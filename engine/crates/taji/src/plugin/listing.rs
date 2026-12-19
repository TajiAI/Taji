//! The row of `GET /read/plugins` and its parts.

use rust_decimal::Decimal;
use schemars::{JsonSchema, Schema};
use serde::Serialize;
use taji_plugin::{Answers, ColumnDecl, Figures, Scope, Shape, UiItem, UiLayer, VerbDecl, Word};

use super::readiness::Readiness;

/// How a plugin came to be seated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginSource {
    /// Added by this build.
    #[default]
    Build,
    /// A `TAJI_PLUGINS` one: refused, its `reason` naming the package, where
    /// this Taji's package holds its id.
    Dev,
    /// Installed from the registry.
    Installed,
    /// Written on this machine, its versions numbered by the kernel.
    Written,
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
/// the sandbox its process runs in and, on a written one, its versions as
/// its seat left them.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    pub source: PluginSource,
    pub publisher: Option<String>,
    pub sandbox: Option<String>,
    pub written: Option<PluginWrittenRow>,
}

/// A written plugin's versions as its row lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PluginWrittenRow {
    /// The newest version; `null` for none.
    pub head: Option<u32>,
    /// The version seated; `null` for none.
    pub seated: Option<u32>,
    /// Whether each new head is seated.
    pub follow: bool,
    /// The seated version's `[grants.net] hosts` and `[sign_in] hosts`, sorted, each once; empty with none seated.
    pub hosts: Vec<String>,
    /// Those of `hosts` the version that last started before it did not reach, until the next seat; empty where none had started, or where its seat started nothing.
    pub added: Vec<String>,
    /// The Taji pane it was forked from, on a plugin a `write {from}` started from one; `null` on any other.
    pub upstream: Option<PluginUpstreamRow>,
}

/// The Taji pane a written plugin was forked from, as its newest version taken from it recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PluginUpstreamRow {
    /// The pane's core kind, `chain`.
    pub id: String,
    /// Its title, `Option chain`.
    pub title: String,
    /// The pane's version the fork was taken from, `<id>@<12 hex>`.
    pub from: String,
    /// The pane's version in this Taji, `<id>@<12 hex>`.
    pub now: String,
    /// Whether `from` is not `now`: Taji's pane changed since.
    pub diverged: bool,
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
    /// Its manifest's `[card]`; `null` without one.
    pub card: Option<PluginCard>,
    /// Its manifest's `[details]`; `null` without one.
    pub details: Option<PluginDetails>,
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
    /// Its versions, on a written one; `null` on any other.
    pub written: Option<PluginWrittenRow>,
    /// What you consent to, on a plugin shipped with this build that runs from boot and waits for your consent (`reason` `consent`); once seated on your consent, the consent you gave; `null` on any other.
    pub consent: Option<PluginConsent>,
    /// What the next launch makes of a plugin compiled into this build whose switch moved since this launch (`plugins/disable`, `plugins/enable`): `false` leaves it out, `true` seats it; `null` on any other.
    pub relaunch: Option<bool>,
    /// Whether it is opted in to trade live (`plugins/live`): `false` on any plugin not installed from Taji's registry, `null` while Taji's vault is locked.
    pub live: Option<bool>,
    /// Whether it declares `[orders]`, so it may propose strategies and opt in to trade live.
    pub orders: bool,
    /// Its `[[sidecars]]` rows, the helpers it runs beside its own process; none on a refused plugin, which runs nothing.
    pub sidecars: Vec<PluginSidecar>,
    /// Its own data budget in USD, a decimal string, which you set by hand in Taji's window (`plugins/budget`); `"0"` until set.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub data_budget: Decimal,
    /// What every pull naming it cost, in USD, a decimal string.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub spent_usd: Decimal,
    /// Whether its manifest keeps records for each Desk (`desk_records`); `false` where no manifest is read.
    pub desk_records: bool,
    /// Whether its manifest may raise notices (`notices`); `false` where no manifest is read.
    pub notices: bool,
    /// The paths it claims.
    pub claims: Vec<String>,
    pub verbs: Vec<PluginVerb>,
    /// The paths of its nodes.
    pub nodes: Vec<String>,
    /// Each key it adds to a core node, so a key read there names its plugin; none on a refused plugin.
    pub fields: Vec<PluginField>,
    /// Its skill fragments.
    pub skill: Vec<String>,
    /// The names of its indicators.
    pub indicators: Vec<String>,
    /// Its own data products.
    pub products: Vec<PluginProduct>,
    /// Its `[[ui.layers]]`: chart layers, each a definition `add_indicator`
    /// takes.
    pub layers: Vec<PluginLayer>,
    /// Its `[[ui.panes]]` where its window half is compiled in, so it lists no
    /// `ui`; empty otherwise, a framed plugin's kinds being `ui.panes`.
    pub panes: Vec<PluginPaneKind>,
    /// Present where its manifest declares `[ui]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "PluginUi")]
    pub ui: Option<PluginUi>,
}

/// A row of `GET /`'s `plugins`: its plugin row less its `details` and each
/// pane kind's `props`, the JSON Schemas `GET /read/plugins` serves, so the
/// root stays an index the agent can read whole.
#[derive(Serialize, JsonSchema)]
pub struct PluginSummary<'a> {
    /// Its manifest's id.
    pub id: &'a str,
    /// Its manifest's name.
    pub name: &'a str,
    /// Its manifest's version.
    pub version: &'a str,
    /// Whether its data costs nothing.
    pub free: bool,
    /// Its vendor's terms, where its manifest states them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub terms: Option<&'a str>,
    pub kind: PluginKind,
    pub mark: Option<&'a PluginMark>,
    /// Its manifest's `[card]`; `null` without one.
    pub card: Option<&'a PluginCard>,
    pub source: PluginSource,
    /// Who published it, on an installed one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub publisher: Option<&'a str>,
    /// The sandbox its process runs in, on a process plugin.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub sandbox: Option<&'a str>,
    /// Read per request.
    pub enabled: bool,
    /// Why it is not enabled; `null` while it is.
    pub reason: Option<&'a str>,
    /// Its versions, on a written one; `null` on any other.
    pub written: Option<&'a PluginWrittenRow>,
    /// What you consent to, on a plugin shipped with this build that waits for your consent; once seated on it, the consent you gave; `null` on any other.
    pub consent: Option<&'a PluginConsent>,
    /// Its plugin row's `relaunch`.
    pub relaunch: Option<bool>,
    /// Its plugin row's `live`, read off that row alone.
    pub live: Option<bool>,
    /// Its plugin row's `orders`.
    pub orders: bool,
    /// Its `[[sidecars]]` rows.
    pub sidecars: &'a [PluginSidecar],
    /// Its own data budget in USD, a decimal string; `"0"` until set.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub data_budget: Decimal,
    /// What every pull naming it cost, in USD, a decimal string.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub spent_usd: Decimal,
    /// Whether it keeps records for each Desk.
    pub desk_records: bool,
    /// Whether it may raise notices.
    pub notices: bool,
    /// The paths it claims.
    pub claims: &'a [String],
    pub verbs: &'a [PluginVerb],
    /// The paths of its nodes.
    pub nodes: &'a [String],
    /// Each key it adds to a core node.
    pub fields: &'a [PluginField],
    /// Its skill fragments.
    pub skill: &'a [String],
    /// The names of its indicators.
    pub indicators: &'a [String],
    /// Its own data products.
    pub products: &'a [PluginProduct],
    /// Its `[[ui.layers]]`.
    pub layers: &'a [PluginLayer],
    /// Its compiled-in `[[ui.panes]]`.
    pub panes: Vec<PaneKindSummary<'a>>,
    /// Present where its manifest declares `[ui]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "PluginUiSummary<'static>")]
    pub ui: Option<PluginUiSummary<'a>>,
}

/// A plugin's pane kind, less `props`.
#[derive(Serialize, JsonSchema)]
pub struct PaneKindSummary<'a> {
    /// `<id>.<word>`, which `layout/add_pane` takes as `kind`.
    pub kind: &'a str,
    /// The text the window shows for it.
    pub label: &'a str,
}

/// A plugin's window half, less each pane's `props`.
#[derive(Serialize, JsonSchema)]
pub struct PluginUiSummary<'a> {
    /// Its document's path.
    pub frame: &'a str,
    /// Its manifest's name.
    pub name: &'a str,
    /// Its `[[ui.panes]]`.
    pub panes: Vec<PluginPaneSummary<'a>>,
    /// Rows in a host menu.
    pub items: &'a [UiItem],
    /// The products its frames may get and stream: its own, then its `[grants] reads`.
    pub reads: &'a [String],
    /// Its `[ui] trades`: its frames read every account's trading state, stage orders in the ticket and ask to place them, each place parked for approval.
    pub trades: bool,
}

/// A plugin's pane, less `props`.
#[derive(Serialize, JsonSchema)]
pub struct PluginPaneSummary<'a> {
    /// `<id>.<word>`.
    pub kind: &'a str,
    /// The text the window shows for it.
    pub label: &'a str,
    /// Its icon's `GET /plugin/<id>/ui/<file>` path; `null` for none, and on an offer.
    pub icon: Option<&'a str>,
    /// Whether the left bar opens it as a page, as it opens Taji's own views; absent where it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub page: bool,
    /// One entry per class its `reads` routes' products are read on, `missing` what no linked, on provider serves there; a class absent, not for it.
    pub readiness: &'a [Readiness],
}

impl<'a> From<&'a Plugin> for PluginSummary<'a> {
    fn from(p: &'a Plugin) -> Self {
        Self {
            id: &p.id,
            name: &p.name,
            version: &p.version,
            free: p.free,
            terms: p.terms.as_deref(),
            kind: p.kind,
            mark: p.mark.as_ref(),
            card: p.card.as_ref(),
            source: p.source,
            publisher: p.publisher.as_deref(),
            sandbox: p.sandbox.as_deref(),
            enabled: p.enabled,
            reason: p.reason.as_deref(),
            written: p.written.as_ref(),
            consent: p.consent.as_ref(),
            relaunch: p.relaunch,
            live: p.live,
            orders: p.orders,
            sidecars: &p.sidecars,
            data_budget: p.data_budget,
            spent_usd: p.spent_usd,
            desk_records: p.desk_records,
            notices: p.notices,
            claims: &p.claims,
            verbs: &p.verbs,
            nodes: &p.nodes,
            fields: &p.fields,
            skill: &p.skill,
            indicators: &p.indicators,
            products: &p.products,
            layers: &p.layers,
            panes: (p.panes.iter())
                .map(|pane| PaneKindSummary {
                    kind: &pane.kind,
                    label: &pane.label,
                })
                .collect(),
            ui: p.ui.as_ref().map(|ui| PluginUiSummary {
                frame: &ui.frame,
                name: &ui.name,
                panes: (ui.panes.iter())
                    .map(|pane| PluginPaneSummary {
                        kind: &pane.kind,
                        label: &pane.label,
                        icon: pane.icon.as_deref(),
                        page: pane.page,
                        readiness: &pane.readiness,
                    })
                    .collect(),
                items: &ui.items,
                reads: &ui.reads,
                trades: ui.trades,
            }),
        }
    }
}

/// What you consent to before a plugin shipped with this build runs from
/// boot: `plugins/enable` sends `digest` back, by hand in Taji's own window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PluginConsent {
    /// One sentence per grant, as an install's consent shows them.
    pub lines: Vec<String>,
    /// Binds `lines` with its manifest's sha256: what `plugins/enable` sends back.
    pub digest: String,
}

/// A helper a plugin declares as a `[[sidecars]]` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PluginSidecar {
    /// Its row's `name`.
    pub name: String,
    /// Whether it runs in the sandbox: a process plugin's always does; a plugin compiled into this build runs its own outside it, as you.
    pub confined: bool,
}

/// `m`'s `[[sidecars]]` rows as its listing rows them.
#[must_use]
pub fn sidecars(m: &taji_plugin::Manifest) -> Vec<PluginSidecar> {
    (m.sidecars.iter())
        .map(|row| PluginSidecar {
            name: row.name.clone(),
            confined: m.process.is_some(),
        })
        .collect()
}

/// A pane kind whose window half is compiled in.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginPaneKind {
    /// `<id>.<word>`, which `layout/add_pane` takes as `kind`.
    pub kind: String,
    /// The text the window shows for it.
    pub label: String,
    /// The JSON Schema of the props its panes hold; `null` for a kind that holds none.
    pub props: Option<Schema>,
}

/// A `[[ui.layers]]` row as declared, and what it needs on each class.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginLayer {
    #[serde(flatten)]
    pub decl: UiLayer,
    /// One entry per class its product is read on, `missing` what no linked, on provider serves there; a class absent, not for it.
    pub readiness: Vec<Readiness>,
    /// Whether some source reads its product `live`: false, a history-only product, whose stream the hub refuses.
    pub streams: bool,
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

/// What a plugin's detail view says and shows of it, as its manifest's
/// `[details]` says.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginDetails {
    /// Its description in plain text, never markup, paragraphs split on blank lines.
    pub text: String,
    /// Its screenshots; none on a plugin that is not seated or has no package directory.
    pub shots: Vec<PluginShot>,
}

/// One screenshot of a plugin.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginShot {
    /// Its `GET /plugin/<id>/shot/<n>` path, a PNG: no token.
    pub src: String,
    /// What it shows.
    pub caption: String,
}

/// What a plugin gives and needs, in a few words each, as its manifest's
/// `[card]` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PluginCard {
    /// What it gives.
    pub value: String,
    /// What it costs; `null` unsaid.
    pub cost: Option<String>,
    /// What linking it needs; `null` unsaid.
    pub needs: Option<String>,
    /// Its market data's timeliness in the vendor's own words; `null` unsaid.
    pub feed: Option<String>,
}

impl From<&taji_plugin::Card> for PluginCard {
    fn from(c: &taji_plugin::Card) -> Self {
        Self {
            value: c.value.clone(),
            cost: c.cost.clone(),
            needs: c.needs.clone(),
            feed: c.feed.clone(),
        }
    }
}

/// A key a plugin adds to a core node.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PluginField {
    /// The core node: `""` the root, `desk/{desk}` a Desk's summary.
    pub node: String,
    /// The key inside it.
    pub key: String,
    /// What it holds, as its manifest says.
    pub description: String,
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
    /// The figures a folded read fills (`footprint`); `null` without.
    pub figures: Option<Figures>,
    /// The longest span, in seconds, one call of its `history` is asked: a
    /// window reads it in pieces of this size, newest first. Absent, whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub piece_s: Option<i64>,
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
    /// Its `[ui] trades`: its frames read every account's trading state, stage orders in the ticket and ask to place them, each place parked for approval.
    pub trades: bool,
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
    /// Whether the left bar opens it as a page, as it opens Taji's own views; absent where it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub page: bool,
    /// The JSON Schema of the props its panes hold; `null` for a kind that holds none.
    pub props: Option<Schema>,
    /// One entry per class its `reads` routes' products are read on, `missing` what no linked, on provider serves there; a class absent, not for it.
    pub readiness: Vec<Readiness>,
}
