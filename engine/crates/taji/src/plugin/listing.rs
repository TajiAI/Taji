//! The row of `GET /read/plugins` and its parts.

use schemars::{JsonSchema, Schema};
use serde::Serialize;
use taji_plugin::{Answers, ColumnDecl, Scope, Shape, UiItem, UiLayer, VerbDecl, Word};

use super::readiness::Readiness;

/// How a plugin came to be seated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginSource {
    /// Added by this build.
    #[default]
    Build,
    /// A `TAJI_PLUGINS` one.
    Dev,
    /// Installed from the registry.
    Installed,
}

/// What a plugin is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// It registers an execution arm.
    Venue,
    /// Any other.
    Data,
}

/// The keys of a plugin's row its entry settles: how it came, whose it is,
/// and the sandbox its process runs in.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    pub source: PluginSource,
    pub publisher: Option<String>,
    pub sandbox: Option<String>,
}

/// Every plugin, seated or refused, in the build's board order.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Plugins(pub Vec<Plugin>);

/// A plugin (`crate::plugin`, the registry of the one seam), seated or
/// refused.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Plugin {
    /// Its manifest's id.
    pub id: String,
    /// Its manifest's name.
    pub name: String,
    /// Its manifest's version.
    pub version: String,
    /// Whether its data costs nothing.
    pub free: bool,
    /// Its vendor's terms, where its manifest states them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub terms: Option<String>,
    pub kind: PluginKind,
    /// Its logo; `null` without one.
    pub mark: Option<PluginMark>,
    pub source: PluginSource,
    /// Who published it, on an installed one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub publisher: Option<String>,
    /// The sandbox its process runs in, on a process plugin.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub sandbox: Option<String>,
    /// Read per request.
    pub enabled: bool,
    /// Why it is not enabled; `null` while it is.
    pub reason: Option<String>,
    /// The paths it claims.
    pub claims: Vec<String>,
    pub verbs: Vec<PluginVerb>,
    /// The paths of its nodes.
    pub nodes: Vec<String>,
    /// Its skill fragments.
    pub skill: Vec<String>,
    /// The names of its indicators.
    pub indicators: Vec<String>,
    /// A process plugin's own data products.
    pub products: Vec<PluginProduct>,
    /// Its `[[ui.layers]]`: chart layers, each a definition `add_indicator`
    /// takes.
    pub layers: Vec<PluginLayer>,
    /// Present where its manifest declares `[ui]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "PluginUi")]
    pub ui: Option<PluginUi>,
}

/// A `[[ui.layers]]` row as declared, and what it needs on each class.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginLayer {
    #[serde(flatten)]
    pub decl: UiLayer,
    /// One entry per class its product is read on, `missing` what no linked, on provider serves there; a class absent, not for it.
    pub readiness: Vec<Readiness>,
}

/// A plugin's logo.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginMark {
    /// Its `GET /plugin/<id>/mark` path, the declared image: no token, and on
    /// the phone's door its session's frame key.
    pub src: String,
    /// A scale that sits it level with the others; `null` for none.
    pub optical: Option<serde_json::Number>,
}

/// A route a plugin adds.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginVerb {
    /// Its segments under the plugin's claims; `{name}` binds one.
    pub route: String,
    /// The tool the bridge derives; absent, a route with no agent tool.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// What it does, as its manifest says.
    pub description: String,
    /// The JSON Schema of its body.
    pub schema: Schema,
    /// `direct` its 200 holds the answer; `changes` a 202 names the node whose `changed` frame carries it.
    pub answers: Answers,
    /// Waits out a trading boot in flight before it runs; present only when true.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// The tokens that may call it.
    pub scopes: Vec<Scope>,
}

impl From<&VerbDecl> for PluginVerb {
    fn from(decl: &VerbDecl) -> Self {
        Self {
            route: decl.route.clone(),
            name: decl.name.clone(),
            description: decl.description.clone(),
            schema: Schema::try_from(decl.schema.clone())
                .expect("a manifest's schema is an object"),
            answers: decl.answers,
            held: decl.held,
            scopes: decl.scopes.clone(),
        }
    }
}

/// A data product a process plugin adds, read as `GET /get/<id>.<name>`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginProduct {
    /// `<id>.<name>`.
    pub product: String,
    /// What its rows hold, as its manifest says.
    pub description: String,
    /// Present on a feature product: what one row is.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Shape")]
    pub shape: Option<Shape>,
    /// How its `estimated` columns are computed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub model: Option<String>,
    /// The query words it takes beyond `symbols`, `from`, `to`, `limit`, `provider`.
    pub words: Vec<Word>,
    /// The columns of its rows.
    pub columns: Vec<ColumnDecl>,
    /// The spans its sources read it at.
    pub spans: Vec<String>,
}

/// What a plugin's window half adds.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginUi {
    /// Its document's path.
    pub frame: String,
    /// Its manifest's name.
    pub name: String,
    /// Its `[[ui.panes]]`.
    pub panes: Vec<PluginPane>,
    /// Rows in a host menu.
    pub items: Vec<UiItem>,
    /// The products its frames may get and stream: its own, then its `[grants] reads`.
    pub reads: Vec<String>,
}

/// A pane kind of a plugin.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginPane {
    /// `<id>.<word>`.
    pub kind: String,
    /// The text the window shows for it.
    pub label: String,
    /// Its icon's `GET /plugin/<id>/ui/<file>` path; `null` for none, and on an offer.
    pub icon: Option<String>,
    /// One entry per class its `reads` routes' products are read on, `missing` what no linked, on provider serves there; a class absent, not for it.
    pub readiness: Vec<Readiness>,
}
