//! The one seam a plugin builds on. A plugin is a crate under `plugins/` that
//! depends on this crate alone, declares itself in its `taji-plugin.toml`
//! ([`Manifest`]) and registers one handler per declaration in
//! [`Plugin::build`]; a binary composes it by its constructor,
//! `taji::Kernel::new().add(P::default).run()`.
//! The kernel's registry (`taji::plugin`) holds every plugin's contributions
//! and serves them on the wire, the tree, `GET /read/plugins`, the bridge's
//! derived tools and the laid skill. A plugin that disagrees with its
//! manifest ([`Build::agrees`]) ends the boot: compiled in, that is a build
//! defect. A Rust process plugin (`[process]` in its manifest) builds on
//! `taji-sdk` (`packages/taji-rs`) instead.

#![warn(missing_docs)]

use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::thread::JoinHandle;

pub use async_trait::async_trait;
pub use dts::products_dts;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
pub use taji_indicators as indicators;

pub mod channel;
mod dts;
pub mod remote;
pub mod report;

#[cfg(feature = "test-support")]
pub mod harness;
#[cfg(all(unix, feature = "test-support"))]
pub mod script;

#[cfg(feature = "vendor")]
pub mod vendor;

#[cfg(feature = "voice")]
pub mod voice;

/// The version of `schema/taji.json`, the contract a process plugin speaks;
/// never this crate's (`tests/schema.rs` holds the two together).
pub const API: &str = "0.1.0";

/// The longest `taji-plugin/1` line, either way, before its newline
/// (`schema/taji.json`'s `KernelMessage`); a reader ends at a longer one.
pub const MAX_LINE: usize = 16 << 20;

/// The most rows one `push` carries (`schema/taji.json`'s `push.rows`
/// `maxItems`): the hub keeps 128 rows a stream (`hub/stream.rs`
/// `TICK_DEPTH`), so more in one push overwrite each other unread.
pub const PUSH_ROWS: usize = 128;

/// The seam. `build` runs once at boot, after the kernel's loop exists, so a
/// worker it spawns can post from the start.
///
/// ```
/// use serde_json::{Value, json};
/// use taji_plugin::{Build, Call, Cx, Manifest, Plugin, Post, Refusal, Verb, async_trait};
///
/// struct Say;
///
/// #[async_trait]
/// impl Verb for Say {
///     async fn call(&self, call: Call, _: &Cx) -> Result<Value, Refusal> {
///         match call.args.get("text") {
///             Some(Value::String(text)) => Ok(json!({ "said": text })),
///             _ => Err(Refusal::new(400, "bad_args", "`text` is a string")),
///         }
///     }
/// }
///
/// struct Echo;
///
/// impl Plugin for Echo {
///     fn manifest(&self) -> Manifest {
///         Manifest::parse(
///             r#"
/// id = "echo"
/// name = "Echo"
/// version = "0.1.0"
///
/// [[kernel.verbs]]
/// route = "echo/say"
/// name = "echo_say"
/// description = "Answers `{said}` with the text it is told."
/// schema = { type = "object", properties = { text = { type = "string" } }, required = ["text"] }
/// scopes = ["local", "agent", "page"]
/// "#,
///         )
///     }
///
///     fn build(&self, b: &mut Build) {
///         b.verb("echo/say", Say);
///     }
/// }
///
/// let mut build = Build::new(Post::new(|_| {}));
/// Echo.build(&mut build);
/// build.agrees(&Echo.manifest()).unwrap();
/// ```
pub trait Plugin: Send + Sync + 'static {
    /// `Manifest::parse(include_str!("../taji-plugin.toml"))`.
    fn manifest(&self) -> Manifest;
    /// Registers one handler per declaration of its manifest, on `b`.
    fn build(&self, b: &mut Build);
    /// `Err(reason)`: its verbs answer `403 plugin_disabled {reason}`, read
    /// per request; its nodes still read.
    fn enabled(&self) -> Result<(), String> {
        Ok(())
    }
    /// One of its own events, posted through [`Post`], on the kernel's
    /// thread; `emit` frames what moved.
    fn on_event(&self, _event: &dyn Any, _emit: &mut Emit) {}
}

/// `taji-plugin.toml`, the one declaration every runtime and the window read.
/// [`Manifest::try_parse`] holds it to the schema; its fields are public so
/// the kernel destructures it whole (`taji::install::lines`), and a literal
/// built by hand is not held to it.
#[derive(Debug, Clone)]
pub struct Manifest {
    /// `[a-z0-9_-]`, the word `GET /read/plugins` lists it by.
    pub id: String,
    /// The plugin's name, as Connections shows it.
    pub name: String,
    /// The plugin's own version.
    pub version: String,
    /// The line atop its page in Connections.
    pub about: Option<String>,
    /// Its data costs nothing (the page says so).
    pub free: bool,
    /// Its vendor's terms, where they bear on how Taji reads it: a keyless
    /// source has no `[[link]]` form to carry them as its `risk`.
    pub terms: Option<String>,
    /// Its logo, a file of its package.
    pub mark: Option<MarkDecl>,
    /// The paths it claims: a route's or a node's leading segments, or those
    /// of the tail under `desk/{desk}/`; a noun the kernel serves is entered
    /// only by a longer path under it (`link/<id>`). Absent, `[id]`.
    pub claims: Vec<String>,
    /// Skill fragments laid beside the `taji` skill, relative to its
    /// directory: `SKILL.md` appended as its own section, any other written whole.
    pub skill: Vec<String>,
    /// `[[kernel.verbs]]`.
    pub verbs: Vec<VerbDecl>,
    /// `[[kernel.nodes]]`.
    pub nodes: Vec<NodeDecl>,
    /// `[[kernel.fields]]`.
    pub fields: Vec<FieldDecl>,
    /// `[[kernel.indicators]]`.
    pub indicators: Vec<IndicatorDecl>,
    /// `[grants]`: what a process plugin may reach.
    pub grants: Grants,
    /// The semver range of [`API`] it runs on: required of a process plugin,
    /// parsed and unused compiled in.
    pub taji: Option<String>,
    /// `[process]`: present, it runs as a process speaking `taji-plugin/1`.
    pub process: Option<ProcessDecl>,
    /// `[[link]]`: the link forms the sheet draws for it.
    pub link: Vec<LinkDecl>,
    /// `[[sources]]`: the data sources it registers, by provider id.
    pub sources: Vec<SourceDecl>,
    /// `[sign_in]`: its one source links by a key or a browser sign-in, and
    /// its process holds markers through its relay, never the values.
    pub sign_in: Option<SignInDecl>,
    /// `[[products]]`: its own data products, each read as `<id>.<name>`.
    pub products: Vec<ProductDecl>,
    /// `[ui]`: what its window half, drawn in sandboxed frames, adds.
    pub ui: Option<UiDecl>,
}

// `deny_unknown_fields` on every table: a misspelt or not-yet-built table
// would otherwise drop a declaration silently.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    id: String,
    name: String,
    version: String,
    about: Option<String>,
    #[serde(default)]
    free: bool,
    terms: Option<String>,
    mark: Option<MarkDecl>,
    claims: Option<Vec<String>>,
    #[serde(default)]
    skill: Vec<String>,
    #[serde(default)]
    kernel: Kernel,
    #[serde(default)]
    grants: Grants,
    taji: Option<String>,
    process: Option<ProcessDecl>,
    #[serde(default)]
    link: Vec<LinkDecl>,
    #[serde(default)]
    sources: Vec<SourceDecl>,
    sign_in: Option<SignInDecl>,
    #[serde(default)]
    products: Vec<ProductDecl>,
    ui: Option<UiDecl>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Kernel {
    #[serde(default)]
    verbs: Vec<VerbDecl>,
    #[serde(default)]
    nodes: Vec<NodeDecl>,
    #[serde(default)]
    fields: Vec<FieldDecl>,
    #[serde(default)]
    indicators: Vec<IndicatorDecl>,
}

/// `[grants]`: absent or empty, no network and no reads; compiled in,
/// parsed and unused.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grants {
    /// The network its process may reach.
    #[serde(default)]
    pub net: Net,
    /// The products its process may `get` (`GET /get/<product>`'s word, or
    /// another plugin's `<id>.<name>`), each `^[a-z0-9_.-]+$`.
    #[serde(default)]
    pub reads: Vec<String>,
}

/// What a process plugin's proxy tunnels to.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Net {
    /// What its proxy tunnels to, each held to `taji_host::proxy::Hosts::parse`,
    /// an installed plugin's to `Hosts::installed`.
    #[serde(default)]
    pub hosts: Vec<String>,
}

/// `schema/taji.json`'s word: `^[a-z0-9_]+$`.
fn word(s: &str) -> bool {
    of(s, b"_")
}

/// `schema/taji.json`'s plugin id and claim segment, a word that may also
/// hold `-` (`daily-index`): `^[a-z0-9_-]+$`.
fn named(s: &str) -> bool {
    of(s, b"_-")
}

fn of(s: &str, also: &[u8]) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || also.contains(&c))
}

const WORD: &str = "^[a-z0-9_]+$";
const NAMED: &str = "^[a-z0-9_-]+$";
const SOURCE: &str = "^[a-z0-9][a-z0-9-]{0,63}$";
const READ: &str = "^[a-z0-9_.-]+$";

/// `schema/taji.json`'s source id, [`SOURCE`].
fn source_id(s: &str) -> bool {
    s.len() <= 64 && !s.starts_with('-') && of(s, b"-")
}

impl TryFrom<Raw> for Manifest {
    type Error = String;

    /// Every value the schema gives a `pattern` held to it: a claim is
    /// literal, so a route under it can never begin with a binding.
    fn try_from(raw: Raw) -> Result<Self, String> {
        if !named(&raw.id) {
            return Err(format!("`id` `{}` is not {NAMED}", raw.id));
        }
        if semver::Version::parse(&raw.version).is_err() {
            return Err(format!(
                "version \"{}\": not semver (MAJOR.MINOR.PATCH, as Cargo and npm require)",
                raw.version
            ));
        }
        if let Some(claim) = (raw.claims.iter().flatten()).find(|c| !c.split('/').all(named)) {
            return Err(format!(
                "claim `{claim}` is not ^[a-z0-9_-]+(/[a-z0-9_-]+)*$"
            ));
        }
        if let Some(name) =
            (raw.kernel.verbs.iter().filter_map(|v| v.name.as_deref())).find(|n| !word(n))
        {
            return Err(format!("[[kernel.verbs]] `name` `{name}` is not {WORD}"));
        }
        if raw.process.is_some() {
            let prefix = format!("{}_", raw.id.replace('-', "_"));
            let mut tools = raw.kernel.verbs.iter().filter_map(|v| v.name.as_deref());
            if let Some(name) = tools.find(|n| !n.starts_with(&prefix)) {
                return Err(format!(
                    "[[kernel.verbs]] `name` `{name}` must start with `{prefix}`, its plugin id with hyphens as underscores"
                ));
            }
        }
        if let Some(f) = raw.kernel.fields.iter().find(|f| !word(&f.key)) {
            return Err(format!("[[kernel.fields]] `key` `{}` is not {WORD}", f.key));
        }
        if let Some(i) = raw.kernel.indicators.iter().find(|i| !word(&i.name)) {
            return Err(format!(
                "[[kernel.indicators]] `name` `{}` is not {WORD}",
                i.name
            ));
        }
        for i in &raw.kernel.indicators {
            if let Some(category) = &i.category
                && !indicators::defs::DEFS
                    .iter()
                    .any(|d| d.category == category)
            {
                return Err(format!(
                    "indicator {}: category `{category}` is no built-in indicator's",
                    i.name
                ));
            }
            for need in &i.needs {
                need.checked(&format!("indicator {}", i.name))?;
            }
        }
        for (i, read) in raw.grants.reads.iter().enumerate() {
            if !of(read, b"_.-") {
                return Err(format!("grants: reads `{read}` is not {READ}"));
            }
            if raw.grants.reads[..i].contains(read) {
                return Err(format!("grants: reads lists `{read}` twice"));
            }
        }
        if raw.link.len() > MAX_FORMS {
            return Err(format!(
                "{} [[link]] forms; at most {MAX_FORMS}",
                raw.link.len()
            ));
        }
        for form in &raw.link {
            form.checked(&raw.id)?;
        }
        if let Some(mark) = &raw.mark {
            mark.checked()?;
        }
        for (i, s) in raw.sources.iter().enumerate() {
            let id = &s.id;
            if !source_id(id) {
                return Err(format!("[[sources]] `id` `{id}` is not {SOURCE}"));
            }
            if raw.sources[..i].iter().any(|held| held.id == *id) {
                return Err(format!("source {id}: declared twice"));
            }
            if raw.process.is_none() {
                if s.reads.is_some() || s.permits.is_some() || s.bars.is_some() {
                    return Err(format!(
                        "source {id}: a compiled-in source's facts are its code's; [[sources]] holds id alone"
                    ));
                }
            } else if s.reads.as_ref().is_none_or(Vec::is_empty) {
                return Err(format!("source {id}: a process source declares its reads"));
            }
            if s.permits.is_some_and(|p| !(2..=64).contains(&p)) {
                return Err(format!("source {id}: permits 2 to 64"));
            }
            if (s.reads.iter().flatten()).any(|r| r.capacity.is_some() && r.span != "live") {
                return Err(format!("source {id}: capacity is a live read's"));
            }
            if (s.reads.iter().flatten()).any(|r| r.delay_s.is_some() && r.span != "live") {
                return Err(format!("source {id}: delay_s is a live read's"));
            }
            if (s.reads.iter().flatten()).any(|r| r.delay_s.is_none() && r.span == "live") {
                return Err(format!("source {id}: a live read states delay_s"));
            }
        }
        if let Some(sign_in) = &raw.sign_in {
            if raw.process.is_none() {
                return Err("sign_in: a [process] plugin's alone".into());
            }
            if !matches!(&raw.sources[..], [one] if one.id == raw.id) {
                return Err("sign_in: one source, named as the plugin".into());
            }
            sign_in.checked()?;
        }
        for (i, p) in raw.products.iter().enumerate() {
            p.checked(&raw, &raw.products[..i])?;
        }
        if let Some(ui) = &raw.ui {
            if raw.taji.is_none() {
                return Err("[ui]: a plugin with a window half declares its `taji` range".into());
            }
            ui.checked(&raw.id, &raw.products)?;
        }
        Ok(Self {
            claims: raw.claims.unwrap_or_else(|| vec![raw.id.clone()]),
            id: raw.id,
            name: raw.name,
            version: raw.version,
            about: raw.about,
            free: raw.free,
            terms: raw.terms,
            mark: raw.mark,
            skill: raw.skill,
            verbs: raw.kernel.verbs,
            nodes: raw.kernel.nodes,
            fields: raw.kernel.fields,
            indicators: raw.kernel.indicators,
            grants: raw.grants,
            taji: raw.taji,
            process: raw.process,
            link: raw.link,
            sources: raw.sources,
            sign_in: raw.sign_in,
            products: raw.products,
            ui: raw.ui,
        })
    }
}

/// `mark`: a plugin's logo, `file` a file of its package, `ui/<name>.svg` or
/// `.png`, served at `GET /plugin/<id>/mark`; `optical` scales it to sit level with the others.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MarkDecl {
    /// The logo's file.
    pub file: String,
    /// A scale, above 0, that sets it level with the others.
    #[serde(default)]
    pub optical: Option<f32>,
}

impl MarkDecl {
    fn checked(&self) -> Result<(), String> {
        if !icon_file(&self.file) {
            return Err(format!("`mark` `{}` is not {ICON}", self.file));
        }
        if self.optical.is_some_and(|o| !(o.is_finite() && o > 0.0)) {
            return Err("`mark` `optical` is not a number above 0".into());
        }
        Ok(())
    }
}

/// Each `[ui]` table's rows, at most.
pub const MAX_UI: usize = 8;

/// `[ui]`: the panes and menu items a plugin's window half adds, each `kind` and `id` its full word `<plugin id>.<word>`, so the
/// layout, `definePlugin` and `GET /read/plugins` spell it one way.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct UiDecl {
    /// The pane kinds it adds.
    #[serde(default)]
    pub panes: Vec<UiPane>,
    /// The menu items it adds.
    #[serde(default)]
    pub items: Vec<UiItem>,
    /// The chart layers it adds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<UiLayer>,
}

/// `[[ui.layers]]`: a chart layer drawing one of its plugin's feature products.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "PluginLayer"))]
#[serde(deny_unknown_fields)]
pub struct UiLayer {
    /// The layer's full word, `<plugin id>.<word>`.
    pub id: String,
    /// Its name in the chart's layer list, 1 to 40 characters.
    pub label: String,
    /// One of its plugin's products with a `shape`, `<plugin id>.<name>`.
    pub product: String,
    /// A stock renderer of the product's shape, or `ui/<name>.js`.
    pub renderer: String,
    /// `ui/<name>.wgsl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    /// Where it draws.
    #[serde(default)]
    pub slot: LayerSlot,
    /// Its settings, held to a product word's rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub style: Vec<Word>,
}

/// Where a layer draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum LayerSlot {
    /// Under the price series.
    Behind,
    /// Over the price series.
    #[default]
    Above,
    /// In a pane docked to the chart's side.
    Dock,
    /// In place of the price series.
    Main,
}

/// `[[ui.panes]]`: a pane kind the grid places.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UiPane {
    /// The pane kind's full word, `<plugin id>.<word>`.
    pub kind: String,
    /// The name the window shows for the pane, 1 to 40 characters.
    pub label: String,
    /// The `GET` routes it draws, as the wire's route table spells them
    /// (`/get/bars`, `/read/desk/<id>/layout`): what an agent reads to see it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    /// The dock's and the gallery's glyph, a file of its package, `ui/<name>.svg` or `.png`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// `[[ui.items]]`: a row in a host menu, `slot` its `<name>@<n>`; a slot the
/// window does not know stays dormant.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct UiItem {
    /// The menu slot the row joins, `<name>@<n>`.
    pub slot: String,
    /// The row's full word, `<plugin id>.<word>`.
    pub id: String,
    /// The row's text, 1 to 40 characters.
    pub label: String,
    /// Position among the rows, lowest first.
    pub order: i32,
    /// A second line under the row, at most 200 characters; a `composer.command@1`
    /// row's, what its argument is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl UiDecl {
    /// Its panes' icon files.
    pub fn icons(&self) -> impl Iterator<Item = &str> {
        self.panes.iter().filter_map(|p| p.icon.as_deref())
    }

    /// Held to `id`'s words, its `products` and the schema's patterns, naming
    /// the table and the value that breaks one.
    fn checked(&self, id: &str, products: &[ProductDecl]) -> Result<(), String> {
        let tables = [
            (
                "panes",
                "kind",
                (self.panes.iter())
                    .map(|p| (&p.kind, &p.label))
                    .collect::<Vec<_>>(),
            ),
            (
                "items",
                "id",
                (self.items.iter())
                    .map(|p| (&p.id, &p.label))
                    .collect::<Vec<_>>(),
            ),
            (
                "layers",
                "id",
                (self.layers.iter())
                    .map(|l| (&l.id, &l.label))
                    .collect::<Vec<_>>(),
            ),
        ];
        if tables.iter().all(|(_, _, rows)| rows.is_empty()) {
            return Err("[ui] declares nothing".into());
        }
        for (table, key, rows) in &tables {
            if rows.len() > MAX_UI {
                return Err(format!(
                    "[[ui.{table}]]: {} rows; at most {MAX_UI}",
                    rows.len()
                ));
            }
            for (i, (name, label)) in rows.iter().enumerate() {
                let own = name
                    .strip_prefix(id)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .is_some_and(word);
                if !own {
                    return Err(format!(
                        "[[ui.{table}]] `{key}` `{name}` is not `{id}.<word>`, <word> {WORD}"
                    ));
                }
                if rows[..i].iter().any(|(held, _)| held == name) {
                    return Err(format!("[[ui.{table}]] `{key}` `{name}` is declared twice"));
                }
                let why = if label.is_empty() {
                    Some("is empty")
                } else if label.chars().count() > 40 {
                    Some("is over 40 characters")
                } else if label.chars().any(char::is_control) {
                    Some("holds a control character")
                } else {
                    None
                };
                if let Some(why) = why {
                    return Err(format!("[[ui.{table}]] `{name}`: `label` {why}"));
                }
            }
        }
        for pane in &self.panes {
            for (i, read) in pane.reads.iter().enumerate() {
                if !route(read) {
                    return Err(format!(
                        "[[ui.panes]] `{}`: reads `{read}` is not {ROUTE}",
                        pane.kind
                    ));
                }
                if pane.reads[..i].contains(read) {
                    return Err(format!(
                        "[[ui.panes]] `{}`: reads lists `{read}` twice",
                        pane.kind
                    ));
                }
            }
            if let Some(file) = pane.icon.as_ref().filter(|file| !icon_file(file)) {
                return Err(format!(
                    "[[ui.panes]] `{}`: `icon` `{file}` is not {ICON}",
                    pane.kind
                ));
            }
        }
        // `<name>(.<name>)*@<n>`, `n` from 1 with no leading zero.
        let slot = |slot: &str| {
            slot.split_once('@').is_some_and(|(name, n)| {
                name.split('.').all(word)
                    && n.bytes().all(|c| c.is_ascii_digit())
                    && n.bytes().next().is_some_and(|c| c != b'0')
            })
        };
        if let Some(item) = self.items.iter().find(|item| !slot(&item.slot)) {
            return Err(format!(
                "[[ui.items]] `{}`: `slot` `{}` is not {SLOT}",
                item.id, item.slot
            ));
        }
        for item in &self.items {
            let why = match item.hint.as_deref() {
                Some(hint) if hint.chars().count() > 200 => Some("is over 200 characters"),
                Some(hint) if hint.chars().any(char::is_control) => {
                    Some("holds a control character")
                }
                _ => None,
            };
            if let Some(why) = why {
                return Err(format!("[[ui.items]] `{}`: `hint` {why}", item.id));
            }
        }
        for layer in &self.layers {
            let at = &layer.id;
            let shape = (layer.product.strip_prefix(id))
                .and_then(|rest| rest.strip_prefix('.'))
                .and_then(|name| products.iter().find(|p| p.name == name))
                .and_then(|p| p.shape);
            let Some(shape) = shape else {
                return Err(format!(
                    "[[ui.layers]] `{at}`: product `{}` is none of its own: name a [[products]] row with a shape, as `{id}.<name>`",
                    layer.product
                ));
            };
            let script = (layer.renderer.strip_prefix("ui/"))
                .and_then(|file| file.strip_suffix(".js"))
                .is_some_and(|name| of(name, b"_-"));
            if !script && !shape.renderers().contains(&layer.renderer.as_str()) {
                return Err(format!(
                    "[[ui.layers]] `{at}`: renderer `{}` does not draw a {} product: use {} or ui/<name>.js",
                    layer.renderer,
                    shape.as_str(),
                    shape.renderers().join(" or ")
                ));
            }
            let shader = |file: &str| {
                (file.strip_prefix("ui/"))
                    .and_then(|file| file.strip_suffix(".wgsl"))
                    .is_some_and(|name| of(name, b"_-"))
            };
            if let Some(file) = layer.shader.as_ref().filter(|file| !shader(file)) {
                return Err(format!(
                    "[[ui.layers]] `{at}`: `shader` `{file}` is not {SHADER}"
                ));
            }
            if layer.shader.is_some()
                && ["taji.heatmap", "taji.bubbles", "taji.footprint"]
                    .contains(&layer.renderer.as_str())
            {
                return Err(format!(
                    "[[ui.layers]] `{at}`: {} ships no shader: drop `shader`",
                    layer.renderer
                ));
            }
            if layer.shader.is_some() && layer.renderer == "taji.levels" {
                return Err(format!(
                    "[[ui.layers]] `{at}`: taji.levels draws lines, which a shader does not recolour: drop `shader`"
                ));
            }
            for w in &layer.style {
                w.checked()
                    .map_err(|why| format!("[[ui.layers]] `{at}`: style {why}"))?;
            }
        }
        Ok(())
    }
}

const ICON: &str = r"^ui/[a-z0-9_-]+\.(svg|png)$";
const SHADER: &str = r"^ui/[a-z0-9_-]+\.wgsl$";

/// [`ICON`].
fn icon_file(file: &str) -> bool {
    file.strip_prefix("ui/")
        .and_then(|file| {
            file.strip_suffix(".svg")
                .or_else(|| file.strip_suffix(".png"))
        })
        .is_some_and(|name| of(name, b"_-"))
}
const SLOT: &str = r"^[a-z0-9_]+(\.[a-z0-9_]+)*@[1-9][0-9]*$";
const ROUTE: &str = r"^/[^\s?#]+$";

/// [`ROUTE`]: a route's path, no query.
fn route(s: &str) -> bool {
    s.len() > 1
        && s.starts_with('/')
        && !s.contains(|c: char| c.is_whitespace() || c == '?' || c == '#')
}

/// A `[[products]]` row: a process plugin's own data product, `<id>.<name>`,
/// its rows objects of `columns`. Serialized, a `GET /read/plugins` row's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductDecl {
    /// `<name>` of `<id>.<name>`.
    pub name: String,
    /// What the product holds, as `GET /describe` says it.
    pub description: String,
    /// Present, a feature product: one row is one instant of this shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// A feature product's alone: the kernel records its rows, pushed and
    /// `history`-answered, per item and words, and asks `history` only for
    /// the spans it has not recorded. The record's key holds no plugin
    /// version, so an upgrade does not recompute a recorded span (each row's
    /// `version` says which computed it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub store: bool,
    /// How its `estimated` columns are computed, 1 to 1,000 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The query words it takes beyond the kernel's ([`READ_WORDS`]).
    #[serde(default)]
    pub words: Vec<Word>,
    /// The row objects' keys, in order.
    pub columns: Vec<ColumnDecl>,
    /// What its rows are computed from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Need>,
}

/// One input a product or an indicator reads: a core product or another
/// plugin's `<id>.<name>`, at `history` or `live`, on `class` (absent, the
/// chart's), and the optional columns of it that it reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Need {
    /// A core product's word (`depth`) or `<id>.<name>`.
    pub product: String,
    /// `history` or `live`.
    pub span: String,
    /// An instrument class word; absent, the chart's class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// A core product's optional columns it reads, each one a provider may
    /// fill ([`taji_brokerage::read::fills_of`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

impl Need {
    /// Whether it holds to its rules, `of` naming its row in a refusal.
    fn checked(&self, of: &str) -> Result<(), String> {
        use taji_brokerage::{DataProduct, InstrumentClass, read::fills_of};
        let product = &self.product;
        if !["history", "live"].contains(&self.span.as_str()) {
            return Err(format!(
                "{of}: needs {product} at span `{}`: history or live",
                self.span
            ));
        }
        if let Some(class) = &self.class
            && InstrumentClass::of_wire(class).is_none()
        {
            return Err(format!(
                "{of}: needs {product} on class `{class}`, no instrument class"
            ));
        }
        let fills = match DataProduct::ALL.into_iter().find(|p| p.wire() == product) {
            Some(core) => fills_of(core),
            None if product
                .split_once('.')
                .is_some_and(|(id, name)| named(id) && word(name)) =>
            {
                if let Some(field) = self.fields.first() {
                    return Err(format!(
                        "{of}: needs {product} field `{field}`: fields name a core product's columns"
                    ));
                }
                &[]
            }
            None => {
                return Err(format!(
                    "{of}: needs `{product}`, neither a core product nor <id>.<name>"
                ));
            }
        };
        for (i, field) in self.fields.iter().enumerate() {
            if !fills.contains(&field.as_str()) {
                return Err(format!(
                    "{of}: needs {product} field `{field}`, no column a provider fills of {product}"
                ));
            }
            if self.fields[..i].contains(field) {
                return Err(format!("{of}: needs {product} field `{field}` twice"));
            }
        }
        Ok(())
    }
}

/// A feature product's shape: what one row is and which columns it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "ProductShape"))]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// Scalars at an instant.
    Values,
    /// A by-price distribution at an instant.
    Profile,
    /// One time column of a price grid.
    Cells,
    /// One event.
    Marks,
}

impl Shape {
    fn as_str(self) -> &'static str {
        match self {
            Self::Values => "values",
            Self::Profile => "profile",
            Self::Cells => "cells",
            Self::Marks => "marks",
        }
    }

    /// The stock renderers that draw it.
    fn renderers(self) -> &'static [&'static str] {
        match self {
            Self::Values => &["taji.levels"],
            Self::Profile => &["taji.profile"],
            Self::Cells => &["taji.heatmap", "taji.footprint"],
            Self::Marks => &["taji.bubbles"],
        }
    }

    /// The columns it requires beyond `ts_utc`.
    fn requires(self) -> &'static [(&'static str, ColumnType)] {
        match self {
            Self::Values => &[],
            Self::Profile => &[
                ("price", ColumnType::ListDecimal),
                ("value", ColumnType::ListFloat),
            ],
            Self::Cells => &[
                ("span_ms", ColumnType::Int),
                ("price", ColumnType::ListDecimal),
                ("value", ColumnType::ListFloat),
            ],
            Self::Marks => &[("price", ColumnType::Decimal), ("size", ColumnType::Float)],
        }
    }
}

/// A typed word: a product's query word or a layer's style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Word {
    /// `^[a-z_]+$`; a product's, none of [`READ_WORDS`].
    pub name: String,
    /// What the word's value is.
    pub r#type: WordType,
    /// Of `type`, within `min` and `max`.
    pub default: Value,
    /// An `int` or `float` word's lower bound, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<serde_json::Number>,
    /// An `int` or `float` word's upper bound, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<serde_json::Number>,
    /// A `string` word's choices, 1 to 32 distinct, `default` one of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    /// One sentence on what the word changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// A word's value type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum WordType {
    /// A whole number.
    Int,
    /// A number.
    Float,
    /// True or false.
    Bool,
    /// Text.
    String,
}

impl Word {
    /// Held to its rules, the sentence naming the word.
    fn checked(&self) -> Result<(), String> {
        let w = &self.name;
        if w.is_empty() || !w.bytes().all(|c| c.is_ascii_lowercase() || c == b'_') {
            return Err(format!("word `{w}` is not ^[a-z_]+$"));
        }
        let (typed, a) = match self.r#type {
            WordType::Int => (self.default.is_i64(), "an int"),
            WordType::Float => (self.default.is_number(), "a float"),
            WordType::Bool => (self.default.is_boolean(), "a bool"),
            WordType::String => (self.default.is_string(), "a string"),
        };
        if !typed {
            return Err(format!("word {w}: default {} is not {a}", self.default));
        }
        let numeric = matches!(self.r#type, WordType::Int | WordType::Float);
        if !numeric && (self.min.is_some() || self.max.is_some()) {
            return Err(format!(
                "word {w}: min and max bound an int or float word alone"
            ));
        }
        let at = self.default.as_f64();
        let low = self.min.as_ref().and_then(serde_json::Number::as_f64);
        let high = self.max.as_ref().and_then(serde_json::Number::as_f64);
        if low.zip(at).is_some_and(|(low, at)| at < low)
            || high.zip(at).is_some_and(|(high, at)| at > high)
        {
            return Err(format!(
                "word {w}: default {} is outside min to max",
                self.default
            ));
        }
        if let Some(values) = &self.values {
            if self.r#type != WordType::String {
                return Err(format!(
                    "word {w}: values list a string word's choices alone"
                ));
            }
            if !(1..=32).contains(&values.len()) {
                return Err(format!("word {w}: values holds 1 to 32 strings"));
            }
            if let Some(v) =
                (values.iter().enumerate()).find_map(|(i, v)| values[..i].contains(v).then_some(v))
            {
                return Err(format!("word {w}: values lists `{v}` twice"));
            }
            if !values.iter().any(|v| self.default.as_str() == Some(v)) {
                return Err(format!(
                    "word {w}: default {} is not one of values",
                    self.default
                ));
            }
        }
        Ok(())
    }
}

/// One key of a product's row objects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ColumnDecl {
    /// The key in each row object.
    pub name: String,
    /// The key's type.
    pub r#type: ColumnType,
    /// Whether a row may hold `null`; false when absent.
    #[serde(default)]
    pub nullable: bool,
    /// What its numbers count; an int, float, decimal or list column's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
    /// Computed under the product's `model`, not observed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
    /// How the kernel folds the column over a time slice; a `cells` column
    /// alone. `sum`: summed per price (a list) or over the slice (a scalar);
    /// absent: the shape's fold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold: Option<ColumnFold>,
    /// One sentence on what the column holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// How the kernel folds a `cells` column over a time slice, its manifest word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum ColumnFold {
    Sum,
}

/// A column's type, each its one JSON form in a row: a string, an integer, a
/// number, a decimal string, a boolean, a `YYYY-MM-DD` string, or an array of
/// its item's form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum ColumnType {
    String,
    Int,
    Float,
    Decimal,
    Bool,
    Date,
    #[serde(rename = "list<float>")]
    ListFloat,
    #[serde(rename = "list<decimal>")]
    ListDecimal,
    #[serde(rename = "list<int>")]
    ListInt,
}

impl ColumnType {
    /// Its manifest word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Int => "int",
            Self::Float => "float",
            Self::Decimal => "decimal",
            Self::Bool => "bool",
            Self::Date => "date",
            Self::ListFloat => "list<float>",
            Self::ListDecimal => "list<decimal>",
            Self::ListInt => "list<int>",
        }
    }

    fn numeric(self) -> bool {
        matches!(self, Self::Int | Self::Float | Self::Decimal)
    }

    fn list(self) -> bool {
        matches!(self, Self::ListFloat | Self::ListDecimal | Self::ListInt)
    }
}

/// What a column's numbers count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// A price in the item's quote currency.
    Price,
    /// US dollars.
    Usd,
    /// Shares.
    Shares,
    /// Contracts.
    Contracts,
    /// A ratio of two figures.
    Ratio,
    /// A percentage.
    Percent,
    /// A count.
    Count,
}

/// The columns the kernel serves on every product row, so none is declared.
pub const KERNELS: [&str; 3] = ["knowable_utc", "recorded", "version"];

/// The words the kernel reads on a product's read (`get`, a `fetch` body, a
/// `/ws/market` stream's members), so none is a product's own.
pub const READ_WORDS: [&str; 33] = [
    "symbols",
    "from",
    "to",
    "limit",
    "provider",
    "class",
    "refresh",
    "wait",
    "at",
    "cursor",
    "store_only",
    "timeframe",
    "session",
    "adjustment",
    "first",
    "stype",
    "legs",
    "names",
    "desk_id",
    "dry_run",
    "product",
    "type",
    "id",
    "accounts",
    "chart",
    "style",
    "box",
    "reversal",
    "lines",
    "one_step_back",
    "ticks",
    "levels",
    "every",
];

impl ProductDecl {
    /// Whether it holds to the schema and its rules in `raw`, `before` the
    /// rows ahead of it.
    fn checked(&self, raw: &Raw, before: &[ProductDecl]) -> Result<(), String> {
        let name = &self.name;
        if !word(name) {
            return Err(format!("[[products]] `name` `{name}` is not {WORD}"));
        }
        if before.iter().any(|held| held.name == *name) {
            return Err(format!("product {name}: declared twice"));
        }
        if raw.process.is_none() {
            return Err(format!(
                "product {name}: a compiled-in plugin's products are its code's"
            ));
        }
        for w in &self.words {
            if READ_WORDS.contains(&w.name.as_str()) {
                return Err(format!(
                    "product {name}: `{}` is a word the kernel reads on a product's read: name the word otherwise",
                    w.name
                ));
            }
            w.checked()
                .map_err(|why| format!("product {name}: {why}"))?;
        }
        if self.columns.is_empty() {
            return Err(format!("product {name}: declares no column"));
        }
        for need in &self.needs {
            need.checked(&format!("product {name}"))?;
        }
        for (i, c) in self.columns.iter().enumerate() {
            if !word(&c.name) {
                return Err(format!("product {name}: column `{}` is not {WORD}", c.name));
            }
            if self.columns[..i].iter().any(|held| held.name == c.name) {
                return Err(format!("product {name}: column {} declared twice", c.name));
            }
            if KERNELS.contains(&c.name.as_str()) {
                return Err(format!(
                    "product {name}: column {} is the kernel's: it serves knowable_utc, recorded and version on every row, so drop it",
                    c.name
                ));
            }
            if c.name == "forming" {
                return Err(format!(
                    "product {name}: column forming is the kernel's: an `every` read adds it to each row, so drop it"
                ));
            }
            if c.unit.is_some() && !(c.r#type.numeric() || c.r#type.list()) {
                return Err(format!(
                    "product {name}: column {} is {}, so it takes no unit: a unit is an int, float, decimal or list column's",
                    c.name,
                    c.r#type.as_str()
                ));
            }
            if c.fold.is_some()
                && !(self.shape == Some(Shape::Cells)
                    && (matches!(c.r#type, ColumnType::Int | ColumnType::Float) || c.r#type.list())
                    && !["ts_utc", "ts_ms", "span_ms", "step", "price"].contains(&c.name.as_str()))
            {
                return Err(format!(
                    "product {name}: column {} takes no fold: a fold is a cells product's int, float or list column's, other than ts_utc, ts_ms, span_ms, step and price",
                    c.name
                ));
            }
        }
        match &self.model {
            Some(model) if model.is_empty() || model.chars().count() > 1_000 => {
                return Err(format!("product {name}: model is 1 to 1,000 characters"));
            }
            None => {
                if let Some(c) = self.columns.iter().find(|c| c.estimated) {
                    return Err(format!(
                        "product {name}: column {} is estimated, so the product declares model: one sentence of how it is computed",
                        c.name
                    ));
                }
            }
            Some(_) => {}
        }
        let stamp = |column: &str| {
            (self.columns.iter())
                .find(|c| c.name == column)
                .map(|c| (c.r#type, c.nullable))
        };
        let Some(shape) = self.shape else {
            if self.store {
                return Err(format!(
                    "product {name}: store records a feature product's rows: declare its shape"
                ));
            }
            let product = format!("{}.{name}", raw.id);
            let history = (raw.sources.iter())
                .flat_map(|s| s.reads.iter().flatten())
                .any(|r| r.product == product && r.span == "history");
            if history && stamp("ts_utc") != Some((ColumnType::Int, false)) {
                return Err(format!(
                    "product {name}: read at history, so it declares ts_utc, a non-nullable int column of epoch seconds"
                ));
            }
            return Ok(());
        };
        let s = shape.as_str();
        if stamp("ts_utc") != Some((ColumnType::Int, false)) {
            return Err(format!(
                "product {name}: a {s} product declares ts_utc, a non-nullable int column of epoch seconds"
            ));
        }
        if let Some(ts_ms) = stamp("ts_ms") {
            if !matches!(shape, Shape::Cells | Shape::Marks) {
                return Err(format!(
                    "product {name}: ts_ms is a cells or marks product's, not a {s} product's"
                ));
            }
            if ts_ms != (ColumnType::Int, false) {
                return Err(format!(
                    "product {name}: ts_ms is a non-nullable int column of epoch milliseconds"
                ));
            }
        }
        if shape == Shape::Values
            && !(self.columns.iter()).any(|c| c.name != "ts_utc" && c.r#type.numeric())
        {
            return Err(format!(
                "product {name}: a values product declares a numeric column besides ts_utc"
            ));
        }
        for (column, r#type) in shape.requires() {
            if stamp(column).map(|(t, _)| t) != Some(*r#type) {
                return Err(format!(
                    "product {name}: a {s} product declares {column}: {}",
                    r#type.as_str()
                ));
            }
        }
        Ok(())
    }
}

/// `[[link]]`: one link form the sheet draws, in text alone (never markup, a
/// URL it opens or a verb): the kernel decides what it posts, at which vault
/// record its verdict is read, and whether this build links it at all
/// (`taji::entitlements::forms`). Serialized, the words of a `GET /read/link/forms` row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LinkDecl {
    /// `<id>` or `<id>-<word>`: what `taji ui --form` names.
    pub form: String,
    /// The forms of one plugin with an `env` are one Paper/Live choice.
    #[serde(default)]
    pub env: Option<LinkEnv>,
    /// How the form links.
    pub kind: LinkKind,
    /// The heading its title sits under (`Brokerages`).
    pub group: String,
    /// The form's name on the sheet (`Alpaca`).
    pub title: String,
    /// The sentence under the title: what the user hands over and where it goes.
    pub lede: String,
    /// What it asks once the vault is open: a form on a closed vault shows it as its step 2.
    pub next: String,
    /// Whether real money is at stake, in a sentence (`No real money: fills are
    /// simulated.`).
    pub risk: String,
    /// The words on the button that links it (`Link paper`).
    pub act: String,
    /// The act's words while its link waits; absent, "Connecting".
    #[serde(default)]
    pub waiting: Option<String>,
    /// While its sign-in waits, a box for the address the browser stopped on.
    #[serde(default)]
    pub paste: bool,
    /// The panel before any field.
    pub brief: LinkBrief,
    /// A sign-in that lapses: the sentence before its due time and "sign in again".
    #[serde(default)]
    pub relink: Option<String>,
    /// The act's words for a sign-in to redo.
    #[serde(default)]
    pub redo: Option<String>,
    /// A refusal word (`unreachable`) to the sentence this form says for it.
    #[serde(default)]
    pub refusals: BTreeMap<String, String>,
    /// A key of `refusals` to the seconds a link that failed so stays held.
    #[serde(default)]
    pub holds: BTreeMap<String, u64>,
    /// What the user types, in order.
    #[serde(default)]
    pub fields: Vec<LinkField>,
    /// `[label, https URL]` each.
    #[serde(default)]
    pub sources: Vec<[String; 2]>,
    /// The user's steps before the act, in order; the kernel adds `vault`, `type`, `sign_in` and `pair`.
    #[serde(default)]
    pub steps: Vec<LinkStep>,
    /// Whether the flow ends in a pairing step (`pair`).
    #[serde(default)]
    pub pairs: bool,
    /// What the user does once it is linked.
    #[serde(default)]
    pub after: Option<String>,
    /// The page the flow's `after` opens for it.
    #[serde(default)]
    pub after_open: Option<AfterOpen>,
}

/// A linked form's act: the `https://` page its button opens.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AfterOpen {
    /// An `https://` URL.
    pub to: String,
    /// The button's words, at most 40 characters.
    pub label: String,
}

/// One step of a form: a title, a sentence, the place it opens and the refusal words that land on it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LinkStep {
    /// The step's word, of `[a-z_]`, unique in the form.
    pub id: String,
    /// The step's heading, at most 60 characters.
    pub title: String,
    /// What the step tells the user, at most 400 characters.
    pub say: String,
    /// An `https://` URL or one of [`OPEN_TARGETS`].
    #[serde(default)]
    pub open: Option<String>,
    /// Keys of the form's `refusals`.
    #[serde(default)]
    pub fails: Vec<String>,
    /// Whether the user's own hand is required, never an agent's.
    #[serde(default)]
    pub yours: bool,
    /// Seconds the step waits on someone else, at most [`MAX_WAIT_S`]; never on a form's first step.
    #[serde(default)]
    pub wait_s: Option<u64>,
}

/// The kernel's closed table of places a step opens besides an `https://` URL.
pub const OPEN_TARGETS: [&str; 3] = [
    "app:messages",
    "settings:full-disk-access",
    "settings:automation",
];

/// The panel a form opens on: why link it, what Taji reads and never does, and what the user needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LinkBrief {
    /// Why to link it.
    pub why: String,
    /// What Taji reads.
    pub reads: String,
    /// What Taji never does.
    pub never: String,
    /// What the user needs to link it.
    pub need: String,
}

/// One typed value, posted under `name`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LinkField {
    /// The key it is posted under, a word.
    pub name: String,
    /// The field's caption, at most 40 characters.
    pub label: String,
    /// How the field is shown.
    pub kind: FieldKind,
    /// Shown until the user types, and posted for a blank: never a secret's.
    #[serde(default)]
    pub default: Option<String>,
    /// A hint under the field, at most 200 characters.
    #[serde(default)]
    pub help: Option<String>,
    /// A password the user keeps, never a value an agent can post; `secret` fields only.
    #[serde(default)]
    pub held: bool,
    /// A step of the form that asks for it, optionally and aside: `text` fields only. Never sealed or carried,
    /// and neither `type` nor the vault counts it.
    #[serde(default)]
    pub on: Option<String>,
}

/// `fields` the user types; `oauth` a sign-in in the browser after them; `start` nothing to type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum LinkKind {
    Fields,
    Oauth,
    Start,
}

/// `secret` masked, never prefilled, cleared at the post; `text` and `url` shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum FieldKind {
    Text,
    Secret,
    Url,
}

/// The environment a form links: the forms of one plugin with an `env` are one Paper/Live choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum LinkEnv {
    Paper,
    Live,
}

/// A manifest's `[[link]]` forms, at most.
pub const MAX_FORMS: usize = 8;
/// One form's fields, at most.
pub const MAX_FIELDS: usize = 8;
/// One form's steps, at most.
pub const MAX_STEPS: usize = 8;
/// A step's `wait_s`, at most: thirty days.
pub const MAX_WAIT_S: u64 = 2_592_000;
/// The step ids the kernel adds by a form's shape.
pub const KERNEL_STEPS: [&str; 4] = ["vault", "type", "sign_in", "pair"];

impl LinkDecl {
    /// Held to `id`'s own forms and the schema's caps: a form is `<id>` or
    /// `<id>-<word>`; in characters a title is at most 80, a lede 500, a next
    /// or risk 400, a group, act or waiting 40, a relink, redo or after 200, a refusal 300, each brief text
    /// 300, a field's label 40 and its help or default 200, a source's or `after_open`'s label
    /// 40; at most [`MAX_FIELDS`] fields, each `name` a word and no secret
    /// with a default; a source and `after_open` `https://`; at most [`MAX_STEPS`] steps, each
    /// `id` of `[a-z_]+`, unique and not the kernel's, a `title` at most 60 and
    /// a `say` 400, an `open` `https://` or one of [`OPEN_TARGETS`], each
    /// `fails` word a key of `refusals` in one step only, a `wait_s` at most
    /// [`MAX_WAIT_S`] and not on the first step; each `holds` key a key of
    /// `refusals`; `held` on a secret field only; `on` a text field's, naming a step.
    ///
    /// # Errors
    /// The sentence naming the form and what it breaks.
    pub fn checked(&self, id: &str) -> Result<(), String> {
        let form = &self.form;
        let own = form == id
            || form
                .strip_prefix(id)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(word);
        if !own {
            return Err(format!(
                "[[link]] `form` `{form}` is not `{id}` or `{id}-<word>`"
            ));
        }
        if self.fields.len() > MAX_FIELDS {
            return Err(format!(
                "[[link]] `{form}`: {} fields; at most {MAX_FIELDS}",
                self.fields.len()
            ));
        }
        if let Some(f) = self.fields.iter().find(|f| !word(&f.name)) {
            return Err(format!(
                "[[link]] `{form}`: field `name` `{}` is not {WORD}",
                f.name
            ));
        }
        if let Some(f) =
            (self.fields.iter()).find(|f| f.kind == FieldKind::Secret && f.default.is_some())
        {
            return Err(format!(
                "[[link]] `{form}`: secret field `{}` has a default",
                f.name
            ));
        }
        if let Some(f) = (self.fields.iter()).find(|f| f.held && f.kind != FieldKind::Secret) {
            return Err(format!(
                "[[link]] `{form}`: field `{}` is `held` but not a secret",
                f.name
            ));
        }
        if let Some(f) = (self.fields.iter()).find(|f| f.on.is_some() && f.kind != FieldKind::Text)
        {
            return Err(format!(
                "[[link]] `{form}`: field `{}` is `on` a step but not text",
                f.name
            ));
        }
        if let Some((f, on)) = (self.fields.iter())
            .filter_map(|f| Some((f, f.on.as_ref()?)))
            .find(|(_, on)| !self.steps.iter().any(|s| s.id == **on))
        {
            return Err(format!(
                "[[link]] `{form}`: field `{}` is `on` `{on}`, not a step of the form",
                f.name
            ));
        }
        if let Some(word) = self.holds.keys().find(|w| !self.refusals.contains_key(*w)) {
            return Err(format!(
                "[[link]] `{form}`: `holds` `{word}` is not a key of `refusals`"
            ));
        }
        let over = |what: &str, text: &str, cap: usize| {
            (text.chars().count() > cap)
                .then(|| format!("[[link]] `{form}`: `{what}` is over {cap} characters"))
        };
        let brief = &self.brief;
        let texts = [
            ("title", Some(&self.title), 80),
            ("lede", Some(&self.lede), 500),
            ("next", Some(&self.next), 400),
            ("risk", Some(&self.risk), 400),
            ("group", Some(&self.group), 40),
            ("act", Some(&self.act), 40),
            ("waiting", self.waiting.as_ref(), 40),
            ("relink", self.relink.as_ref(), 200),
            ("redo", self.redo.as_ref(), 200),
            ("after", self.after.as_ref(), 200),
            ("why", Some(&brief.why), 300),
            ("reads", Some(&brief.reads), 300),
            ("never", Some(&brief.never), 300),
            ("need", Some(&brief.need), 300),
        ];
        let fields = self.fields.iter().flat_map(|f| {
            [
                ("label", Some(&f.label), 40),
                ("help", f.help.as_ref(), 200),
                ("default", f.default.as_ref(), 200),
            ]
        });
        let refusals = (self.refusals.values()).map(|text| ("refusal", Some(text), 300));
        let sources = self
            .sources
            .iter()
            .map(|[label, _]| ("source", Some(label), 40));
        let after_open = (self.after_open.iter()).map(|a| ("after_open label", Some(&a.label), 40));
        let steps = self.steps.iter().flat_map(|s| {
            [
                ("step title", Some(&s.title), 60),
                ("say", Some(&s.say), 400),
            ]
        });
        if let Some(e) = texts
            .into_iter()
            .chain(fields)
            .chain(refusals)
            .chain(sources)
            .chain(after_open)
            .chain(steps)
            .find_map(|(what, text, cap)| over(what, text?, cap))
        {
            return Err(e);
        }
        if let Some([_, url]) = self
            .sources
            .iter()
            .find(|[_, url]| !url.starts_with("https://"))
        {
            return Err(format!("[[link]] `{form}`: source `{url}` is not https://"));
        }
        if let Some(to) = (self.after_open.iter())
            .map(|a| &a.to)
            .find(|to| !to.starts_with("https://"))
        {
            return Err(format!(
                "[[link]] `{form}`: after_open `{to}` is not https://"
            ));
        }
        self.steps_checked()
    }

    /// [`LinkDecl::checked`]'s rules for `steps`.
    fn steps_checked(&self) -> Result<(), String> {
        let form = &self.form;
        if self.steps.len() > MAX_STEPS {
            return Err(format!(
                "[[link]] `{form}`: {} steps; at most {MAX_STEPS}",
                self.steps.len()
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut placed = std::collections::BTreeSet::new();
        for (n, step) in self.steps.iter().enumerate() {
            let id = &step.id;
            if let Some(wait) = step.wait_s
                && (n == 0 || wait > MAX_WAIT_S)
            {
                return Err(format!(
                    "[[link]] `{form}`: step `{id}` `wait_s` {wait} is {}",
                    if n == 0 {
                        "on the first step"
                    } else {
                        "over 2592000"
                    }
                ));
            }
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return Err(format!(
                    "[[link]] `{form}`: step `id` `{id}` is not ^[a-z_]+$"
                ));
            }
            if KERNEL_STEPS.contains(&id.as_str()) {
                return Err(format!(
                    "[[link]] `{form}`: step `id` `{id}` is the kernel's"
                ));
            }
            if !ids.insert(id) {
                return Err(format!("[[link]] `{form}`: step `id` `{id}` is twice"));
            }
            if let Some(to) = &step.open
                && !to.starts_with("https://")
                && !OPEN_TARGETS.contains(&to.as_str())
            {
                return Err(format!(
                    "[[link]] `{form}`: step `{id}` opens `{to}`, not https:// or one of {OPEN_TARGETS:?}"
                ));
            }
            for word in &step.fails {
                if !self.refusals.contains_key(word) {
                    return Err(format!(
                        "[[link]] `{form}`: step `{id}` fails on `{word}`, not a key of `refusals`"
                    ));
                }
                if !placed.insert(word) {
                    return Err(format!(
                        "[[link]] `{form}`: `{word}` fails on more than one step"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// `[process]`: the argv that starts it, `run[0]` relative to the manifest's
/// directory, how long a call waits for its answer and, with `python`,
/// `run[0]` a script Taji's Python runs.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "RawProcess")]
pub struct ProcessDecl {
    /// The argv that starts it.
    pub run: Vec<String>,
    /// How long a call waits for its answer, in seconds.
    pub call_timeout_s: u64,
    /// The Python it runs, where `run[0]` is a script.
    pub python: Option<PythonDecl>,
}

/// `[process] python`: its `lock`, a hashed requirements file inside the
/// directory, or none (the standard library and the SDK alone).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PythonDecl {
    /// The hashed requirements file inside the directory; none, the standard library and the SDK alone.
    pub lock: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProcess {
    run: Vec<String>,
    #[serde(default = "thirty")]
    call_timeout_s: u64,
    python: Option<PythonDecl>,
}

fn thirty() -> u64 {
    30
}

impl TryFrom<RawProcess> for ProcessDecl {
    type Error = String;

    fn try_from(raw: RawProcess) -> Result<Self, String> {
        if raw.run.first().is_none_or(String::is_empty) {
            return Err("[process] `run` names no program".into());
        }
        if !(1..=600).contains(&raw.call_timeout_s) {
            return Err(format!(
                "[process] `call_timeout_s` is {}; it is 1 to 600",
                raw.call_timeout_s
            ));
        }
        Ok(Self {
            run: raw.run,
            call_timeout_s: raw.call_timeout_s,
            python: raw.python,
        })
    }
}

/// `[sign_in]`: how its one source links, and what the relay lets a marker do.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignInDecl {
    /// How the source links.
    pub kind: SignInKind,
    /// What the relay reaches and a marker is bound to: a DNS name (port
    /// 443), `name:port` or a loopback `ip:port` literal, never `*.suffix`.
    pub hosts: Vec<String>,
    /// The urls whose answers move their fields into the login.
    #[serde(default)]
    pub seal: Vec<SealDecl>,
    /// The url prefixes a marker rides by any method, beside `GET`, a
    /// websocket and a `POST` to a seal url.
    #[serde(default)]
    pub posts: Vec<String>,
    /// Where an OAuth sign-in starts.
    pub authorize: Option<String>,
    /// A seal url: a 400 or 401 from it unlinks.
    pub token: Option<String>,
    /// The scopes an OAuth sign-in asks.
    pub scopes: Option<String>,
    /// The audience an OAuth sign-in asks.
    pub audience: Option<String>,
    /// The RFC 8707 resource indicator its authorize request and code exchange carry.
    pub resource: Option<String>,
    /// `http://localhost:<port>[/path]` or `https://127.0.0.1:<port>[/path]`.
    pub callback: Option<String>,
    /// How the client authenticates at `token`.
    pub client_auth: Option<ClientAuth>,
    /// Whether the sign-in uses PKCE.
    #[serde(default)]
    pub pkce: bool,
}

/// How a source links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignInKind {
    /// A data key.
    Key,
    /// An OAuth sign-in.
    Oauth,
}

impl SignInKind {
    /// The fields a link admits, each greeted as its marker: the data key's,
    /// or `OAuthRecord`'s.
    #[must_use]
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Key => &["key"],
            Self::Oauth => &["client_id", "client_secret", "refresh_token"],
        }
    }
}

/// How an OAuth client authenticates at the token url.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientAuth {
    /// HTTP Basic.
    Basic,
    /// In the form body.
    Form,
}

/// A seal url and the JSON pointers its answer's fields are moved in at.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealDecl {
    /// The url.
    pub url: String,
    /// The JSON pointers, in its answer, of the fields moved into the login.
    pub fields: Vec<String>,
}

impl SignInDecl {
    fn checked(&self) -> Result<(), String> {
        if self.hosts.is_empty() {
            return Err("sign_in: hosts takes one host or more".into());
        }
        if self.hosts.iter().any(|h| h.starts_with("*.")) {
            return Err("sign_in: hosts takes no *.suffix".into());
        }
        // The relay reaches a literal by plain http or ws, a marker's value in the
        // clear: never off this machine. A url's host is one of these, so it holds there too.
        let off = |h: &String| {
            h.parse::<std::net::SocketAddr>()
                .is_ok_and(|a| !a.ip().is_loopback())
        };
        if let Some(host) = self.hosts.iter().find(|h| off(h)) {
            return Err(format!(
                "sign_in: {host}: plain http and ws reach a loopback address alone"
            ));
        }
        if self.kind == SignInKind::Oauth {
            if self.authorize.is_none()
                || self.token.is_none()
                || self.callback.is_none()
                || self.client_auth.is_none()
            {
                return Err(
                    "sign_in: oauth needs authorize, token, callback and client_auth".into(),
                );
            }
            if !(self.seal.iter()).any(|s| self.token.as_ref() == Some(&s.url)) {
                return Err("sign_in: token is a seal url".into());
            }
        }
        if let Some(callback) = &self.callback {
            let tail = (callback.strip_prefix("http://localhost:"))
                .or_else(|| callback.strip_prefix("https://127.0.0.1:"));
            let port = tail.map(|t| t.split_once('/').map_or(t, |(port, _)| port));
            if port.and_then(|p| p.parse::<u16>().ok()).is_none() {
                return Err("sign_in: a callback is http://localhost or https://127.0.0.1".into());
            }
        }
        let declared: Vec<_> = self.hosts.iter().filter_map(|h| host_port(h)).collect();
        let urls = (self.seal.iter().map(|s| &s.url))
            .chain(&self.posts)
            .chain(&self.token);
        for url in urls {
            if !reached(url).is_some_and(|at| declared.contains(&at)) {
                return Err(format!("sign_in: {url}'s host is not in hosts"));
            }
        }
        if (self.authorize.as_ref()).is_some_and(|a| !authority(a).is_some_and(|(tls, _)| tls)) {
            return Err("sign_in: authorize is https://, with no user@".into());
        }
        // `refresh_token` stays sealable: a rotation replaces it.
        let typed = self.kind.fields().iter().filter(|f| **f != "refresh_token");
        for field in typed {
            let named = |pointer: &String| {
                (pointer.rsplit('/').next())
                    .is_some_and(|last| last.replace("~1", "/").replace("~0", "~") == *field)
            };
            if self.seal.iter().flat_map(|s| &s.fields).any(named) {
                return Err(format!("sign_in: a seal may not replace {field}"));
            }
        }
        Ok(())
    }
}

/// A host entry's `(host, port)`: an `ip:port` literal, `name:port`, or a name on 443.
fn host_port(entry: &str) -> Option<(String, u16)> {
    if let Ok(addr) = entry.parse::<std::net::SocketAddr>() {
        return Some((addr.ip().to_string(), addr.port()));
    }
    let (name, port) = match entry.rsplit_once(':') {
        Some((name, port)) => (name, port.parse().ok()?),
        None => (entry, 443),
    };
    Some((name.to_ascii_lowercase(), port))
}

/// `url`'s `(host, port)` as the relay reaches it: a name by `https`, an
/// `ip:port` literal by `http`; `None` when spelt otherwise.
fn reached(url: &str) -> Option<(String, u16)> {
    let (tls, authority) = authority(url)?;
    let literal = authority.parse::<std::net::SocketAddr>().is_ok();
    (literal != tls).then(|| host_port(authority)).flatten()
}

/// Whether `url` is `https`, and what sits between its scheme and its path;
/// `None` for another scheme or a `user@`, which consent would show as the host.
fn authority(url: &str) -> Option<(bool, &str)> {
    let (tls, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    (!authority.contains('@')).then_some((tls, authority))
}

/// A `[[sources]]` row: a compiled-in plugin's holds `id` alone, its
/// facts its code's; a `[process]` plugin's is its facts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "RawSource")]
pub struct SourceDecl {
    /// The provider id, the hub's key.
    pub id: String,
    /// What it serves: a `[process]` row's, absent from a compiled-in row.
    pub reads: Option<Vec<SourceRead>>,
    /// The calls in flight at once, 2 to 64; absent, 2.
    pub permits: Option<u16>,
    /// Its bars table, required where a read is `bars`.
    pub bars: Option<BarsDecl>,
}

/// A process source's `bars` table: the timeframes it reads bars at (`1m`,
/// `D`) and the basis its equity bars are on (`raw` where absent).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarsDecl {
    /// The timeframes it reads bars at.
    pub timeframes: Vec<String>,
    /// The basis its equity bars are on.
    pub adjustment: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSource {
    id: String,
    reads: Option<Vec<RawRead>>,
    permits: Option<u16>,
    bars: Option<BarsDecl>,
}

/// A written read row: its `class` and `product` each a word or a list,
/// expanded to a [`SourceRead`] per pair, class-major.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRead {
    class: Words,
    product: Words,
    span: String,
    capacity: Option<u32>,
    delay_s: Option<u32>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Words {
    One(String),
    Many(Vec<String>),
}

impl Words {
    fn listed(&self, id: &str, key: &str) -> Result<&[String], String> {
        let words = match self {
            Self::One(word) => return Ok(std::slice::from_ref(word)),
            Self::Many(words) => words,
        };
        if words.is_empty() {
            return Err(format!("source {id}: a read's {key} list is empty"));
        }
        if let Some(word) =
            (words.iter().enumerate()).find_map(|(i, w)| words[..i].contains(w).then_some(w))
        {
            return Err(format!("source {id}: a read's {key} lists `{word}` twice"));
        }
        Ok(words)
    }
}

impl TryFrom<RawSource> for SourceDecl {
    type Error = String;

    fn try_from(raw: RawSource) -> Result<Self, String> {
        let mut reads = Vec::new();
        for r in raw.reads.iter().flatten() {
            let classes = r.class.listed(&raw.id, "class")?;
            let products = r.product.listed(&raw.id, "product")?;
            for class in classes {
                for product in products {
                    reads.push(SourceRead {
                        class: class.clone(),
                        product: product.clone(),
                        span: r.span.clone(),
                        capacity: r.capacity,
                        delay_s: r.delay_s,
                    });
                }
            }
        }
        Ok(Self {
            reads: raw.reads.map(|_| reads),
            id: raw.id,
            permits: raw.permits,
            bars: raw.bars,
        })
    }
}

/// One read a process source serves: an instrument class word, a product
/// word, its span (`history`, `live`) and, a live read's, how many items it
/// streams at once and how many seconds behind the market it runs (0, realtime).
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRead {
    /// An instrument class word.
    pub class: String,
    /// A product word.
    pub product: String,
    /// `history` or `live`.
    pub span: String,
    /// How many items a live read streams at once.
    pub capacity: Option<u32>,
    /// How many seconds behind the market a live read runs; 0 is realtime.
    pub delay_s: Option<u32>,
}

impl Manifest {
    /// # Panics
    /// On a malformed manifest, with [`Self::try_parse`]'s sentence.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        Self::try_parse(text).unwrap_or_else(|e| panic!("{e}"))
    }

    /// # Errors
    /// `taji-plugin.toml: <why>`, TOML's words, an unknown table or key
    /// named, a value off its schema `pattern`, or a verb's `scopes` or
    /// `schema` off its rules.
    pub fn try_parse(text: &str) -> Result<Self, String> {
        toml::from_str::<Raw>(text)
            .map_err(|e| later(text).unwrap_or_else(|| e.to_string()))
            .and_then(Self::try_from)
            .map_err(|e| format!("taji-plugin.toml: {e}"))
    }

    /// Whether `product` is one its `[[sources]]` rows declare or its `[grants] reads` lists.
    #[must_use]
    pub fn reads(&self, product: &str) -> bool {
        let own = (self.sources.iter())
            .flat_map(|source| source.reads.iter().flatten())
            .any(|read| read.product == product);
        own || self.grants.reads.iter().any(|read| read == product)
    }

    /// The products a framed half may get and stream: its own `[[products]]`
    /// as `<id>.<name>`, then `grants.reads`.
    #[must_use]
    pub fn ui_reads(&self) -> Vec<String> {
        let mut reads: Vec<String> = (self.products.iter())
            .map(|p| format!("{}.{}", self.id, p.name))
            .collect();
        for read in &self.grants.reads {
            if !reads.contains(read) {
                reads.push(read.clone());
            }
        }
        reads
    }

    /// Whether its `taji` range admits `api`, the kernel's [`API`].
    ///
    /// # Errors
    /// The sentence: no range, a range that does not parse, or one that excludes `api`.
    pub fn runs_on(&self, api: &str) -> Result<(), String> {
        match &self.taji {
            Some(range) => range_admits(range, api),
            None => Err(format!(
                "its taji-plugin.toml has no `taji` range; this kernel speaks {api}"
            )),
        }
    }
}

/// `taji` alone, for a manifest the strict parse refused.
#[derive(Deserialize)]
struct Range {
    taji: Option<String>,
}

/// A manifest the strict parse refused, read for its `taji` alone: a range that
/// excludes [`API`] is the sentence to give, not the key a later API added.
fn later(text: &str) -> Option<String> {
    let range = toml::from_str::<Range>(text).ok()?.taji?;
    range_admits(&range, API).err()
}

fn range_admits(range: &str, api: &str) -> Result<(), String> {
    let req = semver::VersionReq::parse(range)
        .map_err(|e| format!("its taji-plugin.toml's `taji = \"{range}\"` is no range: {e}"))?;
    let api = semver::Version::parse(api).map_err(|e| format!("API {api}: {e}"))?;
    if req.matches(&api) {
        Ok(())
    } else {
        Err(format!(
            "its taji-plugin.toml asks for taji `{range}`; this kernel speaks {api}"
        ))
    }
}

/// One verb: its route on the wire (`hello/wave`, `desk/{desk}/hello/wave`;
/// `{name}` binds a segment), the tool name the bridge derives, the words and
/// the body's JSON schema every client reads. Serialized, a `GET /read/plugins` row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "RawVerb")]
pub struct VerbDecl {
    /// The route, `{name}` binding a segment.
    pub route: String,
    /// Absent, the verb is a route with no agent tool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What the tool does, for the agent and `GET /describe`.
    pub description: String,
    /// The JSON schema of the body.
    pub schema: Value,
    /// Whether the 200 or a `changed` frame carries the answer.
    pub answers: Answers,
    /// Waits out a trading boot in flight, as an exit does, before it runs,
    /// and runs one at a time.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// Who may call it: always `local`, never `sheet`, `agent` only where
    /// named, so a verb is closed to the agent unless its manifest opens it.
    /// Absent, `[local, page]`.
    pub scopes: Vec<Scope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVerb {
    route: String,
    name: Option<String>,
    description: String,
    schema: Value,
    #[serde(default)]
    answers: Answers,
    #[serde(default)]
    held: bool,
    scopes: Option<Vec<Scope>>,
}

impl TryFrom<RawVerb> for VerbDecl {
    type Error = String;

    /// `scopes` hold `local`, never `sheet`, and `agent` where the verb has a
    /// `name`: a tool the bridge lists is one the kernel admits it to. `schema`
    /// is an object, as `schema/taji.json` holds it.
    fn try_from(raw: RawVerb) -> Result<Self, String> {
        let route = &raw.route;
        let scopes = match (raw.scopes, &raw.name) {
            (None, Some(_)) => {
                return Err(format!(
                    "[[kernel.verbs]] `{route}`: it has a `name`, a tool the bridge lists, so it must name `scopes` with `agent`"
                ));
            }
            (scopes, _) => scopes.unwrap_or_else(|| vec![Scope::Local, Scope::Page]),
        };
        if scopes.contains(&Scope::Sheet) {
            return Err(format!(
                "[[kernel.verbs]] `{route}`: `scopes` names `sheet`, which only the kernel's own routes admit"
            ));
        }
        if !scopes.contains(&Scope::Local) {
            return Err(format!(
                "[[kernel.verbs]] `{route}`: `scopes` omits `local`"
            ));
        }
        if raw.name.is_some() && !scopes.contains(&Scope::Agent) {
            return Err(format!(
                "[[kernel.verbs]] `{route}`: it has a `name`, a tool the bridge lists, but its `scopes` omit `agent`"
            ));
        }
        if !raw.schema.is_object() {
            return Err(format!(
                "[[kernel.verbs]] `{route}`: `schema` must be a JSON Schema object"
            ));
        }
        Ok(Self {
            route: raw.route,
            name: raw.name,
            description: raw.description,
            schema: raw.schema,
            answers: raw.answers,
            held: raw.held,
            scopes,
        })
    }
}

/// Who is calling, one per-launch token each: `local` the window's main
/// process, `taji-link` and scripts, `agent` the MCP bridge, `page` the
/// window's page, `sheet` its sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum Scope {
    Local,
    Agent,
    Page,
    Sheet,
}

impl std::fmt::Display for Scope {
    /// Its manifest word.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Local => "local",
            Self::Agent => "agent",
            Self::Page => "page",
            Self::Sheet => "sheet",
        })
    }
}

/// A node at the root or under `desk/{desk}/`; `description` is its `GET /describe`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDecl {
    /// The node's path.
    pub path: String,
    /// What `GET /describe` answers for it.
    pub description: String,
}

/// A key inside a core node: `node` `""` the root, `desk/{desk}` a Desk's
/// summary (`GET /read/desk/<id>`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDecl {
    /// The core node: `""` the root, `desk/{desk}` a Desk's summary.
    pub node: String,
    /// The key inside it.
    pub key: String,
    /// What `key` holds, for `references/plugins.md`; optional in the schema.
    #[serde(default)]
    pub description: String,
}

/// `[[kernel.indicators]]`: a catalog name. With `source` (a path beside the
/// manifest, as `skill`), a TypeScript script the kernel compiles on its lane;
/// without, a native `Def` of that name, which a process plugin cannot hold.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndicatorDecl {
    /// The catalog name.
    pub name: String,
    /// A path beside the manifest, of the script the kernel compiles.
    #[serde(default)]
    pub source: Option<String>,
    /// A path beside the manifest, of the script's test.
    #[serde(default)]
    pub test: Option<String>,
    /// What it reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Need>,
    /// Its catalog group, a built-in indicator's category; absent, its plugin.
    #[serde(default)]
    pub category: Option<String>,
    /// Its catalog line.
    #[serde(default)]
    pub description: Option<String>,
}

/// The body of a `[[kernel.indicators]]` row with `source`, and its test's.
pub struct Script {
    /// The catalog name.
    pub name: String,
    /// The script's source.
    pub source: Cow<'static, str>,
    /// The script's test.
    pub test: Option<Cow<'static, str>>,
}

/// What a verb answers: `direct`, its 200 holds the answer; `changes`, a 202
/// naming the node whose `changed` frame carries the outcome.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[allow(
    missing_docs,
    reason = "a variant doc turns the wire schema's `enum` into a `oneOf`; the enum's own doc says each"
)]
pub enum Answers {
    #[default]
    Direct,
    Changes,
}

/// A verb's handler, run on the kernel's tokio runtime.
///
/// ```
/// use serde_json::{Value, json};
/// use taji_plugin::{Call, Cx, Refusal, Verb, async_trait};
///
/// struct Ping;
///
/// #[async_trait]
/// impl Verb for Ping {
///     async fn call(&self, call: Call, _: &Cx) -> Result<Value, Refusal> {
///         if call.args.is_empty() {
///             Ok(json!({ "pong": true }))
///         } else {
///             Err(Refusal::new(400, "bad_args", "`ping` takes no body"))
///         }
///     }
/// }
/// ```
#[async_trait]
pub trait Verb: Send + Sync {
    /// Answers one call of the route with a JSON value, or a [`Refusal`].
    async fn call(&self, call: Call, cx: &Cx) -> Result<Value, Refusal>;
}

/// One call of a verb: the route's bindings and the body's object (`{}` when empty).
pub struct Call {
    /// The route's `{name}` segments, as called.
    pub bindings: HashMap<String, String>,
    /// The body's object.
    pub args: serde_json::Map<String, Value>,
}

/// A verb's refusal, answered `{error, reason, plugin}` with `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The HTTP status.
    pub status: u16,
    /// A code, `^[a-z_]+$`.
    pub error: String,
    /// The words that say what to change.
    pub reason: String,
}

impl Refusal {
    /// A refusal of `status` with its code and the words that say what to change.
    #[must_use]
    pub fn new(status: u16, error: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            status,
            error: error.into(),
            reason: reason.into(),
        }
    }
}

/// What a node or field read sees: the route's bindings and the read's query
/// keys (`log?tail=5`: `tail` → `5`, the value as sent, an empty one absent).
pub struct NodeCtx {
    /// The route's `{name}` segments, as read.
    pub bindings: HashMap<String, String>,
    /// The read's query keys.
    pub query: HashMap<String, String>,
}

impl NodeCtx {
    /// The `desk` binding, where the path has one.
    #[must_use]
    pub fn desk(&self) -> Option<&str> {
        self.bindings.get("desk").map(String::as_str)
    }
}

/// A plugin's door onto the kernel's loop: `post` lands the event in its own
/// [`Plugin::on_event`], on the kernel's thread, from any thread.
#[derive(Clone)]
pub struct Post(Arc<dyn Fn(Box<dyn Any + Send>) + Send + Sync>);

impl Post {
    /// A door that hands each event to `send`.
    pub fn new(send: impl Fn(Box<dyn Any + Send>) + Send + Sync + 'static) -> Self {
        Self(Arc::new(send))
    }

    /// Lands `event` in the plugin's own `on_event`.
    pub fn post(&self, event: impl Any + Send) {
        (self.0)(Box::new(event));
    }
}

/// What an event handler frames, landed in order once the handler returns.
#[derive(Default)]
pub struct Emit {
    frames: Vec<Frame>,
}

/// One of an [`Emit`]'s frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// `changed <path>` on `/ws/live`.
    Changed(String),
    /// `failed <path>` with one tag word, never a credential.
    Failed {
        /// The node a read failed on.
        path: String,
        /// The tag word.
        err: String,
    },
    /// A note on a Desk, as the wire's `notes/add` adds one.
    Note {
        /// The Desk the note is on.
        desk: String,
        /// Who wrote it.
        author: String,
        /// What it says.
        text: String,
    },
}

impl Emit {
    /// Frames `changed <path>`: a node's value moved.
    pub fn changed(&mut self, path: impl Into<String>) {
        self.frames.push(Frame::Changed(path.into()));
    }

    /// Frames `failed <path>` with one tag word `err`, never a credential.
    pub fn failed(&mut self, path: impl Into<String>, err: impl Into<String>) {
        self.frames.push(Frame::Failed {
            path: path.into(),
            err: err.into(),
        });
    }

    /// Frames a note by `author` on the Desk `desk`.
    pub fn note(
        &mut self,
        desk: impl Into<String>,
        author: impl Into<String>,
        text: impl Into<String>,
    ) {
        self.frames.push(Frame::Note {
            desk: desk.into(),
            author: author.into(),
            text: text.into(),
        });
    }

    /// The frames, in order.
    #[must_use]
    pub fn frames(self) -> Vec<Frame> {
        self.frames
    }
}

/// A plugin's one door into the kernel: a verb's handler is handed one
/// ([`Cx::new`]) on every call, and with feature `vendor` a source or a venue
/// arm one over the hub (`Cx::hub`, whose doors are in `vendor`). Owned, so
/// a task outliving the call holds it.
#[derive(Clone)]
pub struct Cx {
    id: Arc<str>,
    post: Option<Post>,
    #[cfg(feature = "vendor")]
    hub: Option<(std::sync::Weak<dyn vendor::Host>, tokio::runtime::Handle)>,
}

impl Cx {
    /// A verb's door: `plugin`'s id and its [`Post`].
    #[must_use]
    pub fn new(plugin: &str, post: Post) -> Self {
        Self {
            id: plugin.into(),
            post: Some(post),
            #[cfg(feature = "vendor")]
            hub: None,
        }
    }

    /// The plugin's id on a verb's door; on a source's or an arm's, its
    /// provider's or venue's wire word.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// `event` to the plugin's own handlers; nothing from a source's or an
    /// arm's door, which the kernel hands no handler.
    pub fn post(&self, event: impl Any + Send) {
        if let Some(post) = &self.post {
            post.post(event);
        }
    }
}

/// `None` is no such node; `Some(Err)` is the node's own refusal, served as a
/// verb's is.
pub type Reader = Box<dyn Fn(&NodeCtx) -> Option<Result<Value, Refusal>> + Send + Sync>;
/// A node's `GET /describe` line, read per request.
pub type Liner = Box<dyn Fn(&NodeCtx) -> Option<String> + Send + Sync>;
/// One read answering several keys of a node, each by name.
pub type Keyed = Box<dyn Fn(&NodeCtx) -> Option<Map<String, Value>> + Send + Sync>;

#[cfg(any(target_os = "macos", target_os = "windows"))]
const APP_DIR: &str = "Taji";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const APP_DIR: &str = "taji";

/// Where a compiled-in arm keeps its own state: `TAJI_STATE_DIR`, else the platform's per-user data dir, as
/// `taji_persist::config::state_dir` resolves it (a plugin may not depend on it).
#[must_use]
pub fn state_dir() -> std::path::PathBuf {
    match std::env::var("TAJI_STATE_DIR") {
        Ok(dir) if !dir.is_empty() => dir.into(),
        _ => dirs::data_local_dir().map_or_else(|| ".".into(), |root| root.join(APP_DIR)),
    }
}

/// One plugin's contributions, as its `build` registers them.
pub struct Build {
    /// The plugin's own [`Post`], to hand a worker or keep.
    pub post: Post,
    /// Each verb's route and handler ([`Self::verb`]).
    pub verbs: Vec<(String, Arc<dyn Verb>)>,
    /// Each node's path and reader ([`Self::node`]).
    pub nodes: Vec<(String, Reader)>,
    /// A node's `GET /describe` line read per request, where its manifest
    /// `description` is not the whole answer.
    pub lines: Vec<(String, Liner)>,
    /// A node, the keys one read answers, the read.
    pub fields: Vec<(String, Vec<String>, Keyed)>,
    /// Each skill fragment's path and text.
    pub skill: Vec<(String, Cow<'static, str>)>,
    /// The bytes of the manifest's `mark` file ([`Self::mark`]).
    pub mark: Option<Cow<'static, [u8]>>,
    /// Each native indicator definition ([`Self::indicator`]).
    pub indicators: Vec<&'static indicators::defs::Def>,
    /// Each script indicator ([`Self::script`]).
    pub scripts: Vec<Script>,
    /// Each worker thread the plugin started.
    pub workers: Vec<JoinHandle<()>>,
    /// Each data source's maker ([`Self::source`]).
    #[cfg(feature = "vendor")]
    pub sources: Vec<vendor::Make>,
    /// Each venue's execution arm ([`Self::venue`]).
    #[cfg(feature = "vendor")]
    pub venues: Vec<Arc<dyn vendor::VenueArm>>,
    /// Each venue's verdict on a link's candidate ([`Self::auth`]).
    #[cfg(feature = "vendor")]
    pub auths: Vec<Arc<dyn vendor::Auth>>,
    /// Each messaging channel's arm ([`Self::channel`]).
    pub channels: Vec<Arc<dyn channel::Channel>>,
    /// Each voice provider's arm ([`Self::voice`]).
    #[cfg(feature = "voice")]
    pub voices: Vec<Arc<dyn voice::Voice>>,
    /// The remote-access arm ([`Self::remote`]).
    pub remotes: Vec<Arc<dyn remote::Remote>>,
    native: Option<Arc<dyn Any + Send + Sync>>,
}

impl Build {
    /// A build for a plugin whose `post` is `post`, holding nothing.
    #[must_use]
    pub fn new(post: Post) -> Self {
        Self {
            post,
            verbs: Vec::new(),
            nodes: Vec::new(),
            lines: Vec::new(),
            fields: Vec::new(),
            skill: Vec::new(),
            mark: None,
            indicators: Vec::new(),
            scripts: Vec::new(),
            workers: Vec::new(),
            #[cfg(feature = "vendor")]
            sources: Vec::new(),
            #[cfg(feature = "vendor")]
            venues: Vec::new(),
            #[cfg(feature = "vendor")]
            auths: Vec::new(),
            channels: Vec::new(),
            #[cfg(feature = "voice")]
            voices: Vec::new(),
            remotes: Vec::new(),
            native: None,
        }
    }

    /// A data source; `make` builds a fresh one for each hub the kernel boots.
    #[cfg(feature = "vendor")]
    pub fn source<S: vendor::Source>(&mut self, make: impl Fn() -> S + Send + Sync + 'static) {
        self.sources.push(Arc::new(move || Arc::new(make())));
    }

    /// A venue's execution arm.
    #[cfg(feature = "vendor")]
    pub fn venue(&mut self, arm: impl vendor::VenueArm) {
        self.venues.push(Arc::new(arm));
    }

    /// A venue's verdict on the credential a link proves.
    #[cfg(feature = "vendor")]
    pub fn auth(&mut self, auth: impl vendor::Auth) {
        self.auths.push(Arc::new(auth));
    }

    /// A messaging channel's arm.
    pub fn channel(&mut self, arm: impl channel::Channel) -> &mut Self {
        self.channels.push(Arc::new(arm));
        self
    }

    /// A voice provider's arm.
    #[cfg(feature = "voice")]
    pub fn voice(&mut self, arm: impl voice::Voice) -> &mut Self {
        self.voices.push(Arc::new(arm));
        self
    }

    /// A remote-access arm.
    pub fn remote(&mut self, arm: impl remote::Remote) -> &mut Self {
        self.remotes.push(Arc::new(arm));
        self
    }

    /// [`Self::new`] holding the kernel's compiled-in door, [`Self::native`].
    #[must_use]
    pub fn with_native(post: Post, native: Arc<dyn Any + Send + Sync>) -> Self {
        Self {
            native: Some(native),
            ..Self::new(post)
        }
    }

    /// The kernel's own door, `taji::native::Native` behind `Any`, kept by
    /// whichever handler needs it after `build`. Only a compiled-in (tier 1)
    /// plugin whose crate depends on the `taji` crate can downcast it, and no
    /// `plugins/*` crate may (`tests/boundaries.rs`): it is the kernel's
    /// compiled-in extension point. A process plugin is never handed it
    /// (`None`).
    #[must_use]
    pub fn native(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.native.clone()
    }

    /// The handler of the `[[kernel.verbs]]` at `route`.
    pub fn verb(&mut self, route: &str, handler: impl Verb + 'static) {
        self.verbs.push((route.to_string(), Arc::new(handler)));
    }

    /// The read of the `[[kernel.nodes]]` at `path`: `None` answers as no node
    /// does, `Some(Err)` refuses with its status and code.
    ///
    /// ```
    /// use serde_json::json;
    /// use taji_plugin::{Build, Post};
    ///
    /// let mut build = Build::new(Post::new(|_| {}));
    /// build.node("echo", |_| Some(Ok(json!({ "text": null }))));
    /// assert_eq!(build.nodes.len(), 1);
    /// ```
    pub fn node(
        &mut self,
        path: &str,
        read: impl Fn(&NodeCtx) -> Option<Result<Value, Refusal>> + Send + Sync + 'static,
    ) {
        self.nodes.push((path.to_string(), Box::new(read)));
    }

    /// The `GET /describe` line of the `[[kernel.nodes]]` at `path`, in place
    /// of its `description`; `None` answers as no node does.
    pub fn line(
        &mut self,
        path: &str,
        line: impl Fn(&NodeCtx) -> Option<String> + Send + Sync + 'static,
    ) {
        self.lines.push((path.to_string(), Box::new(line)));
    }

    /// The read of the `[[kernel.fields]]` `key` in `node`. Absent plugin, absent key.
    pub fn field(
        &mut self,
        node: &str,
        key: &str,
        read: impl Fn(&NodeCtx) -> Option<Value> + Send + Sync + 'static,
    ) {
        let named = key.to_string();
        self.fields(node, &[key], move |ctx| {
            read(ctx).map(|value| Map::from_iter([(named.clone(), value)]))
        });
    }

    /// One read of the `[[kernel.fields]]` `keys` in `node`, for keys built
    /// off one computation; a key the answer leaves out is absent.
    pub fn fields(
        &mut self,
        node: &str,
        keys: &[&str],
        read: impl Fn(&NodeCtx) -> Option<Map<String, Value>> + Send + Sync + 'static,
    ) {
        self.fields.push((
            node.to_string(),
            keys.iter().map(|key| (*key).to_string()).collect(),
            Box::new(read),
        ));
    }

    /// The body of the `skill` fragment at `path`: `include_str!`'d, or read
    /// off a process plugin's package.
    pub fn skill(&mut self, path: &str, body: impl Into<Cow<'static, str>>) {
        self.skill.push((path.to_string(), body.into()));
    }

    /// The bytes of the manifest's `mark` file: `include_bytes!`'d, or read
    /// off a process plugin's package.
    pub fn mark(&mut self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.mark = Some(bytes.into());
    }

    /// The native definition of the `[[kernel.indicators]]` named `def.name`.
    pub fn indicator(&mut self, def: &'static indicators::defs::Def) {
        self.indicators.push(def);
    }

    /// The body of the `[[kernel.indicators]]` named `name`, `include_str!`'d
    /// or read off a process plugin's package, and its test's.
    pub fn script(
        &mut self,
        name: &str,
        source: impl Into<Cow<'static, str>>,
        test: Option<Cow<'static, str>>,
    ) {
        self.scripts.push(Script {
            name: name.to_string(),
            source: source.into(),
            test,
        });
    }

    /// A thread the plugin owns for the kernel's life, spawned now with its [`Post`].
    pub fn worker(&mut self, spawn: impl FnOnce(Post) -> JoinHandle<()>) {
        let handle = spawn(self.post.clone());
        self.workers.push(handle);
    }

    /// Its handlers are exactly `m`'s verbs, nodes, fields, skill fragments,
    /// `mark` and indicators (a `[[kernel.indicators]]` row without `source` a
    /// native one, with it a script), each line is a declared node's, and
    /// its sources' ids are `m`'s `[[sources]]` (none without feature `vendor`).
    ///
    /// # Errors
    /// The first difference, naming the manifest table.
    pub fn agrees(&self, m: &Manifest) -> Result<(), String> {
        let field = |node: &str, key: &str| format!("{key} in node \"{node}\"");
        let indicators = |script: bool| {
            (m.indicators.iter())
                .filter(move |i| i.source.is_some() == script)
                .map(|i| i.name.clone())
                .collect()
        };
        let tables: [(&str, &str, Vec<String>, Vec<String>); 6] = [
            (
                "[[kernel.verbs]]",
                "Build::verb",
                self.verbs.iter().map(|(r, _)| r.clone()).collect(),
                m.verbs.iter().map(|v| v.route.clone()).collect(),
            ),
            (
                "[[kernel.nodes]]",
                "Build::node",
                self.nodes.iter().map(|(p, _)| p.clone()).collect(),
                m.nodes.iter().map(|n| n.path.clone()).collect(),
            ),
            (
                "[[kernel.fields]]",
                "Build::field",
                (self.fields.iter())
                    .flat_map(|(n, keys, _)| keys.iter().map(|k| field(n, k)))
                    .collect(),
                m.fields.iter().map(|f| field(&f.node, &f.key)).collect(),
            ),
            (
                "`skill`",
                "Build::skill",
                self.skill.iter().map(|(p, _)| p.clone()).collect(),
                m.skill.clone(),
            ),
            (
                "[[kernel.indicators]]",
                "Build::indicator",
                self.indicators.iter().map(|d| d.name.to_string()).collect(),
                indicators(false),
            ),
            (
                "[[kernel.indicators]]",
                "Build::script",
                self.scripts.iter().map(|s| s.name.clone()).collect(),
                indicators(true),
            ),
        ];
        let id = &m.id;
        for (table, call, registered, declared) in tables {
            for (i, name) in registered.iter().enumerate() {
                if registered[..i].contains(name) {
                    return Err(format!(
                        "plugin `{id}` registers `{name}` twice with {call}"
                    ));
                }
                if !declared.contains(name) {
                    return Err(format!(
                        "plugin `{id}` registers `{name}` with {call}, but no {table} in its taji-plugin.toml declares it"
                    ));
                }
            }
            if let Some(name) = declared.iter().find(|d| !registered.contains(d)) {
                return Err(format!(
                    "plugin `{id}` declares `{name}` under {table} in its taji-plugin.toml, but registers no handler for it with {call}"
                ));
            }
        }
        for (i, (path, _)) in self.lines.iter().enumerate() {
            if self.lines[..i].iter().any(|(p, _)| p == path) {
                return Err(format!(
                    "plugin `{id}` registers `{path}` twice with Build::line"
                ));
            }
            if !m.nodes.iter().any(|n| n.path == *path) {
                return Err(format!(
                    "plugin `{id}` registers `{path}` with Build::line, but no [[kernel.nodes]] in its taji-plugin.toml declares it"
                ));
            }
        }
        // Sets: a source registered twice is `Vendors::add`'s refusal, named there.
        #[cfg(feature = "vendor")]
        let registered: BTreeSet<&str> =
            self.sources.iter().map(|make| make().facts().id).collect();
        #[cfg(not(feature = "vendor"))]
        let registered: BTreeSet<&str> = BTreeSet::new();
        let declared: BTreeSet<&str> = m.sources.iter().map(|s| s.id.as_str()).collect();
        if registered != declared {
            return Err(format!(
                "plugin {id}: it registers sources {registered:?} and declares {declared:?}"
            ));
        }
        if self.mark.is_some() != m.mark.is_some() {
            return Err(if m.mark.is_some() {
                format!(
                    "plugin `{id}` declares `mark` in its taji-plugin.toml, but registers no bytes for it with Build::mark"
                )
            } else {
                format!(
                    "plugin `{id}` registers bytes with Build::mark, but its taji-plugin.toml declares no `mark`"
                )
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const MANIFEST: &str = r#"
id = "hi"
name = "Hi"
version = "0.1.0"
skill = ["SKILL.md"]

[[kernel.verbs]]
route = "hi/wave"
name = "hi_wave"
description = "Wave."
schema = { type = "object", properties = {} }
scopes = ["local", "agent", "page"]

[[kernel.nodes]]
path = "hi"
description = "the waves"

[[kernel.fields]]
node = ""
key = "hi_waves"
description = "the waves, on the root"
"#;

    struct Wave;
    #[async_trait]
    impl Verb for Wave {
        async fn call(&self, _: Call, _: &Cx) -> Result<Value, Refusal> {
            Ok(json!({}))
        }
    }

    fn built() -> Build {
        let mut b = Build::new(Post::new(|_| {}));
        b.verb("hi/wave", Wave);
        b.node("hi", |_| None);
        b.field("", "hi_waves", |_| None);
        b.skill("SKILL.md", "## Hi\n");
        b
    }

    #[test]
    fn a_manifest_parses_its_tables_and_claims_its_id_by_default() {
        let m = Manifest::parse(MANIFEST);
        assert_eq!(m.claims, vec!["hi".to_string()]);
        assert_eq!(m.verbs[0].answers, Answers::Direct);
        assert_eq!(
            serde_json::to_value(&m.verbs[0]).unwrap(),
            json!({"route": "hi/wave", "name": "hi_wave", "description": "Wave.", "schema": {"type": "object", "properties": {}}, "answers": "direct", "scopes": ["local", "agent", "page"]})
        );
        assert_eq!(m.nodes[0].description, "the waves");
        assert_eq!(m.fields[0].key, "hi_waves");
        built().agrees(&m).unwrap();
    }

    #[test]
    fn an_unknown_table_or_key_is_named() {
        let err = Manifest::try_parse(&MANIFEST.replace("[[kernel.nodes]]", "[[kernel.node]]"))
            .unwrap_err();
        assert!(err.contains("unknown field `node`"), "{err}");
        let err = Manifest::try_parse(&format!("tajj = \">=0.1\"\n{MANIFEST}")).unwrap_err();
        assert!(err.contains("unknown field `tajj`"), "{err}");
        let err = Manifest::try_parse(&format!("{MANIFEST}\n[process]\nrun = [\"x\"]\nrn = 1\n"))
            .unwrap_err();
        assert!(err.contains("unknown field `rn`"), "{err}");
    }

    fn refused(text: &str, why: &str) {
        let err = Manifest::try_parse(text).map(|_| ()).unwrap_err();
        assert!(err.contains(why), "{err}");
    }

    #[test]
    fn an_id_is_a_word() {
        let named = |id: &str| MANIFEST.replace("id = \"hi\"", &format!("id = \"{id}\""));
        for id in ["h-i", "hi_2"] {
            assert_eq!(Manifest::parse(&named(id)).id, id);
        }
        for id in ["", "Hi", "h/i", "{hi}", "h.i"] {
            refused(&named(id), &format!("`id` `{id}` is not ^[a-z0-9_-]+$"));
        }
    }

    #[test]
    fn a_version_is_semver() {
        let versioned =
            |v: &str| MANIFEST.replace("version = \"0.1.0\"", &format!("version = \"{v}\""));
        for v in ["2.0.0", "0.1.0-beta.1"] {
            assert_eq!(Manifest::parse(&versioned(v)).version, v);
        }
        for v in ["2", "1.2", "v1.0.0", ""] {
            refused(
                &versioned(v),
                &format!(
                    "version \"{v}\": not semver (MAJOR.MINOR.PATCH, as Cargo and npm require)"
                ),
            );
        }
    }

    #[test]
    fn a_claim_is_words_joined_by_a_slash() {
        let claimed =
            |claim: &str| MANIFEST.replace("skill =", &format!("claims = [\"{claim}\"]\nskill ="));
        for claim in ["link/hi_2", "hi", "link/h-i"] {
            assert_eq!(
                Manifest::parse(&claimed(claim)).claims,
                vec![claim.to_string()]
            );
        }
        for claim in ["{a}", "hi/{b}", "", "hi/", "/hi", "hi//wave", "Hi", "h.i"] {
            refused(
                &claimed(claim),
                &format!("claim `{claim}` is not ^[a-z0-9_-]+(/[a-z0-9_-]+)*$"),
            );
        }
    }

    #[test]
    fn a_verbs_name_is_a_word() {
        for name in ["", "hi-wave", "hi/wave", "Hi"] {
            refused(
                &MANIFEST.replace("name = \"hi_wave\"", &format!("name = \"{name}\"")),
                &format!("[[kernel.verbs]] `name` `{name}` is not ^[a-z0-9_]+$"),
            );
        }
    }

    #[test]
    fn a_fields_key_is_a_word() {
        for key in ["", "hi-waves", "hi.waves", "Hi"] {
            refused(
                &MANIFEST.replace("key = \"hi_waves\"", &format!("key = \"{key}\"")),
                &format!("[[kernel.fields]] `key` `{key}` is not ^[a-z0-9_]+$"),
            );
        }
    }

    const FORM: &str = r#"
[[link]]
form = "hi-paper"
env = "paper"
kind = "fields"
group = "Brokerages"
title = "Hi"
lede = "Paste the pair."
next = "Paste the pair"
risk = "No real money."
act = "Link paper"
sources = [["Docs", "https://hi.example/docs"]]
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "key", label = "API key", kind = "secret" }, { name = "callback", label = "Callback URL", kind = "url", default = "https://127.0.0.1:8182" }]
"#;

    #[test]
    fn a_link_form_parses_its_words_fields_and_sources() {
        let m = Manifest::parse(&format!("{MANIFEST}{FORM}"));
        let form = &m.link[0];
        assert_eq!(
            (form.form.as_str(), form.env, form.kind),
            ("hi-paper", Some(LinkEnv::Paper), LinkKind::Fields)
        );
        assert_eq!(form.fields[0].kind, FieldKind::Secret);
        assert_eq!(
            form.fields[1].default.as_deref(),
            Some("https://127.0.0.1:8182")
        );
        assert!(Manifest::parse(MANIFEST).link.is_empty());
    }

    #[test]
    fn a_manifest_declares_its_about_free_mark_and_a_forms_redo_and_refusals() {
        let declared = |mark: &str| {
            let form = FORM.replace(
                "act = \"Link paper\"\n",
                "act = \"Link paper\"\nredo = \"Sign in again.\"\nrefusals = { unreachable = \"Start it first.\" }\n",
            );
            let head = format!("about = \"A hi.\"\nfree = true\nmark = {mark}\n");
            format!("{}{MANIFEST}{form}", head)
        };
        let m = Manifest::parse(&declared("{ file = \"ui/mark.svg\", optical = 1.1 }"));
        assert_eq!(m.about.as_deref(), Some("A hi."));
        assert!(m.free);
        assert_eq!(
            m.mark,
            Some(MarkDecl {
                file: "ui/mark.svg".into(),
                optical: Some(1.1)
            })
        );
        assert_eq!(m.link[0].redo.as_deref(), Some("Sign in again."));
        assert_eq!(m.link[0].refusals["unreachable"], "Start it first.");
        let bare = Manifest::parse(MANIFEST);
        assert_eq!((bare.about, bare.free, bare.mark), (None, false, None));
        for file in [
            "mark.svg",
            "ui/mark.gif",
            "ui/a/b.svg",
            "ui/Mark.svg",
            "../ui/m.png",
        ] {
            refused(
                &declared(&format!("{{ file = \"{file}\" }}")),
                &format!("`mark` `{file}` is not ^ui/[a-z0-9_-]+\\.(svg|png)$"),
            );
        }
        refused(
            &declared("{ file = \"ui/mark.png\", optical = 0.0 }"),
            "`mark` `optical` is not a number above 0",
        );
    }

    #[test]
    fn a_forms_steps_parse_and_are_held_to_their_rules() {
        const STEPS: &str = r#"refusals = { no_access = "Allow it.", no_chat = "Text yourself." }
steps = [{ id = "access", title = "Allow access", say = "Turn Taji on.", open = "settings:full-disk-access", fails = ["no_access"] }, { id = "chat", title = "Text yourself", say = "Send one text.", open = "https://hi.example/chat", fails = ["no_chat"] }]
"#;
        let stepped = |steps: &str| format!("{MANIFEST}{FORM}{steps}");
        let m = Manifest::parse(&stepped(STEPS));
        let steps = &m.link[0].steps;
        assert_eq!(steps.len(), 2);
        assert_eq!(
            (steps[0].id.as_str(), steps[0].open.as_deref()),
            ("access", Some("settings:full-disk-access"))
        );
        assert_eq!(steps[1].fails, ["no_chat"]);
        let bare = "steps = [{ id = \"one\", title = \"T\", say = \"S.\" }]\n";
        let bare_m = Manifest::parse(&stepped(bare));
        let one = &bare_m.link[0].steps[0];
        assert_eq!(
            (
                one.open.as_ref(),
                one.fails.len(),
                one.yours,
                bare_m.link[0].pairs
            ),
            (None, 0, false, false)
        );
        let paired =
            "pairs = true\nsteps = [{ id = \"one\", title = \"T\", say = \"S.\", yours = true }]\n";
        let paired_m = Manifest::parse(&stepped(paired));
        assert!(paired_m.link[0].pairs);
        assert!(paired_m.link[0].steps[0].yours);
        assert!(
            Manifest::parse(&format!("{MANIFEST}{FORM}")).link[0]
                .steps
                .is_empty()
        );
        let step = |id: &str| format!("{{ id = \"{id}\", title = \"T\", say = \"S.\" }}");
        let nine = (0..9).map(|i| step(&"s".repeat(i + 1))).collect::<Vec<_>>();
        refused(
            &stepped(&format!("steps = [{}]\n", nine.join(", "))),
            "[[link]] `hi-paper`: 9 steps; at most 8",
        );
        for id in ["", "Chat", "chat2", "ch-at"] {
            refused(
                &stepped(&format!("steps = [{}]\n", step(id))),
                &format!("step `id` `{id}` is not ^[a-z_]+$"),
            );
        }
        for id in KERNEL_STEPS {
            refused(
                &stepped(&format!("steps = [{}]\n", step(id))),
                &format!("step `id` `{id}` is the kernel's"),
            );
        }
        refused(
            &stepped(&format!("steps = [{}, {}]\n", step("chat"), step("chat"))),
            "step `id` `chat` is twice",
        );
        let long = |title: usize, say: usize| {
            format!(
                "steps = [{{ id = \"a\", title = \"{}\", say = \"{}\" }}]\n",
                "t".repeat(title),
                "s".repeat(say)
            )
        };
        assert_eq!(
            Manifest::parse(&stepped(&long(60, 400))).link[0].steps[0]
                .say
                .len(),
            400
        );
        refused(&stepped(&long(61, 1)), "`step title` is over 60 characters");
        refused(&stepped(&long(1, 401)), "`say` is over 400 characters");
        for to in ["http://hi.example", "app:mail", "settings:camera"] {
            refused(
                &stepped(&format!(
                    "steps = [{{ id = \"a\", title = \"T\", say = \"S.\", open = \"{to}\" }}]\n"
                )),
                &format!("step `a` opens `{to}`, not https:// or one of"),
            );
        }
        refused(
            &stepped(&STEPS.replace("[\"no_chat\"]", "[\"no_phone\"]")),
            "step `chat` fails on `no_phone`, not a key of `refusals`",
        );
        refused(
            &stepped(&STEPS.replace("[\"no_chat\"]", "[\"no_access\"]")),
            "`no_access` fails on more than one step",
        );
    }

    #[test]
    fn a_wait_a_hold_and_a_held_field_parse_and_are_refused_out_of_place() {
        const STEPS: &str = r#"refusals = { captcha = "Wait." }
holds = { captcha = 3600 }
steps = [{ id = "a", title = "T", say = "S." }, { id = "b", title = "T", say = "S.", wait_s = 2592000 }]
"#;
        let stepped = |steps: &str| format!("{MANIFEST}{FORM}{steps}");
        let m = Manifest::parse(&stepped(STEPS));
        let form = &m.link[0];
        assert_eq!(
            (
                form.steps[0].wait_s,
                form.steps[1].wait_s,
                form.holds["captcha"]
            ),
            (None, Some(2_592_000), 3600)
        );
        let held = FORM.replace("kind = \"secret\" }", "kind = \"secret\", held = true }");
        assert!(Manifest::parse(&format!("{MANIFEST}{held}")).link[0].fields[0].held);
        refused(
            &stepped(&STEPS.replace("wait_s = 2592000", "wait_s = 2592001")),
            "`wait_s` 2592001 is over 2592000",
        );
        refused(
            &stepped(&STEPS.replace("say = \"S.\" }, {", "say = \"S.\", wait_s = 1 }, {")),
            "step `a` `wait_s` 1 is on the first step",
        );
        refused(
            &stepped(&STEPS.replace("holds = { captcha", "holds = { penalized")),
            "`holds` `penalized` is not a key of `refusals`",
        );
        refused(
            &format!(
                "{MANIFEST}{}",
                FORM.replace("kind = \"secret\" }", "kind = \"url\", held = true }")
            ),
            "field `key` is `held` but not a secret",
        );
    }

    #[test]
    fn a_field_on_a_step_is_text_and_names_a_step_of_the_form() {
        const STEPPED: &str = "steps = [{ id = \"scan\", title = \"T\", say = \"S.\" }]\n";
        let with = |field: &str| {
            let form = FORM.replace(
                "act = \"Link paper\"",
                &format!("act = \"Link paper\"\n{STEPPED}"),
            );
            // The form's own fields come first in the table, so the extra one is appended to its array.
            form.replace("fields = [", &format!("fields = [{field}, "))
        };
        let on = "{ name = \"phone\", label = \"Number\", kind = \"text\", on = \"scan\" }";
        let m = Manifest::parse(&format!("{MANIFEST}{}", with(on)));
        let fields = &m.link[0].fields;
        assert_eq!(fields[0].on.as_deref(), Some("scan"));
        assert_eq!(fields[1].on, None);
        refused(
            &format!("{MANIFEST}{}", with(&on.replace("\"text\"", "\"secret\""))),
            "field `phone` is `on` a step but not text",
        );
        refused(
            &format!("{MANIFEST}{}", with(&on.replace("\"text\"", "\"url\""))),
            "field `phone` is `on` a step but not text",
        );
        refused(
            &format!(
                "{MANIFEST}{}",
                with(&on.replace("on = \"scan\"", "on = \"nope\""))
            ),
            "field `phone` is `on` `nope`, not a step of the form",
        );
    }

    #[test]
    fn a_marks_bytes_are_registered_when_and_only_when_declared() {
        let with = format!("{}{MANIFEST}", "mark = { file = \"ui/mark.svg\" }\n");
        let m = Manifest::parse(&with);
        let mut b = built();
        assert_eq!(
            b.agrees(&m).unwrap_err(),
            "plugin `hi` declares `mark` in its taji-plugin.toml, but registers no bytes for it with Build::mark"
        );
        b.mark(&b"<svg/>"[..]);
        b.agrees(&m).unwrap();
        assert_eq!(
            b.agrees(&Manifest::parse(MANIFEST)).unwrap_err(),
            "plugin `hi` registers bytes with Build::mark, but its taji-plugin.toml declares no `mark`"
        );
    }

    #[test]
    fn a_link_form_is_its_plugins_own() {
        for form in ["hi", "hi-live", "hi-paper_2"] {
            let _ = Manifest::parse(&format!(
                "{MANIFEST}{}",
                FORM.replace("\"hi-paper\"", &format!("\"{form}\""))
            ));
        }
        for form in ["ho", "hi-", "hix", "hi-Paper", "hi-pa-per", "ho-hi"] {
            refused(
                &format!(
                    "{MANIFEST}{}",
                    FORM.replace("\"hi-paper\"", &format!("\"{form}\""))
                ),
                &format!("[[link]] `form` `{form}` is not `hi` or `hi-<word>`"),
            );
        }
    }

    #[test]
    fn a_link_forms_words_are_held_to_their_caps() {
        let long = |n: usize| "x".repeat(n);
        for (key, cap) in [("title", 80), ("lede", 500), ("next", 400), ("risk", 400)] {
            let line = FORM
                .lines()
                .find(|l| l.starts_with(&format!("{key} =")))
                .unwrap();
            let at = |n: usize| {
                format!(
                    "{MANIFEST}{}",
                    FORM.replace(line, &format!("{key} = \"{}\"", long(n)))
                )
            };
            let _ = Manifest::parse(&at(cap));
            refused(
                &at(cap + 1),
                &format!("[[link]] `hi-paper`: `{key}` is over {cap} characters"),
            );
        }
        let labelled = |n: usize| {
            format!(
                "{MANIFEST}{}",
                FORM.replace("label = \"API key\"", &format!("label = \"{}\"", long(n)))
            )
        };
        let _ = Manifest::parse(&labelled(40));
        refused(
            &labelled(41),
            "[[link]] `hi-paper`: `label` is over 40 characters",
        );
    }

    /// Every other free text a form shows, each at its cap and one over.
    #[test]
    fn a_link_forms_other_words_are_held_to_their_caps() {
        let long = |n: usize| "x".repeat(n);
        let spelled = FORM
            .replace(
                "act = \"Link paper\"",
                "act = \"Link paper\"\nwaiting = \"Linking\"\nrelink = \"Signs out.\"",
            )
            .replace(
                "label = \"API key\"",
                "label = \"API key\", help = \"From the site.\"",
            );
        for (key, was, cap) in [
            ("group", "group = \"Brokerages\"", 40),
            ("act", "act = \"Link paper\"", 40),
            ("waiting", "waiting = \"Linking\"", 40),
            ("relink", "relink = \"Signs out.\"", 200),
            ("why", "why = \"Why.\"", 300),
            ("reads", "reads = \"Reads.\"", 300),
            ("never", "never = \"Never.\"", 300),
            ("need", "need = \"Need.\"", 300),
            ("help", "help = \"From the site.\"", 200),
            ("default", "default = \"https://127.0.0.1:8182\"", 200),
            ("source", "[\"Docs\", ", 40),
        ] {
            let at = |n: usize| {
                let to = match key {
                    "source" => format!("[\"{}\", ", long(n)),
                    "default" => format!("default = \"https://{}\"", long(n - 8)),
                    _ => format!("{key} = \"{}\"", long(n)),
                };
                format!("{MANIFEST}{}", spelled.replace(was, &to))
            };
            let _ = Manifest::parse(&at(cap));
            refused(
                &at(cap + 1),
                &format!("[[link]] `hi-paper`: `{key}` is over {cap} characters"),
            );
        }
    }

    #[test]
    fn a_forms_after_parses_and_is_held_to_its_cap() {
        let bare = Manifest::parse(&format!("{MANIFEST}{FORM}"));
        assert_eq!(bare.link[0].after, None);

        let with_after = |value: &str| {
            format!(
                "{MANIFEST}{}",
                FORM.replace(
                    "act = \"Link paper\"",
                    &format!("act = \"Link paper\"\nafter = \"{value}\""),
                )
            )
        };
        let m = Manifest::parse(&with_after("Message your app in Slack."));
        assert_eq!(
            m.link[0].after.as_deref(),
            Some("Message your app in Slack.")
        );

        let _ = Manifest::parse(&with_after(&"x".repeat(200)));
        refused(
            &with_after(&"x".repeat(201)),
            "[[link]] `hi-paper`: `after` is over 200 characters",
        );
    }

    #[test]
    fn a_link_form_has_at_most_eight_fields_and_a_manifest_eight_forms() {
        let field = |i: usize| format!("{{ name = \"f{i}\", label = \"F\", kind = \"text\" }}");
        let fields = |n: usize| {
            let all: Vec<_> = (0..n).map(field).collect();
            format!(
                "{MANIFEST}{}",
                FORM.lines()
                    .map(|l| if l.starts_with("fields =") {
                        format!("fields = [{}]", all.join(", "))
                    } else {
                        l.to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        };
        let _ = Manifest::parse(&fields(8));
        refused(&fields(9), "[[link]] `hi-paper`: 9 fields; at most 8");
        let forms = |n: usize| {
            let all: String = (0..n)
                .map(|i| FORM.replace("\"hi-paper\"", &format!("\"hi-f{i}\"")))
                .collect();
            format!("{MANIFEST}{all}")
        };
        let _ = Manifest::parse(&forms(8));
        refused(&forms(9), "9 [[link]] forms; at most 8");
    }

    #[test]
    fn a_link_fields_name_is_a_word_and_a_secret_has_no_default() {
        for name in ["", "api-key", "Key", "a b", "venue/x"] {
            refused(
                &format!(
                    "{MANIFEST}{}",
                    FORM.replace("name = \"key\"", &format!("name = \"{name}\""))
                ),
                &format!("[[link]] `hi-paper`: field `name` `{name}` is not ^[a-z0-9_]+$"),
            );
        }
        refused(
            &format!(
                "{MANIFEST}{}",
                FORM.replace(
                    "kind = \"secret\" }",
                    "kind = \"secret\", default = \"hunter2\" }"
                )
            ),
            "[[link]] `hi-paper`: secret field `key` has a default",
        );
    }

    #[test]
    fn a_forms_after_open_is_https_and_its_label_held_to_40() {
        let with = |to: &str, label: &str| {
            format!(
                "{MANIFEST}{}",
                FORM.replace(
                    "act = \"Link paper\"",
                    &format!(
                        "act = \"Link paper\"\nafter_open = {{ to = \"{to}\", label = \"{label}\" }}"
                    ),
                )
            )
        };
        let m = Manifest::parse(&with("https://hi.example/admin", "Turn off key expiry"));
        let open = m.link[0].after_open.as_ref().expect("after_open");
        assert_eq!(
            (open.to.as_str(), open.label.as_str()),
            ("https://hi.example/admin", "Turn off key expiry")
        );
        refused(
            &with("http://hi.example/admin", "Open"),
            "[[link]] `hi-paper`: after_open `http://hi.example/admin` is not https://",
        );
        refused(
            &with("https://hi.example/admin", &"x".repeat(41)),
            "[[link]] `hi-paper`: `after_open label` is over 40 characters",
        );
    }

    #[test]
    fn a_link_forms_source_is_https() {
        for url in [
            "http://hi.example/docs",
            "javascript:alert(1)",
            "hi.example",
        ] {
            refused(
                &format!("{MANIFEST}{}", FORM.replace("https://hi.example/docs", url)),
                &format!("[[link]] `hi-paper`: source `{url}` is not https://"),
            );
        }
    }

    #[test]
    fn a_verbs_scopes_hold_local_never_sheet_and_agent_for_a_tool() {
        const LISTED: &str = "scopes = [\"local\", \"agent\", \"page\"]\n";
        let scoped = |scopes: &str| MANIFEST.replace(LISTED, &format!("scopes = {scopes}\n"));
        let unnamed = |text: String| text.replace("name = \"hi_wave\"\n", "");
        assert_eq!(
            Manifest::parse(&unnamed(MANIFEST.replace(LISTED, ""))).verbs[0].scopes,
            [Scope::Local, Scope::Page],
            "absent, `[local, page]`"
        );
        assert_eq!(
            Manifest::parse(&unnamed(scoped("[\"local\"]"))).verbs[0].scopes,
            [Scope::Local]
        );
        let why = "[[kernel.verbs]] `hi/wave`:";
        refused(
            &scoped("[\"local\", \"agent\", \"sheet\"]"),
            &format!("{why} `scopes` names `sheet`"),
        );
        refused(
            &scoped("[\"agent\", \"page\"]"),
            &format!("{why} `scopes` omits `local`"),
        );
        let tool = format!(
            "{why} it has a `name`, a tool the bridge lists, but its `scopes` omit `agent`"
        );
        refused(&scoped("[\"local\", \"page\"]"), &tool);
        refused(
            &MANIFEST.replace(LISTED, ""),
            &format!(
                "{why} it has a `name`, a tool the bridge lists, so it must name `scopes` with `agent`"
            ),
        );
        refused(&scoped("[\"local\", \"root\"]"), "unknown variant `root`");
    }

    fn ranged(range: Option<&str>) -> Manifest {
        let taji = range
            .map(|r| format!("taji = \"{r}\"\n"))
            .unwrap_or_default();
        Manifest::parse(&format!("{taji}{MANIFEST}"))
    }

    #[test]
    fn runs_on_matches_the_range_against_the_api() {
        ranged(Some(">=0.1, <0.2")).runs_on("0.1.0").unwrap();
        assert_eq!(
            ranged(Some(">=0.2")).runs_on("0.1.0").unwrap_err(),
            "its taji-plugin.toml asks for taji `>=0.2`; this kernel speaks 0.1.0"
        );
        assert_eq!(
            ranged(None).runs_on("0.1.0").unwrap_err(),
            "its taji-plugin.toml has no `taji` range; this kernel speaks 0.1.0"
        );
        let err = ranged(Some("about 0.2")).runs_on("0.1.0").unwrap_err();
        assert!(
            err.starts_with("its taji-plugin.toml's `taji = \"about 0.2\"` is no range: "),
            "{err}"
        );
    }

    #[test]
    fn process_takes_a_program_and_a_timeout_in_bounds() {
        let with = |table: &str| Manifest::try_parse(&format!("{MANIFEST}\n[process]\n{table}\n"));
        let p = with("run = [\"echo\", \"-v\"]").unwrap().process.unwrap();
        assert_eq!(
            (p.run, p.call_timeout_s),
            (vec!["echo".into(), "-v".into()], 30)
        );
        assert_eq!(
            with("run = [\"echo\"]\ncall_timeout_s = 600")
                .unwrap()
                .process
                .unwrap()
                .call_timeout_s,
            600
        );
        for (table, why) in [
            ("run = []", "names no program"),
            (
                "run = [\"echo\"]\ncall_timeout_s = 0",
                "is 0; it is 1 to 600",
            ),
            (
                "run = [\"echo\"]\ncall_timeout_s = 601",
                "is 601; it is 1 to 600",
            ),
        ] {
            let err = with(table).unwrap_err();
            assert!(err.contains(why), "{table}: {err}");
        }
        assert!(Manifest::parse(MANIFEST).process.is_none());
    }

    #[test]
    fn process_python_takes_a_lock_or_none() {
        let with = |table: &str| Manifest::try_parse(&format!("{MANIFEST}\n[process]\n{table}\n"));
        let python = |table: &str| with(table).unwrap().process.unwrap().python;
        assert_eq!(python("run = [\"main.py\"]"), None);
        assert_eq!(
            python("run = [\"main.py\"]\npython = {}"),
            Some(PythonDecl { lock: None })
        );
        assert_eq!(
            python("run = [\"main.py\"]\npython = { lock = \"requirements.lock\" }"),
            Some(PythonDecl {
                lock: Some("requirements.lock".into())
            })
        );
        let err = with("run = [\"main.py\"]\npython = { version = \"3.15\" }").unwrap_err();
        assert!(err.contains("unknown field `version`"), "{err}");
    }

    #[test]
    fn a_manifest_reads_its_sources_products_and_its_granted_ones() {
        let m = Manifest::parse(&format!("{MANIFEST}\n[grants]\nreads = [\"tide.daily\"]\n"));
        assert!(m.reads("tide.daily"), "granted");
        for product in ["bars", "tide", "hi", "hi.waves", "other.waves"] {
            assert!(!m.reads(product), "{product}: not granted");
        }
        let prefix = Manifest::parse(&MANIFEST.replace("id = \"hi\"", "id = \"tide\""));
        assert!(!prefix.reads("tide.daily"), "nothing is granted by prefix");
        let sourced = Manifest::parse(&format!(
            "{MANIFEST}\n[process]\nrun = [\"x\"]\n\n[[sources]]\nid = \"hi\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }}]\n"
        ));
        assert!(sourced.reads("quotes"), "its own source's product");
        assert!(!sourced.reads("bars"));
    }

    /// `MANIFEST` with a `taji` range, which `[ui]` needs, and `ui` after it.
    fn windowed(ui: &str) -> String {
        let ranged = MANIFEST.replace(
            "version = \"0.1.0\"",
            "version = \"0.1.0\"\ntaji = \">=0.1, <0.2\"",
        );
        format!("{ranged}\n{ui}")
    }

    const UI: &str = r#"
[[ui.panes]]
kind = "hi.levels"
label = "Levels"
reads = ["/get/bars", "/read/desk/<id>/layout"]
icon = "ui/levels.svg"

[[ui.panes]]
kind = "hi.say"
label = "Say"

[[ui.items]]
slot = "chart.menu@1"
id = "hi.mark"
label = "Mark here"
order = 0

[[ui.items]]
slot = "composer.command@1"
id = "hi.go"
label = "Go"
order = 1
hint = "a symbol or two"
"#;

    #[test]
    fn a_full_ui_parses_and_round_trips() {
        let ui = Manifest::parse(&windowed(UI)).ui.expect("[ui]");
        assert_eq!(
            ui,
            UiDecl {
                panes: vec![
                    UiPane {
                        kind: "hi.levels".into(),
                        label: "Levels".into(),
                        reads: vec!["/get/bars".into(), "/read/desk/<id>/layout".into()],
                        icon: Some("ui/levels.svg".into())
                    },
                    UiPane {
                        kind: "hi.say".into(),
                        label: "Say".into(),
                        reads: vec![],
                        icon: None
                    }
                ],
                items: vec![
                    UiItem {
                        slot: "chart.menu@1".into(),
                        id: "hi.mark".into(),
                        label: "Mark here".into(),
                        order: 0,
                        hint: None
                    },
                    UiItem {
                        slot: "composer.command@1".into(),
                        id: "hi.go".into(),
                        label: "Go".into(),
                        order: 1,
                        hint: Some("a symbol or two".into())
                    }
                ],
                layers: vec![],
            }
        );
        let json = serde_json::to_value(&ui).unwrap();
        assert_eq!(serde_json::from_value::<UiDecl>(json).unwrap(), ui);
        assert_eq!(Manifest::parse(MANIFEST).ui, None);
        let panes = "[[ui.panes]]\nkind = \"hi.levels\"\nlabel = \"Levels\"\n";
        let one = Manifest::parse(&windowed(panes)).ui.unwrap();
        assert_eq!((one.panes.len(), one.items.len()), (1, 0));
        assert!(one.panes[0].reads.is_empty(), "reads defaults to none");
        for gone in ["panels", "sides"] {
            refused(
                &windowed(&format!(
                    "[[ui.{gone}]]\nid = \"hi.say\"\nlabel = \"Say\"\norder = 0\n"
                )),
                &format!("unknown field `{gone}`"),
            );
        }
    }

    #[test]
    fn each_ui_refusal_names_its_sentence() {
        let pane = |kind: &str, label: &str| {
            format!("[[ui.panes]]\nkind = \"{kind}\"\nlabel = \"{label}\"\n")
        };
        let iconed = |icon: &str| format!("{}icon = \"{icon}\"\n", pane("hi.say", "Say"));
        let item = |slot: &str| {
            format!(
                "[[ui.items]]\nslot = \"{slot}\"\nid = \"hi.mark\"\nlabel = \"Mark\"\norder = 0\n"
            )
        };
        refused(
            &format!("{MANIFEST}\n{}", pane("hi.levels", "Levels")),
            "[ui]: a plugin with a window half declares its `taji` range",
        );
        refused(&windowed("[ui]\n"), "[ui] declares nothing");
        refused(&windowed("[ui]\npanes = []\n"), "[ui] declares nothing");
        let nine: String = (0..9).map(|i| pane(&format!("hi.p{i}"), "P")).collect();
        refused(&windowed(&nine), "[[ui.panes]]: 9 rows; at most 8");
        let eight: String = (0..8).map(|i| pane(&format!("hi.p{i}"), "P")).collect();
        assert_eq!(
            Manifest::parse(&windowed(&eight)).ui.unwrap().panes.len(),
            8
        );
        for kind in [
            "other.levels",
            "hi.Levels",
            "hi.",
            "hilevels",
            "hi.a.b",
            "hi",
        ] {
            refused(
                &windowed(&pane(kind, "L")),
                &format!("[[ui.panes]] `kind` `{kind}` is not `hi.<word>`, <word> ^[a-z0-9_]+$"),
            );
        }
        refused(
            &windowed(&format!("{}{}", pane("hi.a", "A"), pane("hi.a", "B"))),
            "[[ui.panes]] `kind` `hi.a` is declared twice",
        );
        for read in ["get/bars", "/", "/get/bars?symbols=", "/read/a b"] {
            refused(
                &windowed(&format!("{}reads = [\"{read}\"]\n", pane("hi.a", "A"))),
                &format!("[[ui.panes]] `hi.a`: reads `{read}` is not ^/[^\\s?#]+$"),
            );
        }
        refused(
            &windowed(&format!(
                "{}reads = [\"/get/bars\", \"/get/bars\"]\n",
                pane("hi.a", "A")
            )),
            "[[ui.panes]] `hi.a`: reads lists `/get/bars` twice",
        );
        for (label, why) in [
            ("", "is empty"),
            (&"x".repeat(41), "is over 40 characters"),
            ("a\\tb", "holds a control character"),
            ("a\\u0085b", "holds a control character"),
        ] {
            refused(
                &windowed(&pane("hi.a", label)),
                &format!("[[ui.panes]] `hi.a`: `label` {why}"),
            );
        }
        assert!(Manifest::try_parse(&windowed(&pane("hi.a", &"é".repeat(40)))).is_ok());
        for icon in [
            "notes.svg",
            "ui/notes.gif",
            "ui/a/b.svg",
            "ui/.svg",
            "ui/Notes.png",
        ] {
            refused(
                &windowed(&iconed(icon)),
                &format!(
                    "[[ui.panes]] `hi.say`: `icon` `{icon}` is not ^ui/[a-z0-9_-]+\\.(svg|png)$"
                ),
            );
        }
        assert!(Manifest::try_parse(&windowed(&iconed("ui/say-2.png"))).is_ok());
        let hinted = |hint: &str| format!("{}hint = \"{hint}\"\n", item("composer.command@1"));
        for (hint, why) in [
            ("a\\tb", "holds a control character"),
            (&"x".repeat(201), "is over 200 characters"),
        ] {
            refused(
                &windowed(&hinted(hint)),
                &format!("[[ui.items]] `hi.mark`: `hint` {why}"),
            );
        }
        assert!(Manifest::try_parse(&windowed(&hinted(&"é".repeat(200)))).is_ok());
        for slot in [
            "chart.menu",
            "chart.menu@0",
            "chart.menu@01",
            "Chart@1",
            "chart..menu@1",
            "@1",
        ] {
            refused(
                &windowed(&item(slot)),
                &format!(
                    "[[ui.items]] `hi.mark`: `slot` `{slot}` is not ^[a-z0-9_]+(\\.[a-z0-9_]+)*@[1-9][0-9]*$"
                ),
            );
        }
        assert!(Manifest::try_parse(&windowed(&item("details.sections@12"))).is_ok());
        let err = Manifest::try_parse(&windowed("[ui]\npages = []\n")).unwrap_err();
        assert!(err.contains("unknown field `pages`"), "{err}");
    }

    #[test]
    fn a_framed_half_reads_its_own_products_then_its_granted_ones() {
        let products = r#"
[process]
run = ["x"]

[grants]
reads = ["bars", "hi.levels"]

[[products]]
name = "levels"
description = "Levels."
columns = [{ name = "price", type = "decimal" }]
"#;
        let m = Manifest::parse(&windowed(&format!("{products}{UI}")));
        assert_eq!(m.ui_reads(), ["hi.levels", "bars"]);
        assert!(Manifest::parse(MANIFEST).ui_reads().is_empty());
    }

    #[test]
    fn grants_parse_and_an_unknown_key_under_them_is_refused() {
        let with = |table: &str| Manifest::try_parse(&format!("{MANIFEST}\n[grants]\n{table}\n"));
        let hosts = r#"net.hosts = ["data.example.com", "*.example.net", "127.0.0.1:4002"]"#;
        assert_eq!(
            with(hosts).unwrap().grants.net.hosts,
            ["data.example.com", "*.example.net", "127.0.0.1:4002"]
        );
        assert_eq!(Manifest::parse(MANIFEST).grants, Grants::default());
        let reads = with(r#"reads = ["bars", "tide.daily", "other-plugin.depth_2"]"#).unwrap();
        assert_eq!(
            reads.grants.reads,
            ["bars", "tide.daily", "other-plugin.depth_2"]
        );
        for (table, why) in [
            (
                r#"reads = ["bars", "bars"]"#,
                "grants: reads lists `bars` twice",
            ),
            (
                r#"reads = ["Bars"]"#,
                "grants: reads `Bars` is not ^[a-z0-9_.-]+$",
            ),
            (r#"reads = [""]"#, "grants: reads `` is not ^[a-z0-9_.-]+$"),
        ] {
            refused(&format!("{MANIFEST}\n[grants]\n{table}\n"), why);
        }
        for (table, unknown) in [
            ("net.host = []", "unknown field `host`"),
            ("secrets = {}", "unknown field `secrets`"),
        ] {
            let err = with(table).unwrap_err();
            assert!(err.contains(unknown), "{table}: {err}");
        }
    }

    #[test]
    fn a_handler_and_its_declaration_must_agree() {
        let mut m = Manifest::parse(MANIFEST);
        m.verbs[0].route = "hi/bow".into();
        assert_eq!(
            built().agrees(&m).unwrap_err(),
            "plugin `hi` registers `hi/wave` with Build::verb, but no [[kernel.verbs]] in its taji-plugin.toml declares it"
        );
        let m = Manifest::parse(MANIFEST);
        let mut b = built();
        b.fields.clear();
        assert_eq!(
            b.agrees(&m).unwrap_err(),
            "plugin `hi` declares `hi_waves in node \"\"` under [[kernel.fields]] in its taji-plugin.toml, but registers no handler for it with Build::field"
        );
        let mut b = built();
        b.skill("SKILL.md", "again");
        assert_eq!(
            b.agrees(&m).unwrap_err(),
            "plugin `hi` registers `SKILL.md` twice with Build::skill"
        );
    }

    const LEVELS: &str = "[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"levels\"\ndescription = \"A ladder.\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\" }, { name = \"size\", type = \"float\", nullable = true }]\n";

    #[test]
    fn a_product_row_parses_and_is_refused_off_its_rules() {
        let m = Manifest::parse(&format!("{MANIFEST}\n{LEVELS}"));
        assert_eq!(
            m.products,
            [ProductDecl {
                name: "levels".into(),
                description: "A ladder.".into(),
                shape: None,
                store: false,
                model: None,
                words: Vec::new(),
                columns: vec![
                    ColumnDecl {
                        name: "ts_utc".into(),
                        r#type: ColumnType::Int,
                        nullable: false,
                        unit: None,
                        estimated: false,
                        fold: None,
                        doc: None,
                    },
                    ColumnDecl {
                        name: "price".into(),
                        r#type: ColumnType::Decimal,
                        nullable: false,
                        unit: None,
                        estimated: false,
                        fold: None,
                        doc: None,
                    },
                    ColumnDecl {
                        name: "size".into(),
                        r#type: ColumnType::Float,
                        nullable: true,
                        unit: None,
                        estimated: false,
                        fold: None,
                        doc: None,
                    },
                ],
                needs: Vec::new(),
            }]
        );
        let product = |body: &str| {
            format!(
                "{MANIFEST}\n[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\n{body}\n"
            )
        };
        for (text, why) in [
            (
                format!(
                    "{MANIFEST}\n{LEVELS}\n[[products]]\nname = \"levels\"\ndescription = \"\"\ncolumns = [{{ name = \"a\", type = \"int\" }}]\n"
                ),
                "product levels: declared twice",
            ),
            (
                product(
                    "columns = [{ name = \"a\", type = \"int\" }, { name = \"a\", type = \"float\" }]",
                ),
                "product p: column a declared twice",
            ),
            (
                product(
                    "words = [{ name = \"limit\", type = \"int\", default = 1 }]\ncolumns = [{ name = \"a\", type = \"int\" }]",
                ),
                "product p: `limit` is a word the kernel reads on a product's read: name the word otherwise",
            ),
            (product("columns = []"), "product p: declares no column"),
            (
                format!(
                    "{MANIFEST}\n[[products]]\nname = \"p\"\ndescription = \"\"\ncolumns = [{{ name = \"a\", type = \"int\" }}]\n"
                ),
                "product p: a compiled-in plugin's products are its code's",
            ),
        ] {
            refused(&text, why);
        }
        let err = Manifest::try_parse(&product("columns = [{ name = \"a\", type = \"long\" }]"))
            .unwrap_err();
        assert!(err.contains("unknown variant `long`"), "{err}");
    }

    #[test]
    fn a_need_names_a_product_its_span_class_and_the_fields_it_reads() {
        let needs = |needs: &str| {
            format!(
                "{MANIFEST}\n[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\ncolumns = [{{ name = \"a\", type = \"int\" }}]\nneeds = [{needs}]\n\n[[kernel.indicators]]\nname = \"i\"\nsource = \"i.ts\"\nneeds = [{{ product = \"toy.p\", span = \"live\" }}]\n"
            )
        };
        let m = Manifest::parse(&needs(
            "{ product = \"trades\", span = \"live\", fields = [\"off_exchange\"] }, { product = \"chains\", span = \"history\", class = \"option\", fields = [\"iv\", \"open_interest\"] }",
        ));
        assert_eq!(
            m.products[0].needs,
            [
                Need {
                    product: "trades".into(),
                    span: "live".into(),
                    class: None,
                    fields: vec!["off_exchange".into()],
                },
                Need {
                    product: "chains".into(),
                    span: "history".into(),
                    class: Some("option".into()),
                    fields: vec!["iv".into(), "open_interest".into()],
                },
            ]
        );
        assert_eq!(m.indicators[0].needs[0].product, "toy.p");
        for (body, why) in [
            (
                "{ product = \"trades\", span = \"live\", fields = [\"side\"] }",
                "product p: needs trades field `side`, no column a provider fills of trades",
            ),
            (
                "{ product = \"trades\", span = \"live\", fields = [\"size\", \"size\"] }",
                "product p: needs trades field `size` twice",
            ),
            (
                "{ product = \"depth\", span = \"now\" }",
                "product p: needs depth at span `now`: history or live",
            ),
            (
                "{ product = \"depth\", span = \"live\", class = \"bond\" }",
                "product p: needs depth on class `bond`, no instrument class",
            ),
            (
                "{ product = \"ticks\", span = \"live\" }",
                "product p: needs `ticks`, neither a core product nor <id>.<name>",
            ),
            (
                "{ product = \"toy.q\", span = \"live\", fields = [\"a\"] }",
                "product p: needs toy.q field `a`: fields name a core product's columns",
            ),
        ] {
            refused(&needs(body), why);
        }
        refused(
            &format!(
                "{MANIFEST}\n[[kernel.indicators]]\nname = \"i\"\nsource = \"i.ts\"\nneeds = [{{ product = \"chains\", span = \"history\", fields = [\"mid\"] }}]\n"
            ),
            "indicator i: needs chains field `mid`, no column a provider fills of chains",
        );
    }

    #[test]
    fn a_script_names_a_built_in_category() {
        let row = |category: &str| {
            format!(
                "{MANIFEST}\n[[kernel.indicators]]\nname = \"i\"\nsource = \"i.ts\"\ncategory = \"{category}\"\ndescription = \"One line.\"\n"
            )
        };
        let m = Manifest::parse(&row("Volatility"));
        assert_eq!(m.indicators[0].category.as_deref(), Some("Volatility"));
        assert_eq!(m.indicators[0].description.as_deref(), Some("One line."));
        refused(
            &row("Options"),
            "indicator i: category `Options` is no built-in indicator's",
        );
    }

    #[test]
    fn a_history_product_declares_ts_utc() {
        let read = |span: &str| {
            let delay = if span == "live" { ", delay_s = 0" } else { "" };
            format!(
                "\n[[sources]]\nid = \"hi\"\nreads = [{{ class = \"index\", product = \"hi.p\", span = \"{span}\"{delay} }}]\n"
            )
        };
        let product = |columns: &str| {
            format!(
                "{MANIFEST}\n[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"p\"\ndescription = \"\"\ncolumns = [{columns}]\n"
            )
        };
        let why = "product p: read at history, so it declares ts_utc, a non-nullable int column of epoch seconds";
        for columns in [
            "{ name = \"price\", type = \"decimal\" }",
            "{ name = \"ts_utc\", type = \"float\" }",
            "{ name = \"ts_utc\", type = \"int\", nullable = true }",
        ] {
            refused(&(product(columns) + &read("history")), why);
            let live = product(columns) + &read("live");
            assert!(Manifest::try_parse(&live).is_ok(), "{columns} at live");
        }
        let stamped = product("{ name = \"ts_utc\", type = \"int\" }") + &read("history");
        assert!(Manifest::try_parse(&stamped).is_ok());
    }

    const TS: &str = "{ name = \"ts_utc\", type = \"int\" }";

    /// `MANIFEST` as a process plugin with one product `p`: `head` its keys
    /// before `columns`.
    fn feature(head: &str, columns: &str) -> String {
        format!(
            "{MANIFEST}\n[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\n{head}\ncolumns = [{columns}]\n"
        )
    }

    #[test]
    fn a_feature_product_parses_its_shape_store_model_words_and_column_facts() {
        let text = feature(
            "shape = \"values\"\nstore = true\nmodel = \"Gamma by open interest.\"\nwords = [{ name = \"dte\", type = \"int\", default = 45, min = 1, max = 730, doc = \"Longest expiry, in days.\" }]",
            &format!(
                "{TS}, {{ name = \"net\", type = \"float\", unit = \"usd\", estimated = true, doc = \"Net gamma.\" }}, {{ name = \"by\", type = \"list<int>\", unit = \"count\" }}"
            ),
        );
        let p = &Manifest::parse(&text).products[0];
        assert_eq!((p.shape, p.store), (Some(Shape::Values), true));
        assert_eq!(p.model.as_deref(), Some("Gamma by open interest."));
        assert_eq!(
            serde_json::to_value(&p.words).unwrap(),
            json!([{ "name": "dte", "type": "int", "default": 45, "min": 1, "max": 730, "doc": "Longest expiry, in days." }])
        );
        assert_eq!(
            p.columns[1],
            ColumnDecl {
                name: "net".into(),
                r#type: ColumnType::Float,
                nullable: false,
                unit: Some(Unit::Usd),
                estimated: true,
                fold: None,
                doc: Some("Net gamma.".into()),
            }
        );
        assert_eq!(p.columns[2].r#type, ColumnType::ListInt);
        for (list, r#type) in [
            ("list<float>", ColumnType::ListFloat),
            ("list<decimal>", ColumnType::ListDecimal),
        ] {
            let text = feature("", &format!("{{ name = \"a\", type = \"{list}\" }}"));
            assert_eq!(Manifest::parse(&text).products[0].columns[0].r#type, r#type);
        }
        assert_eq!(
            serde_json::to_value(&Manifest::parse(&format!("{MANIFEST}\n{LEVELS}")).products[0])
                .unwrap()["columns"][0],
            json!({ "name": "ts_utc", "type": "int", "nullable": false }),
            "a column without the new keys serializes as before"
        );
        for (head, columns, why) in [
            ("shape = \"lines\"", TS, "unknown variant `lines`"),
            (
                "",
                "{ name = \"a\", type = \"int\", unit = \"yen\" }",
                "unknown variant `yen`",
            ),
            (
                "words = [{ name = \"n\", type = \"long\", default = 1 }]",
                TS,
                "unknown variant `long`",
            ),
        ] {
            refused(&feature(head, columns), why);
        }
    }

    #[test]
    fn store_is_a_feature_products() {
        refused(
            &feature("store = true", TS),
            "product p: store records a feature product's rows: declare its shape",
        );
    }

    #[test]
    fn a_model_is_1_to_1000_characters() {
        let why = "product p: model is 1 to 1,000 characters";
        refused(&feature("model = \"\"", TS), why);
        refused(
            &feature(&format!("model = \"{}\"", "é".repeat(1_001)), TS),
            why,
        );
        let longest = feature(&format!("model = \"{}\"", "é".repeat(1_000)), TS);
        assert!(Manifest::try_parse(&longest).is_ok());
    }

    #[test]
    fn an_estimated_column_needs_the_products_model() {
        refused(
            &feature("", "{ name = \"net\", type = \"float\", estimated = true }"),
            "product p: column net is estimated, so the product declares model: one sentence of how it is computed",
        );
    }

    #[test]
    fn a_unit_is_a_numeric_or_list_columns() {
        for r#type in ["string", "bool", "date"] {
            refused(
                &feature(
                    "",
                    &format!("{{ name = \"a\", type = \"{type}\", unit = \"price\" }}"),
                ),
                &format!(
                    "product p: column a is {type}, so it takes no unit: a unit is an int, float, decimal or list column's"
                ),
            );
        }
    }

    #[test]
    fn a_fold_is_a_cells_numeric_or_list_columns() {
        let cells = |columns: &str| {
            feature(
                "shape = \"cells\"",
                &format!(
                    "{TS}, {{ name = \"span_ms\", type = \"int\" }}, {{ name = \"price\", type = \"list<decimal>\" }}, {{ name = \"value\", type = \"list<float>\", fold = \"sum\" }}{columns}"
                ),
            )
        };
        let m = Manifest::parse(&cells(
            ", { name = \"gap\", type = \"int\", fold = \"sum\" }, { name = \"n\", type = \"list<int>\", fold = \"sum\" }, { name = \"x\", type = \"float\" }",
        ));
        let folds: Vec<_> = m.products[0].columns.iter().map(|c| c.fold).collect();
        let sum = Some(ColumnFold::Sum);
        assert_eq!(folds, [None, None, None, sum, sum, sum, None]);
        let why = |name: &str| {
            format!(
                "product p: column {name} takes no fold: a fold is a cells product's int, float or list column's, other than ts_utc, ts_ms, span_ms, step and price"
            )
        };
        for (column, name) in [
            ("{ name = \"s\", type = \"string\", fold = \"sum\" }", "s"),
            ("{ name = \"d\", type = \"decimal\", fold = \"sum\" }", "d"),
            ("{ name = \"b\", type = \"bool\", fold = \"sum\" }", "b"),
            (
                "{ name = \"step\", type = \"float\", fold = \"sum\" }",
                "step",
            ),
            (
                "{ name = \"ts_ms\", type = \"int\", fold = \"sum\" }",
                "ts_ms",
            ),
        ] {
            refused(&cells(&format!(", {column}")), &why(name));
        }
        let stamped = |name: &str| {
            let column = |n: &str, t: &str| {
                let fold = if n == name { ", fold = \"sum\"" } else { "" };
                format!("{{ name = \"{n}\", type = \"{t}\"{fold} }}")
            };
            [
                column("ts_utc", "int"),
                column("span_ms", "int"),
                column("price", "list<decimal>"),
                column("value", "list<float>"),
            ]
            .join(", ")
        };
        for name in ["ts_utc", "span_ms", "price"] {
            refused(&feature("shape = \"cells\"", &stamped(name)), &why(name));
        }
        let values = feature(
            "shape = \"values\"",
            &format!("{TS}, {{ name = \"v\", type = \"float\", fold = \"sum\" }}"),
        );
        refused(&values, &why("v"));
        let unshaped = feature("", "{ name = \"v\", type = \"float\", fold = \"sum\" }");
        refused(&unshaped, &why("v"));
    }

    #[test]
    fn a_words_name_is_lettered_and_none_the_kernel_reads() {
        refused(
            &feature(
                "words = [{ name = \"day1\", type = \"int\", default = 1 }]",
                TS,
            ),
            "product p: word `day1` is not ^[a-z_]+$",
        );
        for w in READ_WORDS {
            refused(
                &feature(
                    &format!("words = [{{ name = \"{w}\", type = \"bool\", default = true }}]"),
                    TS,
                ),
                &format!(
                    "product p: `{w}` is a word the kernel reads on a product's read: name the word otherwise"
                ),
            );
        }
    }

    #[test]
    fn a_words_default_is_of_its_type() {
        for (r#type, default, a) in [
            ("int", "1.5", "an int"),
            ("float", "\"1\"", "a float"),
            ("bool", "1", "a bool"),
            ("string", "false", "a string"),
        ] {
            let value: Value = serde_json::from_str(default).unwrap();
            refused(
                &feature(
                    &format!(
                        "words = [{{ name = \"w\", type = \"{type}\", default = {default} }}]"
                    ),
                    TS,
                ),
                &format!("product p: word w: default {value} is not {a}"),
            );
        }
        let float = feature(
            "words = [{ name = \"w\", type = \"float\", default = 1 }]",
            TS,
        );
        assert!(Manifest::try_parse(&float).is_ok(), "an integer is a float");
    }

    #[test]
    fn min_and_max_bound_a_numeric_word_around_its_default() {
        refused(
            &feature(
                "words = [{ name = \"w\", type = \"string\", default = \"a\", min = 1 }]",
                TS,
            ),
            "product p: word w: min and max bound an int or float word alone",
        );
        let why = "product p: word w: default 5 is outside min to max";
        refused(
            &feature(
                "words = [{ name = \"w\", type = \"int\", default = 5, min = 6 }]",
                TS,
            ),
            why,
        );
        refused(
            &feature(
                "words = [{ name = \"w\", type = \"int\", default = 5, max = 4.5 }]",
                TS,
            ),
            why,
        );
        let edges = feature(
            "words = [{ name = \"w\", type = \"int\", default = 5, min = 5, max = 5 }]",
            TS,
        );
        assert!(Manifest::try_parse(&edges).is_ok());
    }

    fn lens(word: &str) -> String {
        feature(&format!("words = [{{ name = \"lens\", {word} }}]"), TS)
    }

    #[test]
    fn a_string_words_values_parse_and_hold_its_default() {
        let p = &Manifest::parse(&lens(
            "type = \"string\", default = \"gamma\", values = [\"gamma\", \"vanna\"]",
        ))
        .products[0];
        assert_eq!(
            p.words[0].values.as_deref(),
            Some(&["gamma".to_string(), "vanna".to_string()][..])
        );
    }

    #[test]
    fn values_are_a_string_words_alone() {
        refused(
            &lens("type = \"int\", default = 1, values = [\"1\"]"),
            "product p: word lens: values list a string word's choices alone",
        );
    }

    #[test]
    fn values_hold_1_to_32_strings() {
        let why = "product p: word lens: values holds 1 to 32 strings";
        refused(
            &lens("type = \"string\", default = \"a\", values = []"),
            why,
        );
        let many: Vec<String> = (0..33).map(|i| format!("\"v{i}\"")).collect();
        refused(
            &lens(&format!(
                "type = \"string\", default = \"v0\", values = [{}]",
                many.join(", ")
            )),
            why,
        );
        let most = many[..32].join(", ");
        let at_most = lens(&format!(
            "type = \"string\", default = \"v0\", values = [{most}]"
        ));
        assert!(Manifest::try_parse(&at_most).is_ok());
    }

    #[test]
    fn values_are_distinct() {
        refused(
            &lens("type = \"string\", default = \"a\", values = [\"a\", \"b\", \"a\"]"),
            "product p: word lens: values lists `a` twice",
        );
    }

    #[test]
    fn a_default_is_one_of_its_values() {
        refused(
            &lens("type = \"string\", default = \"rho\", values = [\"gamma\", \"vanna\"]"),
            "product p: word lens: default \"rho\" is not one of values",
        );
        refused(
            &layered(&layer(
                "hi.walls",
                "hi.levels",
                "taji.levels",
                "style = [{ name = \"tone\", type = \"string\", default = \"red\", values = [\"blue\"] }]\n",
            )),
            "[[ui.layers]] `hi.walls`: style word tone: default \"red\" is not one of values",
        );
    }

    #[test]
    fn a_product_leaves_the_kernels_columns_to_the_kernel() {
        for column in KERNELS {
            let why = format!(
                "product p: column {column} is the kernel's: it serves knowable_utc, recorded and version on every row, so drop it"
            );
            refused(
                &feature(
                    "shape = \"values\"",
                    &format!(
                        "{TS}, {{ name = \"{column}\", type = \"int\" }}, {{ name = \"v\", type = \"float\" }}"
                    ),
                ),
                &why,
            );
            refused(
                &format!(
                    "{MANIFEST}\n[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\ncolumns = [{{ name = \"{column}\", type = \"int\" }}]\n"
                ),
                &why,
            );
        }
    }

    #[test]
    fn a_feature_product_declares_ts_utc() {
        let why = "product p: a marks product declares ts_utc, a non-nullable int column of epoch seconds";
        let marks =
            "{ name = \"price\", type = \"decimal\" }, { name = \"size\", type = \"float\" }";
        for ts in [
            "",
            "{ name = \"ts_utc\", type = \"int\", nullable = true }, ",
            "{ name = \"ts_utc\", type = \"float\" }, ",
        ] {
            refused(&feature("shape = \"marks\"", &format!("{ts}{marks}")), why);
        }
    }

    #[test]
    fn ts_ms_is_a_non_nullable_int_on_cells_and_marks() {
        let marks = format!(
            "{TS}, {{ name = \"price\", type = \"decimal\" }}, {{ name = \"size\", type = \"float\" }}"
        );
        assert!(
            Manifest::try_parse(&feature(
                "shape = \"marks\"",
                &format!("{marks}, {{ name = \"ts_ms\", type = \"int\" }}")
            ))
            .is_ok()
        );
        refused(
            &feature(
                "shape = \"values\"",
                &format!("{TS}, {{ name = \"ts_ms\", type = \"int\" }}"),
            ),
            "product p: ts_ms is a cells or marks product's, not a values product's",
        );
        refused(
            &feature(
                "shape = \"marks\"",
                &format!("{marks}, {{ name = \"ts_ms\", type = \"int\", nullable = true }}"),
            ),
            "product p: ts_ms is a non-nullable int column of epoch milliseconds",
        );
    }

    #[test]
    fn a_values_product_declares_a_number_besides_ts_utc() {
        refused(
            &feature(
                "shape = \"values\"",
                &format!("{TS}, {{ name = \"note\", type = \"string\" }}"),
            ),
            "product p: a values product declares a numeric column besides ts_utc",
        );
        assert!(
            Manifest::try_parse(&feature(
                "shape = \"values\"",
                &format!("{TS}, {{ name = \"v\", type = \"decimal\" }}")
            ))
            .is_ok()
        );
    }

    #[test]
    fn a_profile_cells_or_marks_product_declares_its_columns() {
        let price = "{ name = \"price\", type = \"list<decimal>\" }";
        let value = "{ name = \"value\", type = \"list<float>\" }";
        let span = "{ name = \"span_ms\", type = \"int\" }";
        for (shape, columns, why) in [
            (
                "profile",
                format!("{TS}, {value}"),
                "a profile product declares price: list<decimal>",
            ),
            (
                "profile",
                format!("{TS}, {price}, {{ name = \"value\", type = \"float\" }}"),
                "a profile product declares value: list<float>",
            ),
            (
                "cells",
                format!("{TS}, {price}, {value}"),
                "a cells product declares span_ms: int",
            ),
            (
                "cells",
                format!("{TS}, {span}, {value}"),
                "a cells product declares price: list<decimal>",
            ),
            (
                "marks",
                format!("{TS}, {{ name = \"size\", type = \"float\" }}"),
                "a marks product declares price: decimal",
            ),
            (
                "marks",
                format!("{TS}, {{ name = \"price\", type = \"decimal\" }}"),
                "a marks product declares size: float",
            ),
        ] {
            refused(
                &feature(&format!("shape = \"{shape}\""), &columns),
                &format!("product p: {why}"),
            );
        }
        for (shape, columns) in [
            ("profile", format!("{TS}, {price}, {value}")),
            ("cells", format!("{TS}, {span}, {price}, {value}")),
        ] {
            assert!(
                Manifest::try_parse(&feature(&format!("shape = \"{shape}\""), &columns)).is_ok(),
                "{shape}"
            );
        }
    }

    /// `windowed` with a `values` product `levels`, a `marks` product
    /// `prints`, an unshaped `raw`, and `layer` after them.
    fn layered(layer: &str) -> String {
        windowed(&format!(
            "[process]\nrun = [\"toy\"]\n\n[[products]]\nname = \"levels\"\ndescription = \"L.\"\nshape = \"values\"\ncolumns = [{TS}, {{ name = \"net\", type = \"float\" }}]\n\n[[products]]\nname = \"prints\"\ndescription = \"P.\"\nshape = \"marks\"\ncolumns = [{TS}, {{ name = \"price\", type = \"decimal\" }}, {{ name = \"size\", type = \"float\" }}]\n\n[[products]]\nname = \"raw\"\ndescription = \"R.\"\ncolumns = [{TS}]\n\n{layer}"
        ))
    }

    fn layer(id: &str, product: &str, renderer: &str, more: &str) -> String {
        format!(
            "[[ui.layers]]\nid = \"{id}\"\nlabel = \"Walls\"\nproduct = \"{product}\"\nrenderer = \"{renderer}\"\n{more}"
        )
    }

    #[test]
    fn a_layer_parses_its_keys_and_sits_above_by_default() {
        let full = layer(
            "hi.walls",
            "hi.levels",
            "ui/walls.js",
            "shader = \"ui/walls.wgsl\"\nslot = \"behind\"\nstyle = [{ name = \"opacity\", type = \"float\", default = 0.8, min = 0, max = 1 }]\n",
        );
        let ui = Manifest::parse(&layered(&full)).ui.unwrap();
        assert_eq!(
            ui.layers,
            [UiLayer {
                id: "hi.walls".into(),
                label: "Walls".into(),
                product: "hi.levels".into(),
                renderer: "ui/walls.js".into(),
                shader: Some("ui/walls.wgsl".into()),
                slot: LayerSlot::Behind,
                style: vec![Word {
                    name: "opacity".into(),
                    r#type: WordType::Float,
                    default: json!(0.8),
                    min: Some(0.into()),
                    max: Some(1.into()),
                    values: None,
                    doc: None,
                }],
            }]
        );
        let json = serde_json::to_value(&ui).unwrap();
        assert_eq!(serde_json::from_value::<UiDecl>(json).unwrap(), ui);
        let bare = layer("hi.bubbles", "hi.prints", "ui/bubbles.js", "");
        let ui = Manifest::parse(&layered(&bare)).ui.unwrap();
        assert_eq!((ui.layers[0].slot, ui.panes.len()), (LayerSlot::Above, 0));
        refused(
            &layered(&layer(
                "hi.walls",
                "hi.levels",
                "taji.levels",
                "slot = \"under\"\n",
            )),
            "unknown variant `under`",
        );
    }

    #[test]
    fn a_layers_id_and_label_are_held_as_every_ui_rows() {
        refused(
            &layered(&layer("other.walls", "hi.levels", "taji.levels", "")),
            "[[ui.layers]] `id` `other.walls` is not `hi.<word>`, <word> ^[a-z0-9_]+$",
        );
        refused(
            &layered(
                &layer("hi.walls", "hi.levels", "taji.levels", "")
                    .replace("Walls", &"x".repeat(41)),
            ),
            "[[ui.layers]] `hi.walls`: `label` is over 40 characters",
        );
        let nine: String = (0..9)
            .map(|i| layer(&format!("hi.l{i}"), "hi.levels", "taji.levels", ""))
            .collect();
        refused(&layered(&nine), "[[ui.layers]]: 9 rows; at most 8");
    }

    #[test]
    fn a_layer_draws_one_of_its_own_shaped_products() {
        for product in ["hi.raw", "hi.none", "other.levels"] {
            refused(
                &layered(&layer("hi.walls", product, "taji.levels", "")),
                &format!(
                    "[[ui.layers]] `hi.walls`: product `{product}` is none of its own: name a [[products]] row with a shape, as `hi.<name>`"
                ),
            );
        }
    }

    #[test]
    fn a_layers_renderer_fits_its_products_shape() {
        refused(
            &layered(&layer("hi.walls", "hi.levels", "taji.bubbles", "")),
            "[[ui.layers]] `hi.walls`: renderer `taji.bubbles` does not draw a values product: use taji.levels or ui/<name>.js",
        );
        refused(
            &layered(&layer("hi.dots", "hi.prints", "ui/dots.ts", "")),
            "[[ui.layers]] `hi.dots`: renderer `ui/dots.ts` does not draw a marks product: use taji.bubbles or ui/<name>.js",
        );
    }

    #[test]
    fn a_layers_shader_is_a_wgsl_file_of_its_package() {
        refused(
            &layered(&layer(
                "hi.walls",
                "hi.levels",
                "taji.levels",
                "shader = \"walls.wgsl\"\n",
            )),
            "[[ui.layers]] `hi.walls`: `shader` `walls.wgsl` is not ^ui/[a-z0-9_-]+\\.wgsl$",
        );
    }

    #[test]
    fn a_shader_does_not_recolour_taji_levels() {
        refused(
            &layered(&layer(
                "hi.walls",
                "hi.levels",
                "taji.levels",
                "shader = \"ui/walls.wgsl\"\n",
            )),
            "[[ui.layers]] `hi.walls`: taji.levels draws lines, which a shader does not recolour: drop `shader`",
        );
    }

    #[test]
    fn a_shader_does_not_recolour_the_raster_or_the_circles() {
        let cells = format!(
            "[[products]]\nname = \"book\"\ndescription = \"B.\"\nshape = \"cells\"\ncolumns = [{TS}, {{ name = \"span_ms\", type = \"int\" }}, {{ name = \"price\", type = \"list<decimal>\" }}, {{ name = \"value\", type = \"list<float>\" }}]\n\n"
        );
        for (product, renderer) in [
            ("hi.book", "taji.heatmap"),
            ("hi.book", "taji.footprint"),
            ("hi.prints", "taji.bubbles"),
        ] {
            let text = layered(&layer(
                "hi.walls",
                product,
                renderer,
                "shader = \"ui/walls.wgsl\"\n",
            ));
            refused(
                &text.replace("[[ui.layers]]", &format!("{cells}[[ui.layers]]")),
                &format!("[[ui.layers]] `hi.walls`: {renderer} ships no shader: drop `shader`"),
            );
        }
    }

    #[test]
    fn a_product_leaves_forming_to_the_kernel() {
        refused(
            &feature(
                "shape = \"values\"",
                &format!(
                    "{TS}, {{ name = \"forming\", type = \"bool\" }}, {{ name = \"v\", type = \"float\" }}"
                ),
            ),
            "product p: column forming is the kernel's: an `every` read adds it to each row, so drop it",
        );
    }

    #[test]
    fn a_layers_style_is_held_to_a_words_rules() {
        refused(
            &layered(&layer(
                "hi.walls",
                "hi.levels",
                "taji.levels",
                "style = [{ name = \"opacity\", type = \"float\", default = 2, max = 1 }]\n",
            )),
            "[[ui.layers]] `hi.walls`: style word opacity: default 2 is outside min to max",
        );
        // A style word travels to the window, never on a read.
        Manifest::try_parse(&layered(&layer(
            "hi.walls",
            "hi.levels",
            "taji.levels",
            "style = [{ name = \"limit\", type = \"float\", default = 0.5 }]\n",
        )))
        .expect("a style word the kernel reads on a product's read");
    }

    #[test]
    fn sign_in_is_refused_off_its_rules() {
        const HEAD: &str = "[process]\nrun = [\"hi\"]\n\n[[sources]]\nid = \"hi\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\n";
        const KEY: &str = "kind = \"key\"\nhosts = [\"api.example.com\", \"127.0.0.1:9000\"]\n";
        const OAUTH: &str = "kind = \"oauth\"\nhosts = [\"api.example.com\"]\nauthorize = \"https://example.com/authorize\"\ntoken = \"https://api.example.com/v1/oauth/token\"\ncallback = \"https://127.0.0.1:8182/cb\"\nclient_auth = \"basic\"\nresource = \"https://api.example.com/mcp\"\nseal = [{ url = \"https://api.example.com/v1/oauth/token\", fields = [\"/access_token\", \"/refresh_token\"] }]\n";
        let with = |table: &str| format!("{MANIFEST}\n{HEAD}{table}");
        let key = Manifest::parse(&with(&format!(
            "{KEY}posts = [\"http://127.0.0.1:9000/v1/orders\"]\n"
        )));
        let sign_in = key.sign_in.unwrap();
        assert_eq!(sign_in.kind.fields(), ["key"]);
        assert_eq!(sign_in.posts, ["http://127.0.0.1:9000/v1/orders"]);
        let oauth = Manifest::parse(&with(OAUTH)).sign_in.unwrap();
        assert_eq!(
            (oauth.client_auth, oauth.seal[0].fields.len(), oauth.pkce),
            (Some(ClientAuth::Basic), 2, false)
        );
        assert_eq!(
            oauth.resource.as_deref(),
            Some("https://api.example.com/mcp")
        );
        assert!(Manifest::parse(MANIFEST).sign_in.is_none());
        let other = with(KEY).replace("[[sources]]\nid = \"hi\"", "[[sources]]\nid = \"toy\"");
        let compiled = format!("{MANIFEST}\n[[sources]]\nid = \"hi\"\n\n[sign_in]\n{KEY}");
        for (text, why) in [
            (other, "sign_in: one source, named as the plugin"),
            (compiled, "sign_in: a [process] plugin's alone"),
            (
                with("kind = \"key\"\nhosts = [\"*.example.com\"]\n"),
                "sign_in: hosts takes no *.suffix",
            ),
            (
                with("kind = \"key\"\nhosts = []\n"),
                "sign_in: hosts takes one host or more",
            ),
            (
                with(&format!(
                    "{KEY}posts = [\"https://other.example.com/v1\"]\n"
                )),
                "sign_in: https://other.example.com/v1's host is not in hosts",
            ),
            (
                with(&format!("{KEY}posts = [\"http://api.example.com/v1\"]\n")),
                "sign_in: http://api.example.com/v1's host is not in hosts",
            ),
            (
                with(&format!("{KEY}posts = [\"https://127.0.0.1:9000/v1\"]\n")),
                "sign_in: https://127.0.0.1:9000/v1's host is not in hosts",
            ),
            (
                with(&OAUTH.replace("callback = \"https://127.0.0.1:8182/cb\"\n", "")),
                "sign_in: oauth needs authorize, token, callback and client_auth",
            ),
            (
                with(&OAUTH.replace(
                    "seal = [{ url = \"https://api.example.com/v1/oauth/token\"",
                    "seal = [{ url = \"https://api.example.com/v1/other\"",
                )),
                "sign_in: token is a seal url",
            ),
            (
                with(&OAUTH.replace("https://127.0.0.1:8182/cb", "http://127.0.0.1:8182/cb")),
                "sign_in: a callback is http://localhost or https://127.0.0.1",
            ),
            (
                with(&OAUTH.replace("https://127.0.0.1:8182/cb", "https://localhost/cb")),
                "sign_in: a callback is http://localhost or https://127.0.0.1",
            ),
            (
                with(&OAUTH.replace(
                    "api.example.com/v1/oauth/token",
                    "auth.example.com/v1/oauth/token",
                )),
                "sign_in: https://auth.example.com/v1/oauth/token's host is not in hosts",
            ),
            (
                with("kind = \"key\"\nhosts = [\"api.example.com\", \"10.0.0.5:9000\"]\n"),
                "sign_in: 10.0.0.5:9000: plain http and ws reach a loopback address alone",
            ),
            (
                with(&OAUTH.replace(
                    "https://example.com/authorize",
                    "http://example.com/authorize",
                )),
                "sign_in: authorize is https://, with no user@",
            ),
            (
                with(&OAUTH.replace(
                    "https://example.com/authorize",
                    "https://api.example.com@example.com/authorize",
                )),
                "sign_in: authorize is https://, with no user@",
            ),
            (
                with(&format!("{KEY}secret = \"x\"\n")),
                "unknown field `secret`",
            ),
        ] {
            refused(&text, why);
        }
    }

    #[test]
    fn a_seal_may_not_replace_a_typed_field() {
        const HEAD: &str = "[process]\nrun = [\"hi\"]\n\n[[sources]]\nid = \"hi\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\n";
        let key = |pointer: &str| {
            format!(
                "{MANIFEST}\n{HEAD}kind = \"key\"\nhosts = [\"api.example.com\"]\nseal = [{{ url = \"https://api.example.com/v1/login\", fields = [\"{pointer}\"] }}]\n"
            )
        };
        let oauth = |pointer: &str| {
            format!(
                "{MANIFEST}\n{HEAD}kind = \"oauth\"\nhosts = [\"api.example.com\"]\nauthorize = \"https://example.com/authorize\"\ntoken = \"https://api.example.com/v1/oauth/token\"\ncallback = \"https://127.0.0.1:8182/cb\"\nclient_auth = \"basic\"\nseal = [{{ url = \"https://api.example.com/v1/oauth/token\", fields = [\"/access_token\", \"{pointer}\"] }}]\n"
            )
        };
        for ok in ["/token", "/data/keys", "/refresh_token"] {
            assert!(Manifest::try_parse(&key(ok)).is_ok(), "{ok}");
        }
        for ok in ["/refresh_token", "/data/client_ids"] {
            assert!(Manifest::try_parse(&oauth(ok)).is_ok(), "{ok}");
        }
        for pointer in ["/key", "/data/key"] {
            refused(&key(pointer), "sign_in: a seal may not replace key");
        }
        for (field, pointer) in [
            ("client_id", "/client_id"),
            ("client_secret", "/a/client_secret"),
        ] {
            refused(
                &oauth(pointer),
                &format!("sign_in: a seal may not replace {field}"),
            );
        }
    }

    #[test]
    fn a_later_manifest_is_refused_by_its_range() {
        let asks =
            |range: &str| format!("taji = \"{range}\"\n{MANIFEST}\n[future]\nkind = \"new\"\n");
        refused(
            &asks(">=9.0"),
            &format!("asks for taji `>=9.0`; this kernel speaks {API}"),
        );
        let err = Manifest::try_parse(&asks(">=9.0")).unwrap_err();
        assert!(!err.contains("unknown field"), "{err}");
        refused(&asks(">=0.1, <0.2"), "unknown field `future`");
        refused(&format!("{MANIFEST}\n[future]\n"), "unknown field `future`");
    }

    #[test]
    fn a_tool_is_named_for_its_plugin() {
        let process = |id: &str, name: &str| {
            MANIFEST
                .replace("id = \"hi\"", &format!("id = \"{id}\""))
                .replace("name = \"hi_wave\"", &format!("name = \"{name}\""))
                + "\n[process]\nrun = [\"hi\"]\n"
        };
        for (id, name) in [("hi", "hi_wave"), ("toy-feed", "toy_feed_levels")] {
            assert_eq!(
                Manifest::parse(&process(id, name)).verbs[0].name.as_deref(),
                Some(name)
            );
        }
        for (id, name) in [
            ("hi", "wave"),
            ("hi", "hi"),
            ("hi", "hix_wave"),
            ("toy-feed", "toy_levels"),
        ] {
            refused(
                &process(id, name),
                &format!(
                    "`name` `{name}` must start with `{}_`, its plugin id with hyphens as underscores",
                    id.replace('-', "_")
                ),
            );
        }
        let compiled = MANIFEST.replace("name = \"hi_wave\"", "name = \"wave\"");
        assert!(
            Manifest::try_parse(&compiled).is_ok(),
            "a compiled-in plugin's tool names are its code's"
        );
    }

    #[test]
    fn a_source_row_is_refused_off_its_rules() {
        const PROCESS: &str = "[process]\nrun = [\"toy\"]\n";
        const READ: &str =
            "reads = [{ class = \"index\", product = \"index_daily\", span = \"history\" }]";
        let with = |tail: &str| format!("{MANIFEST}\n{tail}");
        let m = Manifest::parse(&with(&format!(
            "{PROCESS}[[sources]]\nid = \"toy\"\n{READ}\npermits = 2\n"
        )));
        assert_eq!(
            m.sources,
            [SourceDecl {
                id: "toy".into(),
                reads: Some(vec![SourceRead {
                    class: "index".into(),
                    product: "index_daily".into(),
                    span: "history".into(),
                    capacity: None,
                    delay_s: None,
                }]),
                permits: Some(2),
                bars: None,
            }]
        );
        assert_eq!(
            Manifest::parse(&with("[[sources]]\nid = \"toy\"\n")).sources[0].reads,
            None
        );
        let live = Manifest::parse(&with(&format!(
            "{PROCESS}[[sources]]\nid = \"toy\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0, capacity = 5 }}]\n"
        )));
        assert_eq!(live.sources[0].reads.as_ref().unwrap()[0].capacity, Some(5));
        assert_eq!(live.sources[0].reads.as_ref().unwrap()[0].delay_s, Some(0));
        for (tail, why) in [
            (
                format!("[[sources]]\nid = \"toy\"\n{READ}\n"),
                "source toy: a compiled-in source's facts are its code's; [[sources]] holds id alone",
            ),
            (
                "[[sources]]\nid = \"toy\"\npermits = 2\n".into(),
                "source toy: a compiled-in source's facts are its code's; [[sources]] holds id alone",
            ),
            (
                format!("{PROCESS}[[sources]]\nid = \"toy\"\n"),
                "source toy: a process source declares its reads",
            ),
            (
                "[[sources]]\nid = \"toy\"\n[[sources]]\nid = \"toy\"\n".into(),
                "source toy: declared twice",
            ),
            (
                format!("{PROCESS}[[sources]]\nid = \"toy\"\n{READ}\npermits = 65\n"),
                "source toy: permits 2 to 64",
            ),
            (
                format!("{PROCESS}[[sources]]\nid = \"toy\"\n{READ}\npermits = 0\n"),
                "source toy: permits 2 to 64",
            ),
            (
                format!("{PROCESS}[[sources]]\nid = \"toy\"\n{READ}\npermits = 1\n"),
                "source toy: permits 2 to 64",
            ),
            (
                format!(
                    "{PROCESS}[[sources]]\nid = \"toy\"\nreads = [{{ class = \"index\", product = \"trades\", span = \"history\", capacity = 5 }}]\n"
                ),
                "source toy: capacity is a live read's",
            ),
            (
                format!(
                    "{PROCESS}[[sources]]\nid = \"toy\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\" }}]\n"
                ),
                "source toy: a live read states delay_s",
            ),
            (
                format!(
                    "{PROCESS}[[sources]]\nid = \"toy\"\nreads = [{{ class = \"option\", product = \"chains\", span = \"history\", delay_s = 0 }}]\n"
                ),
                "source toy: delay_s is a live read's",
            ),
            (
                "[[sources]]\nid = \"toy\"\nreads = []\n".into(),
                "source toy: a compiled-in source's facts are its code's; [[sources]] holds id alone",
            ),
            (
                "[[sources]]\nid = \"-toy\"\n".into(),
                "[[sources]] `id` `-toy` is not ^[a-z0-9][a-z0-9-]{0,63}$",
            ),
        ] {
            refused(&with(&tail), why);
        }
    }

    #[test]
    fn a_read_row_lists_classes_and_products() {
        const HEAD: &str = "[process]\nrun = [\"toy\"]\n[[sources]]\nid = \"toy\"\n";
        let with = |reads: &str| format!("{MANIFEST}\n{HEAD}reads = [{reads}]\n");
        let row = |class: &str, product: &str| {
            format!("{{ class = {class}, product = {product}, span = \"live\", delay_s = 0 }}")
        };
        let rows = [
            ("equity", "quotes"),
            ("equity", "trades"),
            ("crypto", "quotes"),
            ("crypto", "trades"),
        ]
        .map(|(c, p)| row(&format!("\"{c}\""), &format!("\"{p}\"")))
        .join(", ");
        assert_eq!(
            Manifest::parse(&with(&row(
                "[\"equity\", \"crypto\"]",
                "[\"quotes\", \"trades\"]"
            )))
            .sources,
            Manifest::parse(&with(&rows)).sources
        );
        refused(
            &with(&row("[]", "\"quotes\"")),
            "source toy: a read's class list is empty",
        );
        refused(
            &with(&row("\"equity\"", "[\"quotes\", \"quotes\"]")),
            "source toy: a read's product lists `quotes` twice",
        );
    }

    #[test]
    fn a_declared_source_is_registered() {
        let m = Manifest::parse(&format!("{MANIFEST}\n[[sources]]\nid = \"toy\"\n"));
        assert_eq!(
            built().agrees(&m).unwrap_err(),
            "plugin hi: it registers sources {} and declares {\"toy\"}"
        );
    }

    #[cfg(feature = "vendor")]
    #[test]
    fn a_registered_source_is_declared() {
        use vendor::{Facts, Plan, Seated, Source, Unit, VendorError};

        static TOY: Facts = Facts {
            id: "toy",
            ..Facts::NONE
        };
        struct Toy;
        #[async_trait]
        impl Source for Toy {
            fn facts(&self) -> &'static Facts {
                &TOY
            }
            fn seat(&self, _: &Cx) -> Option<Seated> {
                None
            }
            async fn probe(&self, _: &Cx) -> Option<Plan> {
                None
            }
            async fn read(&self, _: &Cx, _: &Unit) -> Result<Value, VendorError> {
                Ok(Value::Null)
            }
        }
        let mut b = built();
        b.source(|| Toy);
        assert_eq!(
            b.agrees(&Manifest::parse(MANIFEST)).unwrap_err(),
            "plugin hi: it registers sources {\"toy\"} and declares {}"
        );
        b.agrees(&Manifest::parse(&format!(
            "{MANIFEST}\n[[sources]]\nid = \"toy\"\n"
        )))
        .unwrap();
    }

    #[test]
    fn a_line_is_a_declared_nodes() {
        let m = Manifest::parse(MANIFEST);
        let mut b = built();
        b.line("hi", |_| Some("2 waves".into()));
        b.agrees(&m).unwrap();
        b.line("hi", |_| None);
        assert_eq!(
            b.agrees(&m).unwrap_err(),
            "plugin `hi` registers `hi` twice with Build::line"
        );
        let mut b = built();
        b.line("bye", |_| None);
        assert_eq!(
            b.agrees(&m).unwrap_err(),
            "plugin `hi` registers `bye` with Build::line, but no [[kernel.nodes]] in its taji-plugin.toml declares it"
        );
    }

    #[test]
    fn a_held_verb_says_so_and_an_unheld_one_says_nothing() {
        let m = Manifest::try_parse(&MANIFEST.replace(
            "schema = { type = \"object\", properties = {} }",
            "schema = { type = \"object\", properties = {} }\nheld = true",
        ))
        .unwrap();
        assert!(m.verbs[0].held);
        assert_eq!(serde_json::to_value(&m.verbs[0]).unwrap()["held"], true);
        let m = Manifest::parse(MANIFEST);
        assert!(!m.verbs[0].held);
        assert!(
            serde_json::to_value(&m.verbs[0])
                .unwrap()
                .get("held")
                .is_none()
        );
    }

    #[test]
    fn the_native_door_is_the_kernels_alone() {
        assert!(Build::new(Post::new(|_| {})).native().is_none());
        let b = Build::with_native(Post::new(|_| {}), Arc::new(7_u32));
        assert_eq!(
            b.native().and_then(|n| n.downcast::<u32>().ok()).as_deref(),
            Some(&7)
        );
    }

    #[test]
    fn a_worker_and_a_cx_post_through_the_plugins_door() {
        let (tx, rx) = std::sync::mpsc::channel();
        let post = Post::new(move |e| tx.send(e).unwrap());
        let mut b = Build::new(post.clone());
        b.worker(|post| std::thread::spawn(move || post.post(1_u8)));
        b.workers.pop().unwrap().join().unwrap();
        let cx = Cx::new("hi", post);
        cx.post("two");
        assert_eq!(cx.id(), "hi");
        assert!(rx.recv().unwrap().is::<u8>());
        assert!(rx.recv().unwrap().is::<&str>());
    }
}
