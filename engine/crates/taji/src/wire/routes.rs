//! Every core verb the wire answers, one row each, and the scopes that may
//! call it: the one table [`crate::plugin::Registry::admits`] reads. A route
//! is in the plugin route syntax (`{name}` binds a segment), its first
//! segment a literal, or the whole path of a `POST` outside `/verb/`; two
//! rows that can bind one target carry the same scopes, gate and effect, but
//! an order door, which binds first as the wire reads `trading/orders/`.
//! Beside them [`LEAVES`], what each of the agent's leaves on its request's row.
//! Also `GET /read/routes`, the catalog of every route, built off the header
//! table atop `mod.rs`, these rows and the enabled plugins' manifests.

use std::sync::LazyLock;

use schemars::{JsonSchema, Schema};
use serde::Serialize;
use serde_json::{Map, Value, json};
use taji_brokerage::{DataProduct, Subject};
use taji_plugin::Scope::{self, Agent, Local, Page, Sheet};

use super::Code;

/// The wire's version, served as `api` by `GET /read/routes` and `x-taji-api` on every answer.
pub const API: &str = "0.13.0";

pub struct Row {
    pub route: &'static str,
    pub scopes: &'static [Scope],
    pub gate: Gate,
    pub effect: Effect,
}

/// Whether a call not on the by-hand token waits for a human, decided in
/// `held` (`mod.rs`): `Policy` while the account's approvals are on, and
/// `Hand` always, for every token; `Always` the agent's alone; `Protective`
/// the agent's alone, while the account's approvals are on, where the act
/// withdraws a protective exit (`withdrawn`, `mod.rs`); `Window` is refused
/// unless by hand; `Plain` is refused on a plain page token alone. Where
/// `local` or the agent would wait, a plain page or the sheet is refused
/// instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Gate {
    None,
    Policy,
    Always,
    Protective,
    Hand,
    Window,
    Plain,
}

/// What a route does, and so which of the agent's tools calls it: `order` a
/// trading verb a venue hears, `stage` one no venue hears, `asks` a verb that
/// asks the user (the `commit` tool's description says which), `write` any
/// other `POST`, `read` a `GET`.
// An `asks` row is built by `asks`, `gated` or `hand`; the `commit` tool's
// description is in `agent/src/mcp/catalog.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    /// A `GET`.
    Read,
    /// A `POST` that changes Taji's own state.
    Write,
    /// A `POST` the MCP `commit` tool's description lists, every plugin verb among them.
    Asks,
    /// A `trading/` verb a venue hears: it sends, or takes back what was sent.
    Order,
    /// A `trading/` verb no venue hears: the draft, a plan's draft, a route or a preview.
    Stage,
}

/// An HTTP method of the wire's routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Post,
}

/// One refusal a route may answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RefusalCode {
    /// Its HTTP status.
    pub status: u16,
    /// Its `error`.
    pub code: Code,
}

impl From<Code> for RefusalCode {
    fn from(code: Code) -> Self {
        Self {
            status: code.status(),
            code,
        }
    }
}

/// The refusals any route may answer: the header's opening paragraph's and
/// those its `any verb`, `any proxy ask`, `Host` and token rows name.
pub const EVERY_ROUTE_REFUSALS: &[Code] = &[
    Code::BadAsk,
    Code::Passkey,
    Code::Token,
    Code::Unauthorized,
    Code::Hand,
    Code::Scope,
    Code::Secret,
    Code::NoNode,
    Code::UnknownRoute,
    Code::NotAProxy,
    Code::Declined,
    Code::NotByHand,
    Code::VaultLocked,
    Code::Host,
    Code::NoReplay,
    Code::NotLinked,
    Code::TooManyRows,
    Code::ApprovalsFull,
    Code::RateLimited,
    Code::Io,
    Code::NoVerb,
    Code::NoProduct,
    Code::HeadTooLarge,
    Code::Internal,
    Code::Panicked,
    Code::Store,
    Code::AppGone,
    Code::NoAnswer,
    Code::NotReady,
    Code::BadArgs,
    Code::PluginDisabled,
];

/// One route an agent can find, as `GET /read/routes` lists it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Route {
    pub method: Method,
    /// The path as the header table spells it (`<x>` binds a segment); a plugin verb's `{x}` is spelled `<x>`.
    pub route: String,
    /// The tokens the route admits.
    pub scopes: Vec<Scope>,
    /// Which tool calls it; absent on a `GET` under `/ws/`, `/app/` or `/plugin/`, which no tool calls.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Effect")]
    pub effect: Option<Effect>,
    /// Its first clause, at most 160 chars.
    pub summary: String,
    /// The header cell's Answer verbatim; a chart `<tool>` row's is the tool's description, a newline, the cell's Answer; a data product's or a plugin product's then a line `Columns: <name> <type>, …`, `?` after a nullable one.
    pub doc: String,
    /// The input schema: a core `POST`'s JSON body with `$ref`s to `#/components/schemas/<Name>` in `GET /read/openapi`; a plugin verb's; a core data read's typed query words; a plugin product's `{symbols, from, to, limit, provider}` as a core read types them, and its words, each as its manifest declares it (type, bounds, `values`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Schema")]
    pub schema: Option<Schema>,
    /// The refusals its header row names; any route may also answer the `Catalog`'s `refusals`.
    pub refusals: Vec<RefusalCode>,
    /// The id of the plugin that adds it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub plugin: Option<String>,
}

/// Every route an agent can find, as `GET /read/routes` answers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Catalog {
    /// This kernel's version.
    pub version: &'static str,
    /// The wire's version.
    pub api: &'static str,
    /// One row per `GET` and per `POST` the header table documents, then each enabled plugin's verbs and products.
    pub rows: Vec<Route>,
    /// The refusals every route may answer besides those its row names.
    pub refusals: Vec<RefusalCode>,
}

const OPEN: &[Scope] = &[Local, Agent, Page];
/// A link act that takes no secret: every client's.
const LINK: &[Scope] = &[Local, Agent, Page, Sheet];
/// A human's choice the agent does not make: setting approvals, stopping or taking over its chat.
const HUMAN: &[Scope] = &[Local, Page, Sheet];
/// The trading verbs: every client's but the sheet's.
const ORDER: &[Scope] = &[Local, Agent, Page];
/// An order placed with no draft: the agent places only its draft ([`refused`]).
const RAW: &[Scope] = &[Local, Page];
/// The trading verbs that place with no draft.
const RAW_PLACES: [&str; 2] = [
    "trading/orders/{class}/place",
    "trading/{account}/account/market",
];
/// The Agent panel, whose cards an agent never answers, and approving what
/// the agent asked.
pub(crate) const WINDOW: &[Scope] = &[Local, Page];
/// A link that puts a secret in or widens what Taji may reach: the sheet's,
/// never the page's, which any script it runs could call.
const KEYED: &[Scope] = &[Local, Agent, Sheet];
/// The data budget, the backup password made, typed, proven, changed or made
/// void, and the device's slot spent to open the vault or written anew: the
/// sheet's alone.
const SHEET: &[Scope] = &[Local, Sheet];
/// A strategy's arm and resume (W6): yours on `local`, the
/// sheet or your phone, and your agent's; never a page, which any script it
/// runs could call.
const ARMS: &[Scope] = &[Local, Agent, Sheet];

/// What a `GET` takes unless [`GETS`] names it: every token.
const ANY: &[Scope] = &[Local, Agent, Page, Sheet];

/// Each `GET` some token is refused, by route; the wire (`mod.rs`) and
/// `/ws/agent`'s and `/ws/voice`'s auth (`ws.rs`, `voice.rs`) read it.
pub const GETS: &[Row] = &[
    // Its lines hold skill text nobody has agreed to yet.
    get("read/plugins/index", &[Local, Page, Sheet]),
    // Every chat's transcript, a key the user pasted in one included.
    get("read/agent/search", &[Local, Page, Sheet]),
    get("ws/agent", WINDOW),
    get("ws/voice", WINDOW),
    get("read/ui/capture", OPEN),
];

/// The scopes `GET /<route>` answers, `route` its path without the query.
#[must_use]
pub fn get_scopes(route: &str) -> &'static [Scope] {
    (GETS.iter())
        .find(|row| row.route == route)
        .map_or(ANY, |row| row.scopes)
}

/// `scopes` as words: `local, page or sheet`.
#[must_use]
pub fn who(scopes: &[Scope]) -> String {
    let words: Vec<String> = scopes.iter().map(ToString::to_string).collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => words.concat(),
    }
}

/// Why a token of `scope` is refused `route`, which `target` bound: the
/// agent's raw place names the door that takes its order's terms, any other of
/// the agent's the user's window.
#[must_use]
pub fn refused(route: &str, target: &str, scopes: &[Scope], scope: Scope) -> String {
    let said = format!("`{route}` answers {}, not {scope}", who(scopes));
    if scope != Agent {
        return said;
    }
    if !RAW_PLACES.contains(&route) {
        return format!("{said}: the user does it in Taji's window");
    }
    let acct = match target.split('/').collect::<Vec<_>>()[..] {
        ["trading", acct, "account", "market"] => acct,
        _ => "<acct>",
    };
    format!(
        "{said}: place through `verb/trading/{acct}/draft/place` with the order's terms as `draft`"
    )
}

/// The `POST` path outside `/verb/` that buys a token, before any is read.
pub const APP_TOKEN: &str = "/app/token";

const fn row(route: &'static str, scopes: &'static [Scope]) -> Row {
    Row {
        route,
        scopes,
        gate: Gate::None,
        effect: Effect::Write,
    }
}

const fn get(route: &'static str, scopes: &'static [Scope]) -> Row {
    Row {
        effect: Effect::Read,
        ..row(route, scopes)
    }
}

const fn asks(route: &'static str, scopes: &'static [Scope]) -> Row {
    Row {
        effect: Effect::Asks,
        ..row(route, scopes)
    }
}

const fn gated(route: &'static str, scopes: &'static [Scope], gate: Gate) -> Row {
    Row {
        gate,
        ..asks(route, scopes)
    }
}

/// A verb that waits for a human unless by hand.
const fn hand(route: &'static str, scopes: &'static [Scope]) -> Row {
    gated(route, scopes, Gate::Hand)
}

/// A verb refused unless by hand.
const fn window(route: &'static str, scopes: &'static [Scope]) -> Row {
    Row {
        gate: Gate::Window,
        ..row(route, scopes)
    }
}

/// A trading verb no venue hears.
const fn stage(route: &'static str) -> Row {
    Row {
        effect: Effect::Stage,
        ..row(route, ORDER)
    }
}

/// A trading verb a venue hears that sends no order: never gated.
const fn regroup(route: &'static str) -> Row {
    Row {
        effect: Effect::Order,
        ..row(route, ORDER)
    }
}

/// A trading verb that can send an order: one not by hand waits while approvals are on.
const fn order(route: &'static str) -> Row {
    Row {
        effect: Effect::Order,
        gate: Gate::Policy,
        ..row(route, ORDER)
    }
}

/// A trading verb that places with no draft: not the agent's.
const fn raw(route: &'static str) -> Row {
    Row {
        scopes: RAW,
        ..order(route)
    }
}

/// A trading verb that takes back what was sent: the agent's waits while
/// approvals are on where it withdraws a protective exit. Cancelling a leg on
/// an armed plan may re-seat remaining legs (placing new venue orders).
const fn withdraw(route: &'static str) -> Row {
    Row {
        gate: Gate::Protective,
        ..order(route)
    }
}

/// Whether some one target binds both routes: as long, each segment equal or
/// a binding in either.
#[must_use]
pub fn overlap(a: &str, b: &str) -> bool {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split('/').collect(), b.split('/').collect());
    a.len() == b.len()
        && (a.iter().zip(&b)).all(|(x, y)| x == y || x.starts_with('{') || y.starts_with('{'))
}

/// A strategy's arm and resume: a phone posts either only within its by-hand window, and never for a live row
/// ([`super::remote::route`]); their `CORE` rows are these targets.
pub(crate) const ARM: &str = "strategies/{desk}/{id}/{name}/arm";
pub(crate) const RESUME: &str = "strategies/{desk}/{id}/{name}/resume";

pub const CORE: &[Row] = &[
    asks("/fetch", OPEN),
    // It reads any path the kernel can and answers a CSV's header: never a page's.
    row("data/register", &[Local, Agent]),
    asks("data/dump", OPEN),
    row("data/cache/set", OPEN),
    // Before every `trading/{account}/…` row: the wire reads `trading/orders/` as the order doors'.
    stage("trading/orders/{class}/route"),
    raw("trading/orders/{class}/place"),
    stage("trading/orders/{class}/preview"),
    order("trading/{account}/breaks/{break_id}/adopt"),
    stage("trading/{account}/draft/stage"),
    stage("trading/{account}/draft/edit"),
    stage("trading/{account}/draft/clear"),
    order("trading/{account}/draft/place"),
    stage("trading/{account}/plans/draft"),
    order("trading/{account}/plans/open"),
    order("trading/{account}/plans/legs/create"),
    order("trading/{account}/plans/arm"),
    withdraw("trading/{account}/plans/disarm"),
    order("trading/{account}/plans/discard"),
    order("trading/{account}/orders/{order}/reprice"),
    withdraw("trading/{account}/orders/{order}/cancel"),
    withdraw("trading/{account}/orders/cancel_all"),
    order("trading/{account}/positions/{contract}/exercise"),
    regroup("trading/{account}/groups/create"),
    regroup("trading/{account}/groups/update"),
    regroup("trading/{account}/groups/split"),
    regroup("trading/{account}/groups/merge"),
    raw("trading/{account}/account/market"),
    window("trading/resume", WINDOW),
    order("trading/{account}/positions/{symbol}/close"),
    order("trading/{account}/positions/{symbol}/reverse"),
    row("desk/{desk}/layout/set_layout", OPEN),
    row("desk/{desk}/layout/add_pane", OPEN),
    asks("desk/{desk}/layout/remove_pane", OPEN),
    row("desk/{desk}/layout/focus_pane", OPEN),
    asks("desk/{desk}/layout/set_kind", OPEN),
    asks("desk/{desk}/layout/close_pane", OPEN),
    // On a draft's answer it stores the draft, so its gate is then `Plain` (`provisional::gate`).
    row("desk/{desk}/layout/keep", OPEN),
    row("desk/{desk}/layout/set_props", OPEN),
    row("desk/{desk}/layout/set_sync", OPEN),
    row("desk/{desk}/layout/set_link", OPEN),
    row("desk/{desk}/layout/move_pane", OPEN),
    row("desk/{desk}/layout/resize", OPEN),
    row("desk/{desk}/layout/popup", OPEN),
    row("desk/{desk}/layouts/add", OPEN),
    row("desk/{desk}/layouts/pick", OPEN),
    row("desk/{desk}/layouts/rename", OPEN),
    row("desk/{desk}/layouts/order", OPEN),
    asks("desk/{desk}/layouts/remove", OPEN),
    row("desk/{desk}/layouts/copy", OPEN),
    row("desk/{desk}/chart/set_view", OPEN),
    row("desk/{desk}/chart/{pane}/set_view", OPEN),
    row("desk/{desk}/chart/set_width", OPEN),
    row("desk/{desk}/chart/{pane}/set_width", OPEN),
    row("desk/{desk}/chart/set_provider", OPEN),
    row("desk/{desk}/chart/{pane}/set_provider", OPEN),
    row("desk/{desk}/chart/{tool}", OPEN),
    row("desk/{desk}/chart/{pane}/{tool}", OPEN),
    row("desk/{desk}/chart/undo", OPEN),
    row("desk/{desk}/chart/redo", OPEN),
    row("desks/new", OPEN),
    row("desks/order", OPEN),
    // Unheld, so `DESK.md` may be any session's text: the skill and the bridge's `read` say so where it is read.
    row("desk/{desk}/write", OPEN),
    row("desk/{desk}/indicators/write", OPEN),
    row("desk/{desk}/indicators/check", OPEN),
    row("desk/{desk}/indicators/compare", OPEN),
    row("desk/{desk}/indicators/{name}/seat", OPEN),
    gated("link/prefer", LINK, Gate::Always),
    row("desk/{desk}/series/add", OPEN),
    asks("desk/{desk}/series/remove", OPEN),
    row("desk/{desk}/watches/add", OPEN),
    row("desk/{desk}/watches/edit", OPEN),
    row("desk/{desk}/watches/pause", OPEN),
    asks("desk/{desk}/watches/remove", OPEN),
    row("desk/{desk}/watches/clone", OPEN),
    row("desk/{desk}/watches/read", OPEN),
    asks("desk/{desk}/watches/clear_log", OPEN),
    row("desk/{desk}/playbooks/run", OPEN),
    row("desk/{desk}/playbooks/{playbook}/run", OPEN),
    row("desk/{desk}/playbooks/{playbook}/seat", OPEN),
    // The agent saves a playbook; the window saves none yet (M8).
    row("desk/{desk}/playbooks/write", &[Local, Agent]),
    row("desk/{desk}/instruments/compare", OPEN),
    row("desk/{desk}/studies/run", OPEN),
    row("desk/{desk}/studies/{study}/cancel", OPEN),
    row("desk/{desk}/tables/{table}/cancel", OPEN),
    row("desk/{desk}/watchlist/add", OPEN),
    asks("desk/{desk}/watchlist/remove", OPEN),
    row("desk/{desk}/watchlist/set", OPEN),
    row("desk/{desk}/watchlist/create", OPEN),
    row("desk/{desk}/watchlist/rename", OPEN),
    row("desk/{desk}/watchlist/pick", OPEN),
    row("desk/{desk}/watchlist/flag", OPEN),
    asks("desk/{desk}/watchlist/unflag_all", OPEN),
    row("desk/{desk}/watchlist/copy", OPEN),
    asks("desk/{desk}/watchlist/clear", OPEN),
    asks("desk/{desk}/watchlist/delete", OPEN),
    row("desk/{desk}/symbol_notes/add", OPEN),
    row("desk/{desk}/symbol_notes/edit", OPEN),
    asks("desk/{desk}/symbol_notes/remove", OPEN),
    row("desk/{desk}/notes/add", OPEN),
    row("desk/{desk}/switch", OPEN),
    row("desk/{desk}/rename", OPEN),
    asks("desk/{desk}/delete", OPEN),
    row("ui/display_tz", OPEN),
    row("ui/stage", OPEN),
    row("ui/cursor", OPEN),
    row("ui/point", OPEN),
    row("ui/takeaway", OPEN),
    row("ui/sources", OPEN),
    row("ui/settings/set", OPEN),
    row("ui/sounds/add", OPEN),
    asks("ui/sounds/remove", OPEN),
    row("link/vault/mint", SHEET),
    row("link/vault/unlock", SHEET),
    gated("link/vault/lock", LINK, Gate::Always),
    row("link/vault/forget", SHEET),
    row("link/vault/rekey", SHEET),
    row("link/vault/prove", SHEET),
    row("link/vault/unlock_device", SHEET),
    row("link/vault/enroll_device", SHEET),
    gated("link/vault/ttl", LINK, Gate::Always),
    gated("link/venue/link", KEYED, Gate::Always),
    gated("link/venue/oauth", KEYED, Gate::Always),
    row("link/plugin/oauth", SHEET),
    row("plugins/install", SHEET),
    row("plugins/enable", SHEET),
    window("plugins/budget", SHEET),
    row("plugins/disable", SHEET),
    row("plugins/uninstall", SHEET),
    // W6: the agent never sets or clears a live grant; local, the sheet and the phone clear it, the by-hand sheet token alone sets it.
    row("plugins/live", SHEET),
    // A by-hand row's handler asks the by-hand sheet token itself: `Gate::Window` would refuse `local` a sim row. W6: no `page`, by hand or not.
    asks(ARM, ARMS),
    asks(RESUME, ARMS),
    // Anyone halts, the agent included: never parked, as a stop must not wait.
    row("strategies/{desk}/{id}/{name}/halt", LINK),
    row("strategies/{desk}/{id}/{name}/disarm", LINK),
    // The agent writes a plugin and picks its version, the window's Revert too; the trader's switch stays the sheet's.
    row("plugins/{id}/write", &[Local, Agent]),
    row("plugins/{id}/edit", &[Local, Agent]),
    row("plugins/{id}/check", &[Local, Agent]),
    row("plugins/{id}/dismiss", &[Local, Agent]),
    // By hand in the window, a view's Eject drafts and Revert seats; a page's plain token does neither.
    Row {
        gate: Gate::Plain,
        ..row("plugins/{id}/provisional", &[Local, Agent, Page])
    },
    Row {
        gate: Gate::Plain,
        ..row("plugins/{id}/seat", &[Local, Agent, Page])
    },
    gated("link/venue/redirect", KEYED, Gate::Always),
    gated("link/venue/start", KEYED, Gate::Always),
    gated("link/venue/cancel", LINK, Gate::Always),
    gated("link/venue/unlink", LINK, Gate::Always),
    gated("link/data/link", KEYED, Gate::Always),
    gated("link/data/unlink", LINK, Gate::Always),
    gated("link/data/reopen", LINK, Gate::Always),
    gated("link/data/sign_out", LINK, Gate::Always),
    row("link/data/budget", SHEET),
    gated("link/venue/redetect", LINK, Gate::Always),
    hand("link/accounts/{handle}/approve", LINK),
    window("link/accounts/{handle}/approvals", HUMAN),
    gated("link/account/alias", LINK, Gate::Always),
    window("approvals/{id}/approve", WINDOW),
    window("approvals/{id}/edit", WINDOW),
    row("approvals/{id}/decline", OPEN),
    row("ui/snapshot", OPEN),
    // A page's answer to a capture: the agent's would be pixels it made up.
    row("ui/captured", &[Local, Page]),
    // The window's report of a written pane's throw; the agent reads it in health.
    row("ui/pane_fault", &[Local, Page]),
    asks("ui/quit", OPEN),
    row("ui/gone", OPEN),
    row("report/write", OPEN),
    asks("report/send", OPEN),
    row("clock/start", &[Local]),
    row("ui/open", &[Local]),
    row("ui/sheet", &[Local]),
    row("ui/window", &[Local]),
    gated("agent/detect", OPEN, Gate::Always),
    gated("agent/connect", OPEN, Gate::Always),
    gated("agent/disconnect", OPEN, Gate::Always),
    row("agent/start", WINDOW),
    row("agent/prompt", WINDOW),
    row("agent/unqueue", WINDOW),
    // An agent does not take back its own request.
    row("agent/undo", WINDOW),
    row("agent/cancel", HUMAN),
    row("agent/stop", WINDOW),
    row("agent/edit", WINDOW),
    row("agent/config", WINDOW),
    row("agent/answer", WINDOW),
    row("agent/rename", WINDOW),
    row("agent/delete", WINDOW),
    row("agent/pin", WINDOW),
    row("agent/move", WINDOW),
    row("agent/sign_in", WINDOW),
    row("agent/wakes/read", WINDOW),
    row("channels/link", SHEET),
    asks("channels/unlink", LINK),
    // The owner's own chat: the agent's `channels/send` raises no card for a picture.
    row("channels/send", &[Local, Agent]),
    row("voice/link", SHEET),
    asks("voice/unlink", LINK),
    // A code buys a phone the by-hand window's reach: minted only by hand.
    window("remote/link", HUMAN),
    asks("remote/stop", LINK),
    asks("remote/unlink", LINK),
    asks("remote/forget", LINK),
    asks("remote/sign_out", LINK),
    row("flow/open", LINK),
    row("flow/mark", LINK),
    row("flow/need", LINK),
    row("flow/pass", LINK),
    row("flow/hand", HUMAN),
    row("flow/take", HUMAN),
    row("flow/secret", KEYED),
];

/// What an agent's `POST` leaves on the row of the request it was made for
/// ([`crate::requests`]).
#[derive(Debug, Clone, Copy)]
pub enum Leaves {
    /// The parts the desk's difference names; a view it opens later files its own.
    Part,
    /// No change the trader sees.
    Nothing,
    /// What Undo leaves alone, in words, where the act moved no part.
    Line(&'static str),
    /// A [`Self::Line`] worded by the act, `None` where this one changed nothing.
    Says(fn(&Deed<'_>) -> Option<String>),
}

use Leaves::{Line, Nothing, Part, Says};

/// One act and its answer, as its words read them.
#[derive(Debug)]
pub struct Deed<'a> {
    /// The target's segments.
    at: Vec<&'a str>,
    body: Value,
    answer: Value,
}

impl Deed<'_> {
    /// `did` and the body's `key` in quotes; `None` where it names none.
    fn named(&self, did: &str, key: &str) -> Option<String> {
        let name = self.body[key].as_str()?.trim();
        (!name.is_empty()).then(|| format!("{did} “{name}”"))
    }

    /// `did` and the item the body's `symbol` names.
    fn on_symbol(&self, did: &str) -> Option<String> {
        self.body["symbol"].as_str().map(|item| on(did, item))
    }

    /// `did` and the version the body seats.
    fn to_version(&self, did: &str) -> Option<String> {
        Some(format!("{did} to version {}", self.body["version"]))
    }

    /// The level the body's `price` holds; `None` for an indicator's plot.
    fn price(&self) -> Option<String> {
        self.body["price"]
            .as_f64()
            .map(taji_pane_layout::price_words)
    }
}

/// `did AAPL`, its item spelled `equity:AAPL`.
fn on(did: &str, item: &str) -> String {
    let item = taji_trading::unescape(item);
    let name = (item.parse::<Subject>()).map_or_else(|_| item.clone(), |item| item.key());
    format!("{did} {name}")
}

/// A watchlist row's words: a section's name (`###Growth`), else its item.
fn listed(deed: &Deed<'_>, did: &str, end: &str) -> Option<String> {
    let row = deed.body["symbol"].as_str()?;
    let said = match row.strip_prefix("###") {
        Some(section) => format!("{did} the section “{}”", section.trim()),
        None => on(did, row),
    };
    Some(format!("{said}{end}"))
}

/// Every `POST` the agent's token may make, first match first, and what it
/// leaves; a plugin's verb is [`stays`]'s own.
pub const LEAVES: &[(&str, Leaves)] = &[
    ("/fetch", Nothing),
    (
        "data/register",
        Says(|deed| deed.named("Added the dataset", "name")),
    ),
    ("data/dump", Line("Saved data to a file")),
    (
        "data/cache/set",
        Says(|deed| {
            (deed.body["dry_run"] != true).then(|| "Changed how long data is kept".to_string())
        }),
    ),
    ("trading/orders/{class}/route", Nothing),
    ("trading/orders/{class}/preview", Nothing),
    (
        "trading/{account}/breaks/{break_id}/adopt",
        Line("Adopted a position"),
    ),
    (
        "trading/{account}/draft/stage",
        Says(|deed| deed.on_symbol("Drafted an order for")),
    ),
    (
        "trading/{account}/draft/edit",
        Line("Edited the order draft"),
    ),
    (
        "trading/{account}/draft/clear",
        Line("Cleared the order draft"),
    ),
    ("trading/{account}/draft/place", Line("Placed an order")),
    (
        "trading/{account}/plans/draft",
        Says(|deed| deed.on_symbol("Drafted a plan for")),
    ),
    (
        "trading/{account}/plans/open",
        Says(|deed| deed.on_symbol("Opened a plan on")),
    ),
    (
        "trading/{account}/plans/legs/create",
        Says(|deed| deed.on_symbol("Added a leg to the plan on")),
    ),
    (
        "trading/{account}/plans/arm",
        Says(|deed| deed.on_symbol("Armed the plan on")),
    ),
    (
        "trading/{account}/plans/disarm",
        Says(|deed| deed.on_symbol("Disarmed the plan on")),
    ),
    (
        "trading/{account}/plans/discard",
        Says(|deed| deed.on_symbol("Discarded the plan on")),
    ),
    (
        "trading/{account}/orders/{order}/reprice",
        Says(|deed| {
            let price = &deed.body["price"];
            let price = (price.as_str()).map_or_else(|| price.to_string(), str::to_string);
            Some(format!("Repriced an order to {price}"))
        }),
    ),
    (
        "trading/{account}/orders/{order}/cancel",
        Line("Cancelled an order"),
    ),
    (
        "trading/{account}/orders/cancel_all",
        Line("Cancelled every order"),
    ),
    (
        "trading/{account}/positions/{contract}/exercise",
        Says(|deed| {
            let did = match deed.body["action"] == "do_not_exercise" {
                true => "Asked not to exercise",
                false => "Exercised",
            };
            Some(on(did, deed.at[3]))
        }),
    ),
    (
        "trading/{account}/positions/{symbol}/close",
        Says(|deed| Some(on("Sent an order to close", deed.at[3]))),
    ),
    (
        "trading/{account}/positions/{symbol}/reverse",
        Says(|deed| Some(on("Sent an order to reverse", deed.at[3]))),
    ),
    ("trading/{account}/groups/create", Line("Grouped positions")),
    (
        "trading/{account}/groups/update",
        Line("Changed a position group"),
    ),
    (
        "trading/{account}/groups/split",
        Line("Split a position group"),
    ),
    (
        "trading/{account}/groups/merge",
        Line("Merged position groups"),
    ),
    (
        "desk/{desk}/layout/set_layout",
        Line("Rearranged the layout"),
    ),
    // It opens a pane, but for a draft's new code in the answer showing it.
    ("desk/{desk}/layout/add_pane", Line("Revised a draft view")),
    ("desk/{desk}/layout/remove_pane", Part),
    ("desk/{desk}/layout/focus_pane", Nothing),
    ("desk/{desk}/layout/set_kind", Part),
    ("desk/{desk}/layout/close_pane", Part),
    ("desk/{desk}/layout/keep", Line("Kept a view on the desk")),
    ("desk/{desk}/layout/set_props", Part),
    (
        "desk/{desk}/layout/set_sync",
        Line("Changed what the charts share"),
    ),
    (
        "desk/{desk}/layout/set_link",
        Says(|deed| {
            let did = match deed.body["link"].is_null() {
                true => "Unlinked a pane",
                false => "Linked a pane",
            };
            Some(did.to_string())
        }),
    ),
    ("desk/{desk}/layout/move_pane", Line("Moved a pane")),
    ("desk/{desk}/layout/resize", Line("Resized the layout")),
    ("desk/{desk}/layout/popup", Part),
    (
        "desk/{desk}/layouts/add",
        Says(|deed| {
            (deed.named("Added the layout", "name")).or_else(|| Some("Added a layout".to_string()))
        }),
    ),
    (
        "desk/{desk}/layouts/pick",
        Line("Switched to another layout"),
    ),
    (
        "desk/{desk}/layouts/rename",
        Says(|deed| deed.named("Renamed a layout to", "name")),
    ),
    ("desk/{desk}/layouts/order", Line("Reordered the layouts")),
    ("desk/{desk}/layouts/remove", Line("Removed a layout")),
    ("desk/{desk}/layouts/copy", Line("Copied the layout")),
    ("desk/{desk}/chart/set_view", Line("Changed a chart's view")),
    (
        "desk/{desk}/chart/{pane}/set_view",
        Line("Changed a chart's view"),
    ),
    ("desk/{desk}/chart/set_width", Nothing),
    ("desk/{desk}/chart/{pane}/set_width", Nothing),
    (
        "desk/{desk}/chart/set_provider",
        Line("Changed a chart's data source"),
    ),
    (
        "desk/{desk}/chart/{pane}/set_provider",
        Line("Changed a chart's data source"),
    ),
    (
        "desk/{desk}/chart/undo",
        Says(|deed| stepped(deed, "Undid a chart edit")),
    ),
    (
        "desk/{desk}/chart/redo",
        Says(|deed| stepped(deed, "Redid a chart edit")),
    ),
    ("desk/{desk}/chart/{tool}", Says(charted)),
    ("desk/{desk}/chart/{pane}/{tool}", Says(charted)),
    (
        "desks/new",
        Says(|deed| (deed.named("Added the desk", "name")).filter(|_| deed.body["dry"] != true)),
    ),
    ("desks/order", Line("Reordered the desks")),
    (
        "desk/{desk}/write",
        Says(|deed| {
            let file = deed.body["file"].as_str()?;
            Some(match file.strip_prefix("documents/") {
                Some(document) => format!("Wrote the document “{document}”"),
                None => "Wrote the desk's instructions".to_string(),
            })
        }),
    ),
    (
        "desk/{desk}/indicators/write",
        Says(|deed| deed.named("Wrote the indicator", "name")),
    ),
    ("desk/{desk}/indicators/check", Nothing),
    ("desk/{desk}/indicators/compare", Nothing),
    (
        "desk/{desk}/indicators/{name}/seat",
        Says(|deed| deed.to_version(&format!("Set the indicator “{}”", deed.at[3]))),
    ),
    ("link/prefer", Line("Changed a routing preference")),
    (
        "desk/{desk}/series/add",
        Says(|deed| {
            let dataset = deed.body["dataset"].as_str()?;
            let name = dataset.split_once(':').map_or(dataset, |(_, name)| name);
            Some(format!("Added the series “{name}” to the chart"))
        }),
    ),
    (
        "desk/{desk}/series/remove",
        Line("Removed a series from the chart"),
    ),
    (
        "desk/{desk}/watches/add",
        Says(|deed| {
            (deed.price().map(|price| format!("Alert at {price}")))
                .or_else(|| deed.named("Alert", "name"))
                .or_else(|| deed.on_symbol("Alert on"))
                .or_else(|| Some("Alert on a drawing or indicator".to_string()))
        }),
    ),
    (
        "desk/{desk}/watches/edit",
        Says(|deed| {
            let to = deed.price().map(|price| format!(" to {price}"));
            Some(format!("Changed an alert{}", to.unwrap_or_default()))
        }),
    ),
    ("desk/{desk}/watches/pause", Line("Paused an alert")),
    ("desk/{desk}/watches/remove", Line("Removed an alert")),
    ("desk/{desk}/watches/clone", Line("Copied alerts")),
    ("desk/{desk}/watches/read", Nothing),
    (
        "desk/{desk}/watches/clear_log",
        Line("Cleared the alert log"),
    ),
    ("desk/{desk}/playbooks/run", Part),
    ("desk/{desk}/playbooks/{playbook}/run", Part),
    (
        "desk/{desk}/playbooks/{playbook}/seat",
        Says(|deed| deed.to_version(&format!("Set the playbook “{}”", deed.at[3]))),
    ),
    (
        "desk/{desk}/playbooks/write",
        Says(|deed| deed.named("Saved the playbook", "id")),
    ),
    ("desk/{desk}/instruments/compare", Nothing),
    ("desk/{desk}/studies/run", Line("Ran a study")),
    (
        "desk/{desk}/studies/{study}/cancel",
        Line("Stopped a study"),
    ),
    ("desk/{desk}/tables/{table}/cancel", Line("Stopped a table")),
    (
        "desk/{desk}/watchlist/add",
        Says(|deed| listed(deed, "Added", " to the watchlist")),
    ),
    (
        "desk/{desk}/watchlist/remove",
        Says(|deed| listed(deed, "Removed", " from the watchlist")),
    ),
    (
        "desk/{desk}/watchlist/set",
        Line("Changed what the watchlist shows"),
    ),
    (
        "desk/{desk}/watchlist/create",
        Says(|deed| deed.named("Added the watchlist", "name")),
    ),
    (
        "desk/{desk}/watchlist/rename",
        Says(|deed| deed.named("Renamed a watchlist to", "name")),
    ),
    (
        "desk/{desk}/watchlist/pick",
        Says(|deed| deed.named("Switched to the watchlist", "name")),
    ),
    (
        "desk/{desk}/watchlist/flag",
        Says(|deed| {
            deed.on_symbol(match deed.body["flag"].is_null() {
                true => "Unflagged",
                false => "Flagged",
            })
        }),
    ),
    (
        "desk/{desk}/watchlist/unflag_all",
        Line("Cleared every flag"),
    ),
    (
        "desk/{desk}/watchlist/copy",
        Says(|deed| deed.named("Copied a watchlist to", "name")),
    ),
    ("desk/{desk}/watchlist/clear", Line("Cleared the watchlist")),
    (
        "desk/{desk}/watchlist/delete",
        Says(|deed| deed.named("Deleted the watchlist", "name")),
    ),
    (
        "desk/{desk}/symbol_notes/add",
        Says(|deed| {
            (deed.on_symbol("Added a note on")).or_else(|| Some("Added a note".to_string()))
        }),
    ),
    ("desk/{desk}/symbol_notes/edit", Line("Edited a note")),
    ("desk/{desk}/symbol_notes/remove", Line("Removed a note")),
    ("desk/{desk}/notes/add", Line("Added a note to the desk")),
    ("desk/{desk}/switch", Line("Switched to another desk")),
    (
        "desk/{desk}/rename",
        Says(|deed| deed.named("Renamed the desk to", "name")),
    ),
    ("desk/{desk}/delete", Line("Deleted a desk")),
    (
        "ui/display_tz",
        Says(|deed| deed.named("Changed the time zone to", "display_tz")),
    ),
    (
        "ui/stage",
        Says(|deed| {
            let stage = deed.body["stage"].as_str()?;
            Some(format!("Switched the window to {stage}"))
        }),
    ),
    ("ui/cursor", Nothing),
    // The answer's own marks, which its next one replaces.
    ("ui/point", Nothing),
    ("ui/takeaway", Nothing),
    ("ui/sources", Nothing),
    (
        "ui/settings/set",
        Says(|deed| deed.named("Changed the setting", "key")),
    ),
    (
        "ui/sounds/add",
        Says(|deed| deed.named("Added the sound", "name")),
    ),
    (
        "ui/sounds/remove",
        Says(|deed| deed.named("Removed the sound", "name")),
    ),
    ("link/vault/lock", Line("Locked the vault")),
    ("link/vault/ttl", Line("Changed when the vault locks")),
    ("link/venue/link", Line("Linked an account")),
    ("link/venue/oauth", Line("Linked an account")),
    (ARM, Says(|deed| strategy(deed, "Armed"))),
    (RESUME, Says(|deed| strategy(deed, "Resumed"))),
    (
        "strategies/{desk}/{id}/{name}/halt",
        Says(|deed| strategy(deed, "Halted")),
    ),
    (
        "strategies/{desk}/{id}/{name}/disarm",
        Says(|deed| strategy(deed, "Disarmed")),
    ),
    ("plugins/{id}/write", Says(|deed| plugin(deed, "Wrote"))),
    ("plugins/{id}/edit", Says(|deed| plugin(deed, "Edited"))),
    ("plugins/{id}/check", Nothing),
    ("plugins/{id}/dismiss", Line("Dismissed a draft view")),
    ("plugins/{id}/provisional", Part),
    (
        "plugins/{id}/seat",
        Says(|deed| deed.to_version(&format!("Set the plugin “{}”", deed.at[1]))),
    ),
    ("link/venue/redirect", Line("Finished a sign-in")),
    ("link/venue/start", Line("Started a sign-in")),
    ("link/venue/cancel", Line("Cancelled a sign-in")),
    ("link/venue/unlink", Line("Unlinked an account")),
    ("link/data/link", Line("Linked a data source")),
    ("link/data/unlink", Line("Unlinked a data source")),
    ("link/data/reopen", Line("Reopened a data source")),
    ("link/data/sign_out", Line("Signed out of a data source")),
    ("link/venue/redetect", Line("Looked for brokerages again")),
    (
        "link/accounts/{handle}/approve",
        Line("Changed whether orders route to an account"),
    ),
    (
        "link/account/alias",
        Says(|deed| deed.named("Renamed an account to", "alias")),
    ),
    ("approvals/{id}/decline", Line("Declined a request")),
    ("ui/snapshot", Line("Saved a recording of the desk")),
    ("ui/quit", Nothing),
    ("ui/gone", Nothing),
    ("report/write", Line("Wrote a report")),
    ("report/send", Line("Sent a report")),
    ("agent/detect", Line("Looked for agents again")),
    ("agent/connect", Line("Connected an agent")),
    ("agent/disconnect", Line("Disconnected an agent")),
    ("channels/unlink", Line("Unlinked a message channel")),
    ("channels/send", Line("Sent a message")),
    ("voice/unlink", Line("Unlinked the voice")),
    ("remote/stop", Line("Stopped Remote Control")),
    ("remote/unlink", Line("Unlinked Remote Control")),
    ("remote/forget", Line("Forgot a phone")),
    ("remote/sign_out", Line("Signed a phone out")),
    // A guide's steps; what it links has a line of its own.
    ("flow/open", Nothing),
    ("flow/mark", Nothing),
    ("flow/need", Nothing),
    ("flow/pass", Nothing),
    ("flow/secret", Nothing),
];

/// A chart tool that moved no part: a removal took a drawn series, which is
/// none of the chart's own objects; any other left the chart as it was.
fn charted(deed: &Deed<'_>) -> Option<String> {
    matches!(
        deed.at.last(),
        Some(&("delete_object" | "remove_indicator"))
    )
    .then(|| "Removed a series from the chart".to_string())
}

/// ⌘Z or ⌘⇧Z, where a step was taken.
fn stepped(deed: &Deed<'_>, did: &str) -> Option<String> {
    (!deed.answer["act"].is_null()).then(|| did.to_string())
}

fn strategy(deed: &Deed<'_>, did: &str) -> Option<String> {
    Some(format!("{did} the strategy “{}”", deed.at[3]))
}

fn plugin(deed: &Deed<'_>, did: &str) -> Option<String> {
    Some(format!("{did} the plugin “{}”", deed.at[1]))
}

/// The line an agent's 2xx `POST` to `target` (its path past `/verb/`) leaves
/// under Stays where it moved no part: "Asked for" where `reply` says it waits
/// for the user, else [`LEAVES`]'s, else the plugin's whose verb it is.
#[must_use]
pub fn stays(
    target: &str,
    body: &[u8],
    reply: &super::Reply,
    plugins: &crate::plugin::Registry,
) -> Option<String> {
    let target = target.split('?').next().unwrap_or_default();
    let read = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap_or_default();
    if reply.status == 202 && read(&reply.body)["approval"].is_string() {
        let verb = crate::trading::stakes::verb_of(target, &read(body)).to_lowercase();
        return Some(format!("Asked for: {verb}"));
    }
    let leaves = (LEAVES.iter()).find(|(route, _)| taji_plugin::bind(route, target).is_some());
    match leaves {
        Some((_, Part | Nothing)) => None,
        Some((_, Line(said))) => Some((*said).to_string()),
        Some((_, Says(say))) => say(&Deed {
            at: target.split('/').collect(),
            body: read(body),
            answer: read(&reply.body),
        }),
        None => {
            let id = plugins.owner(target, true)?;
            let named = (plugins.manifests().into_iter()).find(|m| m.id == id)?;
            let verb = target.rsplit('/').next()?.replace('_', " ");
            Some(format!("Used {}: {verb}", named.name))
        }
    }
}

/// `route` with every segment `open…close` written `{}`.
pub(crate) fn erased(route: &str, open: char, close: char) -> String {
    (route.split('/'))
        .map(|s| {
            if s.starts_with(open) && s.ends_with(close) {
                "{}"
            } else {
                s
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// `a[/b]/{c,d}` as `a/c`, `a/d`, `a/b/c` and `a/b/d`.
fn expanded(span: &str) -> Vec<String> {
    if let Some((head, rest)) = span.split_once('[') {
        let (optional, tail) = rest.split_once(']').expect("a closed `[`");
        return [format!("{head}{tail}"), format!("{head}{optional}{tail}")]
            .iter()
            .flat_map(|s| expanded(s))
            .collect();
    }
    if let Some((head, rest)) = span.split_once('{') {
        let (words, tail) = rest.split_once('}').expect("a closed `{`");
        return (words.split(','))
            .flat_map(|w| expanded(&format!("{head}{w}{tail}")))
            .collect();
    }
    vec![span.to_string()]
}

/// One route the header table atop `mod.rs` documents: `GET` or `POST`, the
/// path as its cell spells it (a `GET`'s query cut), the query's words, the
/// row's Answer cell, and the refusal `(status, code)` pairs named in it.
pub struct Documented {
    pub method: &'static str,
    pub route: String,
    /// Each maximal run of `[a-z_]` directly before a `=` after the span's
    /// first `?`; empty on a `POST`.
    pub query: Vec<String>,
    pub answer: &'static str,
    /// The refusals `answer` names that are codes.
    pub refusals: Vec<RefusalCode>,
    /// The span names several routes (`/get/{bars,trades}`): its Answer is
    /// what they share.
    pub shared: bool,
}

fn is_refusal_code(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Extracts a refusal error code from a backticked span right after a status:
/// `` `code` ``, `` `code {fields}` ``, or `` `{"error": "code", ...}` `` / `` `{error: "code", ...}` ``.
fn parse_code_span(span: &str) -> Option<&str> {
    if is_refusal_code(span) {
        return Some(span);
    }
    if let Some((head, _)) = span.split_once(" {")
        && span.ends_with('}')
        && is_refusal_code(head)
    {
        return Some(head);
    }
    let rest = span
        .strip_prefix("{\"error\":")
        .or_else(|| span.strip_prefix("{error:"))?
        .trim_start();
    let rest = rest.strip_prefix('"')?;
    let (code, _) = rest.split_once('"')?;
    is_refusal_code(code).then_some(code)
}

fn is_generic_refusal_span(span: &str) -> bool {
    matches!(
        span,
        "{\"error\", \"reason\"}" | "{error, reason}" | "{\"error\", \"status\", \"path\"}"
    )
}

fn skip_parens(bytes: &[u8], mut pos: usize) -> usize {
    if bytes.get(pos) != Some(&b'(') {
        return pos;
    }
    let mut depth = 0_usize;
    while pos < bytes.len() {
        match bytes[pos] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return pos + 1;
                }
            }
            _ => {}
        }
        pos += 1;
    }
    pos
}

/// Each 4xx or 5xx status written in refusal form (`` 409 `…` ``, outside a
/// backticked span): its status and the byte after its opening backtick.
fn refusal_forms(answer: &str) -> Vec<(u16, usize)> {
    let bytes = answer.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut forms = Vec::new();
    let mut quoted = false;
    for i in 0..bytes.len() {
        if bytes[i] == b'`' {
            quoted = !quoted;
        } else if !quoted
            && matches!(bytes[i], b'4' | b'5')
            && (i == 0 || !(word(bytes[i - 1]) || bytes[i - 1] == b'~'))
            && let Some(digits) = answer.get(i..i + 3)
            && let Ok(status) = digits.parse::<u16>()
            && answer[i + 3..].starts_with(" `")
        {
            forms.push((status, i + 5));
        }
    }
    forms
}

/// Whether `answer` writes a status in refusal form.
#[cfg(test)]
pub(crate) fn has_refusal_form(answer: &str) -> bool {
    !refusal_forms(answer).is_empty()
}

/// Every `(status, code)` refusal pair a header Answer cell names, in order of
/// first appearance: `` 409 `a` ``, `` 409 `a`/`b` ``, `` 409 `a`, `b` or `c` ``
/// (each with an optional `` `{fields}` `` or `(gloss)` after it), a code with
/// its fields (`` `a {at}` ``, `` `{"error": "a", …}` ``), or
/// `` 400 `{error, reason}`: `a` ``.
#[must_use]
pub fn extract_refusals(answer: &str) -> Vec<(u16, String)> {
    let bytes = answer.as_bytes();
    // The backticked span opening at `at` (just past its backtick) and the byte after it.
    let span = |at: usize| {
        let len = answer.get(at..)?.find('`')?;
        Some((&answer[at..at + len], at + len + 1))
    };
    let mut out: Vec<(u16, String)> = Vec::new();
    let mut push = |status: u16, code: &str| {
        let entry = (status, code.to_string());
        if !out.contains(&entry) {
            out.push(entry);
        }
    };
    for (status, at) in refusal_forms(answer) {
        let Some((first, mut pos)) = span(at) else {
            continue;
        };
        if let Some(code) = parse_code_span(first) {
            push(status, code);
        } else if is_generic_refusal_span(first) {
            let after = pos + usize::from(bytes.get(pos) == Some(&b':'));
            if answer[after..].starts_with(" `")
                && let Some((next, end)) = span(after + 2)
                && let Some(code) = parse_code_span(next)
            {
                push(status, code);
                pos = end;
            }
        } else {
            continue;
        }
        loop {
            let mut p = pos;
            if answer[p..].starts_with(" `")
                && let Some((gloss, end)) = span(p + 2)
                && gloss.starts_with('{')
                && parse_code_span(gloss).is_none()
            {
                p = end;
            }
            if bytes.get(p) == Some(&b' ') {
                let after = skip_parens(bytes, p + 1);
                if after != p + 1 {
                    p = after;
                }
            }
            p += if bytes.get(p) == Some(&b'/') {
                1
            } else if answer[p..].starts_with(", ") {
                2
            } else if answer[p..].starts_with(" or ") {
                4
            } else {
                break;
            };
            let Some((next, end)) = (bytes.get(p) == Some(&b'`')).then(|| span(p + 1)).flatten()
            else {
                break;
            };
            let Some(code) = parse_code_span(next).filter(|code| *code != "reason") else {
                break;
            };
            push(status, code);
            pos = end;
        }
    }
    out
}

/// Every route of the header table, each `a[/b]/{c,d}` span expanded, in
/// table order; a route two rows spell alike is listed once per row.
#[must_use]
pub fn documented() -> Vec<Documented> {
    let mut out = Vec::new();
    for line in include_str!("mod.rs").lines() {
        let Some(row) = line.strip_prefix("//! | ") else {
            continue;
        };
        let (cell, answer) = row.split_once(" | ").unwrap_or((row, ""));
        let answer = answer.strip_suffix(" |").unwrap_or(answer);
        // A pair that is no code is the header's error, which `the_header_names_the_codes` catches.
        let refusals: Vec<RefusalCode> = (extract_refusals(answer).iter())
            .filter_map(|(_, code)| Code::parse(code).map(RefusalCode::from))
            .collect();
        for span in cell.split('`').skip(1).step_by(2) {
            let Some((method, path)) = (span.split_once(' '))
                .filter(|(method, path)| ["GET", "POST"].contains(method) && path.starts_with('/'))
            else {
                continue;
            };
            let method = if method == "GET" { "GET" } else { "POST" };
            let query = match (method, span.split_once('?')) {
                ("GET", Some((_, text))) => query_words(text),
                _ => Vec::new(),
            };
            let path = match method {
                "GET" => path
                    .split('?')
                    .next()
                    .unwrap_or(path)
                    .trim_end_matches('[')
                    .to_string(),
                _ => path.to_string(),
            };
            let routes = expanded(&path);
            let shared = routes.len() > 1;
            out.extend(routes.into_iter().map(|route| Documented {
                method,
                route,
                query: query.clone(),
                answer,
                refusals: refusals.clone(),
                shared,
            }));
        }
    }
    out
}

/// Each maximal run of `[a-z_]` directly before a `=` in `text`.
fn query_words(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    (text.match_indices('='))
        .filter_map(|(at, _)| {
            let start = (bytes[..at].iter())
                .rposition(|b| !(b.is_ascii_lowercase() || *b == b'_'))
                .map_or(0, |i| i + 1);
            (start < at).then(|| text[start..at].to_string())
        })
        .collect()
}

/// The gate of `POST /verb/<target>`: the first `CORE` row whose route binds
/// `target`, as [`crate::plugin::Registry::admits`] finds it; `None` where no
/// core row does.
#[must_use]
pub(crate) fn gate_of(target: &str) -> Option<Gate> {
    (CORE.iter())
        .find(|row| taji_plugin::bind(row.route, target).is_some())
        .map(|row| row.gate)
}

/// The areas the wire's routes fall in, as OpenAPI tags: `(tag, description, path prefixes)`.
/// A prefix matches its path whole or up to a `/`; the first area that matches is the route's.
pub(crate) const AREAS: &[(&str, &str, &[&str])] = &[
    (
        "Market data",
        "Bars, quotes, chains and every other data product, what the store holds, and the market socket.",
        &[
            "/get",
            "/fetch",
            "/held",
            "/read/data",
            "/verb/data",
            "/describe/data",
            "/read/options",
            "/read/calendar",
            "/read/seasonals",
            "/read/recorder",
            "/ws/market",
        ],
    ),
    (
        "Trading",
        "Each account's book, orders, drafts, plans, approvals and strategies.",
        &[
            "/read/trading",
            "/verb/trading",
            "/describe/trading",
            "/read/approvals",
            "/verb/approvals",
            "/read/strategies",
            "/verb/strategies",
        ],
    ),
    (
        "Desks and charts",
        "Desks, panes, charts, indicators, drawings, watchlists, alerts, studies and playbooks.",
        &[
            "/read/desk",
            "/read/playbooks",
            "/verb/desk",
            "/read/desks",
            "/verb/desks",
            "/describe/desk",
        ],
    ),
    (
        "Connections",
        "Linking providers and accounts: the forms, guided flows and keys.",
        &["/read/link", "/verb/link", "/read/flows", "/verb/flow"],
    ),
    (
        "Agent",
        "Your agent's sessions, tools and socket.",
        &["/read/agent", "/verb/agent", "/ws/agent"],
    ),
    (
        "Plugins",
        "Installed plugins, their pages and nodes, and the catalog of every part a desk is composed of.",
        &[
            "/read/plugins",
            "/verb/plugins",
            "/describe/plugins",
            "/plugin",
            "/read/catalog",
        ],
    ),
    (
        "Phone and channels",
        "Messaging channels and Remote Control.",
        &[
            "/read/channels",
            "/verb/channels",
            "/read/remote",
            "/verb/remote",
        ],
    ),
    (
        "Voice",
        "The realtime voice in front of your agent.",
        &["/read/voice", "/verb/voice", "/ws/voice"],
    ),
    (
        "Window",
        "The window's page, its state and quitting.",
        &["/app", "/read/ui", "/verb/ui", "/read/busy"],
    ),
    (
        "Wire",
        "The root, the route catalog, the OpenAPI document, the change feed, the event log and reports.",
        &[
            "/",
            "/read/routes",
            "/read/openapi",
            "/read/events",
            "/ws/live",
            "/read/{path}",
            "/describe/{path}",
            "/read/reports",
            "/verb/report",
            "/verb/clock",
        ],
    ),
];

/// The area a path falls in, per [`AREAS`].
#[must_use]
pub(crate) fn area(path: &str) -> Option<&'static str> {
    let under = |prefix: &str| {
        path == prefix
            || (prefix != "/"
                && path
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/')))
    };
    (AREAS.iter())
        .find(|(_, _, prefixes)| prefixes.iter().any(|p| under(p)))
        .map(|(name, ..)| *name)
}

/// Each shared `/get/{…}` header row as `(name, description)`: `data` (rules
/// every product shares), `cursor` (paging) and `hold` (streaming), written
/// once in the OpenAPI `Market data` tag.
#[must_use]
pub(crate) fn shared_data_rules() -> Vec<(&'static str, &'static str)> {
    let mut rules: Vec<(&'static str, &'static str)> = Vec::new();
    for d in documented() {
        if !(d.shared && d.route.starts_with("/get/")) {
            continue;
        }
        let name = if d.query.as_slice() == ["cursor"] {
            "cursor"
        } else if d.query.as_slice() == ["hold"] {
            "hold"
        } else {
            "data"
        };
        if !rules.iter().any(|(held, _)| *held == name) {
            rules.push((name, d.answer));
        }
    }
    rules
}

/// The core rows of `GET /read/routes`: one per documented `GET` and per
/// documented `POST` with a `CORE` row (keyed by its target under `/verb/`,
/// else by its whole path), a route documented twice once, its Answer cells
/// joined (shared `/get/{…}` rules live once in the OpenAPI `Market data` tag). A `POST`'s
/// schema is its [`super::answers::ASKS`] body; one ending `<tool>` is one row
/// per chart tool; a row whose last segment names a chart or layout tool takes
/// its description; a `GET` no tool calls (a socket, a page asset, a plugin's
/// page) names no effect.
static CORE_ROWS: LazyLock<Vec<Route>> = LazyLock::new(|| {
    let schemas: Vec<(&str, Schema)> = (taji_chart_objects::agent_tool_schemas().into_iter())
        .map(|(tool, schema)| (tool.strip_prefix("chart.").unwrap_or(tool), schema))
        .collect();
    let mut rows: Vec<(String, Route)> = Vec::new();
    for Documented {
        method,
        route,
        answer,
        refusals,
        shared,
        ..
    } in documented()
    {
        let (scopes, effect) = if method == "GET" {
            let tool_less = ["/ws/", "/app/", "/plugin/"]
                .iter()
                .any(|prefix| route.starts_with(prefix));
            (
                get_scopes(route.trim_start_matches('/')),
                (!tool_less).then_some(Effect::Read),
            )
        } else {
            let target = erased(route.strip_prefix("/verb/").unwrap_or(&route), '<', '>');
            match CORE
                .iter()
                .find(|row| erased(row.route, '{', '}') == target)
            {
                Some(row) => (row.scopes, Some(row.effect)),
                None => continue,
            }
        };
        let tools: Vec<Option<&str>> = match route.strip_suffix("<tool>") {
            Some(_) if method == "POST" => super::CHART_VERBS.iter().map(|t| Some(*t)).collect(),
            _ => vec![None],
        };
        for tool in tools {
            let route = match tool {
                Some(tool) => route.replace("<tool>", tool),
                None => route.clone(),
            };
            let key = format!("{method} {}", erased(&route, '<', '>'));
            // A target documented twice is one row whose summary and doc say both, the second
            // under its own spelling where that differs (`<order>`, `<id>`). Shared `/get/{…}`
            // rows live once in OpenAPI `tags` instead of repeating on every product row.
            if let Some((_, held)) = rows.iter_mut().find(|(held, _)| *held == key) {
                for r in &refusals {
                    if !held.refusals.contains(r) {
                        held.refusals.push(*r);
                    }
                }
                if shared && route.starts_with("/get/") {
                    continue;
                }
                let spelled = held.route != route;
                if !shared {
                    held.summary.push_str(" | ");
                    if spelled {
                        held.summary.push_str(&format!("{route}: "));
                    }
                    held.summary.push_str(&summary(answer));
                }
                held.doc.push('\n');
                if spelled {
                    held.doc.push_str(&format!("{route}: "));
                }
                held.doc.push_str(answer);
                continue;
            }
            let last = route.rsplit('/').next().unwrap_or_default();
            let description = (schemas.iter())
                .find(|(short, _)| *short == last)
                .and_then(|(_, schema)| schema.get("description")?.as_str());
            let body = super::answers::body(&key);
            rows.push((
                key,
                Route {
                    method: if method == "GET" {
                        Method::Get
                    } else {
                        Method::Post
                    },
                    route,
                    scopes: scopes.to_vec(),
                    effect,
                    summary: summary(description.unwrap_or(answer)),
                    doc: description
                        .map_or_else(|| answer.to_string(), |d| format!("{d}\n{answer}")),
                    schema: body,
                    refusals: refusals.clone(),
                    plugin: None,
                },
            ));
        }
    }
    (rows.into_iter())
        .map(|(_, mut row)| {
            if let Some(words) = super::coverage::data_route_words(&row.route) {
                row.schema = Some(Schema::try_from(words).expect("an object"));
            }
            let product = row
                .route
                .strip_prefix("/get/")
                .and_then(DataProduct::of_wire);
            if let Some(schema) = product.and_then(product_columns) {
                let columns: Vec<String> = (schema.fields().iter())
                    .map(|f| {
                        let nullable = if f.is_nullable() { "?" } else { "" };
                        format!("{} {}{nullable}", f.name(), f.data_type())
                    })
                    .collect();
                row.doc
                    .push_str(&format!("\nColumns: {}", columns.join(", ")));
            }
            row
        })
        .collect()
});

/// The typed rows a core product's row states as `Columns:`; `None` for one
/// it states none of.
pub(crate) fn product_columns(product: DataProduct) -> Option<arrow::datatypes::SchemaRef> {
    DataProduct::ALL
        .contains(&product)
        .then(|| taji_trading::hub::answer_schema(product))?
}

/// At most this many chars of a row's `summary`.
const SUMMARY_CHARS: usize = 160;

/// `text`'s first clause: up to the first ` — `, `; ` or `. ` outside
/// backticks and parentheses, at most [`SUMMARY_CHARS`] chars.
fn summary(text: &str) -> String {
    let mut quoted = false;
    let mut depth = 0_usize;
    let mut end = text.len();
    for (i, c) in text.char_indices() {
        match c {
            '`' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            _ if !quoted
                && depth == 0
                && [" — ", "; ", ". "]
                    .iter()
                    .any(|stop| text[i..].starts_with(stop)) =>
            {
                end = i + usize::from(c == '.');
                break;
            }
            _ => {}
        }
    }
    let clause = &text[..end];
    match clause.char_indices().nth(SUMMARY_CHARS - 1) {
        Some((at, _)) => format!("{}…", &clause[..at]),
        None => clause.to_string(),
    }
}

/// A plugin verb's route with each `{x}` spelled `<x>`, as the header table does.
fn spelled(route: &str) -> String {
    (route.split('/'))
        .map(
            |s| match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => format!("<{name}>"),
                None => s.to_string(),
            },
        )
        .collect::<Vec<_>>()
        .join("/")
}

/// Core product `product`'s `GET /read/routes` summary; `None` for a word no
/// core row reads.
pub(crate) fn product_summary(product: &str) -> Option<String> {
    core_product(product).map(|row| row.summary.clone())
}

/// Core product `product`'s `GET /get/<product>` row; `None` for a word no
/// core row reads.
pub(crate) fn core_product(product: &str) -> Option<&'static Route> {
    let route = format!("/get/{product}");
    CORE_ROWS.iter().find(|row| row.route == route)
}

/// The cached core rows of `GET /read/routes`.
#[cfg(test)]
pub(crate) fn core_rows() -> &'static [Route] {
    &CORE_ROWS
}

/// `GET /read/routes`: the core rows then each enabled plugin's verbs (all
/// `asks`: a manifest declares no effect) and products (`read`), read now.
#[must_use]
pub fn catalog(plugins: &crate::plugin::Registry) -> Catalog {
    let mut rows = CORE_ROWS.clone();
    for m in plugins.enabled_manifests() {
        for verb in &m.verbs {
            rows.push(Route {
                method: Method::Post,
                route: format!("/verb/{}", spelled(&verb.route)),
                scopes: verb.scopes.clone(),
                effect: Some(Effect::Asks),
                summary: summary(&verb.description),
                doc: verb.description.clone(),
                schema: Some(
                    Schema::try_from(verb.schema.clone())
                        .expect("a manifest's schema is an object"),
                ),
                refusals: Vec::new(),
                plugin: Some(m.id.clone()),
            });
        }
        rows.extend(m.products.iter().map(|product| plugin_product(&m, product)));
    }
    Catalog {
        version: crate::VERSION,
        api: API,
        rows,
        refusals: EVERY_ROUTE_REFUSALS
            .iter()
            .copied()
            .map(RefusalCode::from)
            .collect(),
    }
}

/// `m`'s product's `GET /get/<id>.<name>` row: `{symbols, from, to, limit,
/// provider, where, sort_by}` as a core read types them, then its words as declared.
pub(crate) fn plugin_product(
    m: &taji_plugin::Manifest,
    product: &taji_plugin::ProductDecl,
) -> Route {
    let fixed = [
        "symbols", "from", "to", "limit", "provider", "where", "sort_by", "calc",
    ]
    .map(|w| {
        let schema = super::coverage::data_word(w).expect("a core read word");
        (w.to_string(), schema)
    });
    let declared =
        (product.words.iter()).map(|w| (w.name.clone(), taji_indicators_host::property(w)));
    let properties: Map<String, Value> = fixed.into_iter().chain(declared).collect();
    let columns: Vec<String> = (product.columns.iter())
        .map(|c| {
            let kind = json!(c.r#type);
            let kind = kind.as_str().unwrap_or_default();
            format!("{} {kind}{}", c.name, if c.nullable { "?" } else { "" })
        })
        .collect();
    Route {
        method: Method::Get,
        route: format!("/get/{}.{}", m.id, product.name),
        scopes: ANY.to_vec(),
        effect: Some(Effect::Read),
        summary: summary(&product.description),
        doc: format!("{}\nColumns: {}", product.description, columns.join(", ")),
        schema: Some(
            Schema::try_from(json!({
                "type": "object",
                "additionalProperties": false,
                "properties": properties,
            }))
            .expect("an object"),
        ),
        refusals: Vec::new(),
        plugin: Some(m.id.clone()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The sheet moves only on a mark: an agent that does a step and marks
    /// nothing leaves the user clicking Next through what it already did.
    #[test]
    fn the_flow_walk_has_the_agent_mark_each_step_it_does() {
        let flows = (documented().into_iter())
            .find(|d| d.method == "GET" && d.route == "/read/flows")
            .unwrap();
        assert!(
            flows.answer.contains("`flow/mark {flow, step}`"),
            "{}",
            flows.answer
        );
    }

    #[test]
    fn every_header_verb_has_one_row() {
        // A tokenless post (`/app/token`, the phone's sign-in) has no scopes, so no `CORE` row.
        let header: BTreeSet<String> = (documented().iter())
            .filter(|d| d.method == "POST" && !super::super::tokenless("POST", &d.route, None))
            .map(|d| erased(d.route.strip_prefix("/verb/").unwrap_or(&d.route), '<', '>'))
            .collect();
        let core: Vec<String> = CORE.iter().map(|r| erased(r.route, '{', '}')).collect();
        let rows: BTreeSet<String> = core.iter().cloned().collect();
        assert_eq!(rows.len(), core.len(), "two `CORE` rows are one route");
        assert_eq!(
            header.difference(&rows).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "in the header, no `CORE` row"
        );
        assert_eq!(
            rows.difference(&header).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "a `CORE` row, not in the header"
        );
    }

    /// The catalog's core `POST` rows are `CORE`, one each, and every
    /// documented `GET` is a row, taking the scopes the wire admits.
    #[test]
    fn the_catalog_is_core_and_every_header_get() {
        let rows: Vec<Value> = CORE_ROWS.iter().map(super::super::to_wire).collect();
        let of = |method: &str| -> Vec<String> {
            (rows.iter())
                .filter(|r| r["method"] == method)
                .map(|r| erased(r["route"].as_str().unwrap_or_default(), '<', '>'))
                .collect()
        };
        // A chart tool's row is its `<tool>` row's, with the name erased.
        let posts: BTreeSet<String> = (of("POST").iter())
            .map(|r| r.strip_prefix("/verb/").unwrap_or(r).to_string())
            .map(|r| match r.rsplit_once('/') {
                Some((head, last)) if super::super::CHART_VERBS.contains(&last) => {
                    format!("{head}/{{}}")
                }
                _ => r,
            })
            .collect();
        let core: BTreeSet<String> = CORE.iter().map(|r| erased(r.route, '{', '}')).collect();
        assert_eq!(posts, core);
        let gets: BTreeSet<String> = of("GET").into_iter().collect();
        for d in documented().iter().filter(|d| d.method == "GET") {
            assert!(gets.contains(&erased(&d.route, '<', '>')), "{}", d.route);
        }
        let row = |route: &str| {
            (rows.iter())
                .find(|r| r["route"] == route)
                .unwrap_or_else(|| panic!("{route}"))
        };
        assert_eq!(
            row("/read/plugins/index")["scopes"],
            json!(["local", "page", "sheet"])
        );
        assert_eq!(
            row("/read/desks")["scopes"],
            json!(["local", "agent", "page", "sheet"])
        );
        assert_eq!(
            row("/verb/plugins/install")["scopes"],
            json!(["local", "sheet"])
        );
        assert!(row("/verb/desk/<id>/layout/set_layout")["schema"].is_object());
        for (route, effect) in [
            ("/fetch", "asks"),
            ("/verb/desks/new", "write"),
            ("/verb/trading/orders/<class>/place", "order"),
            ("/read/desks", "read"),
            ("/read/events", "read"),
        ] {
            assert_eq!(row(route)["effect"], json!(effect), "{route}");
        }
        for route in ["/read/events", "/read/flows"] {
            assert_eq!(
                row(route)["scopes"],
                json!(["local", "agent", "page", "sheet"]),
                "{route}"
            );
        }
        assert!(row("/ws/live").get("effect").is_none());
        for r in rows.iter().filter(|r| r["method"] == "POST") {
            assert!(r["effect"].is_string(), "{}", r["route"]);
        }
        for route in [
            "/verb/desk/<id>/chart/add_annotation",
            "/verb/desk/<id>/chart/<pane>/set_anchors",
        ] {
            assert!(row(route)["schema"].is_object(), "{route}");
        }
        assert!(
            rows.iter()
                .all(|r| !r["route"].as_str().unwrap().ends_with("/<tool>"))
        );
        assert!(row("/read/desks").get("schema").is_none());
        // `read/desks` is two rows of the header: one row, both Answers.
        assert!(row("/read/desks")["doc"].as_str().unwrap().contains('\n'));
        assert_eq!(row("/read/routes")["summary"], json!("200 `Catalog`"));
        // A product's summary and doc are its own row's text; shared `/get/` rules live once in the `Market data` tag.
        assert_eq!(
            row("/get/bars")["summary"],
            json!("OHLCV bars of each item at a `timeframe`, over a span or a tail.")
        );
        assert!(
            !row("/get/bars")["doc"]
                .as_str()
                .unwrap()
                .contains("the rules every data product shares")
        );
        let rules: Vec<&str> = shared_data_rules().into_iter().map(|(r, _)| r).collect();
        assert_eq!(rules, ["data", "cursor", "hold"]);
        for r in rows.iter() {
            for said in r["summary"].as_str().unwrap().split(" | ") {
                let said = said.split_once(": ").map_or(said, |(_, s)| s);
                assert!(said.chars().count() <= SUMMARY_CHARS + 1, "{said}");
            }
        }
        // A `. ` in parentheses ends no clause.
        assert!(
            row("/verb/desk/<id>/chart/add_indicator")["summary"]
                .as_str()
                .unwrap()
                .contains("(e.g. ")
        );
        // A target documented under two spellings says both.
        let reprice = row("/verb/trading/<acct>/orders/<order>/reprice");
        assert!(
            (reprice["summary"].as_str().unwrap())
                .contains(" | /verb/trading/<acct>/orders/<id>/reprice: "),
            "{}",
            reprice["summary"]
        );
    }

    /// Every typed body is its row's `schema`, its `$ref`s naming components
    /// `document()` publishes (including `<name>Ask` renamings), with no
    /// inlined `$defs`.
    #[test]
    fn every_row_schema_refs_a_document_component() {
        fn refs<'a>(schema: &'a Value, out: &mut Vec<&'a str>) {
            match schema {
                Value::Object(members) => {
                    out.extend(members.get("$ref").and_then(Value::as_str));
                    members.values().for_each(|v| refs(v, out));
                }
                Value::Array(items) => items.iter().for_each(|v| refs(v, out)),
                _ => {}
            }
        }
        let document = super::super::answers::document(&crate::plugin::Registry::default());
        let components = document["components"]["schemas"]
            .as_object()
            .expect("document components");
        let rows: Vec<Value> = CORE_ROWS.iter().map(super::super::to_wire).collect();
        for ask in super::super::answers::ASKS {
            let key = erased(ask.key, '<', '>');
            let row = (rows.iter())
                .find(|r| {
                    format!(
                        "{} {}",
                        r["method"].as_str().unwrap(),
                        erased(r["route"].as_str().unwrap(), '<', '>')
                    ) == key
                })
                .unwrap_or_else(|| panic!("{key}: no row"));
            assert!(row["schema"].is_object(), "{key}: no schema");
            assert!(
                row["schema"].get("$defs").is_none(),
                "{key}: schema inlines $defs"
            );
        }
        for row in &rows {
            let Some(schema) = row.get("schema").filter(|s| s.is_object()) else {
                continue;
            };
            let mut held = Vec::new();
            refs(schema, &mut held);
            for to in held {
                let name = to
                    .strip_prefix("#/components/schemas/")
                    .unwrap_or_else(|| panic!("{}: `{to}` is not a component ref", row["route"]));
                assert!(
                    components.contains_key(name),
                    "{}: `{to}` names no component in document()",
                    row["route"]
                );
            }
        }
        let placing = (rows.iter())
            .find(|r| r["route"] == "/verb/trading/orders/<class>/place")
            .unwrap();
        assert_eq!(placing["schema"]["required"], json!(["kind"]));
        assert_eq!(
            placing["schema"]["properties"]["kind"]["$ref"],
            json!("#/components/schemas/OrderKindAsk")
        );
    }

    /// `/verb/trading/orders/<class>/place` exposes the refusal codes its
    /// header cell names, and the guard fails on a constructed refusal outside
    /// the row while admitting listed and every-route codes.
    #[test]
    fn place_row_names_its_refusals_and_guard_rejects_unlisted() {
        let place = (CORE_ROWS.iter())
            .find(|r| r.route == "/verb/trading/orders/<class>/place")
            .expect("place row");
        for (status, code) in [
            (409, "no_route"),
            (409, "not_bound"),
            (422, "intent_id_reused"),
            (409, "in_flight"),
            (409, "held"),
            (400, "continuous"),
            (404, "account"),
        ] {
            assert!(
                place
                    .refusals
                    .iter()
                    .any(|r| r.status == status && r.code.as_str() == code),
                "missing {status} `{code}` in {:?}",
                place.refusals
            );
        }
        assert_eq!(
            super::super::answers::refusal_conforms(
                "POST",
                "/verb/trading/orders/equity/place",
                409,
                "no_route",
            ),
            Ok(())
        );
        assert_eq!(
            super::super::answers::refusal_conforms(
                "POST",
                "/verb/trading/orders/equity/place",
                400,
                "bad_ask",
            ),
            Ok(())
        );
        assert!(
            super::super::answers::refusal_conforms(
                "POST",
                "/verb/trading/orders/equity/place",
                409,
                "unlisted_fake_code",
            )
            .is_err(),
            "guard must reject a refusal code outside the row and every-route list"
        );
    }

    /// `plugins/install` names the refusals `Installed::install` gives past
    /// the registry's: a locked vault where another publisher's package must
    /// forget the link, and a record or data budget that cannot be written.
    #[test]
    fn the_install_row_names_vault_and_io() {
        let install = (CORE_ROWS.iter())
            .find(|r| r.route == "/verb/plugins/install")
            .expect("install row");
        for (status, code) in [(409, "vault"), (500, "io")] {
            assert!(
                (install.refusals.iter()).any(|r| r.status == status && r.code.as_str() == code),
                "missing {status} `{code}` in {:?}",
                install.refusals
            );
        }
    }

    /// Any header cell that writes a status number in refusal form
    /// (`<4xx|5xx> `...``) must yield at least one `(status, code)` pair.
    #[test]
    fn every_refusal_form_cell_yields_a_pair() {
        let unparsed: Vec<String> = documented()
            .into_iter()
            .filter(|d| has_refusal_form(d.answer) && d.refusals.is_empty())
            .map(|d| format!("{} {}", d.method, d.route))
            .collect();
        assert!(
            unparsed.is_empty(),
            "header cells with refusal form yielding no (status, code) pair: {unparsed:?}"
        );
    }

    /// Each data product is a header row of its own, its doc opening with
    /// what is true of it; no `/get/<product>` row stands for them all.
    #[test]
    fn every_product_is_its_own_header_row() {
        for product in DataProduct::ALL {
            let route = format!("/get/{}", product.wire());
            let own = (documented().into_iter())
                .find(|d| d.method == "GET" && d.route == route)
                .unwrap_or_else(|| panic!("{route}: no header row"));
            let row = (CORE_ROWS.iter())
                .find(|r| r.route == route)
                .unwrap_or_else(|| panic!("{route}: no catalog row"));
            assert!(row.doc.starts_with(own.answer), "{route}");
        }
        assert!(CORE_ROWS.iter().all(|r| r.route != "/get/<product>"));
    }

    #[test]
    fn no_row_begins_with_a_binding() {
        for row in CORE {
            assert!(!row.route.starts_with('{'), "{}", row.route);
        }
    }

    #[test]
    fn rows_that_bind_one_target_agree() {
        for (i, a) in CORE.iter().enumerate() {
            for b in &CORE[i + 1..] {
                if overlap(a.route, b.route) && !a.route.starts_with("trading/orders/{class}/") {
                    assert_eq!(
                        (a.scopes, a.gate, a.effect),
                        (b.scopes, b.gate, b.effect),
                        "`{}` and `{}`",
                        a.route,
                        b.route
                    );
                }
            }
        }
    }

    /// The `asks` rows no gate holds.
    const ASKS: [&str; 26] = [
        "/fetch",
        "data/dump",
        "desk/{desk}/delete",
        "desk/{desk}/layout/remove_pane",
        "desk/{desk}/layout/set_kind",
        "desk/{desk}/layout/close_pane",
        "desk/{desk}/layouts/remove",
        "desk/{desk}/series/remove",
        "desk/{desk}/watches/remove",
        "desk/{desk}/watches/clear_log",
        "desk/{desk}/watchlist/remove",
        "desk/{desk}/watchlist/unflag_all",
        "desk/{desk}/watchlist/clear",
        "desk/{desk}/watchlist/delete",
        "desk/{desk}/symbol_notes/remove",
        "ui/sounds/remove",
        "ui/quit",
        "report/send",
        "channels/unlink",
        "voice/unlink",
        "remote/stop",
        "remote/unlink",
        "remote/forget",
        "remote/sign_out",
        ARM,
        RESUME,
    ];

    /// An account's trading row is `stage` where [`STAGED`] names it, else `order`, an
    /// `Always` or `Hand` one `asks`, [`ASKS`] the ungated `asks`, every other
    /// `write`; a path outside `/verb/` is never held, since an approved act is
    /// re-sent under `/verb/`.
    #[test]
    fn every_row_has_the_effect_its_kind_names() {
        let mut asked = Vec::new();
        for row in CORE {
            let want = if STAGED.contains(&row.route) {
                Effect::Stage
            } else if row.route.starts_with("trading/") && row.route != RESUME_TRADING {
                Effect::Order
            } else if matches!(row.gate, Gate::Always | Gate::Hand) || ASKS.contains(&row.route) {
                Effect::Asks
            } else {
                Effect::Write
            };
            assert_eq!(row.effect, want, "{}", row.route);
            if row.effect == Effect::Asks && row.gate == Gate::None {
                assert!(row.scopes.contains(&Agent), "{}", row.route);
                asked.push(row.route);
            }
            if row.route.starts_with('/') {
                assert_eq!(row.gate, Gate::None, "{}", row.route);
            }
        }
        assert_eq!(asked.iter().collect::<BTreeSet<_>>(), ASKS.iter().collect());
        assert_eq!(asked.len(), ASKS.len());
    }

    /// The run's four tokens and the scope each holds.
    const TOKENS: [(&str, Scope); 4] = [
        (super::super::tests::TOKEN, Local),
        (super::super::tests::AGENT, Agent),
        ("test-page", Page),
        ("test-sheet", Sheet),
    ];

    /// The wire over an `answer` that counts its calls and answers 200 `{}`,
    /// its agent unbudgeted.
    fn counted() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let heard = calls.clone();
        let addr = super::super::tests::unbudgeted_wire(move |_| {
            heard.fetch_add(1, Ordering::SeqCst);
            super::super::Reply::json(200, &json!({}))
        });
        (addr, calls)
    }

    /// An answer's status and `error`.
    fn refusal((status, body): (u16, String)) -> (u16, Value) {
        let body: Value = serde_json::from_str(&body).unwrap_or_default();
        (status, body["error"].clone())
    }

    /// Each `CORE` row, its bindings filled, answers a token its scopes omit
    /// 403 `scope`, and a token they hold neither that nor 404 `unknown_route`.
    #[test]
    fn every_post_answers_as_its_row_says() {
        let (addr, _) = counted();
        for row in CORE {
            let route = erased(row.route, '{', '}').replace("{}", "x");
            let path = if route.starts_with('/') {
                route
            } else {
                format!("/verb/{route}")
            };
            for (token, scope) in TOKENS {
                let got = refusal(super::super::tests::post_as(addr, token, &path, "{}"));
                if row.scopes.contains(&scope) {
                    assert_ne!(got, (403, json!("scope")), "{path} as {scope}");
                    assert_ne!(got, (404, json!("unknown_route")), "{path} as {scope}");
                } else {
                    assert_eq!(got, (403, json!("scope")), "{path} as {scope}");
                }
            }
        }
    }

    /// A registry holding one plugin, whose verb is `echo/{who}/say`.
    fn echoing() -> crate::plugin::Registry {
        let echo = r#"id = "echo"
name = "Echo"
version = "0.1.0"

[[kernel.verbs]]
route = "echo/{who}/say"
scopes = ["local", "agent", "page"]
description = "Says."
schema = { type = "object" }
"#;
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = crate::plugin::Registry::new(&wake, None);
        registry.add(crate::plugin::tests::of(echo), &wake, None);
        registry
    }

    /// A route the agent may post that `LEAVES` does not sort would change what
    /// the trader sees with no word of it on the request's row; one behind a
    /// row that binds it first would be worded as another.
    #[test]
    fn request_files_sorts_every_post_the_agent_may_make() {
        let made: BTreeSet<&str> = (CORE.iter())
            .filter(|row| row.scopes.contains(&Agent))
            .map(|row| row.route)
            .collect();
        let sorted: BTreeSet<&str> = LEAVES.iter().map(|(route, _)| *route).collect();
        assert_eq!(sorted, made);
        for (at, (route, _)) in LEAVES.iter().enumerate() {
            let target = erased(route, '{', '}').replace("{}", "x");
            let first =
                (LEAVES.iter()).position(|(route, _)| taji_plugin::bind(route, &target).is_some());
            assert_eq!(first, Some(at), "{route}");
        }
    }

    /// Each kind of line: a fixed one, one that names its thing, a parked act,
    /// a plugin's verb, and the acts that leave none.
    #[test]
    fn request_files_an_act_in_the_traders_words() {
        let registry = echoing();
        let desk = "desk/00000000-0000-0000-0000-000000000001";
        let changed = json!({"node": "x"});
        let parked = json!({"approval": "00000000-0000-0000-0000-000000000002",
            "expires_at": 1, "window": true, "summary": "draft/place on taji_sim"});
        for (target, body, status, answer, want) in [
            (
                format!("{desk}/watches/add"),
                json!({"symbol": "equity:AAPL", "when": "crosses", "price": 142.3}),
                200,
                &changed,
                Some("Alert at 142.30"),
            ),
            (
                format!("{desk}/watches/add"),
                json!({"symbol": "equity:AAPL", "when": "moving_up", "value": 2, "bars": 5}),
                200,
                &changed,
                Some("Alert on AAPL"),
            ),
            (
                format!("{desk}/watchlist/add"),
                json!({"symbol": "equity:NVDA"}),
                200,
                &changed,
                Some("Added NVDA to the watchlist"),
            ),
            (
                format!("{desk}/watchlist/remove"),
                json!({"symbol": "###Growth"}),
                200,
                &changed,
                Some("Removed the section “Growth” from the watchlist"),
            ),
            (
                format!("{desk}/studies/run"),
                json!({}),
                200,
                &changed,
                Some("Ran a study"),
            ),
            (
                format!("{desk}/chart/7/delete_object"),
                json!({"id": "00000000-0000-0000-0000-000000000003"}),
                200,
                &changed,
                Some("Removed a series from the chart"),
            ),
            (
                format!("{desk}/chart/undo"),
                json!({}),
                200,
                &json!({"node": "x", "act": null}),
                None,
            ),
            (
                format!("{desk}/chart/7/set_symbol"),
                json!({"symbol": "equity:AAPL"}),
                200,
                &changed,
                None,
            ),
            (
                format!("{desk}/layout/focus_pane"),
                json!({"pane_id": 7}),
                200,
                &changed,
                None,
            ),
            (
                "desks/new".to_string(),
                json!({"name": "Earnings", "dry": true}),
                200,
                &changed,
                None,
            ),
            (
                "trading/taji_sim/draft/stage".to_string(),
                json!({"symbol": "equity:AAPL", "side": "buy", "qty": 10}),
                200,
                &changed,
                Some("Drafted an order for AAPL"),
            ),
            (
                "trading/taji_sim/draft/place".to_string(),
                json!({"rev": "00000000-0000-0000-0000-000000000004"}),
                202,
                &json!({"node": "x", "intent_id": "00000000-0000-0000-0000-000000000005"}),
                Some("Placed an order"),
            ),
            (
                "trading/taji_sim/draft/place".to_string(),
                json!({"rev": "00000000-0000-0000-0000-000000000004"}),
                202,
                &parked,
                Some("Asked for: place order"),
            ),
            (
                "trading/taji_sim/positions/equity:AAPL/close".to_string(),
                json!({}),
                202,
                &changed,
                Some("Sent an order to close AAPL"),
            ),
            (
                "echo/me/say".to_string(),
                json!({}),
                200,
                &changed,
                Some("Used Echo: say"),
            ),
        ] {
            let reply = super::super::Reply::json(status, answer);
            let body = body.to_string();
            let said = stays(&target, body.as_bytes(), &reply, &registry);
            assert_eq!(said.as_deref(), want, "{target} {body}");
        }
    }

    /// A `POST` no row binds is 404 `unknown_route` under every token, and no
    /// handler hears it; a plugin's verb is bound under `/verb/` alone.
    #[test]
    fn an_unlisted_post_is_no_route_before_a_handler() {
        let (addr, calls) = counted();
        let unlisted = [
            "/nope",
            "/verb/nope",
            "/verb/fetch",
            "/verb//fetch",
            "/verb/ui//quit",
            "/fetch/x",
            "/read/desks",
            "/",
        ];
        for path in unlisted {
            for (token, _) in TOKENS {
                let got = refusal(super::super::tests::post_as(addr, token, path, "{}"));
                assert_eq!(got, (404, json!("unknown_route")), "{path} as {token}");
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        let addr = super::super::tests::wire_over(Arc::new(echoing()));
        let post = |path: &str| {
            refusal(super::super::tests::post_as(
                addr,
                super::super::tests::TOKEN,
                path,
                "{}",
            ))
        };
        assert_eq!(post("/echo/x/say"), (404, json!("unknown_route")));
        assert_ne!(post("/verb/echo/x/say"), (404, json!("unknown_route")));
    }

    /// Every `POST` outside `/verb/` the header documents is refused for its
    /// missing token, but the one that buys a token, which reads the nonce.
    #[test]
    fn only_the_token_post_answers_without_a_token() {
        let (addr, _) = counted();
        let outside: Vec<String> = (documented().into_iter())
            .filter(|d| d.method == "POST" && !d.route.starts_with("/verb/"))
            .map(|d| d.route)
            .collect();
        assert!(outside.iter().any(|r| r == APP_TOKEN), "{outside:?}");
        for path in outside {
            let (status, body) = super::super::tests::http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n{{}}"
                ),
            );
            let token = body.contains("x-taji-token");
            assert_eq!((status, token), (401, path != APP_TOKEN), "{path}: {body}");
        }
    }

    /// The verbs that open or wipe the vault, set the data budget, set
    /// approvals, approve what the agent asked or take it into the ticket, start the Agent panel on a
    /// flow, stop its chat or take the flow back, opt a plugin in to
    /// trade live or out, and resume halted trading.
    const HUMAN_VERBS: [&str; 16] = [
        "link/vault/mint",
        "link/vault/forget",
        "link/vault/unlock",
        "link/vault/rekey",
        "link/vault/prove",
        "link/vault/unlock_device",
        "link/vault/enroll_device",
        "link/data/budget",
        "link/accounts/{handle}/approvals",
        "approvals/{id}/approve",
        "approvals/{id}/edit",
        "flow/hand",
        "flow/take",
        "agent/cancel",
        "plugins/live",
        RESUME_TRADING,
    ];

    /// Halted trading resumed: the one `trading/` row that is no account's.
    const RESUME_TRADING: &str = "trading/resume";

    /// The verbs whose nonce buys a token at the tokenless `POST /app/token`.
    const MINTS: [&str; 2] = ["ui/open", "ui/sheet"];

    /// W6: local, your agent and the sheet arm and resume, never
    /// a page, and both are the MCP `commit` tool's, an MCP client asking
    /// before either; no approval gate on the row: the kernel's answer
    /// parks your agent's ask per key ([`super::strategies::parked`]).
    #[test]
    fn arm_and_resume_are_the_agents_commit_tool() {
        assert_eq!(API, "0.13.0");
        for route in [ARM, RESUME] {
            let row = (CORE.iter()).find(|r| r.route == route).expect(route);
            assert_eq!(row.scopes, [Local, Agent, Sheet], "{route}");
            assert_eq!(
                (row.effect, row.gate),
                (Effect::Asks, Gate::None),
                "{route}"
            );
        }
    }

    /// No Agent panel verb is the agent's or the sheet's, and no verb that opens
    /// or wipes the vault, sets the data budget or approvals, approves, or
    /// mints a nonce is the agent's: a nonce would buy it the page's token.
    #[test]
    fn the_agent_reaches_no_human_verb() {
        let panel: Vec<&Row> = (CORE.iter())
            .filter(|r| r.route.starts_with("agent/") && r.scopes == WINDOW)
            .collect();
        let human: Vec<&Row> = (CORE.iter())
            .filter(|r| HUMAN_VERBS.contains(&r.route) || MINTS.contains(&r.route))
            .collect();
        assert!(!panel.is_empty());
        assert_eq!(human.len(), HUMAN_VERBS.len() + MINTS.len());
        for row in panel {
            assert!(
                !row.scopes.contains(&Agent) && !row.scopes.contains(&Sheet),
                "{}",
                row.route
            );
        }
        for row in human {
            assert!(!row.scopes.contains(&Agent), "{}", row.route);
        }
    }

    /// The trading verbs no venue hears: the agent's `stage` tool, apart
    /// from `order`, which sends.
    const STAGED: [&str; 6] = [
        "trading/{account}/draft/stage",
        "trading/{account}/draft/edit",
        "trading/{account}/draft/clear",
        "trading/{account}/plans/draft",
        "trading/orders/{class}/preview",
        "trading/orders/{class}/route",
    ];

    /// The position-group edits: the venue hears them, no order goes, and none is gated.
    const REGROUPS: [&str; 4] = [
        "trading/{account}/groups/create",
        "trading/{account}/groups/update",
        "trading/{account}/groups/split",
        "trading/{account}/groups/merge",
    ];

    /// The trading verbs that take back what was sent.
    const WITHDRAWS: [&str; 3] = [
        "trading/{account}/orders/{order}/cancel",
        "trading/{account}/orders/cancel_all",
        "trading/{account}/plans/disarm",
    ];

    /// Every act a person may be asked to let through (a row a gate parks,
    /// every trading verb a venue hears, a strategy's arm and resume) has a
    /// verb of its own on its card: none reads `Approve request`, and no
    /// trading verb falls to `Send to account`.
    #[test]
    fn every_held_act_has_its_own_verb() {
        let held: Vec<&str> = (CORE.iter())
            .filter(|row| {
                !matches!(row.gate, Gate::None | Gate::Window | Gate::Plain)
                    || row.effect == Effect::Order
            })
            .map(|row| row.route)
            .chain([ARM, RESUME])
            .collect();
        let verb = |route: &str| {
            let target: Vec<String> = (route.split('/'))
                .map(|s| match s.strip_prefix('{') {
                    Some(name) => format!("x{}", name.trim_end_matches('}')),
                    None => s.to_string(),
                })
                .collect();
            crate::trading::stakes::verb_of(&target.join("/"), &serde_json::Value::Null)
        };
        let generic: Vec<(&str, &str)> = (held.iter())
            .map(|route| (*route, verb(route)))
            .filter(|(_, verb)| matches!(*verb, "Approve request" | "Send to account"))
            .collect();
        assert_eq!(generic, Vec::<(&str, &str)>::new());
    }

    /// Every trading verb of an account is every client's but the sheet's, and one not by
    /// hand waits on the account's approvals unless [`STAGED`] or [`REGROUPS`] names it, the
    /// agent's alone and only where it withdraws a protective exit where
    /// [`WITHDRAWS`] names it; the vault's clock, a venue's or a data source's link and unlink and the
    /// agent platforms' config are the agent's to ask only; approving a row
    /// waits unless by hand; approving an act, turning approvals off, and
    /// resuming halted trading are by hand alone.
    #[test]
    fn every_trading_row_is_gated_unless_named() {
        let trading: Vec<&Row> = (CORE.iter())
            .filter(|r| r.route.starts_with("trading/") && r.route != RESUME_TRADING)
            .collect();
        let named = |list: &[&str]| trading.iter().filter(|r| list.contains(&r.route)).count();
        assert_eq!(
            (named(&STAGED), named(&REGROUPS), named(&WITHDRAWS)),
            (STAGED.len(), REGROUPS.len(), WITHDRAWS.len())
        );
        for row in trading {
            let gate = if STAGED.contains(&row.route) || REGROUPS.contains(&row.route) {
                Gate::None
            } else if WITHDRAWS.contains(&row.route) {
                Gate::Protective
            } else {
                Gate::Policy
            };
            let scopes = if RAW_PLACES.contains(&row.route) {
                RAW
            } else {
                ORDER
            };
            assert_eq!((row.scopes, row.gate), (scopes, gate), "{}", row.route);
        }
        let gated = |gate: Gate| -> Vec<&str> {
            (CORE.iter())
                .filter(|r| r.gate == gate)
                .filter(|r| !r.route.starts_with("trading/") || r.route == RESUME_TRADING)
                .map(|r| r.route)
                .collect()
        };
        assert_eq!(gated(Gate::Policy), Vec::<&str>::new());
        assert_eq!(gated(Gate::Protective), Vec::<&str>::new());
        assert_eq!(
            gated(Gate::Always),
            [
                "link/prefer",
                "link/vault/lock",
                "link/vault/ttl",
                "link/venue/link",
                "link/venue/oauth",
                "link/venue/redirect",
                "link/venue/start",
                "link/venue/cancel",
                "link/venue/unlink",
                "link/data/link",
                "link/data/unlink",
                "link/data/reopen",
                "link/data/sign_out",
                "link/venue/redetect",
                "link/account/alias",
                "agent/detect",
                "agent/connect",
                "agent/disconnect"
            ]
        );
        assert_eq!(gated(Gate::Hand), ["link/accounts/{handle}/approve"]);
        assert_eq!(
            gated(Gate::Plain),
            ["plugins/{id}/provisional", "plugins/{id}/seat"]
        );
        assert_eq!(
            gated(Gate::Window),
            [
                RESUME_TRADING,
                "plugins/budget",
                "link/accounts/{handle}/approvals",
                "approvals/{id}/approve",
                "approvals/{id}/edit",
                "remote/link"
            ]
        );
    }

    /// A plugin verb is never held, so no verb a shipped brokerage's manifest
    /// declares (one with a Paper/Live link) admits the agent.
    #[test]
    fn no_shipped_brokerage_verb_admits_the_agent() {
        let dir = std::path::Path::new(env!("TAJI_CHECKOUT")).join("plugins");
        let mut verbs = 0;
        for entry in std::fs::read_dir(&dir).expect("the plugins dir") {
            let path = entry.expect("an entry").path().join("taji-plugin.toml");
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let m = taji_plugin::Manifest::parse(&text);
            let brokerage = m.link.iter().any(|l| l.env.is_some());
            for verb in &m.verbs {
                verbs += 1;
                assert!(
                    !(brokerage && verb.scopes.contains(&Agent)),
                    "{}: {}",
                    m.id,
                    verb.route
                );
            }
        }
        assert!(verbs > 0, "no shipped verb read under {}", dir.display());
    }

    /// `data/register` reads any path the kernel can and answers its header:
    /// the local and agent tokens', never a page's or the sheet's.
    #[test]
    fn data_register_is_the_local_and_agent_tokens() {
        let (addr, _) = counted();
        for (token, scope) in TOKENS {
            let got = refusal(super::super::tests::post_as(
                addr,
                token,
                "/verb/data/register",
                "{}",
            ));
            let refused = matches!(scope, Page | Sheet);
            assert_eq!(got == (403, json!("scope")), refused, "{scope}: {got:?}");
        }
    }

    /// A raw place is the user's: the agent's is 403 `scope` naming
    /// `draft/place` and its terms; `local`'s and the page's are admitted.
    #[test]
    fn the_agent_places_only_by_draft_place() {
        let (addr, _) = counted();
        for (path, acct) in [
            ("/verb/trading/orders/equity/place", "<acct>"),
            ("/verb/trading/taji_sim/account/market", "taji_sim"),
        ] {
            for (token, scope) in TOKENS {
                let (status, body) = super::super::tests::post_as(addr, token, path, "{}");
                let body: Value = serde_json::from_str(&body).unwrap_or_default();
                match scope {
                    Agent => {
                        assert_eq!((status, &body["error"]), (403, &json!("scope")), "{path}");
                        let reason = body["reason"].as_str().unwrap_or_default();
                        let draft = format!(
                            ": place through `verb/trading/{acct}/draft/place` with the order's terms as `draft`"
                        );
                        assert!(reason.ends_with(&draft), "{path}: {reason}");
                    }
                    Local | Page => {
                        assert_ne!(
                            (status, &body["error"]),
                            (403, &json!("scope")),
                            "{path} as {scope}"
                        );
                    }
                    Sheet => {}
                }
            }
        }
    }

    /// Every chat's transcript is the user's to search, never the agent's.
    #[test]
    fn the_agent_token_cannot_search_the_chats() {
        let (addr, _) = counted();
        for (token, scope) in TOKENS {
            let got = refusal(super::super::tests::get_as(
                addr,
                token,
                "/read/agent/search?q=key",
            ));
            assert_eq!(
                got == (403, json!("scope")),
                scope == Agent,
                "{scope}: {got:?}"
            );
        }
    }

    /// Each row the page lost to the sheet: `Page` 403 `scope`, `Sheet` admitted.
    #[test]
    fn the_page_is_refused_what_the_sheet_holds() {
        let registry = crate::plugin::Registry::default();
        let page = |verb: &str| {
            let refused = registry.admits(verb, Page).expect_err(verb);
            let body: serde_json::Value = serde_json::from_slice(&refused.body).expect("json");
            (refused.status, body["error"].clone())
        };
        let scope = (403, serde_json::json!("scope"));
        assert_eq!(page("link/venue/link"), scope);
        assert_eq!(page("link/venue/oauth"), scope);
        assert_eq!(page("link/venue/redirect"), scope);
        assert_eq!(page("link/venue/start"), scope);
        assert_eq!(page("link/data/link"), scope);
        assert_eq!(page("link/data/budget"), scope);
        assert_eq!(page("link/plugin/oauth"), scope);
        assert_eq!(page("flow/secret"), scope);
        let agent = registry.admits("link/plugin/oauth", Agent);
        assert_eq!(agent.map(|_| ()).map_err(|r| r.status), Err(403));
        // Every vault verb that takes or spends a vault secret, or widens how
        // the vault opens, is the sheet's alone; the local token (`taji-link`,
        // a headless `vault/mint`) keeps them.
        let vault = [
            "link/vault/mint",
            "link/vault/unlock",
            "link/vault/unlock_device",
            "link/vault/prove",
            "link/vault/rekey",
            "link/vault/enroll_device",
            "link/vault/forget",
        ];
        for verb in vault {
            assert_eq!(page(verb), scope, "{verb}");
            registry.admits(verb, Local).expect(verb);
        }
        for verb in [
            "link/venue/link",
            "link/venue/oauth",
            "link/venue/redirect",
            "link/venue/start",
            "link/data/link",
            "link/data/budget",
            "link/plugin/oauth",
            "flow/secret",
        ]
        .into_iter()
        .chain(vault)
        {
            registry.admits(verb, Sheet).expect(verb);
        }
    }

    /// `GET /app/sheet/` is the sheet's own page, under the page's CSP and a
    /// `DENY` no browser frames.
    #[test]
    fn the_sheet_page_is_served_and_never_framed() {
        let dir = tempfile::tempdir().expect("a temp dir");
        std::fs::create_dir(dir.path().join("sheet")).expect("the sheet's dir");
        std::fs::write(dir.path().join("sheet/index.html"), "<!doctype html>sheet")
            .expect("the sheet");
        std::fs::write(dir.path().join("index.html"), "<!doctype html>page").expect("the page");
        let mut env = crate::wire::app::Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let addr = super::super::tests::wire(
            |_| super::super::Reply::json(200, &serde_json::json!({})),
            super::super::ws::Stamper::booted(),
        );
        let get = |path: &str| {
            super::super::tests::head(
                addr,
                &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            )
        };
        let sheet = get("/app/sheet/?n=abc&form=vault");
        assert_eq!(sheet[0], "HTTP/1.1 200 OK", "{sheet:?}");
        assert!(
            sheet.contains(&"X-Frame-Options: DENY".to_string()),
            "{sheet:?}"
        );
        // The same page spelled escaped is held to the same header.
        for spelled in [
            "/app/%73heet/?n=abc",
            "/app/sheet/index.html",
            "/app/%73heet/index.html",
        ] {
            let got = get(spelled);
            assert_eq!(got[0], "HTTP/1.1 200 OK", "{spelled}: {got:?}");
            assert!(
                got.contains(&"X-Frame-Options: DENY".to_string()),
                "{spelled}: {got:?}"
            );
        }
        assert!(
            sheet.contains(&format!(
                "Content-Security-Policy: {}",
                super::super::Door::Local.csp(addr.port())
            )),
            "{sheet:?}"
        );
        assert_eq!(
            super::super::app::page("sheet/").body,
            b"<!doctype html>sheet"
        );
        let page = get("/app/");
        assert!(
            !page.iter().any(|line| line.starts_with("X-Frame-Options")),
            "{page:?}"
        );
    }

    /// `ui/sheet`'s nonce buys the `sheet` token, never the page's, and only once.
    #[test]
    fn a_sheet_nonce_buys_the_sheet_token_once() {
        let ui = super::super::app::Ui::new(7790);
        let tokens = super::super::Tokens::fixed("local", "agent", "page", "sheet");
        let now = std::time::Instant::now();
        let nonce = ui.mint_at(Sheet, false, now);
        let bought = ui.exchange_at(Some(&nonce), &tokens, now, || {});
        assert_eq!(bought.status, 200);
        assert_eq!(bought.body, br#"{"token":"sheet"}"#);
        assert_eq!(
            ui.exchange_at(Some(&nonce), &tokens, now, || {}).status,
            401
        );
    }

    /// Why `route` names a vendor's own surface, else `None`: a vendor word in
    /// any segment, a `venue`/`provider` namespace of its own outside `link`,
    /// or a binding that picks a vendor.
    fn leak(route: &str, vendors: &BTreeSet<String>) -> Option<String> {
        let route = route.strip_prefix('/').unwrap_or(route);
        let route = ["read/", "verb/", "describe/"]
            .iter()
            .find_map(|p| route.strip_prefix(p))
            .unwrap_or(route);
        let segments: Vec<&str> = route.split('/').collect();
        let namespace = segments[0];
        let bound = |s: &str| {
            (s.starts_with('<') && s.ends_with('>')) || (s.starts_with('{') && s.ends_with('}'))
        };
        for (i, segment) in segments.iter().enumerate() {
            let name = segment.trim_matches(['<', '>', '{', '}']);
            if let Some(token) = (name.split(['.', '-', '_', ' '])).find(|t| vendors.contains(*t)) {
                return Some(format!("`{segment}` names the vendor `{token}`"));
            }
            if !bound(segment)
                && namespace != "link"
                && [
                    "venue",
                    "venues",
                    "vendor",
                    "vendors",
                    "provider",
                    "providers",
                    "broker",
                    "brokers",
                ]
                .contains(segment)
            {
                return Some(format!("`{segment}` is a vendor namespace outside `link`"));
            }
            if bound(segment) {
                let by_handle = name == "handle"
                    && namespace == "link"
                    && i > 0
                    && segments[i - 1] == "accounts";
                if ["venue", "vendor", "provider", "broker", "source", "plugin"].contains(&name)
                    || (name == "handle" && !by_handle)
                {
                    return Some(format!("`{segment}` binds a vendor"));
                }
            }
        }
        None
    }

    /// `read/venue/<handle>/<tool>` put a vendor's own tools in a route: no
    /// route, core row or product word may name a vendor.
    #[test]
    fn no_route_names_a_vendor() {
        let mut vendors = BTreeSet::new();
        for m in crate::wire::fixture::composed().enabled_manifests() {
            // A source reading only its own plugin's products computes them: no vendor's.
            let own = |r: &taji_plugin::SourceRead| r.product.starts_with(&format!("{}.", m.id));
            let computes = |s: &taji_plugin::SourceDecl| {
                (s.reads.as_ref()).is_some_and(|reads| !reads.is_empty() && reads.iter().all(own))
            };
            if m.sources.is_empty() || m.sources.iter().all(computes) {
                continue;
            }
            vendors.insert(m.id.split('-').next().unwrap_or(&m.id).to_string());
            vendors.insert(m.id.clone());
            vendors.extend(m.sources.iter().map(|s| s.id.clone()));
        }
        assert!(vendors.contains("robinhood") && vendors.contains("alpaca"));

        for route in [
            "/read/venue/<handle>/<tool>",
            "venue/{handle}/{write}",
            "/read/robinhood/scans",
        ] {
            assert!(leak(route, &vendors).is_some(), "{route}");
        }
        for route in [
            "link/accounts/{handle}/approve",
            "/verb/link/venue/link",
            "trading/{account}/orders/{order}/cancel",
        ] {
            assert_eq!(leak(route, &vendors), None, "{route}");
        }

        let composed = crate::wire::fixture::composed();
        let rows = super::super::to_wire(catalog(&composed));
        let manifests = composed.enabled_manifests();
        let routes = (documented().into_iter().map(|d| d.route))
            .chain(CORE.iter().map(|r| r.route.to_string()))
            .chain(taji_brokerage::DataProduct::ALL.map(|p| p.wire().to_string()))
            .chain(
                (rows["rows"].as_array().expect("catalog rows").iter())
                    .map(|row| row["route"].as_str().expect("a row's route").to_string()),
            )
            .chain(manifests.iter().flat_map(|m| {
                (m.nodes.iter().map(|n| n.path.clone()))
                    .chain(m.fields.iter().map(|f| f.key.clone()))
            }));
        let leaks: Vec<String> = routes
            .filter_map(|route| leak(&route, &vendors).map(|why| format!("{route}: {why}")))
            .collect();
        assert_eq!(leaks, Vec::<String>::new());
    }

    /// No route sends as a strategy (S2): no row under `strategies/`
    /// names a lane ask, and no wire source line outside a comment calls the
    /// door, names its type or names the strategies' lane. It does not prove
    /// that a `crate::strategies` function a handler calls reaches neither:
    /// `only_the_lane_calls_the_door` holds the door to the lane alone.
    #[test]
    fn no_route_sends_as_an_strategy() {
        fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("a source dir") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    found.push(path);
                }
            }
        }
        let rows = (CORE.iter().chain(GETS).map(|row| row.route)).chain([ARM, RESUME]);
        let mut sends: Vec<String> = rows
            .filter(|route| {
                route.starts_with("strategies/")
                    && (route.split('/')).any(|s| taji_host::ORDER_ASKS.contains(&s))
            })
            .map(ToString::to_string)
            .collect();
        let mut found = Vec::new();
        sources(
            &std::path::Path::new(crate::CRATE_DIR).join("src/wire"),
            &mut found,
        );
        // Spelled apart so this test's own text names none of them.
        let (call, door) = ([".door", "("].concat(), ["strategy::", "Door"].concat());
        let (kernel, its) = ("strategies", ["la", "ne"].concat());
        for path in found {
            let text = std::fs::read_to_string(&path).expect("readable");
            for (n, line) in text.lines().enumerate() {
                let code = !line.trim_start().starts_with("//");
                if code
                    && (line.contains(&call)
                        || line.contains(&door)
                        || (line.contains(kernel) && line.contains(&its)))
                {
                    sends.push(format!("{}:{}", path.display(), n + 1));
                }
            }
        }
        assert_eq!(sends, Vec::<String>::new());
    }

    #[test]
    fn a_documented_get_names_its_query_words() {
        let query = |route: &str| {
            (documented().into_iter())
                .filter(|d| d.method == "GET" && d.route == route)
                .flat_map(|d| d.query)
                .collect::<Vec<_>>()
        };
        // Documented twice: bare, then with `q`.
        assert_eq!(query("/read/desks"), ["q"]);
        assert_eq!(query("/get/series"), ["symbols", "from", "to", "limit"]);
        assert_eq!(query("/read/routes"), Vec::<String>::new());
        assert_eq!(
            (documented().iter())
                .filter(|d| d.method == "POST" && !d.query.is_empty())
                .count(),
            0
        );
    }

    #[test]
    fn a_target_has_the_gate_of_the_first_core_row_that_binds_it() {
        assert_eq!(gate_of("link/prefer"), Some(Gate::Always));
        assert_eq!(gate_of("link/accounts/x/approve"), Some(Gate::Hand));
        assert_eq!(gate_of("no/such/verb"), None);
    }

    #[test]
    fn the_catalog_serves_the_version_the_api_the_rows_and_the_every_route_refusals() {
        let body = super::super::to_wire(catalog(&crate::plugin::Registry::default()));
        assert_eq!(body["version"], crate::VERSION);
        assert_eq!(body["api"], API);
        assert!(body["rows"].as_array().is_some_and(|r| !r.is_empty()));
        assert_eq!(
            body["refusals"][0],
            json!({"status": 400, "code": "bad_ask"})
        );
        assert_eq!(body.as_object().map(Map::len), Some(4));
    }
}
