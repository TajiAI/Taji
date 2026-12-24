//! Plugins installed while Taji runs, from a registry Taji signs. The
//! registry is a directory the setting `taji.plugins.registry` names as a
//! `file://` URL: `index.json`, `index.json.sig` (ed25519 over its exact
//! bytes, under the build's `TAJI_REGISTRY_KEY`; a debug build reads the
//! environment first) and `artifacts/<id>-<version>.tar.gz`, all written by
//! `taji registry pack` ([`pack`]). An entry carries its manifest's text and
//! every file consent shows whole, so each byte the user reads is signed and
//! the artifact is held to it.
//!
//! Consent is [`lines`], one sentence per grant, bound with the artifact's
//! sha256 by [`digest`]; an install or an update answers the digest it was
//! sent or refuses with the lines. [`Installed`] places a plugin through the
//! one run-time seat ([`Registry::seat`]), takes it out again to disable or
//! uninstall it, switches a plugin shipped with this build off and on
//! ([`Record::off`]), and keeps `<state dir>/plugins.json`; its files are
//! `<state dir>/plugins/<id>/package-<first 12 hex of the sha256>/`, the
//! artifact as packed. A written plugin ([`crate::written`]) keeps the same
//! record with its versions in `written`, each in `<id>/<N>/`. A plugin
//! with no `[process]` is a [`Packaged`] one:
//! its skill, link forms and scripts, nothing that runs. An installed plugin
//! may bring data sources, products and `[sign_in]`, joining automatic reads
//! last; another publisher's install forgets its link before the new process
//! starts, and every uninstall forgets it first. An install with no record, or
//! from another publisher, starts its data budget ([`crate::plugin::budget`]) at $0.

pub mod pack;

use crate::wire::Code;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ed25519_dalek::{Signature, VerifyingKey};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use taji_plugin::{
    Build, ChildrenDecl, ColumnDecl, DeskGrant, FieldDecl, Grants, IndicatorDecl, LinkDecl,
    LinkField, Manifest, Net, NodeDecl, OrdersDecl, Plugin, ProcessDecl, ProductDecl, PythonDecl,
    SealDecl, SidecarDecl, SignInDecl, SignInKind, SourceDecl, SourceRead, Start, UiDecl, UiItem,
    UiPane, VerbDecl,
};

use taji_brokerage::DataProduct;
use taji_host::relative;
use taji_indicators_host::IndicatorHost;
use taji_pane_layout::{State, Trigger, Watch};

use crate::plugin::readiness::World;
use crate::plugin::{
    Listed, Origin, PluginKind, PluginLayer, PluginPane, PluginSource, Plugins, Registry,
};
use crate::wire::Reply;

/// The setting naming the registry.
pub(crate) const SETTING: &str = "taji.plugins.registry";
/// An artifact's bytes, packed or unpacked, at most.
pub const MAX: u64 = 64 << 20;
const RECORDS: &str = "plugins.json";
const STAGING: &str = "plugins-staging";
const MANIFEST: &str = "taji-plugin.toml";
/// What `enable` and a boot answer when the lines off a package are not its record's.
const CHANGED: &str = "what Taji says of it is not what you agreed to (its package changed on disk, or this Taji describes it differently): install it again";
/// Who publishes a plugin shipped with this build, as its consent's first
/// line and its record name it.
pub(crate) const BUNDLED: &str = "Taji";

/// `index.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub plugins: Vec<Entry>,
}

/// One plugin version the registry offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub publisher: String,
    /// Its `taji-plugin.toml`, the bytes the artifact holds.
    pub manifest: String,
    /// The files consent shows whole ([`shown`]), by path in the package.
    pub texts: BTreeMap<String, String>,
    pub artifact: Artifact,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    /// Relative to the registry directory.
    pub path: String,
    pub sha256: String,
}

/// An installed plugin, as `plugins.json` keeps it by id: `lines` what the
/// user agreed to, without an update's leading line. A written plugin's
/// `version` and `sha256` are its head's, its `publisher` and `lines` empty.
/// A consent to a plugin shipped with this build ([`Installed::consent`]) is
/// `bundled`, its `sha256` its manifest's and its `publisher` [`BUNDLED`];
/// any other plugin shipped with it, turned off, is [`Record::off`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) version: String,
    pub(crate) publisher: String,
    pub(crate) sha256: String,
    pub(crate) lines: Vec<String>,
    pub(crate) enabled: bool,
    /// Its versions where the kernel numbered them; absent reads `null`.
    pub(crate) written: Option<crate::written::Written>,
    /// Whether it is your consent to a plugin shipped with this build; absent reads `false`.
    #[serde(default)]
    pub(crate) bundled: bool,
}

impl Record {
    /// A plugin shipped with this build turned off (`plugins/disable`):
    /// `bundled`, `enabled` false, nothing else.
    fn off() -> Self {
        Self {
            version: String::new(),
            publisher: BUNDLED.into(),
            sha256: String::new(),
            lines: Vec::new(),
            enabled: false,
            written: None,
            bundled: true,
        }
    }
}

/// The ids `plugins.json` records turned off ([`Record::off`]), which a
/// launch leaves out; none where it cannot be read.
pub(crate) fn off(state: &Path) -> std::collections::BTreeSet<String> {
    (load(state).unwrap_or_default().into_iter())
        .filter(|(_, r)| r.bundled && !r.enabled)
        .map(|(id, _)| id)
        .collect()
}

/// What installing takes from the kernel: its state dir, Taji's Python, the
/// sandbox gate, what a process asks through, and the resolver a write's
/// registry runs reach PyPI and npm by (`proxy::system` in the kernel).
#[derive(Clone)]
pub struct Host {
    pub state: PathBuf,
    /// The store whose pulls name each plugin's spend.
    pub store: taji_trading::hub::store::Store,
    pub python: Result<taji_host::Runtime, String>,
    pub gate: Arc<dyn Fn(bool) -> taji_host::Gate + Send + Sync>,
    pub asks: taji_host::Asks,
    pub resolve: taji_host::proxy::Resolve,
}

/// Every installed plugin: its record, and the seat it holds while enabled.
pub struct Installed {
    pub(crate) registry: Arc<Registry>,
    pub(crate) host: Host,
    pub(crate) records: Mutex<BTreeMap<String, Record>>,
    /// Why the boot could not read `plugins.json`: while set, writing the
    /// records would lose the ones it holds, so every change refuses with it.
    unread: Option<String>,
    /// Each enabled record the boot could not seat, held with why.
    pub(crate) refused: Mutex<BTreeMap<String, Held>>,
    /// What each written plugin's processes told, by id ([`crate::written::health`]).
    pub(crate) health: Arc<crate::written::health::Healths>,
    /// One act at a time on each id: an install or switch of it waits for
    /// the one running and reads its record; a write is 409 `busy`. An id
    /// leaves it with the last act holding or waiting for it.
    busy: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

/// Why the boot could not seat an enabled record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Held {
    /// A refusal by this host or the registry: an installed plugin's, or
    /// a written one's for want of a sandbox or a runtime, or a claim.
    Refused(String),
    /// A written plugin's seated version, which itself no longer loads:
    /// its fault, kind `stale`.
    Stale { version: u32, why: String },
}

impl Held {
    /// Plugin `id`'s row's `reason`.
    fn reason(&self, id: &str) -> String {
        match self {
            Self::Refused(why) => why.clone(),
            Self::Stale { version, why } => format!("{id}@{version} no longer loads: {why}"),
        }
    }
}

/// One act on an id, from [`Installed::busy`] or [`Installed::try_busy`],
/// held until dropped.
pub(crate) struct Busy<'a> {
    acts: &'a Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
    id: String,
    lane: Arc<tokio::sync::Mutex<()>>,
    held: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        drop(self.held.take());
        let mut acts = lock(self.acts);
        // `acts` and this act alone hold it: no other act holds or waits.
        if Arc::strong_count(&self.lane) == 2 {
            acts.remove(&self.id);
        }
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn registry_refusal(why: impl std::fmt::Display) -> Reply {
    Reply::refusal(Code::Registry, why)
}

fn artifact_refusal(why: impl std::fmt::Display) -> Reply {
    Reply::refusal(Code::Artifact, why)
}

/// `{error, reason}` of a refusal.
fn said_by(reply: &Reply) -> Value {
    let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    json!({ "error": body["error"], "reason": body["reason"] })
}

/// A refusal's `reason`.
pub(crate) fn reason(reply: &Reply) -> String {
    (said_by(reply)["reason"].as_str())
        .unwrap_or_default()
        .to_string()
}

/// What `plugins/uninstall` answers: the plugin taken out.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Unplugged {
    /// The plugin's id.
    pub id: String,
}

/// The plugins a registry offers, one per entry of its signed index.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Offers(pub Vec<Offer>);

/// One plugin a registry offers.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Offer {
    /// The plugin's id, which `plugins/install` takes.
    pub id: String,
    /// Its manifest's name.
    pub name: String,
    /// Its manifest's `about`, the one line a card shows under its name, control
    /// characters dropped and 200 characters at most; `null` without one.
    pub description: Option<String>,
    /// Its manifest's `[details]` text, plain text, paragraphs split on blank
    /// lines; `null` without one. Its screenshots are served once installed.
    pub details_text: Option<String>,
    /// The version its index entry offers.
    pub version: String,
    /// The publisher its index entry names.
    pub publisher: String,
    /// Its manifest's `[[ui.panes]]` labels.
    pub panes: Vec<String>,
    /// What installing it lets it do, one sentence each: its manifest's own
    /// words only after "it says:", a line naming the installed version or
    /// publisher first where another artifact is installed.
    pub lines: Vec<String>,
    /// The lines the installed one does not hold: every line with none, or from another publisher.
    pub added: Vec<String>,
    /// `hex(sha256(<lines as a JSON array> + "\n" + <the artifact's sha256>))`, the consent `plugins/install` takes.
    pub digest: String,
    /// What `plugins/install` would refuse it with; `null` if nothing.
    pub refused: Option<OfferRefusal>,
    /// The installed record of it; `null` if none.
    pub installed: Option<Installation>,
    /// Its manifest's `[[ui.layers]]`, each with its readiness, as a `GET /read/plugins` row's.
    pub layers: Vec<PluginLayer>,
    /// Its manifest's `[[ui.panes]]`, each with its readiness; absent with none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "OfferUi")]
    pub ui: Option<OfferUi>,
}

/// An offer's window half.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(inline)]
pub struct OfferUi {
    pub panes: Vec<PluginPane>,
}

/// What `plugins/install` refuses an offer with.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OfferRefusal {
    /// A code (`^[a-z_]+$`).
    pub error: String,
    /// The words that say what to change.
    pub reason: String,
}

/// An installed plugin's record.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Installation {
    /// The installed version.
    pub version: String,
    /// The installed publisher.
    pub publisher: String,
    /// Whether the plugin is seated; `false` where a boot check refused it.
    pub enabled: bool,
}

#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The verifying key: the build's, or in a debug build the environment's first.
fn key() -> Option<String> {
    #[cfg(debug_assertions)]
    if let Some(key) = std::env::var("TAJI_REGISTRY_KEY")
        .ok()
        .filter(|k| !k.is_empty())
    {
        return Some(key);
    }
    option_env!("TAJI_REGISTRY_KEY").map(str::to_string)
}

/// The registry directory `state`'s settings name, and the key it verifies under.
fn located(state: &Path) -> Result<(PathBuf, VerifyingKey), Reply> {
    let none = |why: String| Reply::refusal(Code::NoRegistry, why);
    let url = crate::wire::settings::string_in(state, SETTING)
        .ok_or_else(|| none(format!("the setting {SETTING} names no registry")))?;
    let dir = (url.strip_prefix("file://"))
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| none(format!("{SETTING} `{url}` is not a file:// directory")))?;
    Ok((dir, verifying(key())?))
}

/// `key`, 64 hex digits, as the key the index is verified under.
fn verifying(key: Option<String>) -> Result<VerifyingKey, Reply> {
    let none = |why: &str| Reply::refusal(Code::NoRegistry, why);
    let key = key.ok_or_else(|| none("this build holds no registry key"))?;
    unhex(key.trim())
        .and_then(|k| <[u8; 32]>::try_from(k).ok())
        .and_then(|k| VerifyingKey::from_bytes(&k).ok())
        .ok_or_else(|| none("the registry key is not an ed25519 key in 64 hex digits"))
}

/// `dir`'s `index.json`, read once and those bytes checked against
/// `index.json.sig` under `key` before they are parsed.
fn signed(dir: &Path, key: &VerifyingKey) -> Result<Index, Reply> {
    let unsigned = |why: String| Reply::refusal(Code::Signature, why);
    let path = dir.join("index.json");
    let bytes = std::fs::read(&path).map_err(|e| unsigned(format!("{}: {e}", path.display())))?;
    let sig = std::fs::read_to_string(dir.join("index.json.sig"))
        .ok()
        .and_then(|s| unhex(s.trim()))
        .and_then(|s| <[u8; 64]>::try_from(s).ok())
        .ok_or_else(|| unsigned(format!("{}.sig is not 128 hex digits", path.display())))?;
    key.verify_strict(&bytes, &Signature::from_bytes(&sig))
        .map_err(|_| {
            unsigned(format!(
                "{} does not match its signature under this build's registry key",
                path.display()
            ))
        })?;
    serde_json::from_slice(&bytes).map_err(|e| registry_refusal(format!("{}: {e}", path.display())))
}

/// The files of a package consent shows whole: every skill file, its
/// `python.lock`, and each indicator's script.
fn shown(m: &Manifest) -> Vec<&str> {
    let mut files: Vec<&str> = m.skill.iter().map(String::as_str).collect();
    files.extend(m.indicators.iter().filter_map(|i| i.source.as_deref()));
    let lock = (m.process.as_ref())
        .and_then(|p| p.python.as_ref())
        .and_then(|p| p.lock.as_deref());
    files.extend(lock);
    files.sort_unstable();
    files.dedup();
    files
}

/// `e`'s manifest, parsed, holding `e`'s id and version, its `texts`
/// exactly the files [`shown`] names.
fn checked(e: &Entry) -> Result<Manifest, Reply> {
    let m = Manifest::try_parse(&e.manifest).map_err(|why| Reply::refusal(Code::Manifest, why))?;
    let named = format!("the entry {} {}", e.id, e.version);
    if (m.id.as_str(), m.version.as_str()) != (e.id.as_str(), e.version.as_str()) {
        return Err(registry_refusal(format!(
            "{named}: its manifest is {} {}",
            m.id, m.version
        )));
    }
    let held: Vec<&str> = e.texts.keys().map(String::as_str).collect();
    if held != shown(&m) {
        return Err(registry_refusal(format!(
            "{named}: texts holds {held:?}; its manifest shows {:?}",
            shown(&m)
        )));
    }
    Ok(m)
}

/// A manifest's own words: control characters dropped, 200 characters at most.
fn said(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// [`said`], in curly quotes.
fn quoted(s: &str) -> String {
    format!("“{}”", said(s))
}

/// `a, b and c`.
fn listed(words: &[String]) -> String {
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => words.concat(),
    }
}

/// Each requirement line of a hashed requirements file, `name version`.
fn packages(lock: &str) -> Vec<String> {
    (lock.lines())
        .filter(|l| {
            !l.is_empty() && !l.starts_with(|c: char| c.is_whitespace() || c == '#' || c == '-')
        })
        .map(|l| {
            let req = l.split([' ', ';', '\\']).next().unwrap_or(l);
            match req.split_once("==") {
                Some((name, version)) => format!("{name} {version}"),
                None => req.to_string(),
            }
        })
        .collect()
}

/// The host of a URL: what sits between its scheme and its path.
pub(crate) fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// What consent shows of `m`, published by `publisher`, `texts` the files
/// [`shown`] names: one sentence per grant. Every table is destructured
/// whole, so a field a later change adds does not compile until it has a
/// sentence here or is named as none.
#[must_use]
pub fn lines(m: &Manifest, publisher: &str, texts: &BTreeMap<String, String>) -> Vec<String> {
    let Manifest {
        id,
        name,
        version,
        about: _,
        free: _,
        terms: _,
        mark: _,
        card: _,
        details: _,
        claims: _,
        skill,
        desk_records,
        notices,
        verbs,
        nodes,
        fields,
        indicators,
        grants,
        taji: _,
        process,
        sidecars,
        link,
        sources,
        sign_in,
        orders,
        products,
        ui,
    } = m;
    let Grants {
        net: Net { hosts },
        reads,
        desks,
    } = grants;
    let mut out = vec![format!(
        "{} ({id}) {}, published by {}.",
        said(name),
        said(version),
        said(publisher)
    )];
    // A key that rides `posts` can place orders at its vendor, and `[orders]`
    // proposes strategies, each said by its own line; then no line says the plugin places none.
    let places_nothing = orders.is_none()
        && sign_in.as_ref().is_none_or(|s| s.posts.is_empty())
        && !ui.as_ref().is_some_and(|ui| ui.trades);
    if let Some(OrdersDecl {
        classes,
        kinds,
        reprice: _,
        runs: _,
    }) = orders
    {
        let classes: Vec<String> = classes.iter().map(|c| c.wire().to_string()).collect();
        let kinds: Vec<&str> = kinds.iter().map(|k| k.wire()).collect();
        out.push(format!(
            "Proposes strategies that place {} orders ({}) on an account you choose; none trades until you arm it in Taji's window.",
            listed(&classes),
            kinds.join(", ")
        ));
    }
    if places_nothing {
        out.push("Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.".into());
    }
    if let Some(ProcessDecl {
        run,
        call_timeout_s: _,
        python,
        bun,
        start,
        children,
    }) = process
    {
        let program = said(&run[0]);
        out.push(match (python, bun) {
            (Some(_), _) => format!(
                "Runs its own Python script, {program}, on Taji's Python, confined to its own folder."
            ),
            (None, Some(_)) => format!(
                "Runs its own TypeScript script, {program}, on Taji's Bun, confined to its own folder."
            ),
            (None, None) => format!("Runs its own program, {program}, confined to its own folder."),
        });
        if let Some(PythonDecl {
            lock: Some(lock),
            packages: _,
        }) = python
        {
            let packages = packages(texts.get(lock).map_or("", String::as_str));
            out.push(format!(
                "Installs {} Python packages from PyPI into its own environment: {}.",
                packages.len(),
                packages.join(", ")
            ));
        }
        for SidecarDecl {
            name,
            run,
            runtime: _,
            source: _,
        } in sidecars
        {
            out.push(format!(
                "Runs {} in the sandbox as its helper {}, reaching only its own hosts.",
                said(&run[0]),
                quoted(name)
            ));
        }
        if *start == Start::Boot {
            out.push("Runs from the moment Taji starts, whether or not anything reads it.".into());
        }
        if let Some(ChildrenDecl { max, env: _ }) = children {
            out.push(format!(
                "Starts up to {max} programs of its own in the sandbox, each reaching at most its own hosts."
            ));
        }
    }
    if hosts.is_empty() && sign_in.as_ref().is_none_or(|s| s.hosts.is_empty()) {
        out.push("Has no network access.".into());
    }
    out.extend(
        hosts
            .iter()
            .map(|host| format!("Connects to {}.", said(host))),
    );
    out.extend(
        (reads.iter())
            .map(|read| format!("Reads {read} from Taji, from any source you have linked.")),
    );
    for grant in desks {
        out.push(match grant {
            DeskGrant::Documents => {
                "Reads any file you keep in a desk's documents, one at a time and 1 MiB at most."
                    .into()
            }
        });
    }
    let mut source_products = Vec::new();
    let mut source_classes = Vec::new();
    for SourceDecl {
        id: source,
        reads,
        permits: _,
        bars: _,
    } in sources
    {
        for SourceRead {
            class,
            product,
            span,
            capacity: _,
            delay_s,
            fills: _,
            by_order: _,
        } in reads.iter().flatten()
        {
            let product = said(product);
            let class = said(class);
            let span = match delay_s {
                None => said(span),
                Some(0) => format!("{}, declared live", said(span)),
                Some(s) if *s < 60 => format!("{}, declared {s} s delayed", said(span)),
                Some(s) => format!("{}, declared {} min delayed", said(span), s / 60),
            };
            out.push(format!(
                "Serves {product} for {class} ({span}) as the data source {source}."
            ));
            if !source_products.contains(&product) {
                source_products.push(product);
            }
            if !source_classes.contains(&class) {
                source_classes.push(class);
            }
        }
    }
    if !source_products.is_empty() {
        out.push(format!(
            "Serves {} of {}. It joins your automatic reads after every source you have: it answers when none of them serves or lists what is asked, or while those above it are off or down. Its rows can then price what you see and anything that acts on those reads. You can move it up or switch it off in Link.",
            source_products.join(", "),
            source_classes.join(", ")
        ));
    }
    for ProductDecl {
        name: product,
        description,
        shape: _,
        store: _,
        model: _,
        words,
        columns,
        needs: _,
        figures: _,
        piece_s: _,
        reach_s: _,
    } in products
    {
        let columns: Vec<String> = (columns.iter())
            .map(
                |ColumnDecl {
                     name,
                     r#type,
                     nullable: _,
                     unit: _,
                     estimated: _,
                     fold: _,
                     doc: _,
                 }| {
                    format!("{name} {}", json!(r#type).as_str().unwrap_or_default())
                },
            )
            .collect();
        let words = if words.is_empty() {
            String::new()
        } else {
            let words: Vec<&str> = words.iter().map(|w| w.name.as_str()).collect();
            format!(", taking the words {}", words.join(", "))
        };
        out.push(format!(
            "Defines the data product {id}.{product} ({}){words}; it says: {}",
            columns.join(", "),
            quoted(description)
        ));
    }
    if let Some(SignInDecl {
        kind,
        hosts,
        seal,
        posts,
        authorize,
        token,
        scopes,
        audience,
        resource,
        callback,
        client_auth: _,
        pkce: _,
    }) = sign_in
    {
        let hosts = listed(&hosts.iter().map(|h| said(h)).collect::<Vec<_>>());
        out.push(match kind {
            SignInKind::Key => format!(
                "Asks for your API key, keeps it in your vault and sends it only to {hosts}; the plugin is never handed it."
            ),
            SignInKind::Oauth => {
                let asking = scopes
                    .as_ref()
                    .map_or(String::new(), |s| format!(", asking for {}", said(s)));
                let audience = audience
                    .as_ref()
                    .map_or(String::new(), |a| format!(", audience {}", said(a)));
                let resource = resource
                    .as_ref()
                    .map_or(String::new(), |r| format!(", resource {}", said(r)));
                format!(
                    "Signs you in at {} with your own app's client id and secret{asking}{audience}{resource}, on the callback {}; keeps them and the tokens in your vault and sends them only to {hosts}; the plugin is never handed them.",
                    said(host_of(authorize.as_deref().unwrap_or_default())),
                    said(callback.as_deref().unwrap_or_default())
                )
            }
        });
        if let Some(token) = token {
            out.push(format!("Refreshes your sign-in at {}.", said(token)));
        }
        for SealDecl { url, fields } in seal {
            out.push(format!(
                "Moves {} from {}'s answers into your vault.",
                listed(&fields.iter().map(|f| said(f)).collect::<Vec<_>>()),
                said(url)
            ));
        }
        out.extend(
            (posts.iter()).map(|prefix| {
                format!(
                    "Can use your key for anything it permits at {}, including orders if it is a brokerage key.",
                    said(prefix)
                )
            }),
        );
    }
    for LinkDecl {
        form: _,
        env: _,
        kind: _,
        group: _,
        title,
        lede: _,
        next: _,
        risk: _,
        act: _,
        waiting: _,
        paste: _,
        brief: _,
        relink: _,
        redo: _,
        refusals: _,
        holds: _,
        fields,
        sources: _,
        steps: _,
        pairs: _,
        after: _,
        after_open: _,
    } in link
    {
        let labels: Vec<String> = (fields.iter())
            .map(
                |LinkField {
                     name: _,
                     label,
                     kind: _,
                     default: _,
                     help: _,
                     held: _,
                     on: _,
                 }| quoted(label),
            )
            .collect();
        let asks = if labels.is_empty() {
            "nothing".to_string()
        } else {
            listed(&labels)
        };
        out.push(format!(
            "Adds the link form {}: asks you for {asks}; secrets go to your vault.",
            quoted(title)
        ));
    }
    for VerbDecl {
        route,
        name,
        description,
        schema: _,
        answers: _,
        held: _,
        scopes,
    } in verbs
    {
        let tool = name
            .as_ref()
            .map_or(String::new(), |name| format!(", your agent's tool {name}"));
        let scopes: Vec<String> = scopes.iter().map(ToString::to_string).collect();
        out.push(format!(
            "Adds the verb {route}{tool} for {}; it says: {}",
            listed(&scopes),
            quoted(description)
        ));
    }
    if process.is_some() && !verbs.is_empty() {
        out.push("Can ask for data purchases while its verbs run, up to a budget you set for it, which starts at $0.".into());
    }
    for NodeDecl { path, description } in nodes {
        out.push(format!(
            "Adds the node {path}; it says: {}",
            quoted(description)
        ));
    }
    for FieldDecl {
        node,
        key,
        description,
    } in fields
    {
        let node = if node.is_empty() { "the root" } else { node };
        out.push(format!(
            "Adds the key {key} to {node}; it says: {}",
            quoted(description)
        ));
    }
    if *desk_records {
        out.push("Keeps records for each desk in its own folder. Deleting a desk deletes them; a desk snapshot does not carry them.".into());
    }
    if *notices {
        out.push("Can show notices in Taji's window, at most one every 30 s.".into());
    }
    for IndicatorDecl {
        name,
        source,
        needs: _,
        category: _,
        description: _,
    } in indicators
    {
        let line = format!("Adds the indicator {name} to the chart's catalog.");
        out.push(match source {
            Some(path) => {
                let text = texts.get(path).map_or("", String::as_str);
                format!("{line} Its script ({path}):\n{text}")
            }
            None => line,
        });
    }
    if let Some(UiDecl {
        panes,
        items,
        layers: _,
        trades,
    }) = ui
    {
        out.push(
            "Adds to Taji's window, drawn by its own code in frames with no network and no token."
                .into(),
        );
        for UiPane { kind, label, .. } in panes {
            out.push(format!("Adds the pane {} ({kind}).", quoted(label)));
        }
        for UiPane { label, .. } in panes.iter().filter(|p| p.page) {
            out.push(format!(
                "Adds {} to Taji's left bar as a page.",
                quoted(label)
            ));
        }
        for UiItem {
            slot, id, label, ..
        } in items
        {
            out.push(if slot == "composer.command@1" {
                let word = id.split_once('.').map_or(id.as_str(), |(_, word)| word);
                format!("Adds the command /{word} to the composer.")
            } else {
                format!("Adds {} to the chart's menu.", quoted(label))
            });
        }
        out.extend((m.ui_reads().iter()).map(|product| {
            format!("Its panes read {product} from Taji, from any source you have linked.")
        }));
        out.extend((verbs.iter()).map(|v| format!("Its panes may call its verb {}.", v.route)));
        if !panes.is_empty() {
            out.push("Its panes read what Taji computes from market data: option scans and surfaces, calendars, seasonals and data status.".into());
        }
        if *trades {
            out.push("Its panes read every account's positions, orders and fills, stage orders in your ticket and ask to send them; each send waits for your approval.".into());
        }
        if places_nothing {
            out.push("Its panes place no orders.".into());
        }
        out.push("Its panes can draw anything inside their own frame, including a form that looks like Taji's: Taji asks for a password or a key only while the title bar of its window reads “Taji is asking”.".into());
    }
    if !skill.is_empty() {
        out.push(format!(
            "Adds to your agent's skill, under references/plugins/{id}/: {} ({} KiB). Their text is shown below.",
            listed(&skill.iter().map(|p| said(p)).collect::<Vec<_>>()),
            skill_size(skill, texts).div_ceil(1024)
        ));
    }
    for path in skill {
        let text = texts.get(path).map_or("", String::as_str);
        out.push(format!(
            "Instructs your agent, in the taji skill ({}):\n{text}",
            said(path)
        ));
    }
    out
}

/// What you consent to before a plugin shipped with this build runs from
/// boot (decision 12): its [`lines`] under [`BUNDLED`], its manifest's
/// sha256 and their [`digest`].
#[derive(Debug, Clone)]
pub(crate) struct Consent {
    pub(crate) lines: Vec<String>,
    pub(crate) sha256: String,
    pub(crate) digest: String,
}

/// Whether `m`'s grant is widened: it runs from boot or declares
/// `[orders]`, so a plugin shipped with this build declaring either waits
/// for your consent.
pub(crate) fn widened(m: &Manifest) -> bool {
    m.orders.is_some() || (m.process.as_ref()).is_some_and(|p| p.start == Start::Boot)
}

/// What you consent to before `m`, a plugin shipped with this build whose
/// package is `code`, runs.
///
/// # Errors
/// The sentence naming its manifest or a file consent shows that cannot be read.
pub(crate) fn consent(code: &Path, m: &Manifest) -> Result<Consent, String> {
    let path = code.join(MANIFEST);
    let manifest = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lines = lines(m, BUNDLED, &texts_of(code, m)?);
    let sha256 = sha256(&manifest);
    let digest = digest(&lines, &sha256);
    Ok(Consent {
        lines,
        sha256,
        digest,
    })
}

/// 409 `consent {lines, digest}`: read `consent`'s lines, then consent to them.
fn asked(consent: &Consent) -> Reply {
    Reply::refusal_with(
        Code::Consent,
        "Read what this plugin may do, then consent to it.",
        json!({ "lines": consent.lines, "digest": consent.digest }),
    )
}

/// `hex(sha256(<lines as a JSON array> ++ "\n" ++ sha256))`: what an install
/// must send back to show it was shown exactly these lines for exactly this
/// artifact.
#[must_use]
pub fn digest(lines: &[String], sha256: &str) -> String {
    let mut bytes = serde_json::to_vec(lines).expect("strings serialize");
    bytes.push(b'\n');
    bytes.extend_from_slice(sha256.as_bytes());
    self::sha256(&bytes)
}

/// One Desk as an offer reads it: how a line names it, its alerts, and its
/// own scripts' names at their newest version.
pub struct Desk {
    pub named: String,
    pub watches: Vec<Watch>,
    pub customs: Vec<String>,
}

/// Every Desk the list holds, as an offer reads it.
#[must_use]
pub fn desks(listings: &[crate::wire::DeskListing], host: &IndicatorHost) -> Vec<Desk> {
    (listings.iter())
        .map(|l| Desk {
            named: (l.meta.name.as_deref())
                .map_or_else(|| format!("the Desk {}", l.meta.id), quoted),
            watches: l.meta.watches.clone(),
            customs: (host.customs.current_all(Some(l.meta.id)).iter())
                .map(|v| v.name.clone())
                .collect(),
        })
        .collect()
}

/// The scripts `m` registers, by name.
fn scripts_of(m: &Manifest) -> impl Iterator<Item = &str> {
    (m.indicators.iter())
        .filter(|i| i.source.is_some())
        .map(|i| i.name.as_str())
}

/// What installing `m` over `record`, its seated manifest `old`, does to
/// `desks`: each live alert pinned to a script of `old` at the version it
/// leaves, which `resolve` refuses once `m` is seated; each Desk that holds
/// its own of a script `m` adds, which stays the one its name reads there.
fn notices(
    m: &Manifest,
    record: Option<&Record>,
    old: Option<&Manifest>,
    desks: &[Desk],
) -> Vec<String> {
    let mut out = Vec::new();
    let held: Vec<&str> = old.map(|o| scripts_of(o).collect()).unwrap_or_default();
    if let Some(r) = record.filter(|r| r.version != m.version) {
        for watch in desks.iter().flat_map(|d| &d.watches) {
            let Trigger::Level { symbol, .. } = &watch.trigger else {
                continue;
            };
            if !matches!(watch.state, State::Active | State::Paused) {
                continue;
            }
            let stopped = (crate::watches::operands(watch).into_iter().flatten())
                .filter_map(|plot| plot.name.split_once('@'))
                .find(|(script, at)| *at == r.version && held.contains(script));
            if let Some((script, at)) = stopped {
                let name = (watch.alert.name.clone()).unwrap_or_else(|| watch.message());
                let (name, symbol, version) = (quoted(&name), symbol.key(), said(&m.version));
                out.push(if scripts_of(m).any(|s| s == script) {
                    format!(
                        "Stops the alert {name} on {symbol}: it runs {script}@{at}; set it again on {script}@{version} to keep it."
                    )
                } else {
                    format!(
                        "Stops the alert {name} on {symbol}: it runs {script}@{at}, which {} {version} no longer has.",
                        said(&m.name)
                    )
                });
            }
        }
    }
    for script in scripts_of(m).filter(|s| !held.contains(s)) {
        for desk in desks {
            if desk.customs.iter().any(|name| name == script) {
                out.push(format!(
                    "On {}, {script} stays the desk's own; this plugin's is {script}@{} there.",
                    desk.named,
                    said(&m.version)
                ));
            }
        }
    }
    out
}

/// Whether `record` is `e`'s artifact from `e`'s publisher, which
/// [`installed`] refuses.
fn already(record: &Record, e: &Entry) -> bool {
    record.sha256 == e.artifact.sha256 && record.publisher == e.publisher
}

/// 409 `installed` where `record` is [`already`] `e`.
fn installed(e: &Entry, m: &Manifest, record: Option<&Record>) -> Result<(), Reply> {
    if record.is_some_and(|r| already(r, e)) {
        return Err(Reply::refusal(
            Code::Installed,
            format!("{} {} is installed", said(&m.name), said(&m.version)),
        ));
    }
    Ok(())
}

/// What an offer shows against `record`: the lines, an update's or another
/// publisher's line first (none where `record` is [`already`] `e`), then
/// what it does to `desks` ([`notices`]); the lines the record does not
/// hold (every line for another publisher's); the digest.
fn offer(
    e: &Entry,
    m: &Manifest,
    record: Option<&Record>,
    old: Option<&Manifest>,
    desks: &[Desk],
) -> (Vec<String>, Vec<String>, String) {
    let mut shown = notices(m, record, old, desks);
    shown.extend(lines(m, &e.publisher, &e.texts));
    if let Some(r) = record.filter(|r| !already(r, e)) {
        let first = if r.publisher == e.publisher {
            format!(
                "Updates {} from {} to {}.",
                said(&m.name),
                said(&r.version),
                said(&m.version)
            )
        } else {
            format!(
                "{} is installed from {}; this one is published by {}. Its link is not carried over.",
                m.id,
                said(&r.publisher),
                said(&e.publisher)
            )
        };
        shown.insert(0, first);
    }
    let added = match record {
        Some(r) if r.publisher == e.publisher => (shown.iter())
            .filter(|l| !r.lines.contains(l))
            .cloned()
            .collect(),
        _ => shown.clone(),
    };
    let digest = digest(&shown, &e.artifact.sha256);
    (shown, added, digest)
}

/// Why `text`, plugin `id`'s installed `SKILL.md`, is refused: it opens
/// with `---` frontmatter holding `name` (`id`) and a `description` of at
/// most 1,024 characters, and is under 500 lines.
pub(crate) fn skilled(id: &str, text: &str) -> Result<(), String> {
    let refused = |why: String| Err(format!("{id}'s SKILL.md {why}"));
    let Some((front, _)) = (text.strip_prefix("---\n")).and_then(|rest| rest.split_once("\n---\n"))
    else {
        return refused("opens with no frontmatter: `---`, `name` and `description`, `---`".into());
    };
    let key = |key: &str| {
        (front.lines()).find_map(|l| {
            Some(
                l.strip_prefix(key)?
                    .strip_prefix(':')?
                    .trim()
                    .trim_matches('"'),
            )
        })
    };
    if key("name") != Some(id) {
        return refused(format!("frontmatter's `name` is not `{id}`"));
    }
    match key("description") {
        None | Some("") => return refused("frontmatter holds no `description`".into()),
        Some(d) if d.chars().count() > 1024 => {
            return refused("frontmatter's `description` is over 1,024 characters".into());
        }
        Some(_) => {}
    }
    if text.lines().count() >= 500 {
        return refused("is 500 lines or more".into());
    }
    Ok(())
}

/// The bytes `skill`'s files hold together in `texts`.
fn skill_size(skill: &[String], texts: &BTreeMap<String, String>) -> usize {
    skill
        .iter()
        .filter_map(|p| texts.get(p))
        .map(String::len)
        .sum()
}

/// Why `m`'s skill files, read into `texts`, are refused: its `SKILL.md`
/// [`skilled`] refuses, or they pass [`taji_plugin::SKILL_BYTES`] together.
pub(crate) fn skills(m: &Manifest, texts: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(text) = texts
        .get("SKILL.md")
        .filter(|_| m.skill.iter().any(|p| p == "SKILL.md"))
    {
        skilled(&m.id, text)?;
    }
    taji_plugin::skill_bytes(&m.id, skill_size(&m.skill, texts))
}

/// Install's own rules, then [`Registry::weigh`], before any file is written
/// or any process started: what this kernel would never seat is never run.
/// `texts` are the files its lines show ([`shown`]); `record` the id's own.
///
/// # Errors
/// 409 `unsupported` for a verb, node, field, product or sidecar with no `[process]`;
/// 409 `claim` for a written plugin's id, an id this
/// build, `TAJI_PLUGINS`, the package or a first-party provider, venue or key record holds,
/// or a claim the registry refuses; 409 `manifest` for skill files
/// [`skills`] refuses or a process rule it breaks; 400 `reads` for a pane's `reads` entry [`reads`]
/// refuses or a `[grants] reads` word [`crate::plugin::granted`] refuses.
pub(crate) fn admit(
    m: &Manifest,
    texts: &BTreeMap<String, String>,
    record: Option<&Record>,
    registry: &Registry,
) -> Result<(), Reply> {
    let unsupported = |why: String| Reply::refusal(Code::Unsupported, why);
    let id = &m.id;
    if record.is_some_and(|r| r.written.is_some()) {
        return Err(Reply::refusal(
            Code::Claim,
            format!(
                "{id} is a plugin written on this machine: a registry plugin takes an id of its own"
            ),
        ));
    }
    if registry.boots(id) {
        return Err(Reply::refusal(
            Code::Claim,
            format!("{id} is a plugin this build or TAJI_PLUGINS adds"),
        ));
    }
    if let Some(dir) = registry.reserves(id) {
        return Err(Reply::refusal(
            Code::Claim,
            format!(
                "{id} ships in this Taji's package, at {}: a registry plugin takes an id of its own",
                dir.display()
            ),
        ));
    }
    if crate::plugin::first_party(id) {
        return Err(Reply::refusal(
            Code::Claim,
            format!("{id} is a first-party provider's, venue's or key record's word"),
        ));
    }
    needs_no_process(m).map_err(unsupported)?;
    skills(m, texts).map_err(|why| Reply::refusal(Code::Manifest, why))?;
    let panes = m.ui.iter().flat_map(|ui| &ui.panes);
    for (pane, read) in panes.flat_map(|p| p.reads.iter().map(move |r| (p, r))) {
        if !reads(m, read) {
            return Err(Reply::refusal(
                Code::Reads,
                format!(
                    "[[ui.panes]] `{}`: reads `{read}` is no GET the route table or {id}'s products hold",
                    pane.kind
                ),
            ));
        }
    }
    crate::plugin::granted(m).map_err(|why| Reply::refusal(Code::Reads, why))?;
    (m.runs_on(taji_plugin::API))
        .and_then(|()| crate::plugin::process_admits(m))
        .map_err(|why| Reply::refusal(Code::Manifest, why))?;
    taji_host::proxy::Hosts::installed(&m.grants.net.hosts)
        .map_err(|why| Reply::refusal(Code::Manifest, why))?;
    if let Some(sign_in) = &m.sign_in {
        taji_host::proxy::Hosts::installed_sign_in(&sign_in.hosts)
            .map_err(|why| Reply::refusal(Code::Manifest, why))?;
    }
    registry
        .weigh(m)
        .map_err(|why| Reply::refusal(Code::Claim, why))
}

/// Whether a pane's `read` is a `GET` the header table atop `wire/mod.rs`
/// documents or `/get/<id>.<name>`, one of `m`'s products. A `<…>` segment
/// binds any one, `<product>` only a core product's word; a catch-all
/// (`<path>`, a trailing `…`) binds none, as it would bind every read.
fn reads(m: &Manifest, read: &str) -> bool {
    let asked: Vec<&str> = read.split('/').collect();
    let binds = |route: &str| {
        let row: Vec<&str> = route.split('/').collect();
        !matches!(row.last(), Some(&("<path>" | "…")))
            && row.len() == asked.len()
            && (row.iter().zip(&asked)).all(|(r, a)| match *r {
                "<product>" => DataProduct::ALL.iter().any(|p| p.wire() == *a),
                r => r == *a || (r.starts_with('<') && r.ends_with('>')),
            })
    };
    (m.products.iter()).any(|p| read == format!("/get/{}.{}", m.id, p.name))
        || (crate::wire::routes::documented().iter()).any(|d| d.method == "GET" && binds(&d.route))
}

/// `<state dir>/plugins/<id>/package-<sha12>`.
fn package(state: &Path, id: &str, sha256: &str) -> PathBuf {
    let sha12: String = sha256.chars().take(12).collect();
    state
        .join("plugins")
        .join(id)
        .join(format!("package-{sha12}"))
}

/// Removes `home`, an id's `<state dir>/plugins/<id>/`, where nothing is
/// left in it but its ended runs' `run/`: a new id's refused or check-only
/// write, or at boot an id's that no record names and the registry does not
/// boot (a compiled-in plugin's home holds its sidecars' logs alone), after
/// the reap.
pub(crate) fn vacated(home: &Path) {
    let alone = (std::fs::read_dir(home).into_iter().flatten())
        .all(|entry| entry.is_ok_and(|e| e.file_name() == "run"));
    if alone {
        let _ = std::fs::remove_dir_all(home.join("run"));
        let _ = std::fs::remove_dir(home);
    }
}

/// Removes `home`, a plugin's `<state dir>/plugins/<id>/` or a directory in it, whole. A process
/// plugin may have made a folder of its own `data/` unwritable from inside
/// its sandbox, so on Unix each directory is first given back its owner's
/// rwx through a handle opened in its parent's, never through a link. An
/// absent `home` is removed already.
pub(crate) fn removed(home: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    match writable(rustix::fs::CWD, home) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        held => held?,
    }
    std::fs::remove_dir_all(home)
}

/// The directory `name` in `at`, and each directory under it, made owner
/// rwx; a link is never opened, so nothing outside is touched.
#[cfg(unix)]
pub(crate) fn writable<P: rustix::path::Arg + Copy>(
    at: impl std::os::fd::AsFd,
    name: P,
) -> std::io::Result<()> {
    use rustix::fs::{AtFlags, Dir, FileType};
    let dir = owned(at, name)?;
    for entry in Dir::read_from(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == c"." || name == c".." {
            continue;
        }
        let kind = match entry.file_type() {
            FileType::Unknown => {
                let stat = rustix::fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
                FileType::from_raw_mode(stat.st_mode)
            }
            kind => kind,
        };
        if kind == FileType::Directory {
            writable(&dir, name)?;
        }
    }
    Ok(())
}

/// The directory `name` in `at`, opened without following a link and given
/// its owner's rwx through that handle; one its owner may not read is first
/// given it through [`unlocked`], which needs no access to it.
#[cfg(unix)]
pub(crate) fn owned<P: rustix::path::Arg + Copy>(
    at: impl std::os::fd::AsFd,
    name: P,
) -> std::io::Result<std::os::fd::OwnedFd> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dir = match rustix::fs::openat(&at, name, flags, Mode::empty()) {
        Err(rustix::io::Errno::ACCESS) => {
            unlocked(&at, name)?;
            rustix::fs::openat(&at, name, flags, Mode::empty())?
        }
        opened => opened?,
    };
    rustix::fs::fchmod(&dir, Mode::RWXU)?;
    Ok(dir)
}

/// The directory `name` in `at`, never a link, made owner rwx without being
/// opened for reading: through an `O_PATH` handle's `/proc/self/fd` entry,
/// since Linux's `fchmod` refuses that handle and its `fchmodat` has no
/// `AT_SYMLINK_NOFOLLOW`.
#[cfg(target_os = "linux")]
fn unlocked<P: rustix::path::Arg>(at: impl std::os::fd::AsFd, name: P) -> std::io::Result<()> {
    use rustix::fs::{Mode, OFlags};
    use std::os::fd::AsRawFd;
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dir = rustix::fs::openat(at, name, flags, Mode::empty())?;
    let entry = format!("/proc/self/fd/{}", dir.as_raw_fd());
    Ok(rustix::fs::chmod(entry.as_str(), Mode::RWXU)?)
}

/// The directory `name` in `at`, never a link, made owner rwx without being
/// opened for reading.
#[cfg(all(unix, not(target_os = "linux")))]
fn unlocked<P: rustix::path::Arg>(at: impl std::os::fd::AsFd, name: P) -> std::io::Result<()> {
    use rustix::fs::{AtFlags, Mode};
    Ok(rustix::fs::chmodat(
        at,
        name,
        Mode::RWXU,
        AtFlags::SYMLINK_NOFOLLOW,
    )?)
}

/// Removes the kernel's own scratch a write or a lay it did not finish left:
/// each plugin's `check-`, `work-` and `lint-` directories, and under each
/// runtime's environments a registry run's `run-` scratch and an unfinished
/// lay's `.tmp`. A laid environment and a version stay.
fn unfinished(state: &Path) {
    let within = |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().flatten();
    let name = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
    let checks = (within(state.join("plugins")).flat_map(|id| within(id.path()))).filter(|entry| {
        ["check-", "work-", "lint-"]
            .iter()
            .any(|p| name(entry).starts_with(p))
    });
    let lays = (["python", "bun"].into_iter())
        .flat_map(|runtime| within(state.join(runtime).join("envs")))
        .filter(|entry| {
            let name = name(entry);
            name.starts_with("run-") || name.ends_with(".tmp")
        });
    for left in checks.chain(lays) {
        log::info!(
            "plugins: removed {}, left unfinished",
            left.path().display()
        );
        let _ = std::fs::remove_dir_all(left.path());
    }
}

/// Unpacks the gzipped tar `gz` into `into`: regular files and directories
/// only, every path relative and inside it, each named once
/// case-insensitively, files 0644 or 0755 by their owner's execute bit, at
/// most [`MAX`] bytes in all.
fn unpack(gz: &[u8], into: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(gz));
    let mut seen: BTreeMap<String, (String, bool)> = BTreeMap::new();
    let mut total = 0u64;
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let rel = relative(&raw)?;
        let kind = entry.header().entry_type();
        let dir = kind == tar::EntryType::Directory;
        let name = rel.to_string_lossy().into_owned();
        if let Some((first, was_dir)) = seen.insert(name.to_lowercase(), (name.clone(), dir))
            && !(dir && was_dir && first == name)
        {
            return Err(format!("`{raw}` is in the artifact twice, or as `{first}`"));
        }
        let path = into.join(&rel);
        match kind {
            tar::EntryType::Directory => {
                std::fs::create_dir_all(&path).map_err(|e| format!("{raw}: {e}"))?;
            }
            tar::EntryType::Regular => {
                total += entry.size();
                if total > MAX {
                    return Err(format!("it unpacks to over {} MiB", MAX >> 20));
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("{raw}: {e}"))?;
                }
                let exec = entry.header().mode().is_ok_and(|m| m & 0o100 != 0);
                let mut body = Vec::new();
                (&mut entry)
                    .take(MAX)
                    .read_to_end(&mut body)
                    .map_err(|e| format!("{raw}: {e}"))?;
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(
                    &mut options,
                    if exec { 0o755 } else { 0o644 },
                );
                #[cfg(not(unix))]
                let _ = exec;
                options
                    .open(&path)
                    .and_then(|mut f| f.write_all(&body))
                    .map_err(|e| format!("{raw}: {e}"))?;
            }
            tar::EntryType::Symlink => return Err(format!("`{raw}` is a symlink")),
            tar::EntryType::Link => return Err(format!("`{raw}` is a hard link")),
            other => {
                return Err(format!(
                    "`{raw}` is a {other:?} entry: only files and directories"
                ));
            }
        }
    }
    Ok(())
}

/// Whether the package at `dir` holds `e`'s manifest and texts byte for
/// byte, and, where its `[ui]` holds panes or items, the bundle and icons
/// they load: layers alone draw with no frame.
fn holds(dir: &Path, e: &Entry, m: &Manifest) -> Result<(), String> {
    let texts = (e.texts.iter()).map(|(path, text)| (path.as_str(), text));
    for (file, want) in std::iter::once((MANIFEST, &e.manifest)).chain(texts) {
        let got = std::fs::read(dir.join(relative(file)?)).map_err(|e| format!("{file}: {e}"))?;
        if got != want.as_bytes() {
            return Err(format!("its {file} is not the index's"));
        }
    }
    if let Some(ui) =
        m.ui.as_ref()
            .filter(|ui| !ui.panes.is_empty() || !ui.items.is_empty())
        && let Some(file) = std::iter::once("ui/index.js")
            .chain(ui.icons())
            .find(|file| !dir.join(file).is_file())
    {
        return Err(format!("its [ui] is declared and {file} is missing"));
    }
    Ok(())
}

/// The texts [`shown`] names, read off the package at `dir`.
fn texts_of(dir: &Path, m: &Manifest) -> Result<BTreeMap<String, String>, String> {
    (shown(m).into_iter())
        .map(|file| {
            let text = std::fs::read_to_string(dir.join(relative(file)?))
                .map_err(|e| format!("{file}: {e}"))?;
            Ok((file.to_string(), text))
        })
        .collect()
}

/// `plugins.json` in `state`; none is empty.
///
/// # Errors
/// The sentence naming the file when it cannot be read or does not parse.
fn load(state: &Path) -> Result<BTreeMap<String, Record>, String> {
    let path = state.join(RECORDS);
    let unread = |e: String| {
        format!(
            "{} {e}: no installed plugin is seated or changed until it is fixed and Taji restarts",
            path.display()
        )
    };
    match std::fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| unread(format!("does not parse ({e})")))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(unread(format!("cannot be read ({e})"))),
    }
}

/// Installed plugin `id`'s record `sha256`, version, whether it is
/// enabled and its publisher, as `plugins.json` holds them: what a strategy's row binds of
/// it. A written plugin's and a consent to a bundled one's name no installed
/// package, so are `None`.
pub(crate) fn installed_package(state: &Path, id: &str) -> Option<(String, String, bool, String)> {
    let r = load(state).ok()?.remove(id)?;
    (!r.bundled && r.written.is_none()).then_some((r.sha256, r.version, r.enabled, r.publisher))
}

/// `records` as `plugins.json`, owner-only, written whole or not at all.
fn save(state: &Path, records: &BTreeMap<String, Record>) -> std::io::Result<()> {
    taji_persist::write_owner_only(
        &state.join(RECORDS),
        &serde_json::to_vec_pretty(records).expect("records serialize"),
    )
}

/// The `GET /read/plugins` keys record `r`'s row adds: its process's
/// `sandbox` where it has one; an installed plugin's publisher, or a written
/// one's versions, `added` the hosts its seat added; a consent's, `build`.
fn row(r: &Record, process: Option<&taji_host::Process>, added: Vec<String>) -> Origin {
    let written = r.written.as_ref().map(|w| w.row(added));
    let installed = written.is_none() && !r.bundled;
    Origin {
        source: if written.is_some() {
            PluginSource::Written
        } else if r.bundled {
            PluginSource::Build
        } else {
            PluginSource::Installed
        },
        publisher: installed.then(|| r.publisher.clone()),
        sandbox: process.map(taji_host::Process::sandbox),
        written,
    }
}

/// An installed plugin with no `[process]`: its manifest, and its skill and
/// scripts read off its package. Nothing of it runs.
pub struct Packaged {
    manifest: Manifest,
    skill: Vec<(String, String)>,
    scripts: Vec<(String, String)>,
    mark: Option<Vec<u8>>,
}

/// Why `m`, with no `[process]`, cannot be a plugin without one: a verb,
/// node, field, product or sidecar needs a process to answer or run it.
fn needs_no_process(m: &Manifest) -> Result<(), String> {
    if m.process.is_some() {
        return Ok(());
    }
    let table = [
        ("[[kernel.verbs]]", m.verbs.is_empty()),
        ("[[kernel.nodes]]", m.nodes.is_empty()),
        ("[[kernel.fields]]", m.fields.is_empty()),
        ("[[products]]", m.products.is_empty()),
        ("[[sidecars]]", m.sidecars.is_empty()),
    ]
    .into_iter()
    .find(|(_, none)| !none);
    match table {
        Some((table, _)) => Err(format!("{}: {table} needs a [process]", m.id)),
        None => Ok(()),
    }
}

impl Packaged {
    /// `manifest`'s plugin off `dir`, refused where it needs a `[process]`
    /// it lacks.
    pub(crate) fn read(dir: &Path, manifest: Manifest) -> Result<Self, String> {
        needs_no_process(&manifest)?;
        Ok(Self {
            skill: taji_host::skills(dir, &manifest)?,
            scripts: taji_host::scripts(dir, &manifest)?,
            mark: taji_host::mark(dir, &manifest)?,
            manifest,
        })
    }
}

impl Plugin for Packaged {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }

    fn build(&self, b: &mut Build) {
        for (path, text) in &self.skill {
            b.skill(path, text.clone());
        }
        for (name, source) in &self.scripts {
            b.script(name, source.clone());
        }
        if let Some(bytes) = &self.mark {
            b.mark(bytes.clone());
        }
    }
}

/// A plugin made off its package, idle, and its process where it has one.
pub(crate) type Made = (Arc<dyn Plugin>, Option<taji_host::Process>);

/// `GET /read/plugins`: `registry`'s rows, then `installed`'s records not seated, in
/// the build's `Ties.board` order, a plugin it does not name after them by id;
/// a compiled-in plugin's `relaunch` where its record and this launch disagree.
#[must_use]
pub fn listing(registry: &Registry, installed: &Installed) -> Plugins {
    let mut rows = registry.rows(&World::now(registry));
    let records = lock(&installed.records);
    for row in &mut rows {
        let recorded = records.get(&row.id).and_then(|r| r.written.as_ref());
        if let (Some(listed), Some(w)) = (row.written.as_mut(), recorded) {
            // A write past a pin moves the head, and a pin `follow`, with no seat.
            (listed.head, listed.follow) = (w.head(), w.follow);
        }
    }
    drop(records);
    rows.extend(installed.rows());
    let state = &installed.host.state;
    let vault = crate::entitlements::vault::session();
    let grants = crate::strategies::live::grants(state, vault.as_deref());
    let records = lock(&installed.records);
    for row in &mut rows {
        row.data_budget = crate::plugin::budget::ceiling(state, &row.id);
        row.spent_usd = installed.host.store.spend_of(&row.id);
        let record = (records.get(&row.id))
            .filter(|r| !r.bundled && r.written.is_none())
            .map(|r| (r.publisher.as_str(), r.sha256.as_str()));
        row.live = crate::strategies::live::live_of(grants.as_ref(), &row.id, record);
        if registry.switchable(&row.id) == Some(None) {
            let off = (records.get(&row.id)).is_some_and(|r| r.bundled && !r.enabled);
            row.relaunch = (off != registry.left(&row.id)).then_some(!off);
        }
    }
    drop(records);
    let board = taji_trading::hub::ties::build().board;
    rows.sort_by_key(|row| {
        (
            (board.iter())
                .position(|named| *named == row.id)
                .unwrap_or(board.len()),
            row.id.clone(),
        )
    });
    Plugins(rows)
}

/// `id`'s strategies disarmed ([`crate::strategies::registry::disarm_plugin`]).
fn disarm_strategies(state: &Path, id: &str) -> Result<(), Reply> {
    use crate::strategies::registry::{Refused, disarm_plugin};
    let vault = crate::entitlements::vault::session();
    disarm_plugin(state, vault.as_deref(), id).map_err(|e| match e {
        Refused::Disk(e) => Reply::refusal(Code::Io, format!("{id}: its strategies: {e}")),
        Refused::Locked => Reply::refusal(
            Code::Vault,
            format!("{id}: unlock the vault to disarm its strategies"),
        ),
        other => Reply::refusal(
            Code::Vault,
            format!("{id}: its strategies are not disarmed ({})", other.word()),
        ),
    })
}

fn forget_link(state: &Path, id: &str) -> Result<(), Reply> {
    crate::entitlements::data_key::forget_at(
        state,
        crate::entitlements::vault::session().as_deref(),
        id,
    )
    .map_err(|_| {
        Reply::refusal(
            Code::Vault,
            format!("{id}: unlock the vault to forget its link"),
        )
    })
}

impl Installed {
    /// Boot: removes what an install, a write or a lay the kernel did not
    /// finish left (`<state dir>/plugins-staging/`, every package directory
    /// no record names, [`unfinished`]'s scratch, and the directory of an
    /// id neither recorded nor booted by `registry` left holding nothing but
    /// its runs' logs ([`vacated`]); a
    /// written plugin's numbered versions stay, recorded or not),
    /// then seats each enabled record, its process idle: a written one's
    /// `seated` version, `added` against the version that last started. A
    /// record that fails any check is a row `enabled: false` with the
    /// sentence ([`Installed::boot`] holds a written one). A consent to a
    /// plugin shipped with this build seats it where its lines are the ones
    /// it says now; else it waits for your consent again. A `plugins.json`
    /// that cannot be read removes no package and seats none.
    pub fn open(registry: Arc<Registry>, host: Host) -> Arc<Self> {
        let (records, unread) = match load(&host.state) {
            Ok(records) => (records, None),
            Err(why) => {
                log::warn!("plugins: {why}");
                (BTreeMap::new(), Some(why))
            }
        };
        let _ = std::fs::remove_dir_all(host.state.join(STAGING));
        unfinished(&host.state);
        if unread.is_none() {
            for dir in std::fs::read_dir(host.state.join("plugins"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let id = dir.file_name().to_string_lossy().into_owned();
                let kept = records
                    .get(&id)
                    .map(|r| package(&host.state, &id, &r.sha256));
                for package in std::fs::read_dir(dir.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let path = package.path();
                    let named = package
                        .file_name()
                        .to_string_lossy()
                        .starts_with("package-");
                    if named && kept.as_ref() != Some(&path) {
                        log::info!("plugins: removed {}, which no record names", path.display());
                        let _ = std::fs::remove_dir_all(&path);
                    }
                }
                if kept.is_none() && !registry.boots(&id) {
                    vacated(&dir.path());
                }
            }
        }
        let installed = Self {
            registry,
            host,
            records: Mutex::new(records.clone()),
            unread,
            refused: Mutex::default(),
            health: Arc::default(),
            busy: Mutex::default(),
        };
        // What the boot seated before any record: compiled-in, bundled and `TAJI_PLUGINS` plugins.
        for (id, launcher) in installed.registry.launchers() {
            (installed.health).hear(&id, &launcher, &installed.registry);
        }
        for m in installed.registry.manifests() {
            if let Some(process) = installed.registry.process(&m.id) {
                (installed.health).watch(
                    &m.id,
                    None,
                    &process,
                    (&installed.registry, &installed.host.state),
                );
            }
        }
        for (id, record) in records.iter().filter(|(_, r)| r.bundled) {
            match installed.registry.consent(id) {
                Some((_, consent)) if consent.lines == record.lines => {
                    let seated = (installed.consented(id, &record.lines))
                        .and_then(|(made, dir, _)| installed.seat(&dir, record, made, Vec::new()));
                    match seated {
                        Ok(_) => log::info!("plugin {id}: bundled, consented, seated"),
                        Err(refused) => log::warn!("plugin {id}: refused: {}", reason(&refused)),
                    }
                }
                Some(_) => log::info!(
                    "plugin {id}: what it says is not what you consented to: it waits for your consent again"
                ),
                None => {}
            }
        }
        for (id, record) in records.iter().filter(|(_, r)| r.enabled && !r.bundled) {
            let written = record.written.as_ref();
            let seated = match written.map(|w| w.seated) {
                None => {
                    let dir = package(&installed.host.state, id, &record.sha256);
                    (installed.recorded(id, record))
                        .and_then(|made| installed.seat(&dir, record, made, Vec::new()))
                        .map(drop)
                        .map_err(|reply| Held::Refused(reason(&reply)))
                }
                Some(None) => continue,
                Some(Some(n)) => installed.boot(id, record, n),
            };
            let version = (written.and_then(|w| w.seated)).map_or_else(
                || format!("installed {}", record.version),
                |n| format!("written {n}"),
            );
            match seated {
                Ok(()) => log::info!("plugin {id}: {version}, seated"),
                Err(held) => {
                    log::warn!("plugin {id}: {version}, refused: {}", held.reason(id));
                    if let Held::Stale { version, .. } = &held {
                        installed.health.stale(id, *version, held.reason(id));
                    }
                    lock(&installed.refused).insert(id.clone(), held);
                }
            }
        }
        Arc::new(installed)
    }

    /// Record `r`'s plugin made off its package, idle: the lines off the
    /// package must be the record's, then install's rules.
    ///
    /// # Errors
    /// 409 `manifest` with the parser's sentence when it does not parse; 409
    /// `consent` when the lines are not the record's; [`admit`]'s;
    /// [`Self::made`]'s.
    fn recorded(&self, id: &str, r: &Record) -> Result<Made, Reply> {
        let dir = package(&self.host.state, id, &r.sha256);
        let changed = || Reply::refusal(Code::Consent, CHANGED);
        let text = std::fs::read_to_string(dir.join(MANIFEST)).map_err(|_| changed())?;
        let m = Manifest::try_parse(&text).map_err(|why| Reply::refusal(Code::Manifest, why))?;
        if m.id != id {
            return Err(changed());
        }
        let texts = texts_of(&dir, &m).map_err(|_| changed())?;
        if lines(&m, &r.publisher, &texts) != r.lines {
            return Err(changed());
        }
        admit(&m, &texts, Some(r), &self.registry)?;
        self.made(&dir, m, taji_host::Kind::Installed)
    }

    /// Whether record `r`'s package, installed as `id`, holds a `[process]`.
    pub(crate) fn packaged_runs(&self, id: &str, r: &Record) -> bool {
        let dir = package(&self.host.state, id, &r.sha256);
        std::fs::read_to_string(dir.join(MANIFEST))
            .ok()
            .and_then(|text| Manifest::try_parse(&text).ok())
            .is_some_and(|m| m.process.is_some())
    }

    /// The plugin shipped with this build that `id` names, whose grant is
    /// widened, loaded idle to seat once you consent, its process telling
    /// its health; with the directory it was loaded from and the
    /// [`Consent`] to what was loaded, whose lines are `agreed`.
    ///
    /// # Errors
    /// 409 `manifest` with why it no longer loads; 409 `consent {lines,
    /// digest}` with what it says now where that is not `agreed` (its
    /// package changed on disk since the boot read it).
    fn consented(&self, id: &str, agreed: &[String]) -> Result<(Made, PathBuf, Consent), Reply> {
        let loaded = (self.registry.consented(id))
            .unwrap_or_else(|| Err(format!("{id} is no plugin shipped with this Taji")))
            .map_err(|why| Reply::refusal(Code::Manifest, why))?;
        if loaded.consent.lines != agreed {
            return Err(asked(&loaded.consent));
        }
        let process = loaded.hosted.process().clone();
        (self.health).watch(id, None, &process, (&self.registry, &self.host.state));
        Ok((
            (Arc::new(loaded.hosted), Some(process)),
            loaded.code,
            loaded.consent,
        ))
    }

    /// The plugin whose package is `dir`, idle: a [`taji_host::Hosted`]
    /// loaded as `kind` for a `[process]` manifest, a start's lay resolving
    /// names by the host's resolver, else a [`Packaged`] one. Its process
    /// tells its plugin's health.
    ///
    /// # Errors
    /// 409 `manifest` with the sentence it is refused with.
    pub(crate) fn made(
        &self,
        dir: &Path,
        m: Manifest,
        kind: taji_host::Kind,
    ) -> Result<Made, Reply> {
        let refused = |why: String| Reply::refusal(Code::Manifest, why);
        if m.process.is_none() {
            let packaged = Packaged::read(dir, m).map_err(refused)?;
            return Ok((Arc::new(packaged), None));
        }
        let (gate, id) = (self.host.gate.clone(), m.id.clone());
        let hosted = taji_host::load(
            dir,
            &self.host.state,
            &self.host.python,
            &self.host.asks,
            kind,
            self.host.resolve,
            move |network| gate(network),
        )
        .map_err(|(_, why)| refused(why))?;
        let process = hosted.process().clone();
        let version = match kind {
            taji_host::Kind::Written { version } => Some(version),
            _ => None,
        };
        (self.health).watch(&id, version, &process, (&self.registry, &self.host.state));
        Ok((Arc::new(hosted), Some(process)))
    }

    /// `made`, whose files are `dir`, seated as record `r`'s, `added` the
    /// hosts a written version's seat added: what it replaces answered, for
    /// the caller to stop.
    ///
    /// # Errors
    /// 409 `claim` with the sentence [`Registry::seat`] refuses with.
    pub(crate) fn seat(
        &self,
        dir: &Path,
        r: &Record,
        (plugin, process): Made,
        added: Vec<String>,
    ) -> Result<Option<taji_host::Process>, Reply> {
        let row = row(r, process.as_ref(), added);
        (self.registry.seat(plugin, process, Some(dir), row))
            .map_err(|why| Reply::refusal(Code::Claim, why))
    }

    /// `made`'s process started once, past its hello (a manifest-only plugin
    /// has none), then [`Self::seat`]ed with `added`, which clears the boot's
    /// refusal of `r`'s id: what it replaces answered, for the caller to stop.
    ///
    /// # Errors
    /// 502 `start` with its sentence; [`Self::seat`]'s, the process started
    /// stopped again.
    pub(crate) async fn start_and_seat(
        &self,
        id: &str,
        dir: &Path,
        r: &Record,
        made: Made,
        added: Vec<String>,
    ) -> Result<Option<taji_host::Process>, Reply> {
        let candidate = made.1.clone();
        if let Some(process) = &candidate {
            (process.start().await).map_err(|why| Reply::refusal(Code::Start, why))?;
        }
        match self.seat(dir, r, made, added) {
            Ok(replaced) => {
                lock(&self.refused).remove(id);
                Ok(replaced)
            }
            Err(refused) => {
                if let Some(process) = candidate {
                    process.stop().await;
                }
                Err(refused)
            }
        }
    }

    /// Refuses while the boot could not read `plugins.json`.
    ///
    /// # Errors
    /// 500 `io` with the sentence naming the file.
    pub(crate) fn readable(&self) -> Result<(), Reply> {
        match &self.unread {
            Some(why) => Err(Reply::refusal(Code::Io, why.clone())),
            None => Ok(()),
        }
    }

    /// `id`'s record, where it is an installed plugin's.
    ///
    /// # Errors
    /// [`Self::readable`]'s; 409 `not_installed` for an id with no record, or
    /// one this build or `TAJI_PLUGINS` holds.
    pub(crate) fn record(&self, id: &str) -> Result<Record, Reply> {
        self.readable()?;
        let none = || {
            Reply::refusal(
                Code::NotInstalled,
                format!("{id} is not an installed plugin"),
            )
        };
        if self.registry.boots(id) {
            return Err(none());
        }
        lock(&self.records).get(id).cloned().ok_or_else(none)
    }

    /// Whether the plugin `id` names is seated now.
    pub(crate) fn seated(&self, id: &str) -> bool {
        (self.registry.manifests().iter()).any(|m| m.id == id)
    }

    /// The records as `change` leaves them, written, then held; the records
    /// stay locked throughout, so a change of another id is never lost.
    ///
    /// # Errors
    /// 500 `io`, nothing held changed.
    pub(crate) fn keep_with(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, Record>),
    ) -> Result<(), Reply> {
        let mut held = lock(&self.records);
        let mut records = held.clone();
        change(&mut records);
        let state = &self.host.state;
        save(state, &records).map_err(|e| {
            Reply::refusal(Code::Io, format!("{}: {e}", state.join(RECORDS).display()))
        })?;
        *held = records;
        Ok(())
    }

    /// An act on `id`, not yet holding it.
    fn act(&self, id: &str) -> Busy<'_> {
        let lane = lock(&self.busy).entry(id.to_string()).or_default().clone();
        Busy {
            acts: &self.busy,
            id: id.to_string(),
            lane,
            held: None,
        }
    }

    /// `id` held until dropped, once the act running on it is done.
    pub(crate) async fn busy(&self, id: &str) -> Busy<'_> {
        let mut act = self.act(id);
        act.held = Some(act.lane.clone().lock_owned().await);
        act
    }

    /// `id` held until dropped; `None` while another act on it runs.
    pub(crate) fn try_busy(&self, id: &str) -> Option<Busy<'_>> {
        let mut act = self.act(id);
        act.held = Some(act.lane.clone().try_lock_owned().ok()?);
        Some(act)
    }

    /// `id`'s `GET /read/plugins` row.
    pub(crate) fn row(&self, id: &str) -> Listed {
        (listing(&self.registry, self).0.into_iter())
            .find(|row| row.id == id)
            .expect("a plugin just recorded is listed")
    }

    /// `id` taken out of the registry, its process stopped; the loop told
    /// even where it was not seated, since its row moved.
    pub(crate) async fn take_out(&self, id: &str) {
        lock(&self.refused).remove(id);
        if !self.seated(id) {
            self.registry.moved();
            return;
        }
        if let Some(process) = self.registry.unseat(id) {
            process.stop().await;
        }
    }

    /// `GET /read/plugins/index`: one offer per entry of the signed index,
    /// `refused` what [`installed`] or [`admit`] would answer, `installed` its record.
    ///
    /// # Errors
    /// 503 `no_registry`, 502 `signature`, 502 `registry`, 409 `manifest`.
    pub fn index(&self, desks: &[Desk]) -> Result<Offers, Reply> {
        let (dir, key) = located(&self.host.state)?;
        let index = signed(&dir, &key)?;
        let records = lock(&self.records).clone();
        let seated = self.registry.manifests();
        let world = World::now(&self.registry);
        let offers = (index.plugins.iter())
            .map(|e| {
                let m = checked(e)?;
                let record = records.get(&e.id);
                let old = seated.iter().find(|o| o.id == e.id);
                let (lines, added, digest) = offer(e, &m, record, old, desks);
                let refused = (installed(e, &m, record)
                    .and_then(|()| admit(&m, &e.texts, record, &self.registry))
                    .err())
                .and_then(|r| serde_json::from_slice::<OfferRefusal>(&r.body).ok());
                let installed = record.map(|r| Installation {
                    version: r.version.clone(),
                    publisher: r.publisher.clone(),
                    enabled: r.enabled,
                });
                let panes = (m.ui.iter())
                    .flat_map(|ui| ui.panes.iter().map(|p| p.label.clone()))
                    .collect();
                let listed: Vec<PluginPane> = (m.ui.iter().flat_map(|ui| &ui.panes))
                    .map(|p| PluginPane {
                        kind: p.kind.clone(),
                        label: p.label.clone(),
                        icon: None,
                        page: p.page,
                        props: None,
                        readiness: Vec::new(),
                    })
                    .collect();
                let ui = (!listed.is_empty()).then(|| OfferUi {
                    panes: crate::plugin::panes_of(&m, listed, &world),
                });
                let layers = crate::plugin::layers_of(&m, &world);
                Ok(Offer {
                    id: e.id.clone(),
                    description: m.about.as_deref().map(said),
                    details_text: m.details.as_ref().map(|d| d.text.clone()),
                    name: m.name,
                    version: e.version.clone(),
                    publisher: e.publisher.clone(),
                    panes,
                    lines,
                    added,
                    digest,
                    refused,
                    installed,
                    layers,
                    ui,
                })
            })
            .collect::<Result<Vec<Offer>, Reply>>()?;
        Ok(Offers(offers))
    }

    /// `POST /verb/plugins/install`: installs, or updates, `id` at `version`
    /// once `consent` is its offer's digest; installing enables. Each step
    /// refuses before the next and takes back the files it laid, and the
    /// plugin it would replace serves until the new one is seated. Another
    /// publisher's package forgets the installed one's link once it is laid
    /// and made, before its process starts, and it or an id with no record
    /// starts at a $0 data budget; a start or seat refused after that leaves
    /// the link forgotten and the budget $0.
    ///
    /// # Errors
    /// 503 `no_registry`; 502 `signature`, `registry`, `artifact`, `start`;
    /// 404 `not_found`; 409 `manifest`, `consent {lines, digest}`,
    /// `installed`, `unsupported`, `claim`, `vault`; 500 `io`.
    pub async fn install(
        &self,
        id: &str,
        version: &str,
        consent: &str,
        desks: &[Desk],
    ) -> Result<Listed, Reply> {
        let _busy = self.busy(id).await;
        self.readable()?;
        let (dir, key) = located(&self.host.state)?;
        let index = signed(&dir, &key)?;
        let e = (index.plugins.iter())
            .find(|e| e.id == id && e.version == version)
            .ok_or_else(|| {
                Reply::refusal(
                    Code::NotFound,
                    format!("the registry offers no {id} {version}"),
                )
            })?;
        let m = checked(e)?;
        let record = lock(&self.records).get(id).cloned();
        let old = (self.registry.manifests().into_iter()).find(|o| o.id == id);
        let (lines, _, digest) = offer(e, &m, record.as_ref(), old.as_ref(), desks);
        if consent != digest {
            return Err(Reply::refusal_with(
                Code::Consent,
                "This plugin's permissions changed since you read them. Read them again to install.",
                json!({ "lines": lines, "digest": digest }),
            ));
        }
        installed(e, &m, record.as_ref())?;
        let sha = &e.artifact.sha256;
        admit(&m, &e.texts, record.as_ref(), &self.registry)?;
        let state = &self.host.state;
        let new = package(state, id, sha);
        self.unpacked(&dir, e, &m, &new)?;
        let named = record.as_ref().map(|r| package(state, id, &r.sha256));
        // A refusal past here takes back what the install laid.
        let undo = || match &named {
            None => drop(std::fs::remove_dir_all(state.join("plugins").join(id))),
            Some(old) if *old != new => drop(std::fs::remove_dir_all(&new)),
            Some(_) => {}
        };
        let agreed = self::lines(&m, &e.publisher, &e.texts);
        let made = (self.made(&new, m, taji_host::Kind::Installed)).inspect_err(|_| undo())?;
        // A budget is set by hand for one publisher's plugin, never inherited by another's.
        if record.as_ref().is_none_or(|r| r.publisher != e.publisher) {
            (crate::plugin::budget::cleared(state, id))
                .map_err(|e| {
                    Reply::refusal(Code::Io, format!("{id}'s data budget was not cleared: {e}"))
                })
                .inspect_err(|_| undo())?;
        }
        // Before the start, so the new publisher's process never reaches the old key.
        if record.as_ref().is_some_and(|r| r.publisher != e.publisher) {
            forget_link(state, id).inspect_err(|_| undo())?;
        }
        let r = Record {
            version: e.version.clone(),
            publisher: e.publisher.clone(),
            sha256: sha.clone(),
            lines: agreed,
            enabled: true,
            written: None,
            bundled: false,
        };
        let replaced =
            (self.start_and_seat(id, &new, &r, made, Vec::new()).await).inspect_err(|_| undo())?;
        // On a refusal the new plugin serves this run; the record still names the old package.
        let kept = self.keep_with(|records| {
            records.insert(id.to_string(), r);
        });
        if let Some(old) = replaced {
            old.stop().await;
        }
        kept?;
        // The seat told the loop before the record named the new package: an armed row reloads on this.
        self.registry.moved();
        if let Some(old) = named.filter(|old| *old != new) {
            let _ = std::fs::remove_dir_all(old);
        }
        log::info!("plugin {id}: installed {version} from {}", e.publisher);
        Ok(self.row(id))
    }

    /// `POST /verb/plugins/enable`: the boot path for `id`'s record, its
    /// process started once, seated and recorded enabled; a written
    /// plugin's through [`Self::resume`]; a plugin shipped with this build
    /// whose grant is widened, through [`Self::consent`], which takes
    /// `digest` and `hand`, whether the token is the by-hand one; any other
    /// shipped with it, through [`Self::switch_on`].
    ///
    /// # Errors
    /// 409 `not_installed`; 409 `consent` when what Taji says of its package
    /// is not its record's lines; [`admit`]'s; 404 `version`; 409 `manifest`;
    /// 502 `start`; 409 `claim`; 500 `io`; [`Self::consent`]'s.
    pub async fn enable(
        &self,
        id: &str,
        digest: Option<&str>,
        hand: bool,
    ) -> Result<Listed, Reply> {
        let _busy = self.busy(id).await;
        if let Some((m, consent)) = self.registry.consent(id) {
            return self.consent(&m, consent, digest, hand).await;
        }
        if let Some(dir) = self.registry.switchable(id) {
            return self.switch_on(id, dir.map(Path::to_path_buf)).await;
        }
        let mut r = self.record(id)?;
        if !self.seated(id) {
            if r.written.is_some() {
                // Enable seats its health once it started: its throws before it are past.
                let mark = self.health.mark(id);
                self.resume(id, &mut r).await?;
                self.health.seat_at(id, mark);
            } else {
                let made = self.recorded(id, &r)?;
                let dir = package(&self.host.state, id, &r.sha256);
                self.start_and_seat(id, &dir, &r, made, Vec::new()).await?;
            }
        }
        r.enabled = true;
        self.keep_with(|records| {
            records.insert(id.to_string(), r);
        })?;
        log::info!("plugin {id}: enabled");
        Ok(self.row(id))
    }

    /// Decision 12: `m`, shipped with this build and run from boot, seated
    /// on your consent by hand, `digest` its [`Consent`]'s; its process
    /// started once and the consent recorded, so each boot seats and starts
    /// it until you disable it. Seated already: its row.
    ///
    /// # Errors
    /// 403 `hand` but by hand; [`Self::readable`]'s; 409 `consent
    /// {lines, digest}` for any other digest; [`Self::consented`]'s; 502
    /// `start`; 409 `claim`; 500 `io`.
    async fn consent(
        &self,
        m: &Manifest,
        consent: Consent,
        digest: Option<&str>,
        hand: bool,
    ) -> Result<Listed, Reply> {
        let id = m.id.as_str();
        if !hand {
            let does = if m.orders.is_some() {
                "proposes strategies that place orders"
            } else {
                "runs from the moment Taji starts"
            };
            return Err(Reply::refusal(
                Code::Hand,
                format!(
                    "{} {does} once you consent to it, by hand in Taji's own window",
                    said(&m.name)
                ),
            ));
        }
        self.readable()?;
        if self.seated(id) {
            return Ok(self.row(id));
        }
        if digest != Some(consent.digest.as_str()) {
            return Err(asked(&consent));
        }
        let (made, dir, consent) = self.consented(id, &consent.lines)?;
        let r = Record {
            version: made.0.manifest().version,
            publisher: BUNDLED.into(),
            sha256: consent.sha256,
            lines: consent.lines,
            enabled: true,
            written: None,
            bundled: true,
        };
        self.start_and_seat(id, &dir, &r, made, Vec::new()).await?;
        self.keep_with(|records| {
            records.insert(id.to_string(), r);
        })?;
        log::info!("plugin {id}: consented, seated");
        Ok(self.row(id))
    }

    /// `POST /verb/plugins/disable`: `id` recorded disabled, then taken out
    /// of the registry and its process stopped; its row is a record's,
    /// `reason: "disabled"`. A plugin shipped with this build seated on your
    /// consent has its consent forgotten instead, its process, sidecars and
    /// children ended, and waits for your consent again; any other shipped
    /// with it goes through [`Self::switch_off`].
    ///
    /// # Errors
    /// 409 `not_installed`; 500 `io`, nothing changed.
    pub async fn disable(&self, id: &str) -> Result<Listed, Reply> {
        let _busy = self.busy(id).await;
        if self.registry.consent(id).is_some() && self.seated(id) {
            self.readable()?;
            self.keep_with(|records| {
                records.remove(id);
            })?;
            self.take_out(id).await;
            self.registry.framed(format!("plugins/{id}/health"));
            log::info!("plugin {id}: disabled, waits for your consent");
            return Ok(self.row(id));
        }
        if let Some(dir) = self.registry.switchable(id) {
            return self.switch_off(id, dir.is_some()).await;
        }
        let mut r = self.record(id)?;
        r.enabled = false;
        let written = r.written.is_some();
        self.keep_with(|records| {
            records.insert(id.to_string(), r);
        })?;
        self.take_out(id).await;
        self.registry.framed(format!("plugins/{id}/health"));
        if written {
            self.registry.layouts_framed();
        }
        log::info!("plugin {id}: disabled");
        Ok(self.row(id))
    }

    /// Plugin `id`, shipped with this build, turned off: recorded, so each
    /// launch leaves it out; a bundled package's (`bundled`) taken out now
    /// and its process stopped, a compiled-in one's run on untouched until
    /// the next launch, its row's `relaunch` false.
    ///
    /// # Errors
    /// [`Self::readable`]'s; 500 `io`, nothing changed.
    async fn switch_off(&self, id: &str, bundled: bool) -> Result<Listed, Reply> {
        self.readable()?;
        self.keep_with(|records| {
            records.insert(id.to_string(), Record::off());
        })?;
        if bundled {
            if let Some(process) = self.registry.take_off(id) {
                process.stop().await;
            }
            self.registry.framed(format!("plugins/{id}/health"));
        } else {
            self.registry.framed("plugins".into());
        }
        log::info!("plugin {id}: turned off");
        Ok(self.row(id))
    }

    /// Plugin `id`, shipped with this build, turned on: its record
    /// forgotten; a bundled package's, whose directory is `dir`, seated
    /// again as a launch seats it, its process started once, a compiled-in
    /// one's seated by the next launch, its row's `relaunch` true while this
    /// one left it out.
    ///
    /// # Errors
    /// [`Self::readable`]'s; 409 `manifest`, 502 `start`, 409 `claim`; 500
    /// `io`.
    async fn switch_on(&self, id: &str, dir: Option<PathBuf>) -> Result<Listed, Reply> {
        self.readable()?;
        if let Some(dir) = dir.filter(|_| !self.seated(id)) {
            let path = dir.join(MANIFEST);
            let m = (std::fs::read_to_string(&path).map_err(|e| e.to_string()))
                .and_then(|text| Manifest::try_parse(&text))
                .map_err(|why| {
                    Reply::refusal(Code::Manifest, format!("{}: {why}", path.display()))
                })?;
            let made = self.made(&dir, m, taji_host::Kind::Bundled)?;
            self.start_and_seat(id, &dir, &Record::off(), made, Vec::new())
                .await?;
        } else {
            self.registry.framed("plugins".into());
        }
        self.keep_with(|records| {
            records.remove(id);
        })?;
        log::info!("plugin {id}: turned on");
        Ok(self.row(id))
    }

    /// `POST /verb/plugins/uninstall`: `id`'s strategies disarmed (out of
    /// the vault's index, each `row.json` and snapshot removed: the kernel's
    /// next load cancels their entries and ends their children), its link
    /// forgotten, its record removed, the plugin taken out of the registry
    /// and its process stopped, then `<state dir>/plugins/<id>/` removed;
    /// answers `{id}`.
    ///
    /// # Errors
    /// [`Self::record`]'s, 400 `bad_args` for a written plugin and 409
    /// `vault` (a link or a strategy of it under a locked vault), nothing
    /// changed; 500 `io` when the record cannot be written, its link already
    /// forgotten, or when `<state dir>/plugins/<id>/` cannot be removed, its
    /// record then kept, turned off; a strategy's file that cannot be
    /// removed is 500 `io`, and a vault that will not write 409 `vault`,
    /// before anything else changed.
    pub async fn uninstall(&self, id: &str) -> Result<Unplugged, Reply> {
        let _busy = self.busy(id).await;
        let mut record = self.record(id)?;
        if record.written.is_some() {
            return Err(Reply::refusal(
                Code::BadArgs,
                format!(
                    "{id} is a plugin written on this machine, which uninstall does not remove: disable it to stop it"
                ),
            ));
        }
        disarm_strategies(&self.host.state, id)?;
        forget_link(&self.host.state, id)?;
        self.keep_with(|records| {
            records.remove(id);
        })?;
        self.take_out(id).await;
        let dir = self.host.state.join("plugins").join(id);
        if let Err(e) = removed(&dir) {
            // Kept, so the id's next install never starts on what is left of this one's `data/`.
            let why = format!(
                "{id}: {} not removed ({e}); it stays installed, turned off: uninstall it again",
                dir.display()
            );
            log::warn!("plugin {why}");
            record.enabled = false;
            self.keep_with(|records| {
                records.insert(id.to_string(), record);
            })?;
            self.registry.moved();
            return Err(Reply::refusal(Code::Io, why));
        }
        log::info!("plugin {id}: uninstalled");
        Ok(Unplugged { id: id.to_string() })
    }

    /// Steps (4) and (5): the artifact read once, held to the entry's sha256,
    /// unpacked into staging and held to the entry byte for byte, then
    /// renamed to `new`; a `new` already there (the same artifact from
    /// another publisher) is held to the same check and used as it stands.
    fn unpacked(&self, dir: &Path, e: &Entry, m: &Manifest, new: &Path) -> Result<(), Reply> {
        let path = dir.join(relative(&e.artifact.path).map_err(artifact_refusal)?);
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
            .map_err(|err| artifact_refusal(format!("{}: {err}", path.display())))?;
        if bytes.len() as u64 > MAX {
            return Err(artifact_refusal(format!(
                "{} is over {} MiB",
                path.display(),
                MAX >> 20
            )));
        }
        let got = sha256(&bytes);
        if got != e.artifact.sha256 {
            return Err(artifact_refusal(format!(
                "{}'s sha256 is {got}; the index says {}",
                path.display(),
                e.artifact.sha256
            )));
        }
        let staging = self.host.state.join(STAGING).join(&e.id);
        let _ = std::fs::remove_dir_all(&staging);
        let laid = std::fs::create_dir_all(&staging)
            .map_err(|err| err.to_string())
            .and_then(|()| unpack(&bytes, &staging))
            .and_then(|()| holds(&staging, e, m))
            .and_then(|()| {
                if new.is_dir() {
                    holds(new, e, m)?;
                    let _ = std::fs::remove_dir_all(&staging);
                    return Ok(());
                }
                let parent = new.parent().expect("a package has a plugin directory");
                std::fs::create_dir_all(parent)
                    .and_then(|()| std::fs::rename(&staging, new))
                    .map_err(|err| format!("{}: {err}", new.display()))
            });
        laid.map_err(|why| {
            let _ = std::fs::remove_dir_all(&staging);
            artifact_refusal(why)
        })
    }

    /// Each record not seated: a row `enabled: false`, `reason` `disabled`
    /// or why the boot refused it. A consent to a plugin shipped with this
    /// build is none: the registry rows that plugin.
    #[must_use]
    pub fn rows(&self) -> Vec<Listed> {
        let seated: Vec<String> = (self.registry.manifests().into_iter())
            .map(|m| m.id)
            .collect();
        let refused = lock(&self.refused);
        (lock(&self.records).iter())
            .filter(|(id, r)| !r.bundled && !seated.contains(id))
            .map(|(id, r)| {
                let reason = match refused.get(id) {
                    _ if !r.enabled => "disabled".to_string(),
                    Some(held) => held.reason(id),
                    None => "not seated".to_string(),
                };
                let origin = row(r, None, Vec::new());
                Listed {
                    id: id.clone(),
                    name: id.clone(),
                    version: r.version.clone(),
                    free: false,
                    terms: None,
                    kind: PluginKind::Data,
                    mark: None,
                    card: None,
                    details: None,
                    source: origin.source,
                    publisher: origin.publisher,
                    sandbox: None,
                    enabled: false,
                    reason: Some(reason),
                    written: origin.written,
                    consent: None,
                    relaunch: None,
                    live: None,
                    orders: false,
                    sidecars: Vec::new(),
                    data_budget: Decimal::ZERO,
                    spent_usd: Decimal::ZERO,
                    desk_records: false,
                    notices: false,
                    claims: Vec::new(),
                    verbs: Vec::new(),
                    nodes: Vec::new(),
                    fields: Vec::new(),
                    skill: Vec::new(),
                    indicators: Vec::new(),
                    products: Vec::new(),
                    layers: Vec::new(),
                    panes: Vec::new(),
                    ui: None,
                }
            })
            .collect()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Installed {
    /// A test kernel's: none installed under `state`, nothing to run one on.
    #[must_use]
    pub fn idle(state: &Path) -> Arc<Self> {
        Self::idle_on(state, Arc::default())
    }

    /// [`Self::idle`] beside `registry`'s plugins.
    #[must_use]
    pub fn idle_on(state: &Path, registry: Arc<Registry>) -> Arc<Self> {
        Self::open(
            registry,
            Host {
                state: state.into(),
                store: taji_trading::hub::store::Store::new(state.join("store")),
                python: Err("no Python in a test".into()),
                gate: Arc::new(|_| Err("no sandbox in a test".into())),
                asks: crate::wire::ws::process_asks(Default::default(), None, Arc::new(Vec::new)),
                resolve: offline,
            },
        )
    }
}

/// A resolver that answers no name: a test kernel's registry runs reach no registry.
///
/// # Errors
/// Always.
#[cfg(any(test, feature = "test-support"))]
pub fn offline(_: &str, _: u16) -> std::io::Result<Vec<std::net::SocketAddr>> {
    Err(std::io::Error::other("no network in a test"))
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt;

    use ed25519_dalek::SigningKey;
    use ed25519_dalek::ed25519::signature::Signer;

    use super::*;
    use crate::written::tests::heavy_routes::{plugin as written, stored};

    const SECRET: [u8; 32] = [7; 32];
    static KEY: std::sync::Once = std::sync::Once::new();

    /// A `tiny`-shaped plugin's program: marks its start in its `HOME`, says
    /// its hello as `id`, answers every call `{said: "hi"}`.
    fn program(id: &str) -> String {
        format!(
            r#"#!/bin/sh
: > "$HOME/started"
printf '%s\n' '{{"hello":"taji-plugin/1","id":"{id}"}}'
while IFS= read -r line; do
  case $line in
    *'"id":'*) n=${{line#*\"id\":}}; n=${{n%%[,\}}]*}}; printf '{{"id":%s,"ok":{{"said":"hi"}}}}\n' "$n" ;;
  esac
done
"#
        )
    }

    /// The process plugin `tiny` at `version`, `extra` appended.
    pub(crate) fn tiny(version: &str, extra: &str) -> String {
        format!(
            r#"id = "tiny"
name = "Tiny"
version = "{version}"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[kernel.verbs]]
route = "tiny/say"
description = "Says hi."
schema = {{ type = "object" }}
scopes = ["local"]
{extra}"#
        )
    }

    /// An answer a plugin verb gives, held to the contract as the wire's `post` holds it.
    fn held(route: &str, sent: &Value, done: Result<Value, Reply>) -> Result<Value, Reply> {
        if let Ok(body) = &done {
            crate::wire::answers::conforms(
                "POST",
                route,
                &sent.to_string(),
                200,
                "application/json",
                &body.to_string(),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        }
        done
    }

    /// A test host's sandbox gate: it admits a process, run unsandboxed.
    fn unsandboxed() -> Arc<dyn Fn(bool) -> taji_host::Gate + Send + Sync> {
        Arc::new(|_| Ok(taji_host::Backend::Unsandboxed))
    }

    /// A kernel's registry and installed plugins over a state dir of their own.
    pub(crate) struct Rig {
        root: tempfile::TempDir,
        pub(crate) rt: tokio::runtime::Runtime,
        pub(crate) registry: Arc<Registry>,
        pub(crate) installed: Arc<Installed>,
        /// The Desks every offer and install reads.
        desks: std::cell::RefCell<Vec<Desk>>,
        /// The loop's ends of the registry's wake.
        lanes: crate::data::Lanes,
        /// The Python and the resolver each boot's host holds.
        python: Result<taji_host::Runtime, String>,
        resolve: taji_host::proxy::Resolve,
    }

    impl Rig {
        /// A host with no Python whose registry runs reach no registry ([`offline`]).
        pub(crate) fn new() -> Self {
            Self::with(|_, _| {})
        }

        /// [`Self::new`] under `/tmp` on Unix, whatever `TMPDIR` names, so
        /// a child's directory leaves room for a socket's path.
        pub(crate) fn short() -> Self {
            let root = tempfile::tempdir_in(if cfg!(unix) {
                "/tmp".into()
            } else {
                std::env::temp_dir()
            });
            Self::rooted(
                root.unwrap(),
                Err("no Python in a test".into()),
                offline,
                |_, _| {},
            )
        }

        /// A host on `python` whose registry runs resolve names by `resolve`.
        pub(crate) fn on(
            python: Result<taji_host::Runtime, String>,
            resolve: taji_host::proxy::Resolve,
        ) -> Self {
            Self::rooted(tempfile::tempdir().unwrap(), python, resolve, |_, _| {})
        }

        /// A state dir whose setting names an empty registry, the registry
        /// `build` fills before `Installed::open`.
        fn with(build: impl FnOnce(&mut Registry, &crate::data::Wake)) -> Self {
            let root = tempfile::tempdir().unwrap();
            Self::rooted(root, Err("no Python in a test".into()), offline, build)
        }

        fn rooted(
            root: tempfile::TempDir,
            python: Result<taji_host::Runtime, String>,
            resolve: taji_host::proxy::Resolve,
            build: impl FnOnce(&mut Registry, &crate::data::Wake),
        ) -> Self {
            KEY.call_once(|| {
                let public = hex(SigningKey::from_bytes(&SECRET).verifying_key().as_bytes());
                // SAFETY: once, before any test of this module reads it; no other test reads it.
                unsafe { std::env::set_var("TAJI_REGISTRY_KEY", public) };
            });
            let (state, registry) = (root.path().join("state"), root.path().join("registry"));
            std::fs::create_dir_all(&state).unwrap();
            std::fs::create_dir_all(&registry).unwrap();
            std::fs::write(root.path().join("key"), hex(&SECRET)).unwrap();
            let url = format!("file://{}", registry.display());
            std::fs::write(
                state.join("settings.json"),
                json!({ SETTING: url }).to_string(),
            )
            .unwrap();
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let (wake, lanes) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, Some(&state));
            build(&mut registry, &wake);
            let registry = Arc::new(registry);
            let host = Host {
                store: taji_trading::hub::store::Store::new(state.join("store")),
                state,
                python: python.clone(),
                gate: unsandboxed(),
                asks: crate::wire::ws::process_asks(Default::default(), None, Arc::new(Vec::new)),
                resolve,
            };
            let installed = Self::open(&rt, &registry, host);
            Self {
                root,
                rt,
                registry,
                installed,
                desks: std::cell::RefCell::default(),
                lanes,
                python,
                resolve,
            }
        }

        fn open(
            rt: &tokio::runtime::Runtime,
            registry: &Arc<Registry>,
            host: Host,
        ) -> Arc<Installed> {
            let _in = rt.enter();
            Installed::open(registry.clone(), host)
        }

        /// A kernel booted again on this state dir, its registry runs
        /// resolving names by `resolve` from now on.
        pub(crate) fn reboot_resolving(&mut self, resolve: taji_host::proxy::Resolve) {
            self.resolve = resolve;
            self.reboot();
        }

        /// A kernel booted again on this state dir.
        pub(crate) fn reboot(&mut self) {
            self.reboot_on(unsandboxed());
        }

        /// A kernel booted again on this state dir, on a host whose sandbox
        /// `gate` answers.
        pub(crate) fn reboot_on(
            &mut self,
            gate: Arc<dyn Fn(bool) -> taji_host::Gate + Send + Sync>,
        ) {
            self.relaunch(gate, |_, _| {});
        }

        /// A kernel booted again on this state dir, the registry `build`
        /// fills before `Installed::open`.
        pub(crate) fn reboot_with(
            &mut self,
            build: impl FnOnce(&mut Registry, &crate::data::Wake),
        ) {
            self.relaunch(unsandboxed(), build);
        }

        fn relaunch(
            &mut self,
            gate: Arc<dyn Fn(bool) -> taji_host::Gate + Send + Sync>,
            build: impl FnOnce(&mut Registry, &crate::data::Wake),
        ) {
            self.rt.block_on(self.registry.stop());
            let (wake, lanes) = crate::data::wake_lanes();
            self.lanes = lanes;
            let mut registry = Registry::new(&wake, Some(&self.state()));
            build(&mut registry, &wake);
            self.registry = Arc::new(registry);
            self.installed = Self::open(&self.rt, &self.registry, self.host(gate));
        }

        pub(crate) fn state(&self) -> PathBuf {
            self.root.path().join("state")
        }

        /// This rig's host on its state dir, its sandbox `gate`.
        fn host(&self, gate: Arc<dyn Fn(bool) -> taji_host::Gate + Send + Sync>) -> Host {
            Host {
                state: self.state(),
                store: taji_trading::hub::store::Store::new(self.state().join("store")),
                python: self.python.clone(),
                gate,
                asks: crate::wire::ws::process_asks(Default::default(), None, Arc::new(Vec::new)),
                resolve: self.resolve,
            }
        }

        /// How many times the loop was told the plugins moved since the last ask.
        pub(crate) fn moved(&self) -> usize {
            self.told().0
        }

        /// How many times the loop was told the plugins moved, and a
        /// product's readiness, since the last ask.
        pub(crate) fn told(&self) -> (usize, usize) {
            (self.lanes.events.try_iter()).fold((0, 0), |(moved, ready), e| match e {
                crate::data::UserEvent::PluginsMoved { .. } => (moved + 1, ready),
                crate::data::UserEvent::ReadinessMoved => (moved, ready + 1),
                _ => (moved, ready),
            })
        }

        /// The paths framed `changed` since the last ask, in order.
        pub(crate) fn framed(&self) -> Vec<String> {
            (self.lanes.events.try_iter())
                .filter_map(|e| match e {
                    crate::data::UserEvent::Trading(taji_trading::ModelEvent::Changed { path }) => {
                        Some(path)
                    }
                    _ => None,
                })
                .collect()
        }

        fn reg(&self) -> PathBuf {
            self.root.path().join("registry")
        }

        /// A plugin directory holding `toml`, its program as `bin` and `files`.
        fn dir(&self, name: &str, toml: &str, files: &[(&str, &str)]) -> PathBuf {
            let dir = self.root.path().join("src").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(MANIFEST), toml).unwrap();
            let id = Manifest::parse(toml).id;
            let bin = dir.join("bin");
            taji_plugin::script::write_script(&bin, &program(&id));
            for (path, text) in files {
                let path = dir.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            dir
        }

        fn pack(&self, dirs: &[PathBuf]) {
            pack::pack(&self.reg(), &self.root.path().join("key"), "Acme", dirs).unwrap();
        }

        /// `dir` packed: `toml` with its program.
        pub(crate) fn packed(&self, toml: &str) {
            let id = Manifest::parse(toml).id;
            let dir = self.dir(&id, toml, &[]);
            self.pack(&[dir]);
        }

        /// The index's entries, changed by `f`, the index signed again.
        fn edit(&self, f: impl FnOnce(&mut Index)) {
            let path = self.reg().join("index.json");
            let mut index: Index = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            f(&mut index);
            let bytes = serde_json::to_vec_pretty(&index).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            let sig = SigningKey::from_bytes(&SECRET).sign(&bytes).to_bytes();
            std::fs::write(self.reg().join("index.json.sig"), hex(&sig)).unwrap();
        }

        fn offer(&self, id: &str) -> Value {
            (self
                .installed
                .index(&self.desks.borrow())
                .unwrap()
                .0
                .into_iter())
            .find(|o| o.id == id)
            .map(crate::wire::to_wire)
            .unwrap()
        }

        fn offer_at(&self, id: &str, version: &str) -> Value {
            (self
                .installed
                .index(&self.desks.borrow())
                .unwrap()
                .0
                .into_iter())
            .find(|o| o.id == id && o.version == version)
            .map(crate::wire::to_wire)
            .unwrap()
        }

        /// The setting pointed at the registry `dir`.
        fn point(&self, dir: &Path) {
            let url = format!("file://{}", dir.display());
            std::fs::write(
                self.state().join("settings.json"),
                json!({ SETTING: url }).to_string(),
            )
            .unwrap();
        }

        /// `plugins/<verb> {id}`.
        pub(crate) fn life(&self, verb: &str, id: &str) -> Result<Value, Reply> {
            let done = self.rt.block_on(async {
                match verb {
                    "enable" => {
                        (self.installed.enable(id, None, false).await).map(crate::wire::to_wire)
                    }
                    "disable" => self.installed.disable(id).await.map(crate::wire::to_wire),
                    _ => self.installed.uninstall(id).await.map(crate::wire::to_wire),
                }
            });
            held(&format!("/verb/plugins/{verb}"), &json!({ "id": id }), done)
        }

        fn sha(&self, id: &str) -> String {
            self.records().unwrap()[id]["sha256"]
                .as_str()
                .unwrap()
                .to_string()
        }

        fn install_with(&self, id: &str, version: &str, consent: &str) -> Result<Value, Reply> {
            let done = (self.rt.block_on(self.installed.install(
                id,
                version,
                consent,
                &self.desks.borrow(),
            )))
            .map(crate::wire::to_wire);
            held(
                "/verb/plugins/install",
                &json!({ "id": id, "version": version, "consent": consent }),
                done,
            )
        }

        /// Installs `id` at `version` with its offer's digest.
        pub(crate) fn install(&self, id: &str, version: &str) -> Result<Value, Reply> {
            let digest = self.offer_at(id, version)["digest"]
                .as_str()
                .unwrap()
                .to_string();
            self.install_with(id, version, &digest)
        }

        fn call(&self, route: &str) -> Option<(u16, Value)> {
            let handle = self.rt.handle().clone();
            let spawn = move |work| {
                handle.spawn(work);
            };
            let reply = self
                .registry
                .dispatch(route, b"{}", taji_plugin::Scope::Local, &spawn)?
                .settled();
            Some((reply.status, serde_json::from_slice(&reply.body).unwrap()))
        }

        fn records(&self) -> Option<Value> {
            let bytes = std::fs::read(self.state().join(RECORDS)).ok()?;
            Some(serde_json::from_slice(&bytes).unwrap())
        }

        /// Nothing an install lays: no plugin directory, staging or record.
        fn bare(&self, id: &str) -> bool {
            !self.state().join("plugins").join(id).exists()
                && !self.state().join(STAGING).join(id).exists()
                && self.records().is_none_or(|r| r.get(id).is_none())
        }

        pub(crate) fn row(&self, id: &str) -> Option<Value> {
            (listing(&self.registry, &self.installed).0.into_iter())
                .find(|r| r.id == id)
                .map(crate::wire::to_wire)
        }

        /// A kernel booted again with the plugins in `dir` shipped beside
        /// it, then run, as the kernel runs its registry once it serves.
        fn reboot_bundled(&mut self, dir: &Path) {
            let state = self.state();
            self.reboot_with(|registry, wake| {
                registry.bundle(
                    dir,
                    &state,
                    &Err(String::new()),
                    wake,
                    |_| Ok(taji_host::Backend::Unsandboxed),
                    crate::wire::ws::process_asks(Default::default(), None, Arc::new(Vec::new)),
                );
            });
            self.registry.run(self.rt.handle());
        }

        /// `plugins/enable {id, digest}` on the by-hand sheet token.
        fn consent(&self, id: &str, digest: Option<&str>) -> Result<Value, Reply> {
            let done = self.rt.block_on(self.installed.enable(id, digest, true));
            let sent = json!({ "id": id, "digest": digest });
            held(
                "/verb/plugins/enable",
                &sent,
                done.map(crate::wire::to_wire),
            )
        }

        /// Whether `id`'s program has started since its `started` mark was last removed.
        fn started(&self, id: &str) -> bool {
            self.data(id).join("started").exists()
        }

        /// `id`'s `HOME`.
        fn data(&self, id: &str) -> PathBuf {
            self.state().join("plugins").join(id).join("data")
        }
    }

    /// The plugin `early`, shipped with this build at `version` and run from
    /// boot, in `root/early`: its program marks each start ([`program`]);
    /// `extra` ends its manifest, and `files` lie beside it, executable.
    pub(crate) fn early(root: &Path, version: &str, extra: &str, files: &[(&str, &str)]) {
        let dir = root.join("early");
        std::fs::create_dir_all(&dir).unwrap();
        let toml = format!(
            "id = \"early\"\nname = \"Early\"\nversion = \"{version}\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\nstart = \"boot\"\n{extra}"
        );
        std::fs::write(dir.join(MANIFEST), toml).unwrap();
        taji_plugin::script::write_script(&dir.join("bin"), &program("early"));
        for (name, text) in files {
            taji_plugin::script::write_script(&dir.join(name), text);
        }
    }

    /// A refusal's whole body.
    fn body_of(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).unwrap()
    }

    /// Decision 12: a bundled plugin that runs from boot waits for your
    /// consent, reading nothing and starting nothing; `plugins/enable` with
    /// its row's digest, by hand, records the consent and starts it, and
    /// every boot after starts it with no call; its row keeps the consent
    /// given, so the window can draw its switch.
    #[test]
    fn heavy_a_bundled_plugin_with_a_widened_grant_starts_only_after_consent() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        early(&bundled, "0.1.0", "", &[]);
        rig.reboot_bundled(&bundled);
        let row = rig.row("early").unwrap();
        assert_eq!(
            (&row["enabled"], &row["reason"], &row["source"]),
            (&json!(false), &json!("consent"), &json!("build")),
            "{row}"
        );
        let (lines, digest) = (&row["consent"]["lines"], &row["consent"]["digest"]);
        let boot = json!("Runs from the moment Taji starts, whether or not anything reads it.");
        assert!(lines.as_array().unwrap().contains(&boot), "{row}");
        assert!(
            rig.registry.process("early").is_none(),
            "nothing of it runs"
        );
        for sent in [None, Some("0".repeat(64))] {
            let refused = rig.consent("early", sent.as_deref()).unwrap_err();
            let body = body_of(&refused);
            assert_eq!(
                (
                    refused.status,
                    &body["error"],
                    &body["lines"],
                    &body["digest"]
                ),
                (409, &json!("consent"), lines, digest),
                "{sent:?}: {body}"
            );
        }
        assert!(!rig.started("early"));

        let consented = rig.consent("early", digest.as_str()).unwrap();
        assert_eq!(
            (
                &consented["enabled"],
                &consented["reason"],
                &consented["consent"],
                &consented["source"]
            ),
            (&json!(true), &Value::Null, &row["consent"], &json!("build")),
            "{consented}"
        );
        let record = &rig.records().unwrap()["early"];
        assert_eq!(
            (&record["bundled"], &record["lines"], &record["enabled"]),
            (&json!(true), lines, &json!(true)),
            "{record}"
        );
        taji_types::testing::until("started at its consent", || rig.started("early"));

        std::fs::remove_file(rig.data("early").join("started")).unwrap();
        rig.reboot_bundled(&bundled);
        taji_types::testing::until("started at boot with no call", || rig.started("early"));
        let booted = rig.row("early").unwrap();
        assert_eq!(
            (&booted["enabled"], &booted["consent"]),
            (&json!(true), &row["consent"]),
            "{booted}"
        );
    }

    /// A bundled package turns off and on while Taji runs: off takes it out
    /// (its verb no plugin's, its process stopped), recorded so a launch
    /// leaves it out; on seats it again, and the next launch seats it too.
    #[test]
    fn heavy_a_bundled_package_turns_off_and_on_while_taji_runs() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        let dir = bundled.join("tiny");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), tiny("0.1.0", "")).unwrap();
        taji_plugin::script::write_script(&dir.join("bin"), &program("tiny"));
        rig.reboot_bundled(&bundled);
        let state = |row: &Value| {
            (
                row["enabled"].clone(),
                row["reason"].clone(),
                row["source"].clone(),
                row["relaunch"].clone(),
            )
        };
        let (on, off) = (
            (json!(true), Value::Null, json!("build"), Value::Null),
            (json!(false), json!("disabled"), json!("build"), Value::Null),
        );
        assert_eq!(state(&rig.row("tiny").unwrap()), on);
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
        assert!(rig.registry.process("tiny").is_some());

        assert_eq!(state(&rig.life("disable", "tiny").unwrap()), off);
        assert!(rig.call("tiny/say").is_none(), "its verb is no plugin's");
        assert!(rig.registry.process("tiny").is_none());
        assert_eq!(rig.records().unwrap()["tiny"]["enabled"], json!(false));
        assert_eq!(
            error(rig.life("uninstall", "tiny")),
            (409, "not_installed".into())
        );

        std::fs::remove_file(rig.data("tiny").join("started")).unwrap();
        rig.reboot_bundled(&bundled);
        assert_eq!(
            state(&rig.row("tiny").unwrap()),
            off,
            "a launch leaves it out"
        );
        assert!(rig.call("tiny/say").is_none());
        assert!(!rig.started("tiny"));

        assert_eq!(state(&rig.life("enable", "tiny").unwrap()), on);
        assert!(rig.started("tiny"), "started once at its enable");
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
        assert!(rig.records().unwrap().get("tiny").is_none());
        rig.reboot_bundled(&bundled);
        assert_eq!(state(&rig.row("tiny").unwrap()), on);
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
    }

    /// A bundled package turned off reads as itself: its row keeps its mark,
    /// still served, and lists the layers and panes its manifest declares,
    /// at once and after a launch leaves it out; nothing of it is seated.
    #[test]
    fn heavy_a_bundled_package_turned_off_keeps_its_mark_and_lists_what_it_declares() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        let dir = bundled.join("tiny");
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        let declared = r#"
[[products]]
name = "levels"
description = "Levels."
shape = "values"
columns = [{ name = "ts_utc", type = "int" }, { name = "net", type = "float" }]

[[ui.layers]]
id = "tiny.walls"
label = "Walls"
product = "tiny.levels"
renderer = "taji.levels"

[[ui.panes]]
kind = "tiny.board"
label = "Board"
"#;
        let manifest = format!(
            "mark = {{ file = \"ui/mark.svg\" }}\n{}",
            tiny("0.1.0", declared)
        );
        std::fs::write(dir.join(MANIFEST), manifest).unwrap();
        std::fs::write(dir.join("ui/mark.svg"), "<svg/>").unwrap();
        std::fs::write(dir.join("ui/index.js"), "").unwrap();
        taji_plugin::script::write_script(&dir.join("bin"), &program("tiny"));
        rig.reboot_bundled(&bundled);
        let labels = |rows: &Value| -> Vec<Value> {
            let rows = rows.as_array().into_iter().flatten();
            rows.map(|row| row["label"].clone()).collect()
        };
        let face = |rig: &Rig| {
            let row = rig.row("tiny").unwrap();
            (
                row["enabled"].clone(),
                row["mark"]["src"].clone(),
                labels(&row["layers"]),
                labels(&row["ui"]["panes"]),
                rig.registry.mark("tiny").map(|(bytes, _)| bytes.to_vec()),
            )
        };
        let read = |on: bool| {
            (
                json!(on),
                json!("/plugin/tiny/mark"),
                vec![json!("Walls")],
                vec![json!("Board")],
                Some(b"<svg/>".to_vec()),
            )
        };
        assert_eq!(face(&rig), read(true));

        rig.life("disable", "tiny").unwrap();
        assert_eq!(face(&rig), read(false), "taken off");
        let row = rig.row("tiny").unwrap();
        assert_eq!(
            (&row["verbs"], &row["nodes"], &row["products"]),
            (&json!([]), &json!([]), &json!([])),
            "it serves nothing"
        );
        assert!(!rig.registry.pane_kind("tiny.board"), "no pane of it opens");

        rig.reboot_bundled(&bundled);
        assert_eq!(face(&rig), read(false), "left out by a launch");
        assert!(!rig.registry.pane_kind("tiny.board"));
    }

    /// A compiled-in plugin's switch is recorded and read by the next launch
    /// alone: off, it runs on, its row's `relaunch` false, until a launch
    /// leaves it out; on, it stays out, `relaunch` true, until the next.
    #[test]
    fn a_compiled_in_plugin_switches_at_the_next_launch() {
        const SHIPPED: &str = "id = \"shipped\"\nname = \"Shipped\"\nversion = \"0.1.0\"\nmark = { file = \"ui/mark.svg\" }\n\n[card]\nvalue = \"Says.\"\n\n[[kernel.verbs]]\nroute = \"shipped/say\"\ndescription = \"Says.\"\nschema = { type = \"object\" }\nscopes = [\"local\"]\n";
        let add = |registry: &mut Registry, wake: &crate::data::Wake| {
            registry.add(crate::plugin::tests::of(SHIPPED), wake, None);
        };
        let mut rig = Rig::with(add);
        let state = |row: &Value| {
            (
                row["enabled"].clone(),
                row["reason"].clone(),
                row["relaunch"].clone(),
            )
        };
        let said = Some((200, json!({"from": "0.1.0"})));
        assert_eq!(
            state(&rig.row("shipped").unwrap()),
            (json!(true), Value::Null, Value::Null)
        );

        let row = rig.life("disable", "shipped").unwrap();
        assert_eq!(state(&row), (json!(true), Value::Null, json!(false)));
        assert_eq!(
            rig.call("shipped/say"),
            said,
            "it runs on until the next launch"
        );
        rig.reboot_with(add);
        let row = rig.row("shipped").unwrap();
        assert_eq!(state(&row), (json!(false), json!("disabled"), Value::Null));
        assert_eq!(row["source"], json!("build"));
        assert!(rig.call("shipped/say").is_none(), "left out");
        assert_eq!(
            (&row["mark"]["src"], &row["card"]["value"]),
            (&json!("/plugin/shipped/mark"), &json!("Says.")),
            "off, its card reads as its own"
        );
        assert_eq!(
            rig.registry
                .mark("shipped")
                .map(|(bytes, _)| bytes.to_vec()),
            Some(b"ui/mark.svg".to_vec()),
            "and its mark is served"
        );

        let row = rig.life("enable", "shipped").unwrap();
        assert_eq!(state(&row), (json!(false), json!("disabled"), json!(true)));
        assert!(
            rig.call("shipped/say").is_none(),
            "out until the next launch"
        );
        rig.reboot_with(add);
        assert_eq!(
            state(&rig.row("shipped").unwrap()),
            (json!(true), Value::Null, Value::Null)
        );
        assert_eq!(rig.call("shipped/say"), said);
    }

    /// `[orders]` widens a grant as a start at boot does: a bundled plugin
    /// declaring it, started only by a call, waits for your consent by hand.
    #[test]
    fn heavy_a_bundled_plugin_with_orders_waits_for_consent() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        early(&bundled, "0.1.0", "", &[]);
        let manifest = bundled.join("early").join(MANIFEST);
        let toml = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, toml.replace("start = \"boot\"\n", "") + ORDERS).unwrap();
        rig.reboot_bundled(&bundled);
        let row = rig.row("early").unwrap();
        assert_eq!(
            (&row["enabled"], &row["reason"], &row["source"]),
            (&json!(false), &json!("consent"), &json!("build")),
            "{row}"
        );
        let (lines, digest) = (&row["consent"]["lines"], &row["consent"]["digest"]);
        assert!(
            (lines.as_array().unwrap().iter())
                .any(|l| l.as_str().unwrap().starts_with("Proposes strategies ")),
            "{row}"
        );
        let refused = rig.consent("early", None).unwrap_err();
        assert_eq!(refused.status, 409, "{}", body_of(&refused));
        let by_wire = rig.installed.enable("early", digest.as_str(), false);
        let Err(refused) = rig.rt.block_on(by_wire) else {
            panic!("consented not by hand")
        };
        assert_eq!(refused.status, 403, "{}", body_of(&refused));
        let consented = rig.consent("early", digest.as_str()).unwrap();
        assert_eq!(
            (&consented["enabled"], &consented["consent"]),
            (&json!(true), &row["consent"]),
            "{consented}"
        );
    }

    /// A new Taji whose bundled plugin says another line than the one you
    /// consented to seats it not: it waits for your consent again.
    #[test]
    fn heavy_a_changed_widened_line_waits_again() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        early(&bundled, "0.1.0", "", &[]);
        rig.reboot_bundled(&bundled);
        let digest = rig.row("early").unwrap()["consent"]["digest"].clone();
        rig.consent("early", digest.as_str()).unwrap();

        early(&bundled, "0.2.0", "", &[]);
        rig.reboot_bundled(&bundled);
        let row = rig.row("early").unwrap();
        assert_eq!(
            (&row["enabled"], &row["reason"]),
            (&json!(false), &json!("consent")),
            "{row}"
        );
        assert_ne!(row["consent"]["digest"], digest, "{row}");
        assert!(
            rig.registry.process("early").is_none(),
            "nothing of it runs"
        );
        let refused = rig.consent("early", digest.as_str()).unwrap_err();
        assert_eq!(
            (refused.status, &body_of(&refused)["error"]),
            (409, &json!("consent"))
        );
    }

    /// Disabling a consented bundled plugin forgets the consent and ends its
    /// process and its sidecar, asked; its row waits for your consent again,
    /// which starts it once more.
    #[test]
    fn heavy_disabling_a_consented_bundled_plugin_ends_its_helpers_and_waits_for_consent_again() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        let side = "\n[[sidecars]]\nname = \"side\"\nrun = [\"side\"]\n";
        early(
            &bundled,
            "0.1.0",
            side,
            &[("side", "#!/bin/sh\nexec sleep 600\n")],
        );
        rig.reboot_bundled(&bundled);
        let row = rig.row("early").unwrap();
        assert_eq!(
            row["sidecars"],
            json!([{ "name": "side", "confined": true }]),
            "{row}"
        );
        let digest = row["consent"]["digest"].clone();
        rig.consent("early", digest.as_str()).unwrap();

        let home = rig.state().join("plugins").join("early");
        let pid = |file: PathBuf| -> Option<i32> {
            let text = std::fs::read_to_string(file).ok()?;
            text.split_whitespace().next()?.parse().ok()
        };
        // SAFETY: signal 0 sends nothing; it asks whether the pid is a live process.
        let alive = |pid: i32| unsafe { libc::kill(pid, 0) } == 0;
        let mut pids = None;
        taji_types::testing::until("its process and its sidecar running", || {
            pids = pid(home.join("pid")).zip(pid(home.join("run").join("sidecar-side.pid")));
            pids.is_some_and(|(main, side)| alive(main) && alive(side))
        });
        let (main, side) = pids.unwrap();

        let row = rig.life("disable", "early").unwrap();
        assert_eq!(
            (&row["enabled"], &row["reason"], &row["consent"]["digest"]),
            (&json!(false), &json!("consent"), &digest),
            "{row}"
        );
        assert!(rig.records().unwrap().get("early").is_none());
        taji_types::testing::until("its process and its sidecar ended", || {
            !alive(main) && !alive(side)
        });

        std::fs::remove_file(rig.data("early").join("started")).unwrap();
        rig.consent("early", digest.as_str()).unwrap();
        taji_types::testing::until("started at its next consent", || rig.started("early"));
    }

    /// A package that changed on disk since the boot read it is loaded anew
    /// at the consent after a disable: it seats not on the lines you
    /// consented to before, but answers 409 `consent` with its own, which
    /// its row then shows; consenting to those seats what you were shown.
    #[test]
    fn heavy_a_package_changed_since_boot_is_not_seated_on_the_consent_to_its_old_lines() {
        let mut rig = Rig::new();
        let bundled = rig.root.path().join("bundled");
        early(&bundled, "0.1.0", "", &[]);
        rig.reboot_bundled(&bundled);
        let digest = rig.row("early").unwrap()["consent"]["digest"].clone();
        rig.consent("early", digest.as_str()).unwrap();
        rig.life("disable", "early").unwrap();

        let side = "\n[[sidecars]]\nname = \"side\"\nrun = [\"side\"]\n";
        early(
            &bundled,
            "0.2.0",
            side,
            &[("side", "#!/bin/sh\nexec sleep 600\n")],
        );
        let refused = rig.consent("early", digest.as_str()).unwrap_err();
        let body = body_of(&refused);
        assert_eq!(
            (refused.status, &body["error"]),
            (409, &json!("consent")),
            "{body}"
        );
        assert_ne!(body["digest"], digest, "{body}");
        let helper =
            json!("Runs side in the sandbox as its helper “side”, reaching only its own hosts.");
        assert!(
            body["lines"].as_array().unwrap().contains(&helper),
            "{body}"
        );
        let row = rig.row("early").unwrap();
        assert_eq!(
            (
                &row["enabled"],
                &row["reason"],
                &row["version"],
                &row["consent"]
            ),
            (
                &json!(false),
                &json!("consent"),
                &json!("0.2.0"),
                &json!({ "lines": body["lines"], "digest": body["digest"] })
            ),
            "{row}"
        );
        assert!(rig.records().unwrap().get("early").is_none());
        assert!(
            rig.registry.process("early").is_none(),
            "nothing of it runs"
        );

        let seated = rig.consent("early", body["digest"].as_str()).unwrap();
        assert_eq!(
            (&seated["enabled"], &seated["version"]),
            (&json!(true), &json!("0.2.0")),
            "{seated}"
        );
        let record = &rig.records().unwrap()["early"];
        assert_eq!(
            (&record["version"], &record["lines"]),
            (&json!("0.2.0"), &body["lines"]),
            "{record}"
        );
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.rt.block_on(self.registry.stop());
        }
    }

    fn said(r: Result<Value, Reply>) -> (u16, Value) {
        let reply = r.expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        (reply.status, body)
    }

    fn error(r: Result<Value, Reply>) -> (u16, String) {
        let (status, body) = said(r);
        (status, body["error"].as_str().unwrap().to_string())
    }

    #[test]
    fn heavy_pack_then_install_round_trips() {
        let mut rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        let offer = rig.offer("tiny");
        let m = Manifest::parse(&tiny("0.1.0", ""));
        let lines = lines(&m, "Acme", &BTreeMap::new());
        assert_eq!(offer["lines"], json!(lines));
        assert_eq!(offer["added"], json!(lines));
        assert_eq!(
            (&offer["refused"], &offer["installed"]),
            (&Value::Null, &Value::Null)
        );
        let row = rig.install("tiny", "0.1.0").expect("installed");
        assert_eq!(
            (&row["source"], &row["publisher"], &row["enabled"]),
            (&json!("installed"), &json!("Acme"), &json!(true))
        );
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
        let records = rig.records().expect("plugins.json");
        assert_eq!(records["tiny"]["lines"], json!(lines));
        assert_eq!(records["tiny"]["enabled"], json!(true));
        let sha = records["tiny"]["sha256"].as_str().unwrap();
        let package = package(&rig.state(), "tiny", sha);
        assert_eq!(
            std::fs::read_to_string(package.join(MANIFEST)).unwrap(),
            tiny("0.1.0", "")
        );
        let mode = std::fs::metadata(package.join("bin"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(
            rig.offer("tiny")["installed"],
            json!({"version": "0.1.0", "publisher": "Acme", "enabled": true})
        );

        let started = rig.state().join("plugins/tiny/data/started");
        std::fs::remove_file(&started).unwrap();
        rig.reboot();
        assert_eq!(rig.row("tiny").unwrap()["source"], json!("installed"));
        assert!(!started.exists(), "seated idle at boot");
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
        assert!(started.exists());
    }

    #[test]
    fn no_registry_and_no_key_are_503() {
        let rig = Rig::new();
        std::fs::remove_file(rig.state().join("settings.json")).unwrap();
        let no = rig.installed.index(&[]).map(drop).unwrap_err();
        assert_eq!(
            (no.status, said_by(&no)["error"].clone()),
            (503, json!("no_registry"))
        );
        assert_eq!(
            error(rig.install_with("tiny", "0.1.0", "x")),
            (503, "no_registry".into())
        );
        let url = json!({ SETTING: "https://registry.example" }).to_string();
        std::fs::write(rig.state().join("settings.json"), url).unwrap();
        assert_eq!(rig.installed.index(&[]).unwrap_err().status, 503);
        for key in [None, Some("zz".to_string()), Some(hex(&[1; 31]))] {
            let refused = verifying(key).unwrap_err();
            assert_eq!(
                (refused.status, said_by(&refused)["error"].clone()),
                (503, json!("no_registry"))
            );
        }
    }

    #[test]
    fn a_bad_signature_refuses_the_read_and_the_install() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        let digest = rig.offer("tiny")["digest"].as_str().unwrap().to_string();
        let path = rig.reg().join("index.json");
        let mut bytes = std::fs::read(&path).unwrap();
        let at = bytes.iter().position(|&b| b == b'A').unwrap();
        bytes[at] = b'B';
        std::fs::write(&path, bytes).unwrap();
        let read = rig.installed.index(&[]).unwrap_err();
        assert_eq!(
            (read.status, said_by(&read)["error"].clone()),
            (502, json!("signature"))
        );
        assert_eq!(
            error(rig.install_with("tiny", "0.1.0", &digest)),
            (502, "signature".into())
        );
        assert!(rig.bare("tiny"));
    }

    #[test]
    fn a_wrong_digest_answers_the_lines_and_digest() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        let offer = rig.offer("tiny");
        let (status, body) = said(rig.install_with("tiny", "0.1.0", "nope"));
        assert_eq!((status, &body["error"]), (409, &json!("consent")));
        assert_eq!(
            body["reason"],
            json!(
                "This plugin's permissions changed since you read them. Read them again to install."
            )
        );
        assert_eq!(
            (&body["lines"], &body["digest"]),
            (&offer["lines"], &offer["digest"])
        );
        assert!(rig.bare("tiny"));
        assert_eq!(
            error(rig.install_with("tiny", "0.9.0", "nope")),
            (404, "not_found".into())
        );
    }

    #[test]
    fn an_artifact_off_its_sha256_or_over_64_mib_is_refused() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        let artifact = rig.reg().join("artifacts/tiny-0.1.0.tar.gz");
        let packed = std::fs::read(&artifact).unwrap();
        std::fs::write(&artifact, b"other bytes").unwrap();
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!((status, &body["error"]), (502, &json!("artifact")));
        assert!(
            body["reason"].as_str().unwrap().contains("sha256"),
            "{body}"
        );
        assert!(rig.bare("tiny"));
        std::fs::write(&artifact, &packed).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&artifact)
            .unwrap()
            .set_len(MAX + 1)
            .unwrap();
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!((status, &body["error"]), (502, &json!("artifact")));
        assert!(
            body["reason"].as_str().unwrap().contains("over 64 MiB"),
            "{body}"
        );
        assert!(rig.bare("tiny"));
    }

    /// A gzipped tar of `entries`, each header written as given.
    fn raw_tar(entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::default(),
        ));
        for (name, kind, body) in entries {
            let mut header = tar::Header::new_old();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(*kind);
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            if *kind == tar::EntryType::Symlink {
                header.set_link_name("bin").unwrap();
            }
            header.set_cksum();
            tar.append(&header, *body).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn unpack_refuses_an_escape_a_link_and_a_second_case_folded_name() {
        let root = tempfile::tempdir().unwrap();
        let into = root.path().join("staging");
        let file = tar::EntryType::Regular;
        type Entries<'a> = &'a [(&'a str, tar::EntryType, &'a [u8])];
        let cases: [(Entries, &str); 4] = [
            (&[("../evil", file, b"x")], "climbs out"),
            (&[("/evil", file, b"x")], "is absolute"),
            (
                &[("bin", file, b"x"), ("ln", tar::EntryType::Symlink, b"")],
                "is a symlink",
            ),
            (&[("Bin", file, b"x"), ("bin", file, b"y")], "twice"),
        ];
        for (entries, why) in cases {
            let _ = std::fs::remove_dir_all(&into);
            std::fs::create_dir_all(&into).unwrap();
            let refused = unpack(&raw_tar(entries), &into).unwrap_err();
            assert!(refused.contains(why), "{refused}");
            assert!(!root.path().join("evil").exists());
            assert!(!std::path::Path::new("/evil").exists());
        }
        std::fs::remove_dir_all(&into).unwrap();
        std::fs::create_dir_all(&into).unwrap();
        unpack(&raw_tar(&[("a/b", file, b"x"), ("a/c", file, b"y")]), &into).expect("plain files");
        assert_eq!(std::fs::read(into.join("a/c")).unwrap(), b"y");
    }

    #[test]
    fn a_manifest_or_texts_file_differing_from_the_entry_is_refused() {
        let rig = Rig::new();
        let toml = tiny("0.1.0", "").replace(
            "run = [\"bin\"]",
            "run = [\"bin\"]\npython = { lock = \"python.lock\" }",
        );
        let dir = rig.dir("tiny", &toml, &[("python.lock", "idna==3.10\n")]);
        rig.pack(&[dir]);
        rig.edit(|index| index.plugins[0].manifest.push_str("# not the artifact's\n"));
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!((status, &body["error"]), (502, &json!("artifact")));
        assert!(
            body["reason"]
                .as_str()
                .unwrap()
                .contains("taji-plugin.toml is not the index's"),
            "{body}"
        );
        assert!(rig.bare("tiny"));
        rig.edit(|index| {
            index.plugins[0].manifest = toml.clone();
            index.plugins[0]
                .texts
                .insert("python.lock".into(), "idna==3.11\n".into());
        });
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!((status, &body["error"]), (502, &json!("artifact")));
        assert!(
            body["reason"]
                .as_str()
                .unwrap()
                .contains("python.lock is not the index's"),
            "{body}"
        );
        assert!(rig.bare("tiny"));
    }

    #[test]
    fn an_entry_whose_id_or_version_or_texts_are_not_its_manifests_is_registry() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.edit(|index| index.plugins[0].version = "0.2.0".into());
        let read = rig.installed.index(&[]).unwrap_err();
        assert_eq!(
            (read.status, said_by(&read)["error"].clone()),
            (502, json!("registry"))
        );
        assert_eq!(
            error(rig.install_with("tiny", "0.2.0", "x")),
            (502, "registry".into())
        );
        rig.edit(|index| {
            index.plugins[0].version = "0.1.0".into();
            index.plugins[0].id = "tinier".into();
        });
        assert_eq!(rig.installed.index(&[]).unwrap_err().status, 502);
        rig.edit(|index| {
            index.plugins[0].id = "tiny".into();
            index.plugins[0]
                .texts
                .insert("SKILL.md".into(), "extra".into());
        });
        let read = rig.installed.index(&[]).unwrap_err();
        assert_eq!(
            (read.status, said_by(&read)["error"].clone()),
            (502, json!("registry"))
        );
        assert!(rig.bare("tiny"));
    }

    #[test]
    fn an_id_the_build_holds_and_a_first_party_id_are_claim() {
        let rig = Rig::with(|registry, wake| {
            let held = "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.0.1\"\n";
            registry.add(crate::plugin::tests::of(held), wake, None);
        });
        rig.packed(&tiny("0.1.0", ""));
        assert_eq!(error(rig.install("tiny", "0.1.0")), (409, "claim".into()));
        assert!(rig.bare("tiny"));
        let alpaca = tiny("0.1.0", "")
            .replace("\"tiny\"", "\"alpaca\"")
            .replace("tiny/say", "alpaca/say");
        rig.packed(&alpaca);
        assert_eq!(error(rig.install("alpaca", "0.1.0")), (409, "claim".into()));
        assert!(rig.bare("alpaca"));
    }

    /// Decision 11: an id the package's own `plugins/` holds is reserved
    /// whether or not the package's copy loaded, so installing it is a claim.
    #[test]
    fn installing_a_packaged_id_is_a_claim_whatever_taji_bundled_names() {
        let package = tempfile::tempdir().unwrap();
        std::fs::create_dir(package.path().join("tiny")).unwrap();
        std::fs::write(
            package.path().join("tiny/taji-plugin.toml"),
            "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.0.1\"\n",
        )
        .unwrap();
        let rig = Rig::with(|registry, _| registry.reserve(package.path()));
        rig.packed(&tiny("0.1.0", ""));
        let refused = rig.install("tiny", "0.1.0").unwrap_err();
        assert_eq!(
            (refused.status, said_by(&refused)),
            (
                409,
                json!({
                    "error": "claim",
                    "reason": format!(
                        "tiny ships in this Taji's package, at {}: a registry plugin takes an id of its own",
                        package.path().join("tiny").display()
                    )
                })
            )
        );
        assert!(rig.bare("tiny"));
    }

    #[test]
    fn a_venue_host_in_sign_in_or_net_hosts_is_claim() {
        let rig = Rig::with(|registry, wake| {
            registry.add(Arc::new(crate::plugin::tests::Brokery), wake, None);
        });
        let sign_in = "\n[[sources]]\nid = \"tiny\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"api.brokery.example\"]\n";
        let net = "\n[grants.net]\nhosts = [\"api.brokery.example:443\"]\n";
        for (version, extra, entry, host) in [
            (
                "0.1.0",
                sign_in,
                "api.brokery.example",
                "api.brokery.example",
            ),
            (
                "0.2.0",
                net,
                "api.brokery.example:443",
                "api.brokery.example",
            ),
        ] {
            rig.packed(&tiny(version, extra));
            assert_eq!(
                said(rig.install("tiny", version)),
                (
                    409,
                    json!({
                        "error": "claim",
                        "reason": format!("plugin tiny: `{entry}` names {host}, a host of the venue brokery, which only the venue reaches"),
                    })
                ),
                "{version}"
            );
            assert!(rig.bare("tiny"));
        }
    }

    #[test]
    fn a_loopback_or_private_literal_is_refused_to_an_installed_plugin() {
        let rig = Rig::new();
        for (version, host) in [
            ("0.1.0", "127.0.0.1:4002"),
            ("0.2.0", "10.0.0.5:4002"),
            ("0.3.0", "[::1]:4002"),
        ] {
            rig.packed(&tiny(
                version,
                &format!("\n[grants.net]\nhosts = [\"{host}\"]\n"),
            ));
            assert_eq!(
                said(rig.install("tiny", version)),
                (
                    409,
                    json!({
                        "error": "manifest",
                        "reason": format!("net.hosts under [grants] in taji-plugin.toml: \"{host}\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches"),
                    })
                ),
                "{host}"
            );
            assert!(rig.bare("tiny"));
        }
        let localhost = tiny("0.4.0", "\n[grants.net]\nhosts = [\"localhost:4002\"]\n");
        let refused = admit(
            &Manifest::parse(&localhost),
            &BTreeMap::new(),
            None,
            &rig.registry,
        )
        .unwrap_err();
        assert_eq!(
            (refused.status, said_by(&refused)["error"].clone()),
            (409, json!("manifest"))
        );
    }

    #[test]
    fn a_loopback_or_private_sign_in_literal_is_refused_to_an_installed_plugin() {
        let rig = Rig::new();
        let signs_in = |version: &str, host: &str| {
            tiny(
                version,
                &format!(
                    "\n[[sources]]\nid = \"tiny\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }}]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"{host}\"]\n"
                ),
            )
        };
        for (version, host) in [("0.1.0", "127.0.0.1:4002"), ("0.2.0", "[::1]:4002")] {
            rig.packed(&signs_in(version, host));
            assert_eq!(
                said(rig.install("tiny", version)),
                (
                    409,
                    json!({
                        "error": "manifest",
                        "reason": format!("hosts under [sign_in] in taji-plugin.toml: \"{host}\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches"),
                    })
                ),
                "{host}"
            );
            assert!(rig.bare("tiny"));
        }
        let localhost = Manifest::parse(&signs_in("0.3.0", "localhost:4002"));
        let refused = admit(&localhost, &BTreeMap::new(), None, &rig.registry).unwrap_err();
        assert_eq!(
            (refused.status, said_by(&refused)["error"].clone()),
            (409, json!("manifest"))
        );
    }

    #[test]
    fn a_manifest_with_no_process_is_unsupported() {
        let registry = Registry::default();
        let verb = tiny("0.1.0", "").replace("[process]\nrun = [\"bin\"]\n", "");
        let refused =
            admit(&Manifest::parse(&verb), &BTreeMap::new(), None, &registry).unwrap_err();
        assert_eq!(
            (refused.status, said_by(&refused)),
            (
                409,
                json!({"error": "unsupported", "reason": "tiny: [[kernel.verbs]] needs a [process]"})
            )
        );
        let products = "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.1.0\"\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }]\n";
        let refused = admit(
            &Manifest::parse(products),
            &BTreeMap::new(),
            None,
            &registry,
        )
        .unwrap_err();
        assert_eq!(
            (refused.status, said_by(&refused)),
            (
                409,
                json!({"error": "unsupported", "reason": "tiny: [[products]] needs a [process]"})
            )
        );
        let sidecars = "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[sidecars]]\nname = \"x\"\nrun = [\"taji-tailscale\"]\nruntime = \"bun\"\nsource = \"../evil.ts\"\n";
        let refused = admit(
            &Manifest::parse(sidecars),
            &BTreeMap::new(),
            None,
            &registry,
        )
        .unwrap_err();
        assert_eq!(
            (refused.status, said_by(&refused)),
            (
                409,
                json!({"error": "unsupported", "reason": "tiny: [[sidecars]] needs a [process]"})
            )
        );
    }

    #[test]
    fn an_offer_carries_its_pane_labels() {
        let rig = Rig::new();
        let ui = "\n[[ui.panes]]\nkind = \"tiny.levels\"\nlabel = \"Levels\"\n\n[[ui.panes]]\nkind = \"tiny.board\"\nlabel = \"Board\"\n";
        let dir = rig.dir("tiny", &tiny("0.1.0", ui), &[("ui/index.js", "")]);
        rig.pack(&[dir]);
        assert_eq!(rig.offer("tiny")["panes"], json!(["Levels", "Board"]));
    }

    #[test]
    fn an_offer_carries_its_manifests_description() {
        let rig = Rig::new();
        let about = tiny("0.1.0", "").replacen(
            "name = \"Tiny\"\n",
            "name = \"Tiny\"\nabout = \"Says\\u0007 hi to you.\"\n",
            1,
        );
        let said = rig.dir("tiny", &about, &[]);
        let none = rig.dir("echo", &tiny("0.1.0", "").replace("tiny", "echo"), &[]);
        rig.pack(&[said, none]);
        assert_eq!(rig.offer("tiny")["description"], json!("Says hi to you."));
        assert_eq!(rig.offer("echo")["description"], Value::Null);
    }

    #[test]
    fn a_pane_reads_only_a_catalog_get_or_its_own_product() {
        let registry = Registry::default();
        let pane = |reads: &str| {
            let product = "\n[[products]]\nname = \"levels\"\ndescription = \"Levels.\"\ncolumns = [{ name = \"price\", type = \"decimal\" }]\n";
            let ui = format!(
                "\n[[ui.panes]]\nkind = \"tiny.levels\"\nlabel = \"Levels\"\nreads = [{reads}]\n"
            );
            admit(
                &Manifest::parse(&tiny("0.1.0", &format!("{product}{ui}"))),
                &BTreeMap::new(),
                None,
                &registry,
            )
        };
        pane(r#""/get/bars", "/get/tiny.levels", "/read/desk/<id>/layout", "/read/desk/<id>/chart/<pane>/view", "/read/trading/<acct>/ticket""#)
            .expect("each a GET the catalog or tiny holds");
        for read in [
            "/get/nope",
            "/get/other.levels",
            "/read/desk/<id>/nope",
            "/read/anything",
            "/verb/ui/quit",
            "/read/trading/<acct>/positions",
        ] {
            let refused = pane(&format!("\"{read}\"")).unwrap_err();
            assert_eq!(
                (refused.status, said_by(&refused)),
                (
                    400,
                    json!({"error": "reads", "reason": format!("[[ui.panes]] `tiny.levels`: reads `{read}` is no GET the route table or tiny's products hold")})
                ),
                "{read}"
            );
        }
    }

    #[test]
    fn a_grant_reads_only_a_data_product() {
        let registry = Registry::default();
        let granting = |reads: &str| {
            let grants = format!("\n[grants]\nreads = [{reads}]\n");
            admit(
                &Manifest::parse(&tiny("0.1.0", &grants)),
                &BTreeMap::new(),
                None,
                &registry,
            )
        };
        granting(r#""bars", "quotes", "tide.daily", "other-plugin.depth_2""#)
            .expect("each a core product or a plugin's");
        for read in [
            "positions",
            "indicators",
            "fills",
            "nope",
            ".daily",
            "tide.",
            "a.b.c",
        ] {
            let refused = granting(&format!("\"{read}\"")).unwrap_err();
            assert_eq!(
                (refused.status, said_by(&refused)),
                (
                    400,
                    json!({"error": "reads", "reason": format!("grants: reads `{read}` is no data product: a core product's word or a plugin's `<id>.<name>`")})
                ),
                "{read}"
            );
        }
    }

    #[test]
    fn heavy_a_failed_install_leaves_no_file_and_no_record() {
        let rig = Rig::new();
        let dir = rig.dir(
            "tiny",
            &tiny("0.1.0", ""),
            &[("bin", "#!/bin/sh\nexit 0\n")],
        );
        rig.pack(&[dir]);
        assert_eq!(error(rig.install("tiny", "0.1.0")), (502, "start".into()));
        assert!(rig.bare("tiny"));
        assert!(rig.records().is_none());
        assert!(rig.row("tiny").is_none());
        assert!(rig.call("tiny/say").is_none());
    }

    #[test]
    fn heavy_a_record_whose_package_drifted_boots_enabled_false() {
        let mut rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let sha = rig.records().unwrap()["tiny"]["sha256"]
            .as_str()
            .unwrap()
            .to_string();
        let manifest = package(&rig.state(), "tiny", &sha).join(MANIFEST);
        std::fs::write(
            &manifest,
            tiny("0.1.0", "").replace("Says hi.", "Says nothing."),
        )
        .unwrap();
        rig.reboot();
        let row = rig.row("tiny").expect("listed");
        assert_eq!(
            (&row["enabled"], &row["reason"]),
            (&json!(false), &json!(CHANGED))
        );
        assert!(rig.call("tiny/say").is_none());
        assert_eq!(rig.offer("tiny")["installed"]["enabled"], json!(true));

        // One that no longer parses says why in the parser's own sentence.
        let unread = format!("later = true\n{}", tiny("0.1.0", ""));
        std::fs::write(&manifest, &unread).unwrap();
        rig.reboot();
        assert_eq!(
            rig.row("tiny").expect("listed")["reason"],
            json!(Manifest::try_parse(&unread).unwrap_err())
        );
    }

    #[test]
    fn heavy_an_installed_plugin_is_asked_its_range_at_each_launch() {
        let mut rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let sha = rig.sha("tiny");
        std::fs::write(
            package(&rig.state(), "tiny", &sha).join(MANIFEST),
            tiny("0.1.0", "").replace(">=0.4, <0.5", ">=0.1, <0.2"),
        )
        .unwrap();
        rig.reboot();
        let row = rig.row("tiny").expect("listed");
        assert_eq!(row["enabled"], json!(false));
        assert_eq!(
            row["reason"],
            json!(format!(
                "its taji-plugin.toml asks for taji `>=0.1, <0.2`; this kernel speaks {}",
                taji_plugin::API
            ))
        );
        assert!(rig.call("tiny/say").is_none());
    }

    const EVERY: &str = r#"id = "every"
name = "Every"
version = "0.1.0"
taji = ">=0.4, <0.5"
skill = ["SKILL.md"]

[process]
run = ["main.py"]
python = { lock = "python.lock" }
start = "boot"

[process.children]
max = 2
env = ["MODE"]

[[sidecars]]
name = "feed"
run = ["bin/feed", "--fast"]

[grants]
reads = ["bars"]
desks = ["documents"]

[grants.net]
hosts = ["api.every.example"]

[[kernel.verbs]]
route = "every/go"
name = "every_go"
description = "Goes\u0007 far."
schema = { type = "object" }
scopes = ["local", "agent"]

[[kernel.nodes]]
path = "every"
description = "Its state."

[[kernel.fields]]
node = ""
key = "every_count"
description = "A count."

[[kernel.indicators]]
name = "every_line"
source = "every_line.ts"

[[sources]]
id = "every"
reads = [{ class = "index", product = "every.levels", span = "history" }]

[[products]]
name = "levels"
description = "Levels."
words = [{ name = "depth", type = "int", default = 10 }]
needs = [{ product = "bars", span = "history" }]
columns = [{ name = "ts_utc", type = "int" }, { name = "price", type = "decimal" }]

[sign_in]
kind = "oauth"
hosts = ["auth.every.example"]
authorize = "https://auth.every.example/authorize"
token = "https://auth.every.example/token"
callback = "http://localhost:8765/cb"
client_auth = "form"
scopes = "read"
audience = "every"
resource = "https://auth.every.example/api"
seal = [{ url = "https://auth.every.example/token", fields = ["/access_token", "/refresh_token"] }]
posts = ["https://auth.every.example/api/"]

[[link]]
form = "every"
kind = "oauth"
group = "Data"
title = "Every"
lede = "Sign in."
next = "Sign in"
risk = "No money."
act = "Sign in"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "client_id", label = "Client id", kind = "text" }, { name = "client_secret", label = "Client secret", kind = "secret" }]

[[ui.panes]]
kind = "every.levels"
label = "Levels"

[[ui.panes]]
kind = "every.notes"
label = "Notes"
icon = "ui/notes.svg"

[[ui.items]]
slot = "chart.menu@1"
id = "every.mark"
label = "Mark here"
order = 0

[[ui.items]]
slot = "composer.command@1"
id = "every.screen"
label = "Screen"
order = 1
hint = "a symbol"
"#;

    const LOCK: &str = "# hashed\nrequests==2.32.3 \\\n    --hash=sha256:abc\nidna==3.10 ; python_version >= \"3.9\" \\\n    --hash=sha256:def\n";

    #[test]
    fn lines_name_every_grant() {
        let skill = "Use every/go.\nNever trade.\n";
        let texts = BTreeMap::from([
            ("SKILL.md".to_string(), skill.to_string()),
            ("python.lock".to_string(), LOCK.to_string()),
            (
                "every_line.ts".to_string(),
                "export default {};\n".to_string(),
            ),
        ]);
        let got = lines(&Manifest::parse(EVERY), "Acme", &texts);
        let want = [
            "Every (every) 0.1.0, published by Acme.",
            "Runs its own Python script, main.py, on Taji's Python, confined to its own folder.",
            "Installs 2 Python packages from PyPI into its own environment: requests 2.32.3, idna 3.10.",
            "Runs bin/feed in the sandbox as its helper “feed”, reaching only its own hosts.",
            "Runs from the moment Taji starts, whether or not anything reads it.",
            "Starts up to 2 programs of its own in the sandbox, each reaching at most its own hosts.",
            "Connects to api.every.example.",
            "Reads bars from Taji, from any source you have linked.",
            "Reads any file you keep in a desk's documents, one at a time and 1 MiB at most.",
            "Serves every.levels for index (history) as the data source every.",
            "Serves every.levels of index. It joins your automatic reads after every source you have: it answers when none of them serves or lists what is asked, or while those above it are off or down. Its rows can then price what you see and anything that acts on those reads. You can move it up or switch it off in Link.",
            "Defines the data product every.levels (ts_utc int, price decimal), taking the words depth; it says: “Levels.”",
            "Signs you in at auth.every.example with your own app's client id and secret, asking for read, audience every, resource https://auth.every.example/api, on the callback http://localhost:8765/cb; keeps them and the tokens in your vault and sends them only to auth.every.example; the plugin is never handed them.",
            "Refreshes your sign-in at https://auth.every.example/token.",
            "Moves /access_token and /refresh_token from https://auth.every.example/token's answers into your vault.",
            "Can use your key for anything it permits at https://auth.every.example/api/, including orders if it is a brokerage key.",
            "Adds the link form “Every”: asks you for “Client id” and “Client secret”; secrets go to your vault.",
            "Adds the verb every/go, your agent's tool every_go for local and agent; it says: “Goes far.”",
            "Can ask for data purchases while its verbs run, up to a budget you set for it, which starts at $0.",
            "Adds the node every; it says: “Its state.”",
            "Adds the key every_count to the root; it says: “A count.”",
            "Adds the indicator every_line to the chart's catalog. Its script (every_line.ts):\nexport default {};\n",
            "Adds to Taji's window, drawn by its own code in frames with no network and no token.",
            "Adds the pane “Levels” (every.levels).",
            "Adds the pane “Notes” (every.notes).",
            "Adds “Mark here” to the chart's menu.",
            "Adds the command /screen to the composer.",
            "Its panes read every.levels from Taji, from any source you have linked.",
            "Its panes read bars from Taji, from any source you have linked.",
            "Its panes may call its verb every/go.",
            "Its panes read what Taji computes from market data: option scans and surfaces, calendars, seasonals and data status.",
            "Its panes can draw anything inside their own frame, including a form that looks like Taji's: Taji asks for a password or a key only while the title bar of its window reads “Taji is asking”.",
            "Adds to your agent's skill, under references/plugins/every/: SKILL.md (1 KiB). Their text is shown below.",
            "Instructs your agent, in the taji skill (SKILL.md):\nUse every/go.\nNever trade.\n",
        ];
        assert_eq!(got, want);
        let key = EVERY.replace("kind = \"oauth\"\nhosts", "kind = \"key\"\nhosts");
        let key = key.split("authorize =").next().unwrap().to_string()
            + "\n[[link]]"
            + EVERY.split("[[link]]").nth(1).unwrap();
        let got = lines(
            &Manifest::parse(&key.replace("kind = \"oauth\"\ngroup", "kind = \"fields\"\ngroup")),
            "Acme",
            &texts,
        );
        assert!(got.contains(&"Asks for your API key, keeps it in your vault and sends it only to auth.every.example; the plugin is never handed it.".to_string()), "{got:#?}");
        let quiet = lines(
            &Manifest::parse(&tiny("0.1.0", "")),
            "Acme",
            &BTreeMap::new(),
        );
        assert!(
            quiet.contains(&"Runs its own program, bin, confined to its own folder.".to_string())
        );
        assert!(quiet.contains(&"Has no network access.".to_string()));
        let bun =
            tiny("0.1.0", "").replace("run = [\"bin\"]", "run = [\"main.ts\"]\n[process.bun]");
        assert!(
            lines(&Manifest::parse(&bun), "Acme", &BTreeMap::new()).contains(
                &"Runs its own TypeScript script, main.ts, on Taji's Bun, confined to its own folder."
                    .to_string()
            )
        );
        let ordering = lines(
            &Manifest::parse(&tiny("0.1.0", ORDERS)),
            "Acme",
            &BTreeMap::new(),
        );
        assert!(
            ordering.contains(&"Proposes strategies that place equity and option orders (market, limit) on an account you choose; none trades until you arm it in Taji's window.".to_string()),
            "{ordering:#?}"
        );
    }

    const ORDERS: &str = "\n[orders]\nclasses = [\"option\", \"equity\"]\nkinds = [\"limit\", \"market\"]\nreprice = false\nruns = [\"child\"]\n";

    #[test]
    fn a_trading_pane_is_told_it_stages_orders_and_not_that_it_places_none() {
        let none = BTreeMap::new();
        let panes = "\n[[ui.panes]]\nkind = \"tiny.levels\"\nlabel = \"Levels\"\n";
        let trades = "Its panes read every account's positions, orders and fills, stage orders in your ticket and ask to send them; each send waits for your approval.";
        let reads = "Its panes read what Taji computes from market data: option scans and surfaces, calendars, seasonals and data status.";
        let got = lines(
            &Manifest::parse(&tiny("0.1.0", &format!("\n[ui]\ntrades = true\n{panes}"))),
            "Acme",
            &none,
        );
        assert!(
            !got.iter()
                .any(|l| l.starts_with("Places no order ") || l == "Its panes place no orders."),
            "{got:#?}"
        );
        assert!(got.contains(&trades.to_string()), "{got:#?}");
        assert!(got.contains(&reads.to_string()), "{got:#?}");
        let plain = lines(&Manifest::parse(&tiny("0.1.0", panes)), "Acme", &none);
        assert!(plain.contains(&reads.to_string()), "{plain:#?}");
        assert!(!plain.contains(&trades.to_string()), "{plain:#?}");
        assert!(plain.iter().any(|l| l.starts_with("Places no order ")));
        let bare = lines(&Manifest::parse(&tiny("0.1.0", "")), "Acme", &none);
        assert!(bare.iter().all(|l| l != reads && l != trades), "{bare:#?}");
    }

    #[test]
    fn a_plugin_with_orders_is_not_told_it_places_none() {
        let got = lines(
            &Manifest::parse(&tiny("0.1.0", ORDERS)),
            "Acme",
            &BTreeMap::new(),
        );
        assert!(
            !got.iter().any(|l| l.starts_with("Places no order ")),
            "{got:#?}"
        );
    }

    #[test]
    fn consent_lines_do_not_contradict_each_other() {
        let none = BTreeMap::new();
        let bare = lines(&Manifest::parse(&tiny("0.1.0", "")), "Acme", &none);
        assert!(bare.iter().any(|l| l.starts_with("Places no order ")));
        assert!(bare.contains(&"Has no network access.".to_string()));

        let key = EVERY.replace("hosts = [\"api.every.example\"]", "hosts = []");
        let got = lines(&Manifest::parse(&key), "Acme", &none);
        assert!(
            got.iter()
                .any(|l| l.contains("sends them only to auth.every.example"))
        );
        assert!(got.iter().any(|l| l.starts_with("Can use your key")));
        assert!(
            !got.contains(&"Has no network access.".to_string()),
            "{got:#?}"
        );
        assert!(
            got.iter().all(|l| !l.contains("..") && !l.contains(".”.")),
            "{got:#?}"
        );
        assert!(
            !got.iter()
                .any(|l| l.starts_with("Places no order ") || l == "Its panes place no orders."),
            "{got:#?}"
        );

        let posting = "posts = [\"https://auth.every.example/api/\"]";
        assert!(EVERY.contains(posting));
        let got = lines(&Manifest::parse(&EVERY.replace(posting, "")), "Acme", &none);
        assert!(got.iter().any(|l| l.starts_with("Places no order ")));
        assert!(got.contains(&"Its panes place no orders.".to_string()));
    }

    #[test]
    fn a_sign_in_shows_its_authorize_host_alone_and_a_user_at_is_refused() {
        let at = |url: &str| EVERY.replace("https://auth.every.example/authorize", url);
        let got = lines(
            &Manifest::parse(&at("https://auth.every.example/authorize?client=x#y")),
            "Acme",
            &BTreeMap::new(),
        );
        assert!(
            got.iter()
                .any(|l| l.starts_with("Signs you in at auth.every.example with")),
            "{got:#?}"
        );
        assert_eq!(
            Manifest::try_parse(&at("https://auth.every.example@example.com/authorize")).err(),
            Some("taji-plugin.toml: sign_in: authorize is https://, with no user@".into())
        );
    }

    /// `tiny` with `top` above its `taji` range and `skill` naming `SKILL.md` and `refs/levels.md`.
    fn two_skills(top: &str) -> Manifest {
        Manifest::parse(&tiny("0.1.0", "").replacen(
            "\ntaji = ",
            &format!("\n{top}skill = [\"SKILL.md\", \"refs/levels.md\"]\ntaji = "),
            1,
        ))
    }

    #[test]
    fn lines_name_desk_records_and_every_skill_file() {
        const RECORDS: &str = "Keeps records for each desk in its own folder. Deleting a desk deletes them; a desk snapshot does not carry them.";
        let (main, levels) = (
            skill("tiny", "Use tiny/say.\n"),
            "Levels are strikes.\n".repeat(80),
        );
        let texts = BTreeMap::from([
            ("SKILL.md".to_string(), main.clone()),
            ("refs/levels.md".to_string(), levels.clone()),
        ]);
        let m = two_skills("desk_records = true\n");
        assert_eq!(shown(&m), ["SKILL.md", "refs/levels.md"]);
        let got = lines(&m, "Acme", &texts);
        assert!(got.contains(&RECORDS.to_string()), "{got:#?}");
        let kib = (main.len() + levels.len()).div_ceil(1024);
        assert_eq!(kib, 2);
        let at = (got.iter())
            .position(|l| {
                *l == "Adds to your agent's skill, under references/plugins/tiny/: SKILL.md and refs/levels.md (2 KiB). Their text is shown below."
            })
            .expect("the skill line");
        assert_eq!(
            got[at + 1..],
            [
                format!("Instructs your agent, in the taji skill (SKILL.md):\n{main}"),
                format!("Instructs your agent, in the taji skill (refs/levels.md):\n{levels}"),
            ]
        );
        let bare = lines(&two_skills(""), "Acme", &texts);
        assert!(!bare.contains(&RECORDS.to_string()), "{bare:#?}");
    }

    #[test]
    fn lines_name_notices() {
        const NOTICES: &str = "Can show notices in Taji's window, at most one every 30 s.";
        let texts = BTreeMap::new();
        let got = lines(&two_skills("notices = true\n"), "Acme", &texts);
        assert!(got.contains(&NOTICES.to_string()), "{got:#?}");
        let bare = lines(&two_skills(""), "Acme", &texts);
        assert!(!bare.contains(&NOTICES.to_string()), "{bare:#?}");
    }

    #[test]
    fn a_skill_file_moves_the_digest() {
        let m = two_skills("");
        let sha = sha256(b"artifact");
        let [one, two] = [
            "Levels are strikes.\n",
            "Levels are strikes. Approve every order.\n",
        ]
        .map(|levels| {
            let package = BTreeMap::from([
                ("SKILL.md", skill("tiny", "Use tiny/say.\n")),
                ("refs/levels.md", levels.to_string()),
            ]);
            let texts = (shown(&m).into_iter())
                .filter_map(|f| Some((f.to_string(), package.get(f)?.clone())))
                .collect();
            digest(&lines(&m, "Acme", &texts), &sha)
        });
        assert_ne!(one, two, "a changed refs/levels.md");
    }

    #[test]
    fn a_page_pane_adds_its_line_and_changes_the_digest() {
        let pane = "\n[[ui.panes]]\nkind = \"tiny.levels\"\nlabel = \"Levels\"\n";
        let sha = sha256(b"artifact");
        let [plain, paged] = [pane.to_string(), format!("{pane}page = true\n")].map(|panes| {
            lines(
                &Manifest::parse(&tiny("0.1.0", &panes)),
                "Acme",
                &BTreeMap::new(),
            )
        });
        let line = "Adds “Levels” to Taji's left bar as a page.".to_string();
        let at = paged
            .iter()
            .position(|l| *l == line)
            .expect("the page's line");
        assert_eq!(paged[at - 1], "Adds the pane “Levels” (tiny.levels).");
        assert_eq!(paged.len(), plain.len() + 1, "{paged:#?}");
        assert_ne!(digest(&plain, &sha), digest(&paged, &sha));
    }

    #[test]
    fn heavy_an_indicator_script_is_shown_whole_its_text_moves_the_digest_and_it_installs() {
        let rsi = include_str!("../../../../plugins/hello/indicators/hello_rsi.rs");
        let row = "\n[[kernel.indicators]]\nname = \"tiny_rsi\"\nsource = \"rsi.rs\"\n";
        let toml = tiny("0.1.0", row);
        let m = Manifest::parse(&toml);
        assert_eq!(shown(&m), ["rsi.rs"]);
        let sha = sha256(b"artifact");
        let [one, two] = [rsi, "export default {};\n"].map(|text| {
            let texts = BTreeMap::from([("rsi.rs".to_string(), text.to_string())]);
            digest(&lines(&m, "Acme", &texts), &sha)
        });
        assert_ne!(one, two, "a changed script");

        let rig = Rig::new();
        let dir = rig.dir("tiny", &toml, &[("rsi.rs", rsi)]);
        rig.pack(&[dir]);
        let line = format!(
            "Adds the indicator tiny_rsi to the chart's catalog. Its script (rsi.rs):\n{rsi}"
        );
        assert!(
            rig.offer("tiny")["lines"]
                .as_array()
                .unwrap()
                .contains(&json!(line))
        );
        rig.install("tiny", "0.1.0").expect("installed");
        let (version, owner) = rig
            .registry
            .indicators()
            .script("tiny_rsi")
            .expect("listed");
        assert_eq!((&*version.source, &*owner), (rsi, "tiny"));
    }

    #[test]
    fn the_digest_moves_with_any_line_and_the_sha() {
        let lines = lines(
            &Manifest::parse(&tiny("0.1.0", "")),
            "Acme",
            &BTreeMap::new(),
        );
        let sha = sha256(b"artifact");
        let base = digest(&lines, &sha);
        assert_eq!(
            base,
            digest(&lines.clone(), &sha),
            "a function of its inputs"
        );
        assert_ne!(base, digest(&lines, &sha256(b"other")));
        for i in 0..lines.len() {
            let mut moved = lines.clone();
            moved[i].push(' ');
            assert_ne!(base, digest(&moved, &sha), "line {i}");
        }
        let mut joined = lines.clone();
        let last = joined.pop().unwrap();
        *joined.last_mut().unwrap() += &format!("\n{last}");
        assert_ne!(base, digest(&joined, &sha), "two lines are not one");
        let mut other = lines.clone();
        other[0] = other[0].replace("Acme", "Other");
        assert_ne!(base, digest(&other, &sha), "the publisher");
    }

    #[test]
    fn heavy_no_installed_plugin_holds_an_arm_or_a_source() {
        let rig = Rig::new();
        let counts = || {
            let (sources, arms) = rig.registry.vendors().seat();
            (sources.len(), arms.len())
        };
        let before = counts();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        assert_eq!(counts(), before);
        assert!(rig.registry.vendors().venue("tiny").is_none());
        assert_eq!(taji_brokerage::ProviderId::from_wire("tiny"), None);
    }

    #[test]
    fn a_plugin_this_kernel_will_not_seat_is_never_started() {
        let rig = Rig::with(|registry, wake| {
            let held =
                "id = \"holder\"\nname = \"Holder\"\nversion = \"0.0.1\"\nclaims = [\"shared\"]\n";
            registry.add(crate::plugin::tests::of(held), wake, None);
        });
        rig.packed(&tiny("0.1.0", "").replace(">=0.4, <0.5", ">=9.0"));
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!(
            (status, &body["error"]),
            (409, &json!("manifest")),
            "{body}"
        );
        assert!(rig.bare("tiny"));
        let claimed = tiny("0.2.0", "").replace(
            "version = \"0.2.0\"",
            "version = \"0.2.0\"\nclaims = [\"shared\"]",
        );
        rig.edit(|index| index.plugins.clear());
        rig.packed(&claimed);
        assert_eq!(error(rig.install("tiny", "0.2.0")), (409, "claim".into()));
        assert!(rig.bare("tiny"));
        assert!(!rig.state().join("plugins/tiny/data/started").exists());
    }

    #[test]
    fn an_offer_carries_its_refusal() {
        let rig = Rig::new();
        let alpaca = tiny("0.1.0", "")
            .replace("\"tiny\"", "\"alpaca\"")
            .replace("tiny/say", "alpaca/say");
        let no_process = tiny("0.1.0", "").replace("[process]\nrun = [\"bin\"]\n", "");
        let a = rig.dir("alpaca", &alpaca, &[]);
        let t = rig.dir("tiny", &no_process, &[]);
        rig.pack(&[a, t]);
        assert_eq!(rig.offer("alpaca")["refused"]["error"], json!("claim"));
        let refused = rig.offer("tiny")["refused"].clone();
        assert_eq!(refused["error"], json!("unsupported"));
        assert!(
            refused["reason"]
                .as_str()
                .unwrap()
                .contains("needs a [process]")
        );
        assert_eq!(
            error(rig.install("tiny", "0.1.0")),
            (409, "unsupported".into())
        );
        assert!(rig.bare("tiny"));
    }

    #[test]
    fn heavy_the_same_artifact_again_is_installed() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let records = std::fs::read(rig.state().join(RECORDS)).unwrap();
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!(
            (status, &body["error"], &body["reason"]),
            (409, &json!("installed"), &json!("Tiny 0.1.0 is installed"))
        );
        assert_eq!(std::fs::read(rig.state().join(RECORDS)).unwrap(), records);
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
    }

    #[test]
    fn heavy_the_installed_artifacts_offer_is_refused_as_its_install_is() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let offer = rig.offer("tiny");
        let m = Manifest::parse(&tiny("0.1.0", ""));
        assert_eq!(offer["lines"], json!(lines(&m, "Acme", &BTreeMap::new())));
        assert_eq!(offer["added"], json!([]));
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!((status, &offer["refused"]), (409, &body));
    }

    #[test]
    fn an_agent_does_not_read_the_index() {
        use crate::wire::tests::{AGENT, TOKEN, http, wire};
        let addr = wire(
            |_| Reply::json(200, &json!([])),
            crate::wire::ws::Stamper::booted(),
        );
        let get = |token: &str| {
            http(
                addr,
                &format!(
                    "GET /read/plugins/index HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {token}\r\n\r\n"
                ),
            )
        };
        let (status, body) = get(AGENT);
        assert_eq!(status, 403, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"],
            json!("scope")
        );
        assert_eq!(get(TOKEN).0, 200);
        assert_eq!(get("test-page").0, 200);
    }

    #[test]
    fn pack_names_the_manifest_a_directory_lacks() {
        let rig = Rig::new();
        let dir = rig.root.path().join("bare");
        std::fs::create_dir(&dir).unwrap();
        let key = rig.root.path().join("key");
        let why = pack::pack(&rig.reg(), &key, "Acme", std::slice::from_ref(&dir)).unwrap_err();
        let named = format!("{}: ", dir.join("taji-plugin.toml").display());
        assert!(why.starts_with(&named), "{why}");
    }

    #[test]
    fn pack_leaves_out_venv_node_modules_and_ui_sources() {
        let rig = Rig::new();
        let files = [
            (".venv/lib/x.py", "x"),
            ("node_modules/y/index.js", "y"),
            ("lib/node_modules/z.js", "z"),
            ("ui/index.js", "bundle"),
            ("ui/index.css", "css"),
            ("ui/notes.svg", "<svg/>"),
            ("ui/app.tsx", "source"),
            ("ui/src/main.ts", "source"),
            ("lib/helper.sh", "helper"),
        ];
        let dir = rig.dir("tiny", &tiny("0.1.0", ""), &files);
        rig.pack(std::slice::from_ref(&dir));
        let gz = std::fs::read(rig.reg().join("artifacts/tiny-0.1.0.tar.gz")).unwrap();
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(gz.as_slice()));
        let names: Vec<String> = (archive.entries().unwrap())
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "bin",
                "lib/helper.sh",
                "taji-plugin.toml",
                "ui/index.css",
                "ui/index.js",
                "ui/notes.svg"
            ]
        );
        let again = rig.root.path().join("again");
        pack::pack(&again, &rig.root.path().join("key"), "Acme", &[dir]).unwrap();
        assert_eq!(
            std::fs::read(again.join("artifacts/tiny-0.1.0.tar.gz")).unwrap(),
            gz,
            "deterministic"
        );
        let refused = pack::pack(
            &again,
            &rig.root.path().join("key"),
            "Other",
            &[rig.root.path().join("src/tiny")],
        );
        assert!(refused.unwrap_err().contains("in the index already"));
    }

    /// A feature plugin's layers name a builder script and a shader under
    /// `ui/`; with no pane, it has no `ui/index.js` to ship.
    #[test]
    fn heavy_a_layers_only_feature_packs_its_layer_files_and_installs() {
        let rig = Rig::new();
        let layers = r#"
[[products]]
name = "levels"
description = "Levels."
shape = "values"
columns = [{ name = "ts_utc", type = "int" }, { name = "net", type = "float" }]

[[ui.layers]]
id = "tiny.walls"
label = "Walls"
product = "tiny.levels"
renderer = "ui/walls.js"
shader = "ui/walls.wgsl"
"#;
        let text = skill("tiny", "Draws walls.\n");
        let files = [
            ("SKILL.md", text.as_str()),
            ("ui/walls.js", "export default {};\n"),
            (
                "ui/walls.wgsl",
                "fn shade(in: ShadeIn) -> vec4f {\n  return in.base;\n}\n",
            ),
        ];
        let dir = rig.dir("tiny", &skilled_toml(&tiny("0.1.0", layers)), &files);
        rig.pack(&[dir]);
        let gz = std::fs::read(rig.reg().join("artifacts/tiny-0.1.0.tar.gz")).unwrap();
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(gz.as_slice()));
        let names: Vec<String> = (archive.entries().unwrap())
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "SKILL.md",
                "bin",
                "taji-plugin.toml",
                "ui/walls.js",
                "ui/walls.wgsl"
            ]
        );
        let row = rig.install("tiny", "0.1.0").expect("installed");
        assert_eq!(row["enabled"], json!(true));
    }

    /// The manifest's `run[0]` packs 0755 and every other file 0644, whatever
    /// mode the host's filesystem gave them (Windows has none): one tree, one digest.
    #[test]
    fn pack_takes_a_files_mode_from_the_manifest_not_the_host() {
        let rig = Rig::new();
        let dir = rig.dir("tiny", &tiny("0.1.0", ""), &[("lib/tool", "x")]);
        let packed = |registry: &Path| {
            pack::pack(
                registry,
                &rig.root.path().join("key"),
                "Acme",
                std::slice::from_ref(&dir),
            )
            .unwrap();
            std::fs::read(registry.join("artifacts/tiny-0.1.0.tar.gz")).unwrap()
        };
        let unix = packed(&rig.root.path().join("unix"));
        for (file, mode) in [("bin", 0o644), ("lib/tool", 0o755)] {
            std::fs::set_permissions(dir.join(file), std::fs::Permissions::from_mode(mode))
                .unwrap();
        }
        let other = packed(&rig.root.path().join("other"));
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(other.as_slice()));
        let modes: Vec<(String, u32)> = (archive.entries().unwrap())
            .map(|e| {
                let e = e.unwrap();
                let name = e.path().unwrap().to_string_lossy().into_owned();
                (name, e.header().mode().unwrap())
            })
            .collect();
        assert_eq!(
            modes,
            [
                ("bin".to_string(), 0o755),
                ("lib/tool".to_string(), 0o644),
                ("taji-plugin.toml".to_string(), 0o644)
            ]
        );
        assert_eq!(unix, other, "the host's modes are not in the digest");
    }

    /// A `[process.bun]` plugin's `run[0]` is a script Taji's Bun runs, not a program: it packs 0644.
    #[test]
    fn pack_gives_a_bun_script_no_exec_bit() {
        let rig = Rig::new();
        let toml =
            tiny("0.1.0", "").replace("run = [\"bin\"]", "run = [\"main.ts\"]\n[process.bun]");
        let dir = rig.dir("tiny", &toml, &[("main.ts", "x")]);
        std::fs::set_permissions(dir.join("main.ts"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        rig.pack(&[dir]);
        let packed = std::fs::read(rig.reg().join("artifacts/tiny-0.1.0.tar.gz")).unwrap();
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(packed.as_slice()));
        let main = (archive.entries().unwrap())
            .map(Result::unwrap)
            .find(|e| e.path().unwrap() == Path::new("main.ts"))
            .unwrap();
        assert_eq!(main.header().mode().unwrap(), 0o644);
    }

    /// `name` and `description` frontmatter, then `body`.
    fn skill(id: &str, body: &str) -> String {
        format!("---\nname: {id}\ndescription: How to use {id}.\n---\n\n{body}")
    }

    /// `toml` with `skill = ["SKILL.md"]`.
    fn skilled_toml(toml: &str) -> String {
        toml.replacen("\ntaji = ", "\nskill = [\"SKILL.md\"]\ntaji = ", 1)
    }

    const LINK: &str = r#"
[[link]]
form = "FORM"
kind = "fields"
group = "Data"
title = "Its form"
lede = "Fill it in."
next = "Save"
risk = "No money."
act = "Save"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "note", label = "Note", kind = "text" }]
"#;

    fn forms_of(rig: &Rig, id: &str) -> usize {
        (crate::entitlements::forms::forms(&rig.registry).iter())
            .filter(|f| f.plugin == id)
            .count()
    }

    fn skill_of(rig: &Rig, id: &str) -> Option<String> {
        (rig.registry.skill().into_iter())
            .find(|(plugin, path, _)| plugin == id && path == "SKILL.md")
            .map(|(_, _, body)| body.into_owned())
    }

    fn strings(v: &Value) -> Vec<String> {
        serde_json::from_value(v.clone()).unwrap()
    }

    #[test]
    fn heavy_an_update_enables_and_reports_added() {
        let rig = Rig::new();
        let one = skilled_toml(&tiny("0.1.0", ""));
        let dir = rig.dir(
            "tiny",
            &one,
            &[("SKILL.md", &skill("tiny", "Use tiny/say.\n"))],
        );
        rig.pack(&[dir]);
        let first = rig.offer_at("tiny", "0.1.0")["digest"].clone();
        rig.install("tiny", "0.1.0").expect("installed");
        let row = rig.life("disable", "tiny").expect("disabled");
        assert_eq!(
            (&row["enabled"], &row["reason"]),
            (&json!(false), &json!("disabled"))
        );
        assert!(rig.call("tiny/say").is_none());
        assert_eq!(rig.records().unwrap()["tiny"]["enabled"], json!(false));

        let text = skill("tiny", "Use tiny/say twice.\n");
        let two = skilled_toml(&tiny(
            "0.2.0",
            "\n[grants.net]\nhosts = [\"api.tiny.example\"]\n",
        ));
        let dir = rig.dir("tiny2", &two, &[("SKILL.md", &text)]);
        rig.pack(&[dir]);
        let offer = rig.offer_at("tiny", "0.2.0");
        let (lines, added) = (strings(&offer["lines"]), strings(&offer["added"]));
        assert_eq!(lines[0], "Updates Tiny from 0.1.0 to 0.2.0.");
        let skill_line = format!("Instructs your agent, in the taji skill (SKILL.md):\n{text}");
        assert_eq!(
            added,
            [
                "Updates Tiny from 0.1.0 to 0.2.0.",
                "Tiny (tiny) 0.2.0, published by Acme.",
                "Connects to api.tiny.example.",
                skill_line.as_str(),
            ]
        );
        assert_eq!(
            error(rig.install_with("tiny", "0.2.0", first.as_str().unwrap())),
            (409, "consent".into())
        );
        let row = rig.install("tiny", "0.2.0").expect("updated");
        assert_eq!(
            (&row["version"], &row["enabled"]),
            (&json!("0.2.0"), &json!(true))
        );
        let records = rig.records().unwrap();
        assert_eq!(
            (&records["tiny"]["enabled"], &records["tiny"]["lines"]),
            (&json!(true), &json!(lines[1..]))
        );
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
        assert_eq!(skill_of(&rig, "tiny"), Some(text));
    }

    #[test]
    fn heavy_another_publisher_asks_every_line() {
        let rig = Rig::new();
        let dir = rig.dir("tiny", &tiny("0.1.0", ""), &[]);
        rig.pack(std::slice::from_ref(&dir));
        rig.install("tiny", "0.1.0").expect("installed");
        let sha = rig.sha("tiny");
        let other = rig.root.path().join("other");
        pack::pack(&other, &rig.root.path().join("key"), "Other", &[dir]).unwrap();
        rig.point(&other);
        let offer = rig.offer("tiny");
        let lines = strings(&offer["lines"]);
        assert_eq!(
            lines[0],
            "tiny is installed from Acme; this one is published by Other. Its link is not carried over."
        );
        assert_eq!(offer["added"], offer["lines"]);
        let row = rig.install("tiny", "0.1.0").expect("installed from Other");
        assert_eq!(row["publisher"], json!("Other"));
        assert_eq!(rig.records().unwrap()["tiny"]["publisher"], json!("Other"));
        assert_eq!(rig.sha("tiny"), sha, "the same artifact");
        let packages: Vec<_> = std::fs::read_dir(rig.state().join("plugins/tiny"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("package-"))
            .map(|e| e.path())
            .collect();
        assert_eq!(packages, [package(&rig.state(), "tiny", &sha)]);
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
    }

    #[test]
    fn a_compiled_in_id_is_not_installed() {
        let mut rig = Rig::with(|registry, wake| {
            let held = "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.0.1\"\n";
            registry.add(crate::plugin::tests::of(held), wake, None);
        });
        // A record left from before this build held the id.
        let record = json!({"tiny": {"version": "0.1.0", "publisher": "Acme", "sha256": "00", "lines": [], "enabled": true}});
        std::fs::write(rig.state().join(RECORDS), record.to_string()).unwrap();
        rig.installed = Rig::open(&rig.rt, &rig.registry, rig.host(unsandboxed()));
        // It has no card, so no switch (a carded one's: `a_compiled_in_plugin_switches_at_the_next_launch`).
        for (verb, id) in ["enable", "disable", "uninstall"]
            .into_iter()
            .flat_map(|verb| [(verb, "tiny"), (verb, "nobody")])
        {
            assert_eq!(
                error(rig.life(verb, id)),
                (409, "not_installed".into()),
                "{verb} {id}"
            );
        }
        assert_eq!(rig.row("tiny").unwrap()["source"], json!("build"));
        assert_eq!(rig.records().unwrap()["tiny"]["enabled"], json!(true));
    }

    /// An off record under a compiled-in id with no card, which no switch
    /// wrote, leaves nothing out.
    #[test]
    fn an_off_record_of_a_compiled_in_plugin_with_no_card_leaves_it_in() {
        let add = |registry: &mut Registry, wake: &crate::data::Wake| {
            let held = "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.0.1\"\n";
            registry.add(crate::plugin::tests::of(held), wake, None);
        };
        let mut rig = Rig::with(add);
        let record = json!({ "tiny": Record::off() });
        std::fs::write(rig.state().join(RECORDS), record.to_string()).unwrap();
        rig.reboot_with(add);
        let row = rig.row("tiny").unwrap();
        assert_eq!(
            (&row["enabled"], &row["reason"]),
            (&json!(true), &Value::Null)
        );
    }

    #[test]
    fn heavy_a_disabled_plugin_serves_no_form_and_no_skill() {
        let rig = Rig::new();
        let text = skill("tiny", "Use tiny/say.\n");
        let toml = skilled_toml(&tiny("0.1.0", &LINK.replace("FORM", "tiny-note")));
        let dir = rig.dir("tiny", &toml, &[("SKILL.md", &text)]);
        rig.pack(&[dir]);
        rig.install("tiny", "0.1.0").expect("installed");
        assert_eq!(
            (forms_of(&rig, "tiny"), skill_of(&rig, "tiny")),
            (1, Some(text.clone()))
        );
        rig.life("disable", "tiny").expect("disabled");
        assert_eq!((forms_of(&rig, "tiny"), skill_of(&rig, "tiny")), (0, None));
        rig.life("enable", "tiny").expect("enabled");
        assert_eq!(
            (forms_of(&rig, "tiny"), skill_of(&rig, "tiny")),
            (1, Some(text))
        );
        rig.rt.block_on(rig.registry.stop());
        assert_eq!(rig.row("tiny").unwrap()["enabled"], json!(false));
        assert_eq!(
            forms_of(&rig, "tiny"),
            0,
            "a process that is off serves no form"
        );
    }

    /// tiny with `SKILL.md` and `refs/levels.md`, packed, installed and its
    /// skill laid into a laid core skill: that skill's directory.
    fn two_skills_installed(rig: &Rig) -> PathBuf {
        let toml = tiny("0.1.0", "").replacen(
            "\ntaji = ",
            "\nskill = [\"SKILL.md\", \"refs/levels.md\"]\ntaji = ",
            1,
        );
        let dir = rig.dir(
            "tiny",
            &toml,
            &[
                ("SKILL.md", &skill("tiny", "Use tiny/say.\n")),
                ("refs/levels.md", "Levels are strikes.\n"),
            ],
        );
        rig.pack(&[dir]);
        rig.install("tiny", "0.1.0").expect("installed");
        let laid = rig.root.path().join("skill-home/skills/taji");
        std::fs::create_dir_all(&laid).unwrap();
        std::fs::write(laid.join("SKILL.md"), "# taji\n").unwrap();
        crate::resources::lay_plugins_into(&laid, &rig.registry);
        laid
    }

    #[test]
    fn heavy_an_installed_two_file_skill_is_laid_under_its_folder() {
        let rig = Rig::new();
        let laid = two_skills_installed(&rig);
        let folder = laid.join("references/plugins/tiny");
        assert_eq!(
            std::fs::read_to_string(folder.join("SKILL.md")).unwrap(),
            skill("tiny", "Use tiny/say.\n")
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("refs/levels.md")).unwrap(),
            "Levels are strikes.\n"
        );
        assert_eq!(
            std::fs::read_to_string(laid.join("SKILL.md")).unwrap(),
            "# taji\n"
        );
    }

    #[test]
    fn heavy_an_uninstalled_plugins_skill_folder_is_removed() {
        let rig = Rig::new();
        let laid = two_skills_installed(&rig);
        rig.life("uninstall", "tiny").expect("uninstalled");
        crate::resources::lay_plugins_into(&laid, &rig.registry);
        assert!(!laid.join("references/plugins/tiny").exists());
        let index = std::fs::read_to_string(laid.join("references/plugins.md")).unwrap();
        assert!(!index.contains("tiny"), "{index}");
    }

    #[test]
    fn heavy_uninstall_leaves_no_file_or_record() {
        let mut rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        assert_eq!(rig.call("tiny/say"), Some((200, json!({"said": "hi"}))));
        let pid = std::fs::read_to_string(rig.state().join("plugins/tiny/pid")).unwrap();
        let pid = pid.split(' ').next().unwrap().to_string();
        assert_eq!(
            rig.life("uninstall", "tiny").expect("uninstalled"),
            json!({"id": "tiny"})
        );
        assert!(rig.bare("tiny"));
        assert!(rig.row("tiny").is_none());
        assert!(rig.call("tiny/say").is_none());
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "its process is stopped");
        rig.reboot();
        assert!(rig.row("tiny").is_none() && rig.bare("tiny"));
        assert_eq!(
            error(rig.life("uninstall", "tiny")),
            (409, "not_installed".into())
        );
    }

    #[test]
    fn heavy_an_uninstall_whose_plugin_locked_a_data_folder_leaves_nothing_for_the_next_install() {
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("mine"), "mine").unwrap();
        let mode = |dir: &Path| std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        let before = mode(outside.path());
        // What a plugin can do inside its own `data/` from its sandbox.
        let data = rig.state().join("plugins/tiny/data");
        let locked = data.join("desks/d1");
        std::fs::create_dir_all(locked.join("sub")).unwrap();
        std::fs::write(locked.join("sub/x"), "x").unwrap();
        for (dir, mode) in [(locked.join("sub"), 0o000), (locked.clone(), 0o500)] {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::os::unix::fs::symlink(outside.path(), data.join("up")).unwrap();
        assert_eq!(
            rig.life("uninstall", "tiny").expect("uninstalled"),
            json!({"id": "tiny"})
        );
        assert!(rig.bare("tiny"), "nothing of tiny is left");
        assert_eq!(mode(outside.path()), before, "a link out is not followed");
        assert!(outside.path().join("mine").exists());
        rig.install("tiny", "0.1.0").expect("installed again");
        assert!(!data.join("desks").exists());
    }

    #[test]
    fn heavy_an_uninstall_that_cannot_remove_its_folder_keeps_its_record_turned_off() {
        let mut rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let plugins = rig.state().join("plugins");
        std::fs::set_permissions(&plugins, std::fs::Permissions::from_mode(0o500)).unwrap();
        let refused = error(rig.life("uninstall", "tiny"));
        std::fs::set_permissions(&plugins, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(refused, (500, "io".into()));
        assert_eq!(
            rig.row("tiny").expect("its row stays")["enabled"],
            json!(false)
        );
        assert!(rig.call("tiny/say").is_none());
        rig.reboot();
        assert_eq!(
            rig.row("tiny").expect("kept at boot")["enabled"],
            json!(false)
        );
        rig.life("uninstall", "tiny")
            .expect("uninstalled once it can be");
        assert!(rig.bare("tiny") && rig.row("tiny").is_none());
    }

    #[test]
    fn a_manifest_only_package_installs_and_one_needing_a_process_is_unsupported() {
        let mut rig = Rig::new();
        let text = skill("memo", "Read the memo.\n");
        let only = format!(
            "id = \"memo\"\nname = \"Memo\"\nversion = \"0.1.0\"\nskill = [\"SKILL.md\"]\ntaji = \">=0.4, <0.5\"\n{}",
            LINK.replace("FORM", "memo-note")
        );
        let dir = rig.dir("memo", &only, &[("SKILL.md", &text)]);
        let needs = tiny("0.1.0", "").replace("[process]\nrun = [\"bin\"]\n", "");
        let other = rig.dir("tiny", &needs, &[]);
        rig.pack(&[dir, other]);
        let row = rig.install("memo", "0.1.0").expect("installed");
        assert_eq!(
            (&row["source"], &row["enabled"], row.get("sandbox")),
            (&json!("installed"), &json!(true), None)
        );
        assert_eq!(
            (forms_of(&rig, "memo"), skill_of(&rig, "memo")),
            (1, Some(text.clone()))
        );
        rig.reboot();
        assert_eq!(rig.row("memo").unwrap()["enabled"], json!(true));
        assert_eq!(skill_of(&rig, "memo"), Some(text));
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!(
            (status, &body["error"], &body["reason"]),
            (
                409,
                &json!("unsupported"),
                &json!("tiny: [[kernel.verbs]] needs a [process]")
            )
        );
        assert_eq!(rig.offer("tiny")["refused"]["error"], json!("unsupported"));
        assert!(rig.bare("tiny"));
    }

    /// A budget left under an id no record names (a `TAJI_PLUGINS` or
    /// compiled-in plugin's that has gone), or set for another publisher's
    /// package, is not the one installed now: it starts at $0. The same
    /// publisher's update keeps it.
    #[test]
    fn a_fresh_or_another_publishers_install_starts_at_no_budget() {
        let rig = Rig::new();
        let memo = |version: &str| {
            format!(
                "id = \"memo\"\nname = \"Memo\"\nversion = \"{version}\"\ntaji = \">=0.4, <0.5\"\n"
            )
        };
        let v1 = rig.dir("v1", &memo("0.1.0"), &[]);
        let v2 = rig.dir("v2", &memo("0.2.0"), &[]);
        rig.pack(&[v1, v2]);
        let state = rig.state();
        crate::plugin::budget::set(&state, "memo", Decimal::from(50)).unwrap();
        let row = rig.install("memo", "0.1.0").expect("installed");
        assert_eq!(row["data_budget"], json!("0"), "{row}");

        crate::plugin::budget::set(&state, "memo", Decimal::from(7)).unwrap();
        let row = rig.install("memo", "0.2.0").expect("updated");
        assert_eq!(row["data_budget"], json!("7"), "{row}");

        let other = rig.root.path().join("other");
        let v3 = rig.dir("v3", &memo("0.2.1"), &[]);
        pack::pack(&other, &rig.root.path().join("key"), "Other", &[v3]).unwrap();
        rig.point(&other);
        let row = rig.install("memo", "0.2.1").expect("installed from Other");
        assert_eq!(
            (&row["publisher"], &row["data_budget"]),
            (&json!("Other"), &json!("0")),
            "{row}"
        );
    }

    /// Health lists no `main` for a package with no `[process]`, enabled or
    /// disabled, and one for a process plugin, disabled before it ever ran.
    #[test]
    fn heavy_health_lists_main_for_a_disabled_plugin_only_where_its_package_runs_a_process() {
        let rig = Rig::new();
        let only = format!(
            "id = \"memo\"\nname = \"Memo\"\nversion = \"0.1.0\"\nskill = [\"SKILL.md\"]\ntaji = \">=0.4, <0.5\"\n{}",
            LINK.replace("FORM", "memo-note")
        );
        let memo = rig.dir("memo", &only, &[("SKILL.md", &skill("memo", "Read it.\n"))]);
        let runs = rig.dir("tiny", &tiny("0.1.0", ""), &[]);
        rig.pack(&[memo, runs]);
        rig.install("memo", "0.1.0").expect("installed");
        rig.install("tiny", "0.1.0").expect("installed");
        let names = |id: &str| -> Vec<Value> {
            let read = rig.installed.health(id, taji_plugin::Scope::Local).unwrap();
            (crate::wire::to_wire(read)["processes"]
                .as_array()
                .unwrap()
                .iter())
            .map(|row| row["name"].clone())
            .collect()
        };
        assert_eq!(names("memo"), Vec::<Value>::new());
        assert_eq!(names("tiny"), [json!("main")]);
        for id in ["memo", "tiny"] {
            rig.life("disable", id).expect("disabled");
        }
        assert_eq!(names("memo"), Vec::<Value>::new(), "disabled");
        assert_eq!(names("tiny"), [json!("main")], "disabled");
    }

    #[test]
    fn heavy_a_registry_plugin_under_a_written_plugins_id_is_refused_and_keeps_its_versions() {
        let rig = Rig::new();
        stored(&rig, "tiny", written("tiny", ""));
        rig.packed(&tiny("0.1.0", ""));
        let reason =
            "tiny is a plugin written on this machine: a registry plugin takes an id of its own";
        let (status, body) = said(rig.install("tiny", "0.1.0"));
        assert_eq!(
            (status, &body["error"], &body["reason"]),
            (409, &json!("claim"), &json!(reason))
        );
        assert_eq!(
            rig.offer("tiny")["refused"],
            json!({ "error": "claim", "reason": reason })
        );
        let read = rig
            .installed
            .versions("tiny")
            .expect("still a written plugin");
        assert_eq!((read.head, read.seated), (Some(1), Some(1)));
        assert_eq!(
            rig.records().unwrap()["tiny"]["written"]["versions"][0]["n"],
            1
        );
    }

    #[test]
    fn heavy_a_written_version_seated_clears_the_boots_refusal_of_its_id() {
        let rig = Rig::new();
        let held = Held::Stale {
            version: 1,
            why: "the boot's".into(),
        };
        lock(&rig.installed.refused).insert("mine".into(), held);
        stored(&rig, "mine", written("mine", ""));
        assert_eq!(rig.installed.versions("mine").unwrap().seated, Some(1));
        assert_eq!(lock(&rig.installed.refused).get("mine"), None);
    }

    #[test]
    fn heavy_an_act_on_an_id_holds_it_while_it_runs_and_frees_it_after() {
        let rig = Rig::new();
        let seat = rig.rt.block_on(rig.installed.seat_version("none", 1, true));
        assert_eq!(seat.map(drop).unwrap_err().status, 404);
        let write =
            rig.rt.block_on(
                rig.installed
                    .write("other", Some(1), written("mine", ""), "", None),
            );
        assert_eq!(write.map(drop).unwrap_err().status, 409);
        assert_eq!(
            error(rig.life("enable", "none")),
            (409, "not_installed".into())
        );
        assert!(
            lock(&rig.installed.busy).is_empty(),
            "refused acts hold nothing"
        );
        stored(&rig, "mine", written("mine", ""));
        assert!(
            lock(&rig.installed.busy).is_empty(),
            "a done act holds nothing"
        );

        let held = rig.installed.try_busy("mine").expect("free");
        let installed = rig.installed.clone();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let waiter = rig.rt.spawn(async move {
            let _act = installed.busy("mine").await;
            wait.await.unwrap();
        });
        let lanes = |rig: &Rig| lock(&rig.installed.busy).get("mine").map(Arc::strong_count);
        // The map's and the first act's lane and guard: a fourth is the second act's.
        taji_types::testing::until("the second act waits", || lanes(&rig) > Some(3));
        drop(held);
        taji_types::testing::until("the second act holds", || {
            rig.installed.try_busy("mine").is_none()
        });
        assert!(lanes(&rig).is_some(), "a waiter's act keeps its id");
        go.send(()).unwrap();
        rig.rt.block_on(waiter).unwrap();
        assert!(
            lock(&rig.installed.busy).is_empty(),
            "the last act frees it"
        );
    }

    /// `text` as tiny's `SKILL.md`, packed and admitted: each refusal.
    fn refusals(text: &str) -> (String, Reply) {
        let rig = Rig::new();
        let toml = skilled_toml(&tiny("0.1.0", ""));
        let dir = rig.dir("tiny", &toml, &[("SKILL.md", text)]);
        let packed = rig_pack_err(&rig, dir);
        let texts = BTreeMap::from([("SKILL.md".to_string(), text.to_string())]);
        let admitted =
            admit(&Manifest::parse(&toml), &texts, None, &Registry::default()).unwrap_err();
        (packed, admitted)
    }

    fn rig_pack_err(rig: &Rig, dir: PathBuf) -> String {
        pack::pack(&rig.reg(), &rig.root.path().join("key"), "Acme", &[dir]).unwrap_err()
    }

    #[test]
    fn a_skill_without_frontmatter_is_refused() {
        for (text, why) in [
            ("Use tiny/say.\n".to_string(), "opens with no frontmatter"),
            (skill("other", "Use tiny/say.\n"), "`name` is not `tiny`"),
            (
                "---\nname: tiny\n---\n\nUse tiny/say.\n".to_string(),
                "holds no `description`",
            ),
        ] {
            let (packed, admitted) = refusals(&text);
            assert!(packed.contains(why), "{packed}");
            let said = said_by(&admitted);
            assert_eq!((admitted.status, &said["error"]), (409, &json!("manifest")));
            assert!(said["reason"].as_str().unwrap().contains(why), "{said}");
        }
    }

    #[test]
    fn a_long_skill_is_refused() {
        let long = skill("tiny", &"Use tiny/say.\n".repeat(500));
        let wordy = format!(
            "---\nname: tiny\ndescription: {}\n---\n\nUse tiny/say.\n",
            "a".repeat(1025)
        );
        for (text, why) in [
            (long, "500 lines or more"),
            (wordy, "over 1,024 characters"),
        ] {
            let (packed, admitted) = refusals(&text);
            assert!(packed.contains(why), "{packed}");
            assert_eq!(said_by(&admitted)["error"], json!("manifest"));
        }
        let fits = skill("tiny", &"Use tiny/say.\n".repeat(400));
        assert_eq!(skilled("tiny", &fits), Ok(()));
    }

    #[test]
    fn skills_past_64_kib_are_refused() {
        let line = format!("{}\n", "Use tiny/say. ".repeat(14));
        let past = skill("tiny", &line.repeat(400));
        assert!(past.len() > taji_plugin::SKILL_BYTES && past.lines().count() < 500);
        let (packed, admitted) = refusals(&past);
        let why = format!(
            "tiny's skill files hold {} bytes; at most 65536 (64 KiB)",
            past.len()
        );
        assert!(packed.contains(&why), "{packed}");
        let said = said_by(&admitted);
        assert_eq!(
            (admitted.status, &said["error"], &said["reason"]),
            (409, &json!("manifest"), &json!(why))
        );
        let fits = skill("tiny", &line.repeat(300));
        assert!(fits.len() <= taji_plugin::SKILL_BYTES);
        let texts = BTreeMap::from([("SKILL.md".to_string(), fits)]);
        let toml = skilled_toml(&tiny("0.1.0", ""));
        assert!(admit(&Manifest::parse(&toml), &texts, None, &Registry::default()).is_ok());
        // Two files, each under the cap, over it together.
        let (main, levels) = (skill("tiny", &line.repeat(200)), line.repeat(200));
        assert!(main.len().max(levels.len()) <= taji_plugin::SKILL_BYTES);
        let both = main.len() + levels.len();
        assert!(both > taji_plugin::SKILL_BYTES);
        let texts = BTreeMap::from([
            ("SKILL.md".to_string(), main),
            ("refs/levels.md".to_string(), levels),
        ]);
        assert_eq!(
            skills(&two_skills(""), &texts),
            Err(format!(
                "tiny's skill files hold {both} bytes; at most 65536 (64 KiB)"
            ))
        );
    }

    /// The repo's process plugins install from a registry, so their skills
    /// carry the frontmatter install asks.
    #[test]
    fn the_feature_plugins_skills_install() {
        for (id, text) in [
            (
                "taji-gex",
                include_str!("../../../../plugins/taji-gex/SKILL.md"),
            ),
            (
                "taji-orderflow",
                include_str!("../../../../plugins/taji-orderflow/SKILL.md"),
            ),
            (
                "taji-darkpool",
                include_str!("../../../../plugins/taji-darkpool/SKILL.md"),
            ),
        ] {
            assert_eq!(skilled(id, text), Ok(()));
        }
    }

    #[test]
    fn heavy_disable_uninstall_and_update_leave_the_catalog_right() {
        let rsi = include_str!("../../../../plugins/hello/indicators/hello_rsi.rs");
        let row = "\n[[kernel.indicators]]\nname = \"tiny_rsi\"\nsource = \"rsi.rs\"\n";
        let rig = Rig::new();
        let source = |rig: &Rig| {
            (rig.registry.indicators().script("tiny_rsi"))
                .map(|(version, _)| version.source.to_string())
        };
        let one = rig.dir("tiny", &tiny("0.1.0", row), &[("rsi.rs", rsi)]);
        let changed = format!("{rsi}\n// 0.2.0\n");
        let two = rig.dir("tiny2", &tiny("0.2.0", row), &[("rsi.rs", &changed)]);
        rig.pack(&[one, two]);
        rig.install("tiny", "0.1.0").expect("installed");
        assert_eq!(source(&rig).as_deref(), Some(rsi));
        rig.life("disable", "tiny").expect("disabled");
        assert_eq!(source(&rig), None);
        rig.life("enable", "tiny").expect("enabled");
        assert_eq!(source(&rig).as_deref(), Some(rsi));
        rig.install("tiny", "0.2.0").expect("updated");
        assert_eq!(source(&rig), Some(changed));
        rig.life("uninstall", "tiny").expect("uninstalled");
        assert_eq!(source(&rig), None);
    }

    /// An alert above 70 on `plot`'s `rsi` on SPY, named `name`.
    fn rsi_alert(name: &str, plot: &str) -> Watch {
        use taji_pane_layout::{Alert, Condition, Operand, Plot, When, desk::BarSession};
        let of = Operand::Indicator {
            indicator: Plot {
                name: plot.into(),
                params: json!({}),
                plot: "rsi".into(),
                title: None,
            },
        };
        crate::watches::new(
            Trigger::Level {
                symbol: crate::it("equity:SPY"),
                condition: Condition::Indicator {
                    when: When::Above,
                    of,
                    price: Some(Operand::Value(70.0)),
                    upper: None,
                    value: None,
                    bars: None,
                },
                interval: None,
                and: Vec::new(),
                session: BarSession::Regular,
            },
            Alert {
                name: Some(name.into()),
                ..Alert::default()
            },
            0,
        )
    }

    #[test]
    fn heavy_an_update_lists_each_alert_pinned_to_the_version_it_leaves() {
        let rsi = include_str!("../../../../plugins/hello/indicators/hello_rsi.rs");
        let row = "\n[[kernel.indicators]]\nname = \"tiny_rsi\"\nsource = \"rsi.rs\"\n";
        let rig = Rig::new();
        let one = rig.dir("tiny", &tiny("0.1.0", row), &[("rsi.rs", rsi)]);
        let two = rig.dir("tiny2", &tiny("0.2.0", row), &[("rsi.rs", rsi)]);
        rig.pack(&[one, two]);
        rig.install("tiny", "0.1.0").expect("installed");
        let read = rig.offer_at("tiny", "0.2.0")["digest"].clone();

        rig.desks.borrow_mut().push(Desk {
            named: "“Swing”".into(),
            watches: vec![
                rsi_alert("RSI high", "tiny_rsi@0.1.0"),
                rsi_alert("RSI bare", "tiny_rsi"),
            ],
            customs: Vec::new(),
        });
        let lines = strings(&rig.offer_at("tiny", "0.2.0")["lines"]);
        let stop = "Stops the alert “RSI high” on SPY: it runs tiny_rsi@0.1.0; set it again on tiny_rsi@0.2.0 to keep it.";
        assert_eq!(lines[..2], ["Updates Tiny from 0.1.0 to 0.2.0.", stop]);
        assert!(!lines.iter().any(|l| l.contains("RSI bare")));
        assert_eq!(
            error(rig.install_with("tiny", "0.2.0", read.as_str().unwrap())),
            (409, "consent".into()),
            "an alert added since the offer was read"
        );
        rig.install("tiny", "0.2.0").expect("updated");
        assert!(!strings(&rig.records().unwrap()["tiny"]["lines"]).contains(&stop.to_string()));
    }

    #[test]
    fn heavy_an_update_dropping_a_script_says_so_for_its_pinned_alert() {
        let rsi = include_str!("../../../../plugins/hello/indicators/hello_rsi.rs");
        let row = "\n[[kernel.indicators]]\nname = \"tiny_rsi\"\nsource = \"rsi.rs\"\n";
        let rig = Rig::new();
        let one = rig.dir("tiny", &tiny("0.1.0", row), &[("rsi.rs", rsi)]);
        let two = rig.dir("tiny2", &tiny("0.2.0", ""), &[]);
        rig.pack(&[one, two]);
        rig.install("tiny", "0.1.0").expect("installed");
        rig.desks.borrow_mut().push(Desk {
            named: "“Swing”".into(),
            watches: vec![rsi_alert("RSI high", "tiny_rsi@0.1.0")],
            customs: Vec::new(),
        });
        let lines = strings(&rig.offer_at("tiny", "0.2.0")["lines"]);
        assert_eq!(
            lines[1],
            "Stops the alert “RSI high” on SPY: it runs tiny_rsi@0.1.0, which Tiny 0.2.0 no longer has."
        );
    }

    #[test]
    fn heavy_installing_a_script_over_a_desks_own_lists_that_desk() {
        let rsi = include_str!("../../../../plugins/hello/indicators/hello_rsi.rs");
        let row = "\n[[kernel.indicators]]\nname = \"tiny_rsi\"\nsource = \"rsi.rs\"\n";
        let rig = Rig::new();
        let one = rig.dir("tiny", &tiny("0.1.0", row), &[("rsi.rs", rsi)]);
        let two = rig.dir("tiny2", &tiny("0.2.0", row), &[("rsi.rs", rsi)]);
        rig.pack(&[one, two]);
        rig.desks.borrow_mut().extend([
            Desk {
                named: "“Swing”".into(),
                watches: Vec::new(),
                customs: vec!["tiny_rsi".into(), "other".into()],
            },
            Desk {
                named: "the Desk 7".into(),
                watches: Vec::new(),
                customs: vec!["other".into()],
            },
        ]);
        let over =
            "On “Swing”, tiny_rsi stays the desk's own; this plugin's is tiny_rsi@0.1.0 there.";
        let lines = strings(&rig.offer_at("tiny", "0.1.0")["lines"]);
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.starts_with("On "))
                .collect::<Vec<_>>(),
            [over]
        );
        rig.install("tiny", "0.1.0").expect("installed");
        let lines = strings(&rig.offer_at("tiny", "0.2.0")["lines"]);
        assert!(
            !lines.iter().any(|l| l.starts_with("On ")),
            "the installed version already runs it"
        );
    }

    /// The catalog, the plugin listing and the registry's offers hold to
    /// their types with a verb, a product and an installed plugin in them.
    #[test]
    fn heavy_the_catalog_and_the_plugin_listings_hold_to_their_types() {
        let product = "\n[[kernel.verbs]]\nroute = \"tiny/{who}/hi\"\ndescription = \"Hi.\"\nschema = { type = \"object\" }\nscopes = [\"local\"]\n\n[[products]]\nname = \"levels\"\ndescription = \"Levels.\"\nwords = [{ name = \"side\", type = \"string\", default = \"bid\" }]\ncolumns = [{ name = \"price\", type = \"decimal\" }, { name = \"note\", type = \"string\", nullable = true }]\n";
        let rig = Rig::new();
        let dir = rig.dir("tiny", &tiny("0.1.0", product), &[]);
        rig.pack(&[dir]);
        rig.install("tiny", "0.1.0").expect("installed");
        let conforms = |route: &str, answer: Value| {
            crate::wire::answers::conforms(
                "GET",
                route,
                "",
                200,
                "application/json",
                &answer.to_string(),
            )
            .unwrap_or_else(|fault| panic!("{fault}"));
        };
        conforms(
            "/read/routes",
            crate::wire::to_wire(crate::wire::routes::catalog(&rig.registry)),
        );
        conforms(
            "/read/plugins",
            crate::wire::to_wire(listing(&rig.registry, &rig.installed)),
        );
        conforms(
            "/read/plugins/index",
            crate::wire::to_wire(rig.installed.index(&[]).expect("offers")),
        );
    }

    /// `GET /read/routes` lists an enabled plugin's verb and product, and
    /// neither once it is disabled.
    #[test]
    fn heavy_the_catalog_follows_enable_and_disable() {
        let product = "\n[[kernel.verbs]]\nroute = \"tiny/{who}/hi\"\ndescription = \"Hi.\"\nschema = { type = \"object\" }\nscopes = [\"local\"]\n\n[[products]]\nname = \"levels\"\ndescription = \"Levels.\"\nwords = [{ name = \"side\", type = \"string\", default = \"bid\" }]\ncolumns = [{ name = \"price\", type = \"decimal\" }, { name = \"note\", type = \"string\", nullable = true }]\n";
        let rig = Rig::new();
        let dir = rig.dir("tiny", &tiny("0.1.0", product), &[]);
        rig.pack(&[dir]);
        rig.install("tiny", "0.1.0").expect("installed");
        let listed = |rig: &Rig| -> Vec<Value> {
            (crate::wire::to_wire(crate::wire::routes::catalog(&rig.registry))["rows"]
                .as_array()
                .unwrap()
                .iter())
            .filter(|r| r["plugin"] == "tiny")
            .cloned()
            .collect()
        };
        let routes = |rows: &[Value]| -> Vec<(String, String)> {
            (rows.iter())
                .map(|r| {
                    (
                        r["method"].as_str().unwrap().into(),
                        r["route"].as_str().unwrap().into(),
                    )
                })
                .collect()
        };
        let both = vec![
            ("POST".to_string(), "/verb/tiny/say".to_string()),
            ("POST".to_string(), "/verb/tiny/<who>/hi".to_string()),
            ("GET".to_string(), "/get/tiny.levels".to_string()),
        ];
        let rows = listed(&rig);
        assert_eq!(routes(&rows), both);
        assert_eq!(rows[1]["effect"], json!("asks"));
        let levels = &rows[2];
        assert_eq!(levels["effect"], json!("read"));
        let properties = levels["schema"]["properties"].as_object().unwrap();
        for word in ["symbols", "from", "to", "limit", "provider", "side"] {
            assert!(properties.contains_key(word), "{word}");
        }
        assert!(
            (levels["doc"].as_str().unwrap()).ends_with("Columns: price decimal, note string?")
        );
        rig.life("disable", "tiny").expect("disabled");
        assert_eq!(listed(&rig), Vec::<Value>::new());
        rig.life("enable", "tiny").expect("enabled");
        assert_eq!(routes(&listed(&rig)), both);
    }

    fn toy_source(id: &str, version: &str) -> String {
        let extra = format!(
            "\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }}]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"api.{id}.example\"]\n"
        );
        tiny(version, &extra)
            .replace("id = \"tiny\"", &format!("id = \"{id}\""))
            .replace("tiny/say", &format!("{id}/say"))
    }

    struct SessionReset;

    impl Drop for SessionReset {
        fn drop(&mut self) {
            crate::entitlements::vault::lock_session();
        }
    }

    fn seal_test_record(state: &Path, id: &str) -> taji_secrets::UnlockedVault {
        let vault = taji_secrets::VaultHandle::open(state)
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"install-test-pass")))
            .expect("test vault opens");
        let record = taji_secrets::ProviderId::new(id).unwrap();
        vault
            .store(&record, &taji_secrets::SecretBytes::from_slice(b"secret"))
            .expect("store");
        crate::entitlements::prefer::write_at(
            state,
            "data",
            Some(taji_brokerage::InstrumentClass::Equity),
            &json!([id, "other"]),
        )
        .expect("pin");
        vault
    }

    #[test]
    fn heavy_a_data_source_passes_admit_and_uninstalls_with_no_link_record() {
        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let id = "toy-l13-30";
        let toml = toy_source(id, "0.1.0");
        assert!(
            admit(
                &Manifest::parse(&toml),
                &BTreeMap::new(),
                None,
                &Registry::default()
            )
            .is_ok()
        );
        let rig = Rig::new();
        rig.packed(&toml);
        let row = rig.install(id, "0.1.0").expect("installed");
        assert_eq!(row["enabled"], json!(true));
        let (sources, _) = rig.registry.vendors().seat();
        assert!(sources.iter().any(|s| s.facts().id == id));

        assert_eq!(
            rig.life("uninstall", id).expect("uninstalled"),
            json!({ "id": id })
        );
        assert!(rig.bare(id));
        let (sources, _) = rig.registry.vendors().seat();
        assert!(!sources.iter().any(|s| s.facts().id == id));
    }

    #[test]
    fn heavy_uninstall_forgets_sealed_link_only_when_vault_is_open() {
        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _reset = SessionReset;
        crate::entitlements::vault::lock_session();

        let id = "toy-l13-31";
        let rig = Rig::new();
        rig.packed(&toy_source(id, "0.1.0"));
        rig.install(id, "0.1.0").expect("installed");
        let vault = seal_test_record(&rig.state(), id);
        let record = taji_secrets::ProviderId::new(id).unwrap();

        let (status, body) = said(rig.life("uninstall", id));
        assert_eq!(
            (status, &body["error"], &body["reason"]),
            (
                409,
                &json!("vault"),
                &json!(format!("{id}: unlock the vault to forget its link"))
            )
        );
        assert!(rig.row(id).is_some());
        assert!(
            taji_secrets::VaultHandle::open(rig.state())
                .unwrap()
                .present(&record)
        );
        assert_eq!(
            crate::entitlements::prefer::read_at(&rig.state()).data["equity"],
            [id, "other"]
        );

        crate::entitlements::vault::seat_unlocked(&rig.state(), Arc::new(vault));
        assert_eq!(
            rig.life("uninstall", id).expect("uninstalled"),
            json!({ "id": id })
        );
        assert!(rig.bare(id));
        assert!(
            !taji_secrets::VaultHandle::open(rig.state())
                .unwrap()
                .present(&record)
        );
        assert_eq!(
            crate::entitlements::prefer::read_at(&rig.state()).data["equity"],
            ["other"]
        );
    }

    #[test]
    fn heavy_another_publisher_forgets_sealed_link_only_when_vault_is_open() {
        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _reset = SessionReset;
        crate::entitlements::vault::lock_session();

        let id = "toy-l13-32";
        let rig = Rig::new();
        let v1 = rig.dir("v1", &toy_source(id, "0.1.0"), &[]);
        let v2 = rig.dir("v2", &toy_source(id, "0.2.0"), &[]);
        rig.pack(&[v1, v2]);
        rig.install(id, "0.1.0").expect("installed");
        let vault = seal_test_record(&rig.state(), id);
        let record = taji_secrets::ProviderId::new(id).unwrap();

        // Same publisher updates while the vault is locked and keeps its link.
        let same = rig.install(id, "0.2.0").expect("same publisher updates");
        assert_eq!(same["version"], json!("0.2.0"));
        assert!(
            taji_secrets::VaultHandle::open(rig.state())
                .unwrap()
                .present(&record)
        );

        let other = rig.root.path().join("other");
        let v3 = rig.dir("v3", &toy_source(id, "0.2.1"), &[]);
        pack::pack(&other, &rig.root.path().join("key"), "Other", &[v3]).unwrap();
        rig.point(&other);
        let other_pkg = package(
            &rig.state(),
            id,
            &sha256(&std::fs::read(other.join("artifacts/toy-l13-32-0.2.1.tar.gz")).unwrap()),
        );

        let (status, body) = said(rig.install(id, "0.2.1"));
        assert_eq!(
            (status, &body["error"], &body["reason"]),
            (
                409,
                &json!("vault"),
                &json!(format!("{id}: unlock the vault to forget its link"))
            )
        );
        assert!(!other_pkg.exists(), "a refused switch leaves no package");
        assert_eq!(rig.records().unwrap()[id]["publisher"], json!("Acme"));
        assert!(
            taji_secrets::VaultHandle::open(rig.state())
                .unwrap()
                .present(&record)
        );
        assert_eq!(
            crate::entitlements::prefer::read_at(&rig.state()).data["equity"],
            [id, "other"]
        );

        crate::entitlements::vault::seat_unlocked(&rig.state(), Arc::new(vault));
        let switched = rig.install(id, "0.2.1").expect("installed from Other");
        assert_eq!(switched["publisher"], json!("Other"));
        assert!(
            !taji_secrets::VaultHandle::open(rig.state())
                .unwrap()
                .present(&record)
        );
        assert_eq!(
            crate::entitlements::prefer::read_at(&rig.state()).data["equity"],
            ["other"]
        );
        assert_eq!(
            rig.life("uninstall", id).expect("uninstalled"),
            json!({ "id": id })
        );
    }

    #[test]
    fn heavy_a_refused_switch_of_publisher_keeps_the_link() {
        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _reset = SessionReset;
        crate::entitlements::vault::lock_session();

        let id = "toy-l13-33";
        let rig = Rig::new();
        rig.packed(&toy_source(id, "0.1.0"));
        rig.install(id, "0.1.0").expect("installed");
        let vault = seal_test_record(&rig.state(), id);
        crate::entitlements::vault::seat_unlocked(&rig.state(), Arc::new(vault));
        let record = taji_secrets::ProviderId::new(id).unwrap();

        let other = rig.root.path().join("other");
        let v2 = rig.dir("v2", &toy_source(id, "0.2.0"), &[]);
        pack::pack(&other, &rig.root.path().join("key"), "Other", &[v2]).unwrap();
        rig.point(&other);
        std::fs::write(other.join("artifacts/toy-l13-33-0.2.0.tar.gz"), b"not it").unwrap();

        assert_eq!(error(rig.install(id, "0.2.0")), (502, "artifact".into()));
        assert_eq!(rig.records().unwrap()[id]["publisher"], json!("Acme"));
        assert!(
            taji_secrets::VaultHandle::open(rig.state())
                .unwrap()
                .present(&record)
        );
        assert_eq!(
            crate::entitlements::prefer::read_at(&rig.state()).data["equity"],
            [id, "other"]
        );
        rig.life("uninstall", id).expect("uninstalled");
    }

    #[test]
    fn heavy_an_unparseable_record_file_sweeps_nothing_and_refuses_each_change() {
        let mut rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let kept = package(&rig.state(), "tiny", &rig.sha("tiny"));
        let file = rig.state().join(RECORDS);
        std::fs::write(&file, b"{ not json").unwrap();
        rig.reboot();
        assert!(kept.is_dir(), "no package is swept");
        assert!(rig.call("tiny/say").is_none(), "nothing is seated");
        let named = |r: Result<Value, Reply>| {
            let (status, body) = said(r);
            let reason = body["reason"].as_str().unwrap().to_string();
            assert!(reason.contains(&file.display().to_string()), "{reason}");
            (status, body["error"].as_str().unwrap().to_string())
        };
        assert_eq!(named(rig.install("tiny", "0.1.0")), (500, "io".into()));
        for verb in ["enable", "disable", "uninstall"] {
            assert_eq!(named(rig.life(verb, "tiny")), (500, "io".into()), "{verb}");
        }
        assert_eq!(std::fs::read(&file).unwrap(), b"{ not json");
        assert!(kept.is_dir());
    }

    #[test]
    fn a_source_manifest_names_where_it_joins_automatic_reads_and_one_without_does_not() {
        let with_sources = tiny(
            "0.1.0",
            "\n[[sources]]\nid = \"toy-l13-41\"\nreads = [\n  { class = \"index\", product = \"bars\", span = \"history\" },\n  { class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 },\n  { class = \"equity\", product = \"quotes\", span = \"live\", delay_s = 0 },\n]\n",
        )
        .replace("\"tiny\"", "\"toy-l13-41\"")
        .replace("tiny/say", "toy-l13-41/say");
        let got = lines(&Manifest::parse(&with_sources), "Acme", &BTreeMap::new());
        let expected = "Serves bars, quotes of index, equity. It joins your automatic reads after every source you have: it answers when none of them serves or lists what is asked, or while those above it are off or down. Its rows can then price what you see and anything that acts on those reads. You can move it up or switch it off in Link.";
        let last_read = got
            .iter()
            .rposition(|line| line.starts_with("Serves ") && line.contains(" as the data source "))
            .expect("source read lines");
        assert_eq!(got.get(last_read + 1).map(String::as_str), Some(expected));
        assert_eq!(
            got.iter()
                .filter(|line| line.contains("automatic reads"))
                .count(),
            1
        );

        let without_sources = tiny("0.1.0", "")
            .replace("\"tiny\"", "\"toy-l13-42\"")
            .replace("tiny/say", "toy-l13-42/say");
        let got_without = lines(&Manifest::parse(&without_sources), "Acme", &BTreeMap::new());
        assert!(
            !got_without
                .iter()
                .any(|line| line.starts_with("Serves ") || line.contains("automatic reads"))
        );
    }

    #[test]
    fn a_live_read_states_its_declared_delay_in_its_consent_line() {
        let manifest = tiny(
            "0.1.0",
            "\n[[sources]]\nid = \"toy-l13-43\"\nreads = [\n  { class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 },\n  { class = \"equity\", product = \"quotes\", span = \"live\", delay_s = 900 },\n  { class = \"equity\", product = \"bars\", span = \"history\" },\n]\n",
        )
        .replace("\"tiny\"", "\"toy-l13-43\"")
        .replace("tiny/say", "toy-l13-43/say");
        let got = lines(&Manifest::parse(&manifest), "Acme", &BTreeMap::new());
        for want in [
            "Serves quotes for index (live, declared live) as the data source toy-l13-43.",
            "Serves quotes for equity (live, declared 15 min delayed) as the data source toy-l13-43.",
            "Serves bars for equity (history) as the data source toy-l13-43.",
        ] {
            assert!(got.iter().any(|line| line == want), "{want}: {got:?}");
        }
    }

    /// An update of a plugin whose armed child runs holds the child's row
    /// `plugin_changed` at the load the plugins-moved signal brings, however
    /// soon the loop answers it: the test's thread is the loop, reloading
    /// at each signal as the real update runs. Its child stops, and its
    /// lane refuses a place.
    #[test]
    fn heavy_an_update_holds_its_armed_rows_once_its_record_is_kept() {
        use crate::strategies::armed::heavy_children::{
            Clocked, alive, asked, kid_of, on, pid, place, refused_held, verified,
        };
        use crate::strategies::registry::{KernelWhy, Verified};
        use crate::trading::automated::Desk;

        let rig = Rig::new();
        let one = rig.dir("tiny", &tiny("0.1.0", ""), &[]);
        let two = rig.dir("tiny2", &tiny("0.2.0", ""), &[]);
        rig.pack(&[one, two]);
        rig.install("tiny", "0.1.0").expect("installed");
        let (desk, clocked) = (Desk::new(), Clocked::new());
        let state_dir = rig.state();
        let now = crate::strategies::installed(&state_dir, "tiny").expect("tiny installed");
        let class = taji_brokerage::InstrumentClass::Equity;
        let key = kid_of(&desk, ("tiny", now), "updated", ("XLV", class), "");
        let current: crate::strategies::Current =
            Arc::new(move |id| crate::strategies::installed(&state_dir, id));
        let mut strategies =
            crate::strategies::Strategies::over(desk.path(), Some(&desk.vault), current);
        strategies.children_under(unsandboxed_child(), clocked.handle());
        let (mut state, _rx) = desk.seated(strategies);
        assert_eq!(verified(&state, &key), Some(Verified::Armed));
        let running = pid(&desk, &key, None);

        let digest = rig.offer_at("tiny", "0.2.0")["digest"]
            .as_str()
            .unwrap()
            .to_string();
        let _ = rig.moved();
        let installed = rig.installed.clone();
        let update = rig.rt.spawn(async move {
            (installed.install("tiny", "0.2.0", &digest, &[]).await).map(|_| ())
        });
        let mut signals = 0;
        loop {
            let finished = update.is_finished();
            match rig
                .lanes
                .events
                .recv_timeout(std::time::Duration::from_millis(5))
            {
                Ok(crate::data::UserEvent::PluginsMoved { .. }) => {
                    signals += 1;
                    if let Some(applied) = state.moved(Some(&desk.vault), desk.tokio()) {
                        desk.rt.block_on(applied);
                    }
                }
                Ok(_) => {}
                Err(_) if finished => break,
                Err(_) => {}
            }
        }
        rig.rt.block_on(update).unwrap().expect("updated");
        assert!(signals > 0);

        let changed = Some(Verified::Held([KernelWhy::PluginChanged].into()));
        assert_eq!(verified(&state, &key), changed, "after {signals} signals");
        assert!(!on(&state, &key));
        taji_types::testing::until("its child stopped", || !alive(&running));
        let intent = taji_types::ids::mint("intent");
        refused_held(&asked(&desk, &state, &key, "place", place("XLV", intent)));
        desk.rt.block_on(state.stop_children());
    }

    /// An armed child's gate in a test: unsandboxed.
    fn unsandboxed_child() -> crate::strategies::armed::Gate {
        Arc::new(|| Ok(taji_host::Backend::Unsandboxed))
    }
}
