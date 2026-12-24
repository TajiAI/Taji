//! The wire's answers and bodies as types, and the OpenAPI 3.1 document
//! built off them and the route tables (`schema/wire.json`,
//! `GET /read/openapi`). A route is typed by these rules:
//!
//! 1. A type lives beside the code that builds or parses it and is named for
//!    its noun as `docs/reference/glossary.md` spells it, never for its route. A crate
//!    under `substrate/` follows its own `schema` feature.
//! 2. An answer's builder constructs the type and serializes it
//!    ([`super::Reply::of`], or `serde_json::to_value` inside the tree); a
//!    body's handler takes [`ask`]`::<T>(body)?` and reads members off `T`.
//! 3. Members keep their wire names. A UTC second is an `i64` ending `_utc`;
//!    a price or size the workspace's decimal-string form; an absent answer
//!    member is `Option`, serialized `null`, never skipped; an optional body
//!    member is `Option` with `#[serde(default)]`.
//! 4. No member is `serde_json::Value`. One that cannot be typed is reported,
//!    not written.
//! 5. A body's type is `#[serde(deny_unknown_fields)]`; a member holding a
//!    secret is [`Secret`]. What a type cannot say (one of several members
//!    required, a range, a known id) stays a check after the parse, its
//!    refusal unchanged.
//! 6. The header row's cell (atop `mod.rs`) names the type in backticks, with
//!    no member list; what each member means is `///` on the field, published
//!    as its `description`.
//! 7. A route is a [`TYPED`] or [`ASKS`] row, or listed in [`PROSE`] or
//!    [`PROSE_ASKS`] until it is typed; the writer
//!    (`cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored`)
//!    is rerun and the commit holds the `schema/wire.json` diff.
//! 8. A route joins [`TYPED`] or [`ASKS`] only if a test reaches it through
//!    the wire suite's `get` or `post`, or its fixture is checked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use schemars::JsonSchema;
use schemars::generate::{SchemaGenerator, SchemaSettings};
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use super::examples::{REQUESTS, RESPONSES};
use super::routes::{self, Documented};
use super::{Code, Reply, bad_ask, coverage, data};
use crate::stock_panes::{
    CalendarProps, CardProps, LevelsProps, ProfileProps, TableProps, ViewProps,
};

/// Writes one type's schema into the generator's components and answers its `$ref`.
pub type Schema = fn(&mut SchemaGenerator) -> schemars::Schema;

/// One 2xx JSON answer of one core route: `key` is `<METHOD> <route>` as `GET /read/routes` spells the row;
/// a route that answers more than one status has a row for each.
pub struct Typed {
    pub key: &'static str,
    pub status: u16,
    pub schema: Schema,
}

#[must_use]
pub const fn typed<T: JsonSchema>(key: &'static str, status: u16) -> Typed {
    Typed {
        key,
        status,
        schema: SchemaGenerator::subschema_for::<T>,
    }
}

/// The 202 of a verb that can park: `T` when sent, else [`super::approvals::Awaiting`].
const fn parks<T: JsonSchema>(key: &'static str) -> Typed {
    typed::<super::approvals::SentOrAwaiting<T>>(key, 202)
}

/// The answer of a plain verb ([`super::Changed`]) at `status`.
const fn changed(key: &'static str, status: u16) -> Typed {
    typed::<super::Changed>(key, status)
}

pub const TYPED: &[Typed] = &[
    typed::<super::Line>("GET /describe/<path>", 200),
    typed::<super::Line>("GET /describe/desk/<id>/<path>", 200),
    typed::<super::Root>("GET /", 200),
    typed::<super::Relayed>("POST /verb/approvals/<id>/approve", 200),
    typed::<super::Relayed>("POST /verb/approvals/<id>/approve", 202),
    typed::<crate::report::Delivered>("POST /verb/report/send", 200),
    typed::<super::Node>("GET /read/<path>", 200),
    typed::<super::Node>("GET /read/desk/<id>/<path>", 200),
    typed::<crate::trading::ticket::Ticket>("GET /read/trading/<acct>/ticket", 200),
    typed::<super::Node>("GET /read/trading/<acct>/<path>", 200),
    typed::<schemars::Schema>("GET /describe/trading/orders/<class>", 200),
    typed::<super::Line>("GET /describe/trading/<acct>/<path>", 200),
    typed::<crate::tree::DeskSummary>("GET /read/desk/<id>", 200),
    typed::<super::Line>("GET /describe/data/coverage", 200),
    typed::<super::Line>("GET /describe/plugins", 200),
    typed::<super::Line>("GET /describe/trading/book", 200),
    typed::<super::coverage::Coverage>("GET /read/data/coverage", 200),
    typed::<super::coverage::ClassCoverage>("GET /read/data/coverage/<class>", 200),
    typed::<super::coverage::Freshness>("GET /read/data/freshness", 200),
    typed::<super::coverage::Freshness>("GET /read/data/freshness/<class>", 200),
    typed::<super::coverage::panels::Panels>("GET /read/data/panels", 200),
    typed::<taji_trading::AccountBook>("GET /read/trading/<acct>/account", 200),
    typed::<taji_trading::Capability>("GET /read/trading/<acct>/capability", 200),
    typed::<crate::tree::Instructions>("GET /read/desk/<id>/instructions", 200),
    typed::<crate::tree::Meta>("GET /read/desk/<id>/meta", 200),
    typed::<crate::tree::Arrangement>("GET /read/desk/<id>/layout", 200),
    typed::<crate::tree::Undoable>("GET /read/desk/<id>/undo", 200),
    typed::<crate::tree::Documents>("GET /read/desk/<id>/documents", 200),
    typed::<crate::tree::Document>("GET /read/desk/<id>/documents/<name>", 200),
    typed::<crate::catalog::CatalogRows>("GET /read/desk/<id>/catalog", 200),
    typed::<crate::catalog::CatalogRow>("GET /read/desk/<id>/catalog/<kind>/<part>", 200),
    typed::<crate::tree::Watches>("GET /read/desk/<id>/watches", 200),
    typed::<crate::tree::WatchRow>("GET /read/desk/<id>/watches/<watch>", 200),
    typed::<crate::study::runs::Studies>("GET /read/desk/<id>/studies", 200),
    typed::<crate::study::runs::StudyRun>("GET /read/desk/<id>/studies/<study>", 200),
    typed::<crate::study::runs::Tables>("GET /read/desk/<id>/tables", 200),
    typed::<crate::badge::Badge>("GET /read/desk/<id>/badge", 200),
    typed::<crate::recipe::DeskRecipe>("GET /read/desk/<id>/recipe", 200),
    typed::<super::Takeaway>("GET /read/desk/<id>/takeaway", 200),
    typed::<crate::table::Table>("GET /read/desk/<id>/tables/<table>", 200),
    typed::<crate::playbooks::Playbooks>("GET /read/desk/<id>/playbooks", 200),
    typed::<crate::playbooks::Playbook>("GET /read/desk/<id>/playbooks/<playbook>", 200),
    typed::<crate::playbooks::PlaybookRun>("GET /read/desk/<id>/playbooks/runs/<run>", 200),
    typed::<super::DeskVersions>("GET /read/desk/<id>/playbooks/<playbook>/versions", 200),
    typed::<super::DeskVersions>("GET /read/desk/<id>/indicators/<name>/versions", 200),
    typed::<super::Desks>("GET /read/desks", 200),
    typed::<crate::playbooks::Playbooks>("GET /read/playbooks", 200),
    typed::<crate::playbooks::Playbook>("GET /read/playbooks/<playbook>", 200),
    typed::<crate::report::Reports>("GET /read/reports", 200),
    typed::<crate::report::ReportRecord>("GET /read/reports/<id>", 200),
    typed::<super::WindowState>("GET /read/ui", 200),
    typed::<super::app::Clients>("GET /read/ui/clients", 200),
    typed::<super::Crosshair>("GET /read/ui/cursor", 200),
    typed::<super::Pointer>("GET /read/ui/point", 200),
    typed::<super::Takeaway>("GET /read/ui/takeaway", 200),
    typed::<super::ToolSources>("GET /read/ui/sources", 200),
    typed::<super::settings::SettingValues>("GET /read/ui/settings", 200),
    typed::<super::Running>("GET /read/busy", 200),
    typed::<crate::catalog::CatalogRows>("GET /read/catalog", 200),
    typed::<crate::catalog::CatalogRow>("GET /read/catalog/<kind>/<id>", 200),
    typed::<super::approvals::ApprovalList>("GET /read/approvals", 200),
    typed::<super::approvals::AwaitingOrders>("GET /read/trading/<acct>/awaiting", 200),
    typed::<super::approvals::Approval>("GET /read/approvals/<id>", 200),
    typed::<super::strategies::Listed>("GET /read/strategies", 200),
    typed::<super::strategies::Form>("GET /read/strategies/<desk>/<id>/<name>/arm", 200),
    typed::<super::strategies::ArmedRow>("POST /verb/strategies/<desk>/<id>/<name>/arm", 200),
    parks::<super::strategies::ArmedRow>("POST /verb/strategies/<desk>/<id>/<name>/arm"),
    typed::<super::strategies::StoppedRow>("POST /verb/strategies/<desk>/<id>/<name>/halt", 200),
    typed::<super::strategies::StoppedRow>("POST /verb/strategies/<desk>/<id>/<name>/disarm", 200),
    typed::<super::strategies::ResumedRow>("POST /verb/strategies/<desk>/<id>/<name>/resume", 200),
    parks::<super::strategies::ResumedRow>("POST /verb/strategies/<desk>/<id>/<name>/resume"),
    typed::<super::data::Held>("GET /held", 200),
    typed::<super::channels::ChannelList>("GET /read/channels", 200),
    typed::<super::voice::VoiceList>("GET /read/voice", 200),
    typed::<super::remote::RemoteNode>("GET /read/remote", 200),
    typed::<super::book::Book>("GET /read/trading/book", 200),
    typed::<super::book::Fills>("GET /read/trading/book/fills", 200),
    typed::<super::book::Trades>("GET /read/trading/book/trades", 200),
    typed::<taji_trading::Breaks>("GET /read/trading/<acct>/breaks", 200),
    typed::<taji_trading::BreakRow>("GET /read/trading/<acct>/breaks/<break_id>", 200),
    typed::<taji_trading::HeldExits>("GET /read/trading/exits", 200),
    typed::<super::book::BookOrders>("GET /read/trading/book/orders", 200),
    typed::<taji_trading::Orders>("GET /read/trading/<acct>/orders", 200),
    typed::<taji_trading::AccountFills>("GET /read/trading/<acct>/fills", 200),
    typed::<taji_trading::RoundTrips>("GET /read/trading/<acct>/trades", 200),
    typed::<taji_trading::Groups>("GET /read/trading/<acct>/groups", 200),
    typed::<taji_brokerage::trips::Analytics>("GET /read/trading/<acct>/analytics", 200),
    typed::<super::data::Data>("GET /read/data", 200),
    typed::<super::cache::Cache>("GET /read/data/cache", 200),
    typed::<crate::recorder::Recordings>("GET /read/recorder", 200),
    typed::<super::data::Datasets>("GET /read/data/datasets", 200),
    typed::<super::calendar::Sessions>("GET /read/calendar/<class>", 200),
    typed::<super::options::Finding>("GET /read/options/finder", 200),
    typed::<super::options::PricedSpread>("GET /read/options/payoff", 200),
    typed::<super::options::Presets>("GET /read/options/presets", 200),
    typed::<super::options::VolatilitySurface>("GET /read/options/surface", 200),
    typed::<super::seasonals::Seasonals>("GET /read/seasonals", 200),
    typed::<super::data::Upstreams>("GET /read/data/hub", 200),
    typed::<super::data::Liveness>("GET /read/data/liveness", 200),
    typed::<crate::entitlements::flows::Flows>("GET /read/flows", 200),
    typed::<super::agents::AgentSetup>("GET /read/agent", 200),
    typed::<crate::agent::AgentOffers>("GET /read/agent/adapters", 200),
    typed::<crate::agent::ChatSessions>("GET /read/agent/chats/<desk>", 200),
    typed::<super::events::ClientSessions>("GET /read/agent/clients/<desk>", 200),
    typed::<super::AgentRequests>("GET /read/agent/requests", 200),
    typed::<crate::agent::ChatMatches>("GET /read/agent/search", 200),
    typed::<super::wakes::WakeLog>("GET /read/agent/wakes", 200),
    typed::<super::events::EventLog>("GET /read/events", 200),
    typed::<crate::tree::ChartView>("GET /read/desk/<id>/chart/<pane>/view", 200),
    typed::<crate::tree::ChartView>("GET /read/desk/<id>/chart/view", 200),
    typed::<crate::tree::RangeProfile>("GET /read/desk/<id>/chart/<pane>/profile", 200),
    typed::<crate::tree::RangeProfile>("GET /read/desk/<id>/chart/profile", 200),
    typed::<crate::tree::ComputedDrawings>("GET /read/desk/<id>/chart/<pane>/drawings/values", 200),
    typed::<crate::tree::ComputedDrawings>("GET /read/desk/<id>/chart/drawings/values", 200),
    typed::<crate::tree::Bindings>("GET /read/desk/<id>/chart/<pane>/indicators", 200),
    typed::<crate::tree::Bindings>("GET /read/desk/<id>/chart/indicators", 200),
    typed::<crate::tree::BoundIndicator>(
        "GET /read/desk/<id>/chart/<pane>/indicators/<indicator>",
        200,
    ),
    typed::<crate::tree::BoundIndicator>("GET /read/desk/<id>/chart/indicators/<indicator>", 200),
    typed::<crate::tree::Layouts>("GET /read/desk/<id>/layouts", 200),
    typed::<crate::tree::Layout>("GET /read/desk/<id>/layouts/<lid>", 200),
    typed::<crate::tree::Notes>("GET /read/desk/<id>/notes", 200),
    typed::<crate::symbol_notes::SymbolNotes>("GET /read/desk/<id>/symbol_notes", 200),
    typed::<crate::watchlist::Watchlist>("GET /read/desk/<id>/watchlist", 200),
    typed::<crate::entitlements::link::Link>("GET /read/link", 200),
    typed::<crate::entitlements::link::Accounts>("GET /read/link/accounts", 200),
    typed::<crate::entitlements::forms::Forms>("GET /read/link/forms", 200),
    typed::<crate::entitlements::linking::LastLink>("GET /read/link/last", 200),
    typed::<crate::entitlements::linking::LinkInFlight>("GET /read/link/linking", 200),
    typed::<super::limits::RateLimits>("GET /read/link/rate_limits", 200),
    typed::<crate::entitlements::link::Vault>("GET /read/link/vault", 200),
    typed::<crate::entitlements::link::Sources>("GET /read/link/data", 200),
    typed::<crate::entitlements::link::Venues>("GET /read/link/venues", 200),
    typed::<crate::plugin::Plugins>("GET /read/plugins", 200),
    typed::<crate::install::Offers>("GET /read/plugins/index", 200),
    typed::<crate::written::PluginVersions>("GET /read/plugins/<id>/versions", 200),
    typed::<crate::written::PluginUpstream>("GET /read/plugins/<id>/upstream", 200),
    typed::<crate::written::PluginFiles>("GET /read/plugins/<id>/<n>/files", 200),
    typed::<crate::written::health::PluginHealth>("GET /read/plugins/<id>/health", 200),
    typed::<super::strategies::LiveRead>("GET /read/plugins/<id>/live", 200),
    typed::<routes::Catalog>("GET /read/routes", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/add_annotation", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/add_indicator", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/delete_object", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/remove_indicator", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_anchors", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_provider", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_symbol", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_timeframe", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_view", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_visible_range", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/set_visible_range", 202),
    changed("POST /verb/desk/<id>/chart/<pane>/set_width", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/update_annotation", 200),
    changed("POST /verb/desk/<id>/chart/<pane>/update_indicator", 200),
    changed("POST /verb/desk/<id>/chart/add_annotation", 200),
    changed("POST /verb/desk/<id>/chart/add_indicator", 200),
    changed("POST /verb/desk/<id>/chart/delete_object", 200),
    changed("POST /verb/desk/<id>/chart/remove_indicator", 200),
    changed("POST /verb/desk/<id>/chart/set_anchors", 200),
    changed("POST /verb/desk/<id>/chart/set_provider", 200),
    changed("POST /verb/desk/<id>/chart/set_symbol", 200),
    changed("POST /verb/desk/<id>/chart/set_timeframe", 200),
    changed("POST /verb/desk/<id>/chart/set_view", 200),
    changed("POST /verb/desk/<id>/chart/set_visible_range", 200),
    changed("POST /verb/desk/<id>/chart/set_visible_range", 202),
    changed("POST /verb/desk/<id>/chart/set_width", 200),
    changed("POST /verb/desk/<id>/chart/update_annotation", 200),
    changed("POST /verb/desk/<id>/chart/update_indicator", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/add_pane", 200),
    changed("POST /verb/desk/<id>/layout/close_pane", 200),
    typed::<super::Kept>("POST /verb/desk/<id>/layout/keep", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/focus_pane", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/move_pane", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/popup", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/remove_pane", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/resize", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/set_kind", 200),
    typed::<super::Panes>("POST /verb/desk/<id>/layout/set_layout", 200),
    typed::<super::PropsSet>("POST /verb/desk/<id>/layout/set_props", 200),
    changed("POST /verb/desk/<id>/layout/set_link", 200),
    changed("POST /verb/desk/<id>/layout/set_sync", 200),
    typed::<crate::tree::NewLayout>("POST /verb/desk/<id>/layouts/add", 200),
    typed::<crate::tree::NewLayout>("POST /verb/desk/<id>/layouts/copy", 200),
    changed("POST /verb/desk/<id>/layouts/order", 200),
    changed("POST /verb/desk/<id>/layouts/pick", 200),
    changed("POST /verb/desk/<id>/layouts/remove", 200),
    changed("POST /verb/desk/<id>/layouts/rename", 200),
    typed::<crate::tree::NewNote>("POST /verb/desk/<id>/notes/add", 200),
    typed::<crate::tree::SeriesBindings>("GET /read/desk/<id>/series", 200),
    typed::<crate::tree::NewSeriesBinding>("POST /verb/desk/<id>/series/add", 200),
    typed::<crate::watches::NewWatch>("POST /verb/desk/<id>/watches/add", 200),
    typed::<crate::watches::ClonedWatches>("POST /verb/desk/<id>/watches/clone", 200),
    typed::<super::settings::SettingSet>("POST /verb/ui/settings/set", 200),
    typed::<super::sounds::OwnSound>("POST /verb/ui/sounds/add", 200),
    typed::<super::sounds::OwnSounds>("GET /read/ui/sounds", 200),
    typed::<super::sounds::Unsounded>("POST /verb/ui/sounds/remove", 200),
    changed("POST /verb/desk/<id>/series/remove", 200),
    typed::<crate::symbol_notes::NewSymbolNote>("POST /verb/desk/<id>/symbol_notes/add", 200),
    changed("POST /verb/desk/<id>/symbol_notes/edit", 200),
    changed("POST /verb/desk/<id>/symbol_notes/remove", 200),
    changed("POST /verb/desk/<id>/watches/clear_log", 200),
    changed("POST /verb/desk/<id>/watches/edit", 200),
    changed("POST /verb/desk/<id>/watches/pause", 200),
    changed("POST /verb/desk/<id>/watches/read", 200),
    typed::<crate::watches::Unwatched>("POST /verb/desk/<id>/watches/remove", 200),
    typed::<crate::playbooks::PlaybookRun>("POST /verb/desk/<id>/playbooks/run", 200),
    typed::<crate::playbooks::Playbook>("POST /verb/desk/<id>/playbooks/write", 200),
    typed::<crate::playbooks::PlaybookRun>("POST /verb/desk/<id>/playbooks/<playbook>/run", 200),
    typed::<super::DeskVersions>("POST /verb/desk/<id>/playbooks/<playbook>/seat", 200),
    typed::<crate::study::compare::IdeaCompare>("POST /verb/desk/<id>/instruments/compare", 200),
    typed::<crate::study::runs::StudyRun>("POST /verb/desk/<id>/studies/run", 200),
    typed::<crate::study::runs::StudyRun>("POST /verb/desk/<id>/studies/<study>/cancel", 200),
    typed::<crate::study::runs::TableRun>("POST /verb/desk/<id>/tables/<table>/cancel", 200),
    changed("POST /verb/desk/<id>/watchlist/add", 200),
    changed("POST /verb/desk/<id>/watchlist/clear", 200),
    changed("POST /verb/desk/<id>/watchlist/copy", 200),
    changed("POST /verb/desk/<id>/watchlist/create", 200),
    changed("POST /verb/desk/<id>/watchlist/delete", 200),
    changed("POST /verb/desk/<id>/watchlist/flag", 200),
    changed("POST /verb/desk/<id>/watchlist/pick", 200),
    typed::<crate::watchlist::Unlisted>("POST /verb/desk/<id>/watchlist/remove", 200),
    changed("POST /verb/desk/<id>/watchlist/rename", 200),
    changed("POST /verb/desk/<id>/watchlist/set", 200),
    changed("POST /verb/desk/<id>/watchlist/unflag_all", 200),
    changed("POST /verb/desks/order", 200),
    changed("POST /verb/link/account/alias", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/account/alias", 202),
    typed::<crate::entitlements::link::VaultMinted>("POST /verb/link/vault/mint", 200),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/unlock", 200),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/lock", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/vault/lock", 202),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/forget", 200),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/unlock_device", 200),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/enroll_device", 200),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/rekey", 200),
    typed::<crate::entitlements::link::VaultStanding>("POST /verb/link/vault/prove", 200),
    typed::<crate::entitlements::link::VaultTtl>("POST /verb/link/vault/ttl", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/vault/ttl", 202),
    typed::<crate::entitlements::link::Preferred>("POST /verb/link/prefer", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/prefer", 202),
    typed::<crate::entitlements::link::AccountChanged>(
        "POST /verb/link/accounts/<handle>/approvals",
        200,
    ),
    typed::<crate::entitlements::link::AccountChanged>(
        "POST /verb/link/accounts/<handle>/approve",
        200,
    ),
    typed::<super::approvals::Awaiting>("POST /verb/link/accounts/<handle>/approve", 202),
    typed::<crate::entitlements::link::BudgetSet>("POST /verb/link/data/budget", 200),
    typed::<crate::entitlements::link::DataLinked>("POST /verb/link/data/link", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/data/link", 202),
    typed::<crate::entitlements::link::DataReopened>("POST /verb/link/data/reopen", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/data/reopen", 202),
    typed::<crate::entitlements::link::DataSignedOut>("POST /verb/link/data/sign_out", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/data/sign_out", 202),
    typed::<crate::entitlements::link::DataUnlinked>("POST /verb/link/data/unlink", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/data/unlink", 202),
    typed::<crate::entitlements::link::LinkCancelled>("POST /verb/link/venue/cancel", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/cancel", 202),
    typed::<crate::entitlements::link::PluginSignedIn>("POST /verb/link/plugin/oauth", 200),
    typed::<crate::entitlements::link::VenueLinked>("POST /verb/link/venue/link", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/link", 202),
    typed::<crate::entitlements::link::VenueLinked>("POST /verb/link/venue/oauth", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/oauth", 202),
    typed::<crate::entitlements::link::VenueLinked>("POST /verb/link/venue/redetect", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/redetect", 202),
    typed::<crate::entitlements::link::RedirectHanded>("POST /verb/link/venue/redirect", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/redirect", 202),
    typed::<crate::entitlements::link::VenueLinked>("POST /verb/link/venue/start", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/start", 202),
    typed::<crate::entitlements::link::VenueUnlinked>("POST /verb/link/venue/unlink", 200),
    typed::<super::approvals::Awaiting>("POST /verb/link/venue/unlink", 202),
    typed::<crate::plugin::Listed>("POST /verb/plugins/disable", 200),
    typed::<crate::plugin::budget::PluginBudgetSet>("POST /verb/plugins/budget", 200),
    typed::<crate::plugin::Listed>("POST /verb/plugins/enable", 200),
    typed::<crate::plugin::Listed>("POST /verb/plugins/install", 200),
    typed::<super::strategies::LiveSet>("POST /verb/plugins/live", 200),
    typed::<crate::install::Unplugged>("POST /verb/plugins/uninstall", 200),
    typed::<crate::written::PluginWritten>("POST /verb/plugins/<id>/write", 200),
    typed::<crate::written::PluginWritten>("POST /verb/plugins/<id>/edit", 200),
    typed::<crate::written::PluginChecked>("POST /verb/plugins/<id>/check", 200),
    typed::<crate::written::provisional::ProvisionalPane>(
        "POST /verb/plugins/<id>/provisional",
        200,
    ),
    changed("POST /verb/plugins/<id>/dismiss", 200),
    typed::<crate::plugin::Listed>("POST /verb/plugins/<id>/seat", 200),
    typed::<super::approvals::Approval>("POST /verb/approvals/<id>/decline", 200),
    typed::<super::approvals::Approval>("POST /verb/approvals/<id>/edit", 200),
    typed::<super::channels::ChannelLinked>("POST /verb/channels/link", 200),
    typed::<super::channels::ChannelSent>("POST /verb/channels/send", 200),
    typed::<super::channels::ChannelUnlinked>("POST /verb/channels/unlink", 200),
    typed::<super::voice::VoiceLinked>("POST /verb/voice/link", 200),
    typed::<super::voice::VoiceUnlinked>("POST /verb/voice/unlink", 200),
    typed::<super::remote::RemotePairCode>("POST /verb/remote/link", 200),
    typed::<super::remote::RemoteNode>("POST /verb/remote/stop", 200),
    typed::<super::remote::RemoteNode>("POST /verb/remote/unlink", 200),
    typed::<super::remote::RemoteNode>("POST /verb/remote/forget", 200),
    typed::<super::remote::RemoteNode>("POST /verb/remote/sign_out", 200),
    changed("POST /verb/trading/<acct>/draft/clear", 200),
    parks::<super::Changed>("POST /verb/trading/<acct>/orders/<order>/cancel"),
    parks::<super::Changed>("POST /verb/trading/<acct>/orders/<order>/reprice"),
    parks::<super::Changed>("POST /verb/trading/<acct>/plans/arm"),
    parks::<super::Changed>("POST /verb/trading/<acct>/plans/disarm"),
    changed("POST /verb/trading/<acct>/plans/discard", 200),
    typed::<super::approvals::Awaiting>("POST /verb/trading/<acct>/plans/discard", 202),
    typed::<crate::agent::ChatAnswered>("POST /verb/agent/answer", 200),
    typed::<crate::agent::ChatCancelled>("POST /verb/agent/cancel", 200),
    typed::<crate::agent::ChatConfigured>("POST /verb/agent/config", 200),
    typed::<super::agents::AgentRegistration>("POST /verb/agent/connect", 200),
    typed::<super::approvals::Awaiting>("POST /verb/agent/connect", 202),
    typed::<crate::agent::ChatDeleted>("POST /verb/agent/delete", 200),
    typed::<super::agents::AgentRegistration>("POST /verb/agent/detect", 200),
    typed::<super::approvals::Awaiting>("POST /verb/agent/detect", 202),
    typed::<super::agents::AgentRegistration>("POST /verb/agent/disconnect", 200),
    typed::<super::approvals::Awaiting>("POST /verb/agent/disconnect", 202),
    typed::<crate::agent::ChatOpened>("POST /verb/agent/edit", 200),
    typed::<crate::agent::ChatMoved>("POST /verb/agent/move", 200),
    typed::<crate::agent::ChatPinned>("POST /verb/agent/pin", 200),
    typed::<crate::agent::Prompted>("POST /verb/agent/prompt", 200),
    typed::<crate::agent::ChatRenamed>("POST /verb/agent/rename", 200),
    typed::<crate::agent::SignIn>("POST /verb/agent/sign_in", 200),
    typed::<crate::agent::ChatStarted>("POST /verb/agent/start", 200),
    typed::<crate::agent::AgentStopped>("POST /verb/agent/stop", 200),
    typed::<crate::requests::Request>("POST /verb/agent/undo", 200),
    typed::<crate::agent::Unqueued>("POST /verb/agent/unqueue", 200),
    changed("POST /verb/agent/wakes/read", 200),
    typed::<super::ClockStarted>("POST /verb/clock/start", 200),
    typed::<super::cache::Retained>("POST /verb/data/cache/set", 200),
    typed::<super::data::Dumped>("POST /verb/data/dump", 200),
    typed::<super::register::Registered>("POST /verb/data/register", 200),
    typed::<super::UndoStep>("POST /verb/desk/<id>/chart/redo", 200),
    typed::<super::UndoStep>("POST /verb/desk/<id>/chart/undo", 200),
    typed::<super::DeskRef>("POST /verb/desk/<id>/delete", 200),
    typed::<crate::customs::IndicatorChecked>("POST /verb/desk/<id>/indicators/check", 200),
    typed::<crate::indicators::compare::IndicatorCompared>(
        "POST /verb/desk/<id>/indicators/compare",
        200,
    ),
    typed::<crate::customs::IndicatorWritten>("POST /verb/desk/<id>/indicators/write", 200),
    typed::<super::DeskVersions>("POST /verb/desk/<id>/indicators/<name>/seat", 200),
    typed::<super::DeskRef>("POST /verb/desk/<id>/rename", 200),
    typed::<super::DeskRef>("POST /verb/desk/<id>/switch", 200),
    typed::<super::DeskWritten>("POST /verb/desk/<id>/write", 200),
    typed::<super::DeskFounded>("POST /verb/desks/new", 200),
    typed::<super::FlowHanded>("POST /verb/flow/hand", 200),
    typed::<super::FlowMarked>("POST /verb/flow/mark", 200),
    typed::<super::FlowNeeded>("POST /verb/flow/need", 200),
    typed::<super::FlowOpened>("POST /verb/flow/open", 200),
    typed::<super::FlowPassed>("POST /verb/flow/pass", 200),
    typed::<super::FlowCarried>("POST /verb/flow/secret", 200),
    typed::<super::FlowTaken>("POST /verb/flow/take", 200),
    typed::<crate::report::ReportWritten>("POST /verb/report/write", 200),
    typed::<super::Crosshair>("POST /verb/ui/cursor", 200),
    typed::<super::DisplayZoneSet>("POST /verb/ui/display_tz", 200),
    typed::<super::Departed>("POST /verb/ui/gone", 200),
    typed::<super::app::PageOpened>("POST /verb/ui/open", 200),
    typed::<super::Pointer>("POST /verb/ui/point", 200),
    typed::<super::Takeaway>("POST /verb/ui/takeaway", 200),
    typed::<super::ToolSources>("POST /verb/ui/sources", 200),
    typed::<super::Quitting>("POST /verb/ui/quit", 200),
    typed::<super::app::PageOpened>("POST /verb/ui/sheet", 200),
    typed::<super::Recorded>("POST /verb/ui/snapshot", 200),
    typed::<super::StageSet>("POST /verb/ui/stage", 200),
    typed::<super::WindowStarted>("POST /verb/ui/window", 200),
    typed::<crate::tree::DrawingRead>("GET /read/desk/<id>/drawings/<oid>", 200),
    changed("POST /verb/trading/<acct>/plans/draft", 200),
    changed("POST /verb/trading/<acct>/plans/legs/create", 200),
    parks::<super::Changed>("POST /verb/trading/<acct>/plans/legs/create"),
    changed("POST /verb/trading/<acct>/plans/open", 200),
    typed::<super::approvals::Awaiting>("POST /verb/trading/<acct>/plans/open", 202),
    typed::<super::Exercised>(
        "POST /verb/trading/<acct>/positions/<contract>/exercise",
        200,
    ),
    typed::<super::approvals::Awaiting>(
        "POST /verb/trading/<acct>/positions/<contract>/exercise",
        202,
    ),
    typed::<super::Regrouped>("POST /verb/trading/<acct>/groups/create", 200),
    typed::<super::Regrouped>("POST /verb/trading/<acct>/groups/merge", 200),
    typed::<super::Regrouped>("POST /verb/trading/<acct>/groups/split", 200),
    typed::<super::Regrouped>("POST /verb/trading/<acct>/groups/update", 200),
    parks::<super::IntentSent>("POST /verb/trading/<acct>/positions/<symbol>/close"),
    parks::<super::IntentSent>("POST /verb/trading/<acct>/positions/<symbol>/reverse"),
    parks::<super::IntentSent>("POST /verb/trading/<acct>/account/market"),
    typed::<super::IntentSent>("POST /verb/trading/<acct>/account/market", 200),
    typed::<super::BreakAdopted>("POST /verb/trading/<acct>/breaks/<break_id>/adopt", 200),
    typed::<super::approvals::Awaiting>("POST /verb/trading/<acct>/breaks/<break_id>/adopt", 202),
    typed::<super::DraftSeated>("POST /verb/trading/<acct>/draft/edit", 200),
    parks::<super::IntentSent>("POST /verb/trading/<acct>/draft/place"),
    typed::<super::IntentSent>("POST /verb/trading/<acct>/draft/place", 200),
    typed::<super::DraftSeated>("POST /verb/trading/<acct>/draft/stage", 200),
    typed::<super::Cancellations>("POST /verb/trading/<acct>/orders/cancel_all", 200),
    typed::<super::approvals::Awaiting>("POST /verb/trading/<acct>/orders/cancel_all", 202),
    parks::<super::OrderRouted>("POST /verb/trading/orders/<class>/place"),
    changed("POST /verb/trading/resume", 200),
    typed::<super::IntentSent>("POST /verb/trading/orders/<class>/place", 200),
    typed::<super::Previewed>("POST /verb/trading/orders/<class>/preview", 200),
    typed::<super::RouteAnswer>("POST /verb/trading/orders/<class>/route", 200),
    typed::<super::data::Fetched>("POST /fetch", 200),
];

/// The [`TYPED`] rows that also answer an Arrow IPC stream ([`data::ARROW`]) at
/// their status: `/fetch`'s `quotes` and `trades` buys, as their `get` does.
pub const ALSO_ARROW: &[(&str, u16)] = &[("POST /fetch", 200)];

/// The core JSON routes with no [`TYPED`] row, sorted: it only shrinks.
pub const PROSE: &[&str] = &[];

/// The JSON body of one core `POST`: `key` as [`Typed`]'s.
pub struct Ask {
    pub key: &'static str,
    pub schema: Schema,
    /// The body parsed as its handler parses it ([`ask`]), the value dropped.
    pub parse: fn(&[u8]) -> Result<(), Reply>,
}

#[must_use]
pub const fn asks<T: JsonSchema + DeserializeOwned>(key: &'static str) -> Ask {
    Ask {
        key,
        schema: SchemaGenerator::subschema_for::<T>,
        parse: |body| ask::<T>(body).map(drop),
    }
}

/// The body of the [`ASKS`] row whose key, bindings erased, is `key`: its root
/// schema from [`WIRE_SCHEMAS`] with `$ref`s to `#/components/schemas/<Name>`
/// matching `document()`, `<name>Ask` renamings included.
#[must_use]
pub fn body(key: &str) -> Option<schemars::Schema> {
    let ask = ASKS
        .iter()
        .find(|a| routes::erased(a.key, '<', '>') == key)?;
    let wire = &*WIRE_SCHEMAS;
    let reference = wire.asks.get(ask.key)?;
    let root = match reference["$ref"]
        .as_str()
        .and_then(|to| to.strip_prefix("#/components/schemas/"))
    {
        Some(name) => wire.schemas.get(name)?.clone(),
        None => reference.clone(),
    };
    Some(schemars::Schema::try_from(root).expect("an object"))
}

/// `body` parsed as the type of the [`ASKS`] row binding `POST /verb/<target>`;
/// `Ok` where none binds it.
pub fn parses(target: &str, body: &[u8]) -> Result<(), Reply> {
    let key = format!("POST /verb/{target}");
    (ASKS.iter())
        .find(|row| routes::overlap(&templated(row.key), &key))
        .map_or(Ok(()), |row| (row.parse)(body))
}

pub const ASKS: &[Ask] = &[
    asks::<super::data::Fetching>("POST /fetch"),
    asks::<Nothing>("POST /verb/clock/start"),
    asks::<crate::agent::CardAnswer>("POST /verb/agent/answer"),
    asks::<crate::agent::Cancellation>("POST /verb/agent/cancel"),
    asks::<crate::agent::OptionPick>("POST /verb/agent/config"),
    asks::<super::agents::PlatformPick>("POST /verb/agent/connect"),
    asks::<crate::agent::DeskChat>("POST /verb/agent/delete"),
    asks::<Nothing>("POST /verb/agent/detect"),
    asks::<super::agents::PlatformPick>("POST /verb/agent/disconnect"),
    asks::<crate::agent::QuestionEdit>("POST /verb/agent/edit"),
    asks::<crate::agent::ChatMove>("POST /verb/agent/move"),
    asks::<crate::agent::ChatPin>("POST /verb/agent/pin"),
    asks::<crate::agent::ChatQuestion>("POST /verb/agent/prompt"),
    asks::<crate::agent::ChatTitle>("POST /verb/agent/rename"),
    asks::<crate::agent::SignInAsk>("POST /verb/agent/sign_in"),
    asks::<crate::agent::ChatOpening>("POST /verb/agent/start"),
    asks::<Nothing>("POST /verb/agent/stop"),
    asks::<super::TakingBack>("POST /verb/agent/undo"),
    asks::<crate::agent::QueuedMessage>("POST /verb/agent/unqueue"),
    asks::<super::wakes::WakesRead>("POST /verb/agent/wakes/read"),
    asks::<Nothing>("POST /verb/approvals/<id>/approve"),
    asks::<Nothing>("POST /verb/approvals/<id>/decline"),
    asks::<Nothing>("POST /verb/approvals/<id>/edit"),
    asks::<super::strategies::Arming>("POST /verb/strategies/<desk>/<id>/<name>/arm"),
    asks::<Nothing>("POST /verb/strategies/<desk>/<id>/<name>/disarm"),
    asks::<super::strategies::Halting>("POST /verb/strategies/<desk>/<id>/<name>/halt"),
    asks::<Nothing>("POST /verb/strategies/<desk>/<id>/<name>/resume"),
    asks::<super::channels::ChannelLink>("POST /verb/channels/link"),
    asks::<super::channels::ChannelMessage>("POST /verb/channels/send"),
    asks::<super::channels::ChannelName>("POST /verb/channels/unlink"),
    asks::<Nothing>("POST /verb/remote/link"),
    asks::<Nothing>("POST /verb/remote/stop"),
    asks::<Nothing>("POST /verb/remote/unlink"),
    asks::<super::remote::RemoteForget>("POST /verb/remote/forget"),
    asks::<super::remote::RemoteSignOut>("POST /verb/remote/sign_out"),
    asks::<super::cache::Retention>("POST /verb/data/cache/set"),
    asks::<super::data::Dumping>("POST /verb/data/dump"),
    asks::<super::register::Registration>("POST /verb/data/register"),
    asks::<super::NewAnnotation>("POST /verb/desk/<id>/chart/<pane>/add_annotation"),
    asks::<super::NewIndicator>("POST /verb/desk/<id>/chart/<pane>/add_indicator"),
    asks::<super::ObjectDeletion>("POST /verb/desk/<id>/chart/<pane>/delete_object"),
    asks::<super::IndicatorRemoval>("POST /verb/desk/<id>/chart/<pane>/remove_indicator"),
    asks::<super::Anchoring>("POST /verb/desk/<id>/chart/<pane>/set_anchors"),
    asks::<super::Pinning>("POST /verb/desk/<id>/chart/<pane>/set_provider"),
    asks::<super::SymbolPick>("POST /verb/desk/<id>/chart/<pane>/set_symbol"),
    asks::<super::TimeframePick>("POST /verb/desk/<id>/chart/<pane>/set_timeframe"),
    asks::<super::ViewPicks>("POST /verb/desk/<id>/chart/<pane>/set_view"),
    asks::<super::RangePick>("POST /verb/desk/<id>/chart/<pane>/set_visible_range"),
    asks::<super::Width>("POST /verb/desk/<id>/chart/<pane>/set_width"),
    asks::<super::AnnotationEdit>("POST /verb/desk/<id>/chart/<pane>/update_annotation"),
    asks::<super::IndicatorEdit>("POST /verb/desk/<id>/chart/<pane>/update_indicator"),
    asks::<super::NewAnnotation>("POST /verb/desk/<id>/chart/add_annotation"),
    asks::<super::NewIndicator>("POST /verb/desk/<id>/chart/add_indicator"),
    asks::<super::ObjectDeletion>("POST /verb/desk/<id>/chart/delete_object"),
    asks::<Nothing>("POST /verb/desk/<id>/chart/redo"),
    asks::<super::IndicatorRemoval>("POST /verb/desk/<id>/chart/remove_indicator"),
    asks::<super::Anchoring>("POST /verb/desk/<id>/chart/set_anchors"),
    asks::<super::Pinning>("POST /verb/desk/<id>/chart/set_provider"),
    asks::<super::SymbolPick>("POST /verb/desk/<id>/chart/set_symbol"),
    asks::<super::TimeframePick>("POST /verb/desk/<id>/chart/set_timeframe"),
    asks::<super::ViewPicks>("POST /verb/desk/<id>/chart/set_view"),
    asks::<super::RangePick>("POST /verb/desk/<id>/chart/set_visible_range"),
    asks::<super::Width>("POST /verb/desk/<id>/chart/set_width"),
    asks::<Nothing>("POST /verb/desk/<id>/chart/undo"),
    asks::<super::AnnotationEdit>("POST /verb/desk/<id>/chart/update_annotation"),
    asks::<super::IndicatorEdit>("POST /verb/desk/<id>/chart/update_indicator"),
    asks::<Nothing>("POST /verb/desk/<id>/delete"),
    asks::<super::IndicatorCheck>("POST /verb/desk/<id>/indicators/check"),
    asks::<crate::indicators::compare::IndicatorCompare>("POST /verb/desk/<id>/indicators/compare"),
    asks::<super::CustomIndicator>("POST /verb/desk/<id>/indicators/write"),
    asks::<super::DeskSeat>("POST /verb/desk/<id>/indicators/<name>/seat"),
    asks::<super::NewPane>("POST /verb/desk/<id>/layout/add_pane"),
    asks::<super::PaneClosing>("POST /verb/desk/<id>/layout/close_pane"),
    asks::<super::PaneKeeping>("POST /verb/desk/<id>/layout/keep"),
    asks::<super::PaneFocus>("POST /verb/desk/<id>/layout/focus_pane"),
    asks::<super::PaneMove>("POST /verb/desk/<id>/layout/move_pane"),
    asks::<super::PanePopup>("POST /verb/desk/<id>/layout/popup"),
    asks::<super::PaneRemoval>("POST /verb/desk/<id>/layout/remove_pane"),
    asks::<super::SplitResize>("POST /verb/desk/<id>/layout/resize"),
    asks::<super::PaneRekind>("POST /verb/desk/<id>/layout/set_kind"),
    asks::<super::LayoutReshape>("POST /verb/desk/<id>/layout/set_layout"),
    asks::<super::PropsSetting>("POST /verb/desk/<id>/layout/set_props"),
    asks::<super::PaneLink>("POST /verb/desk/<id>/layout/set_link"),
    asks::<super::SyncPatch>("POST /verb/desk/<id>/layout/set_sync"),
    asks::<super::LayoutAddition>("POST /verb/desk/<id>/layouts/add"),
    asks::<super::LayoutCopy>("POST /verb/desk/<id>/layouts/copy"),
    asks::<super::LayoutOrdering>("POST /verb/desk/<id>/layouts/order"),
    asks::<super::LayoutId>("POST /verb/desk/<id>/layouts/pick"),
    asks::<super::LayoutId>("POST /verb/desk/<id>/layouts/remove"),
    asks::<super::LayoutRenaming>("POST /verb/desk/<id>/layouts/rename"),
    asks::<super::DeskNote>("POST /verb/desk/<id>/notes/add"),
    asks::<super::DeskName>("POST /verb/desk/<id>/rename"),
    asks::<super::series::SeriesAddition>("POST /verb/desk/<id>/series/add"),
    asks::<super::series::SeriesRemoval>("POST /verb/desk/<id>/series/remove"),
    asks::<Nothing>("POST /verb/desk/<id>/switch"),
    asks::<crate::symbol_notes::SymbolNoteDraft>("POST /verb/desk/<id>/symbol_notes/add"),
    asks::<crate::symbol_notes::SymbolNoteEdit>("POST /verb/desk/<id>/symbol_notes/edit"),
    asks::<crate::symbol_notes::SymbolNoteId>("POST /verb/desk/<id>/symbol_notes/remove"),
    asks::<crate::watches::AlertSpec>("POST /verb/desk/<id>/watches/add"),
    asks::<Nothing>("POST /verb/desk/<id>/watches/clear_log"),
    asks::<super::watches::WatchIds>("POST /verb/desk/<id>/watches/clone"),
    asks::<crate::watches::AlertEdit>("POST /verb/desk/<id>/watches/edit"),
    asks::<super::watches::WatchId>("POST /verb/desk/<id>/watches/pause"),
    asks::<super::watches::WatchFires>("POST /verb/desk/<id>/watches/read"),
    asks::<super::watches::WatchId>("POST /verb/desk/<id>/watches/remove"),
    asks::<crate::playbooks::InlineRecipe>("POST /verb/desk/<id>/playbooks/run"),
    asks::<crate::playbooks::Written>("POST /verb/desk/<id>/playbooks/write"),
    asks::<crate::playbooks::PlaybookParams>("POST /verb/desk/<id>/playbooks/<playbook>/run"),
    asks::<super::DeskSeat>("POST /verb/desk/<id>/playbooks/<playbook>/seat"),
    asks::<crate::study::compare::IdeaAsk>("POST /verb/desk/<id>/instruments/compare"),
    asks::<crate::study::Spec>("POST /verb/desk/<id>/studies/run"),
    asks::<Nothing>("POST /verb/desk/<id>/studies/<study>/cancel"),
    asks::<Nothing>("POST /verb/desk/<id>/tables/<table>/cancel"),
    asks::<crate::watchlist::NewListing>("POST /verb/desk/<id>/watchlist/add"),
    asks::<Nothing>("POST /verb/desk/<id>/watchlist/clear"),
    asks::<crate::watchlist::ListRename>("POST /verb/desk/<id>/watchlist/copy"),
    asks::<crate::watchlist::ListName>("POST /verb/desk/<id>/watchlist/create"),
    asks::<crate::watchlist::ListName>("POST /verb/desk/<id>/watchlist/delete"),
    asks::<crate::watchlist::ListingFlag>("POST /verb/desk/<id>/watchlist/flag"),
    asks::<crate::watchlist::ListName>("POST /verb/desk/<id>/watchlist/pick"),
    asks::<crate::watchlist::Listing>("POST /verb/desk/<id>/watchlist/remove"),
    asks::<crate::watchlist::ListRename>("POST /verb/desk/<id>/watchlist/rename"),
    asks::<crate::watchlist::ListDisplay>("POST /verb/desk/<id>/watchlist/set"),
    asks::<Nothing>("POST /verb/desk/<id>/watchlist/unflag_all"),
    asks::<super::DeskFile>("POST /verb/desk/<id>/write"),
    asks::<super::Founding>("POST /verb/desks/new"),
    asks::<super::DeskOrdering>("POST /verb/desks/order"),
    asks::<super::Handoff>("POST /verb/flow/hand"),
    asks::<super::Mark>("POST /verb/flow/mark"),
    asks::<super::Need>("POST /verb/flow/need"),
    asks::<super::Opening>("POST /verb/flow/open"),
    asks::<super::Passing>("POST /verb/flow/pass"),
    asks::<super::Carried>("POST /verb/flow/secret"),
    asks::<super::Taking>("POST /verb/flow/take"),
    asks::<super::AccountAlias>("POST /verb/link/account/alias"),
    asks::<super::ApprovalsSwitch>("POST /verb/link/accounts/<handle>/approvals"),
    asks::<super::RoutingConsent>("POST /verb/link/accounts/<handle>/approve"),
    asks::<super::DataBudget>("POST /verb/link/data/budget"),
    asks::<super::DataKey>("POST /verb/link/data/link"),
    asks::<super::Reopening>("POST /verb/link/data/reopen"),
    asks::<super::SigningOut>("POST /verb/link/data/sign_out"),
    asks::<super::DataSource>("POST /verb/link/data/unlink"),
    asks::<super::PluginSignIn>("POST /verb/link/plugin/oauth"),
    asks::<super::Preference>("POST /verb/link/prefer"),
    asks::<super::PasswordProof>("POST /verb/link/vault/enroll_device"),
    asks::<Nothing>("POST /verb/link/vault/forget"),
    asks::<Nothing>("POST /verb/link/vault/lock"),
    asks::<super::Sealing>("POST /verb/link/vault/mint"),
    asks::<super::PasswordProof>("POST /verb/link/vault/prove"),
    asks::<super::Rekeying>("POST /verb/link/vault/rekey"),
    asks::<super::LockAfter>("POST /verb/link/vault/ttl"),
    asks::<super::Unlocking>("POST /verb/link/vault/unlock"),
    asks::<Nothing>("POST /verb/link/vault/unlock_device"),
    asks::<Nothing>("POST /verb/link/venue/cancel"),
    asks::<super::VenueLink>("POST /verb/link/venue/link"),
    asks::<super::VenueSignIn>("POST /verb/link/venue/oauth"),
    asks::<Nothing>("POST /verb/link/venue/redetect"),
    asks::<super::SignInRedirect>("POST /verb/link/venue/redirect"),
    asks::<super::SignInStart>("POST /verb/link/venue/start"),
    asks::<super::VenueUnlink>("POST /verb/link/venue/unlink"),
    asks::<super::InstalledPlugin>("POST /verb/plugins/disable"),
    asks::<super::PluginBudget>("POST /verb/plugins/budget"),
    asks::<super::PluginEnable>("POST /verb/plugins/enable"),
    asks::<super::PluginInstall>("POST /verb/plugins/install"),
    asks::<super::strategies::Granting>("POST /verb/plugins/live"),
    asks::<super::InstalledPlugin>("POST /verb/plugins/uninstall"),
    asks::<super::PluginWrite>("POST /verb/plugins/<id>/write"),
    asks::<super::PluginEdit>("POST /verb/plugins/<id>/edit"),
    asks::<super::PluginCheck>("POST /verb/plugins/<id>/check"),
    asks::<crate::written::provisional::TsxPane>("POST /verb/plugins/<id>/provisional"),
    asks::<Nothing>("POST /verb/plugins/<id>/dismiss"),
    asks::<super::PluginSeat>("POST /verb/plugins/<id>/seat"),
    asks::<crate::report::Sending>("POST /verb/report/send"),
    asks::<crate::report::Report>("POST /verb/report/write"),
    asks::<super::capture::Captured>("POST /verb/ui/captured"),
    asks::<super::Cursor>("POST /verb/ui/cursor"),
    asks::<super::DisplayZone>("POST /verb/ui/display_tz"),
    asks::<super::Departure>("POST /verb/ui/gone"),
    asks::<super::PaneFault>("POST /verb/ui/pane_fault"),
    asks::<super::app::PageOpening>("POST /verb/ui/open"),
    asks::<super::Pointing>("POST /verb/ui/point"),
    asks::<super::TakeawayAsk>("POST /verb/ui/takeaway"),
    asks::<super::ToolSourcesAsk>("POST /verb/ui/sources"),
    asks::<super::QuitAsk>("POST /verb/ui/quit"),
    asks::<super::settings::Setting>("POST /verb/ui/settings/set"),
    asks::<super::app::SheetOpening>("POST /verb/ui/sheet"),
    asks::<super::Recording>("POST /verb/ui/snapshot"),
    asks::<super::sounds::NewSound>("POST /verb/ui/sounds/add"),
    asks::<super::sounds::SoundName>("POST /verb/ui/sounds/remove"),
    asks::<super::StageChoice>("POST /verb/ui/stage"),
    asks::<super::WindowStart>("POST /verb/ui/window"),
    asks::<super::voice::VoiceLink>("POST /verb/voice/link"),
    asks::<super::voice::VoiceName>("POST /verb/voice/unlink"),
    asks::<super::MarketOrder>("POST /verb/trading/<acct>/account/market"),
    asks::<super::GroupCreation>("POST /verb/trading/<acct>/groups/create"),
    asks::<super::GroupMerge>("POST /verb/trading/<acct>/groups/merge"),
    asks::<super::GroupSplit>("POST /verb/trading/<acct>/groups/split"),
    asks::<super::GroupUpdate>("POST /verb/trading/<acct>/groups/update"),
    asks::<super::Adoption>("POST /verb/trading/<acct>/breaks/<break_id>/adopt"),
    asks::<super::OneClick>("POST /verb/trading/<acct>/draft/clear"),
    asks::<super::DraftEdit>("POST /verb/trading/<acct>/draft/edit"),
    asks::<super::DraftPlacing>("POST /verb/trading/<acct>/draft/place"),
    asks::<super::DraftStaging>("POST /verb/trading/<acct>/draft/stage"),
    asks::<super::OneClick>("POST /verb/trading/<acct>/orders/<order>/cancel"),
    asks::<super::Repricing>("POST /verb/trading/<acct>/orders/<order>/reprice"),
    asks::<super::OneClick>("POST /verb/trading/<acct>/orders/cancel_all"),
    asks::<super::Arming>("POST /verb/trading/<acct>/plans/arm"),
    asks::<super::PlanItem>("POST /verb/trading/<acct>/plans/disarm"),
    asks::<super::PlanItem>("POST /verb/trading/<acct>/plans/discard"),
    asks::<super::PlanDrafting>("POST /verb/trading/<acct>/plans/draft"),
    asks::<super::PairDrawing>("POST /verb/trading/<acct>/plans/legs/create"),
    asks::<super::PlanOpening>("POST /verb/trading/<acct>/plans/open"),
    asks::<super::Exercising>("POST /verb/trading/<acct>/positions/<contract>/exercise"),
    asks::<super::PositionAct>("POST /verb/trading/<acct>/positions/<symbol>/close"),
    asks::<super::PositionAct>("POST /verb/trading/<acct>/positions/<symbol>/reverse"),
    asks::<super::OrderPlacing>("POST /verb/trading/orders/<class>/place"),
    asks::<super::OrderPlacing>("POST /verb/trading/orders/<class>/preview"),
    asks::<super::OrderPlacing>("POST /verb/trading/orders/<class>/route"),
    asks::<super::Resuming>("POST /verb/trading/resume"),
];

/// The core `POST`s with no [`ASKS`] row, sorted: it only shrinks.
pub const PROSE_ASKS: &[&str] = &[];

/// One kind of frame on one socket: `socket` its route, `side` who sends it
/// (`kernel` or `client`), `kind` its `type`.
pub struct Frame {
    pub socket: &'static str,
    pub side: &'static str,
    pub kind: &'static str,
    pub schema: Schema,
}

#[must_use]
pub const fn framed<T: JsonSchema>(
    socket: &'static str,
    side: &'static str,
    kind: &'static str,
) -> Frame {
    Frame {
        socket,
        side,
        kind,
        schema: SchemaGenerator::subschema_for::<T>,
    }
}

pub const FRAMES: &[Frame] = &[
    framed::<super::ws::Auth>("/ws/agent", "client", "auth"),
    framed::<super::ws::ChatSubscribe>("/ws/agent", "client", "subscribe"),
    framed::<super::ws::ChatUnsubscribe>("/ws/agent", "client", "unsubscribe"),
    framed::<super::ws::ChatEvent>("/ws/agent", "kernel", "agent"),
    framed::<super::ws::ChatError>("/ws/agent", "kernel", "error"),
    framed::<super::ws::Numbered<super::ws::Greeting>>("/ws/agent", "kernel", "hello"),
    framed::<super::ws::Auth>("/ws/live", "client", "auth"),
    framed::<super::ws::Beat>("/ws/live", "kernel", "beat"),
    framed::<super::ws::Changes>("/ws/live", "kernel", "changed"),
    framed::<super::ws::Failure>("/ws/live", "kernel", "failed"),
    framed::<super::ws::Hello>("/ws/live", "kernel", "hello"),
    framed::<super::ws::Lagged>("/ws/live", "kernel", "lagged"),
    framed::<super::limits::RateLimitsChanged>("/ws/live", "kernel", "rate_limits"),
    framed::<super::ws::Auth>("/ws/market", "client", "auth"),
    framed::<super::ws::Get>("/ws/market", "client", "get"),
    framed::<super::ws::Stream>("/ws/market", "client", "stream"),
    framed::<super::ws::Unsubscribe>("/ws/market", "client", "unsubscribe"),
    framed::<super::ws::Numbered<super::ws::Dropped>>("/ws/market", "kernel", "dropped"),
    framed::<super::ws::Numbered<super::ws::Refused>>("/ws/market", "kernel", "error"),
    framed::<super::ws::Numbered<super::ws::Greeting>>("/ws/market", "kernel", "hello"),
    framed::<super::ws::Numbered<super::ws::Answered>>("/ws/market", "kernel", "json"),
    framed::<super::ws::Numbered<super::ws::Rows>>("/ws/market", "kernel", "rows"),
    framed::<super::ws::Numbered<super::ws::Status>>("/ws/market", "kernel", "status"),
    framed::<super::ws::Auth>("/ws/voice", "client", "auth"),
    framed::<super::voice::VoiceHeard>("/ws/voice", "client", "audio"),
    framed::<super::voice::VoicePlayed>("/ws/voice", "client", "played"),
    framed::<super::voice::VoiceStart>("/ws/voice", "client", "start"),
    framed::<super::voice::VoiceAudio>("/ws/voice", "kernel", "audio"),
    framed::<super::voice::VoiceCaption>("/ws/voice", "kernel", "caption"),
    framed::<super::voice::VoiceCut>("/ws/voice", "kernel", "cut"),
    framed::<super::voice::VoiceEnded>("/ws/voice", "kernel", "ended"),
    framed::<super::ws::Numbered<super::ws::Greeting>>("/ws/voice", "kernel", "hello"),
    framed::<super::voice::VoiceReady>("/ws/voice", "kernel", "ready"),
    framed::<super::voice::VoiceStatus>("/ws/voice", "kernel", "status"),
];

/// The frames with no [`FRAMES`] row, as `<socket> <side> <kind>`, sorted: it only shrinks.
pub const PROSE_FRAMES: &[&str] = &[];

/// A verb's body as `T`, an empty body read as `{}`.
///
/// # Errors
/// 400 `bad_ask` for a body that is not a JSON object or that `T` refuses
/// (an unknown member included), its reason serde's words.
pub fn ask<T: DeserializeOwned>(body: &[u8]) -> Result<T, Reply> {
    let body: &[u8] = if body.is_empty() { b"{}" } else { body };
    // Through `Value`: serde reads a struct off an array too, and keeps the
    // last of a member sent twice as the hand parses did.
    let body: Value = serde_json::from_slice(body).map_err(bad_ask)?;
    if !body.is_object() {
        return Err(bad_ask("the body is a JSON object"));
    }
    T::deserialize(body).map_err(bad_ask)
}

/// A body member holding a secret: a JSON string, `writeOnly` in its schema;
/// its parse error and its `Debug` name no value.
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // serde's own words for a wrong type quote the value; its words for
        // a missing member name the member alone.
        match Value::deserialize(deserializer)? {
            Value::String(secret) => Ok(Self(secret)),
            _ => Err(D::Error::custom("a secret is a JSON string")),
        }
    }
}

impl JsonSchema for Secret {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Secret".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "writeOnly": true })
    }
}

/// The body of a verb that takes no member: `{}` or none.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

/// The core routes whose answer is not Taji's to type: a body that is not
/// JSON, or a document a published standard owns. Each is its status and its
/// media type, with no schema: a `$ref` to the standard's own schema is a
/// remote fetch every consumer of the document would have to make.
const NOT_OURS: &[(&str, u16, Option<&str>)] = &[
    ("GET /read/openapi", 200, Some("application/json")),
    ("GET /read/ui/capture", 200, Some("image/png")),
    ("POST /verb/ui/captured", 204, None),
    ("POST /verb/ui/pane_fault", 204, None),
];

/// Every refusal's body: further members are the ones its row names.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Refusal {
    /// What was refused, as a code.
    pub error: Code,
    /// The words that say what to change.
    pub reason: String,
}

/// A plugin's refusal, a verb's or a node's: its own code and status.
#[derive(Serialize, JsonSchema)]
pub struct PluginRefusal {
    /// What was refused, in the plugin's own code.
    #[schemars(pattern(r"^[a-z_]+$"))]
    pub error: String,
    /// The words that say what to change.
    pub reason: String,
    /// The id of the plugin that refused.
    pub plugin: String,
}

/// Whether a catalog row is a core route that answers JSON: it has a tool, is
/// no Arrow product (`/get/`) and is not in [`NOT_OURS`].
#[cfg(test)]
fn answers_json(row: &Value) -> bool {
    let key = row_key(row);
    row.get("plugin").is_none()
        && row.get("effect").is_some()
        && !row["route"]
            .as_str()
            .unwrap_or_default()
            .starts_with("/get/")
        && !NOT_OURS.iter().any(|(not, ..)| *not == key)
}

fn row_key(row: &Value) -> String {
    format!(
        "{} {}",
        row["method"].as_str().unwrap_or_default(),
        row["route"].as_str().unwrap_or_default()
    )
}

/// `route` with each `<x>` spelled `{x}`, as OpenAPI templates a path.
fn templated(route: &str) -> String {
    route.replace('<', "{").replace('>', "}")
}

/// A route's `operationId`: its segments joined by `.`, a binding `<x>` or
/// `{x}` spelled `by_x`, so two routes that differ only by one stay apart;
/// `/` is `root`.
fn operation_id(route: &str) -> String {
    let segments: Vec<String> = (route.split('/'))
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            match segment
                .strip_prefix(['<', '{'])
                .and_then(|s| s.strip_suffix(['>', '}']))
            {
                Some(binding) => format!("by_{binding}"),
                None => segment.to_string(),
            }
        })
        .collect();
    if segments.is_empty() {
        "root".into()
    } else {
        segments.join(".")
    }
}

/// Each binding a route's doc closes, as it writes one: `` `<x>` one of `a`, `b` ``.
fn closed_bindings(doc: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut closed = BTreeMap::new();
    for (at, _) in doc.match_indices("` one of `") {
        let Some(name) = doc[..at].rsplit_once("`<").map(|(_, name)| name) else {
            continue;
        };
        let Some(name) = name
            .strip_suffix('>')
            .filter(|name| name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
        else {
            continue;
        };
        let mut rest = &doc[at + "` one of ".len()..];
        let mut values = Vec::new();
        while let Some((value, after)) = rest.strip_prefix('`').and_then(|r| r.split_once('`')) {
            values.push(value);
            rest = after
                .strip_prefix(", or ")
                .or_else(|| after.strip_prefix(", "))
                .or_else(|| after.strip_prefix(" or "))
                .unwrap_or(after);
        }
        closed.insert(name, values);
    }
    closed
}

pub(crate) fn settings() -> SchemaSettings {
    SchemaSettings::draft2020_12().with(|s| s.definitions_path = "/components/schemas".into())
}

/// An answer's object declares no `additionalProperties: false`, so a member
/// added later is additive; a body's stays closed.
pub(crate) fn opened(schema: &mut schemars::Schema) {
    if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
        schema.remove("additionalProperties");
    }
    schemars::transform::transform_subschemas(&mut opened, schema);
}

struct WireSchemas {
    schemas: Map<String, Value>,
    typed: BTreeMap<(&'static str, u16), (Value, String)>,
    asks: BTreeMap<&'static str, Value>,
    frames: BTreeMap<(&'static str, &'static str, &'static str), Value>,
}

static WIRE_SCHEMAS: LazyLock<WireSchemas> = LazyLock::new(build_wire_schemas);

/// The one component builder shared by `document()` and `body()` so catalog
/// rows and `components.schemas` cannot disagree on names or `<name>Ask`
/// renamings.
fn build_wire_schemas() -> WireSchemas {
    let mut answers = (settings().for_serialize())
        .with_transform(opened)
        .into_generator();
    answers.subschema_for::<Refusal>();
    answers.subschema_for::<PluginRefusal>();
    let mut typed = BTreeMap::new();
    for t in TYPED {
        let schema = (t.schema)(&mut answers).to_value();
        let description = described(&schema, &answers);
        typed.insert((t.key, t.status), (schema, description));
    }
    let mut bodies = settings().into_generator();
    let mut asks = BTreeMap::new();
    for a in ASKS {
        asks.insert(a.key, (a.schema)(&mut bodies).to_value());
    }
    // A body types a pane's `props` as any JSON: each kind's own is held here by name.
    bodies.subschema_for::<TableProps>();
    bodies.subschema_for::<CardProps>();
    bodies.subschema_for::<ProfileProps>();
    bodies.subschema_for::<LevelsProps>();
    bodies.subschema_for::<ViewProps>();
    bodies.subschema_for::<CalendarProps>();
    let mut frames = BTreeMap::new();
    for f in FRAMES {
        let generator = if f.side == "client" {
            &mut bodies
        } else {
            &mut answers
        };
        frames.insert((f.socket, f.side, f.kind), (f.schema)(generator).to_value());
    }
    let mut schemas = answers.take_definitions(true);
    let asked = asked(&schemas, bodies.take_definitions(true));
    for schema in asks.values_mut() {
        renamed_refs(schema, &asked.renamed);
    }
    for ((_, side, _), schema) in &mut frames {
        if *side == "client" {
            renamed_refs(schema, &asked.renamed);
        }
    }
    schemas.extend(asked.schemas);
    WireSchemas {
        schemas,
        typed,
        asks,
        frames,
    }
}

const INFO: &str = "The kernel's one interface: HTTP and WebSockets on `127.0.0.1`, used by the window, the MCP bridge, `taji ui` and scripts. \
Send `x-taji-token` on every request, read from `wire-token` in the state directory, where `wire-port` holds the port. \
Conventions, scopes, refusals and feeds: [Wire](https://docs.taji.is/reference/wire/).";

/// The OpenAPI 3.1 document of this kernel: one operation per `GET /read/routes`
/// row, then each enabled plugin's nodes.
#[must_use]
pub fn document(plugins: &crate::plugin::Registry) -> Value {
    let wire = &*WIRE_SCHEMAS;
    let mut queries: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for Documented {
        method,
        route,
        query,
        ..
    } in routes::documented()
    {
        (queries.entry(format!("{method} {}", routes::erased(&route, '<', '>'))))
            .or_default()
            .extend(query);
    }
    let manifests = plugins.enabled_manifests();
    let mut paths: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let catalog = super::to_wire(routes::catalog(plugins));
    // Once, not per row: each call walks every product, class and provider's facts.
    let products = coverage::data_products();
    for row in catalog["rows"].as_array().into_iter().flatten() {
        let method = row["method"].as_str().unwrap_or_default();
        let route = row["route"].as_str().unwrap_or_default();
        let key = row_key(row);
        let words: BTreeSet<String> = match (row.get("plugin"), method) {
            (Some(_), _) | (None, "GET") if row.get("schema").is_some() => {
                (row["schema"]["properties"].as_object().into_iter())
                    .flat_map(|words| words.keys().cloned())
                    .collect()
            }
            _ => (queries.get(&format!("{method} {}", routes::erased(route, '<', '>'))))
                .cloned()
                .unwrap_or_default(),
        };
        let mut scopes: Vec<String> = (row["scopes"].as_array().into_iter().flatten())
            .filter_map(|s| Some(s.as_str()?.to_string()))
            .collect();
        scopes.sort();
        let mut taji = Map::new();
        taji.insert("scopes".into(), json!(scopes));
        if let Some(effect) = row.get("effect") {
            taji.insert("effect".into(), effect.clone());
        }
        if method == "POST"
            && let Some(gate) = routes::gate_of(route.strip_prefix("/verb/").unwrap_or(route))
        {
            taji.insert("gate".into(), json!(gate));
        }
        if let Some(plugin) = row.get("plugin") {
            taji.insert("plugin".into(), plugin.clone());
        }
        let columns = row.get("plugin").and_then(|id| {
            let name = route.rsplit_once('.')?.1;
            let m = manifests.iter().find(|m| *id == m.id.as_str())?;
            let product = m.products.iter().find(|p| p.name == name)?;
            Some(json!(product.columns))
        });
        if let Some(columns) = columns {
            taji.insert("columns".into(), columns);
        }
        let summary = row["summary"].as_str().unwrap_or_default();
        let path = templated(route);
        let title = (super::titles::TITLES.iter())
            .find(|(op, _)| *op == format!("{method} {path}"))
            .map_or(summary, |(_, title)| *title);
        let mut operation = json!({
            "operationId": operation_id(route),
            "summary": title,
            "description": row["doc"],
            "responses": responses(&key, route, row, summary, wire),
        });
        let area = routes::area(&path).or(row.get("plugin").map(|_| "Plugins"));
        operation["tags"] = json!(Vec::from_iter(area));
        if let Some(body) = request_body(&key, row, wire) {
            operation["requestBody"] = body;
        }
        let method = method.to_lowercase();
        let product = (products.as_array().into_iter().flatten())
            .find(|p| route.strip_prefix("/get/") == p["product"].as_str())
            .cloned();
        if let Some(product) = product {
            taji.extend(product_facts(&product, plugins.vendors()));
        }
        if path.contains("{path}") {
            taji.insert("rest".into(), json!(true));
        }
        // A core `POST`'s `schema` is its body, not its query words.
        let typed = (method == "get").then(|| row.get("schema")).flatten();
        let closed = closed_bindings(row["doc"].as_str().unwrap_or_default());
        let query = (method == "get")
            .then(|| REQUESTS.iter().find(|(k, _)| *k == key))
            .flatten()
            .map_or("", |(_, query)| *query);
        operation["parameters"] = parameters(&path, &words, typed, &closed, query);
        operation["x-taji"] = Value::Object(taji);
        paths.entry(path).or_default().insert(method, operation);
    }
    let (mut nodes, mut fields) = (Map::new(), Map::new());
    for m in &manifests {
        for node in &m.nodes {
            nodes.insert(node.path.clone(), json!({ "plugin": m.id }));
            let path = format!("/read/{}", node.path);
            let operation = json!({
                "operationId": operation_id(&path),
                "summary": node.description,
                "description": node.description,
                "tags": [routes::area(&path).unwrap_or("Plugins")],
                "parameters": parameters(&path, &BTreeSet::new(), None, &BTreeMap::new(), ""),
                "responses": {
                    "200": { "description": "No schema declared." },
                    "default": { "$ref": "#/components/responses/Refusal" },
                },
                "x-taji": {
                    "scopes": routes::get_scopes(&format!("read/{}", node.path)),
                    "effect": routes::Effect::Read,
                    "plugin": m.id,
                },
            });
            paths
                .entry(path)
                .or_default()
                .insert("get".into(), operation);
        }
        for field in &m.fields {
            let node = if field.node.is_empty() {
                "/"
            } else {
                &field.node
            };
            fields.insert(format!("{node}.{}", field.key), json!({ "plugin": m.id }));
        }
    }
    let mut words = coverage::data_words();
    for values in words.as_object_mut().into_iter().flat_map(Map::values_mut) {
        if let Some(values) = values.as_array_mut() {
            values.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
    }
    let mut sockets: BTreeMap<&str, BTreeMap<&str, Map<String, Value>>> = BTreeMap::new();
    for f in FRAMES {
        let schema = wire.frames[&(f.socket, f.side, f.kind)].clone();
        (sockets
            .entry(f.socket)
            .or_default()
            .entry(f.side)
            .or_default())
        .insert(f.kind.into(), schema);
    }
    for key in PROSE_FRAMES {
        let mut words = key.split(' ');
        let (Some(socket), Some(side), Some(kind)) = (words.next(), words.next(), words.next())
        else {
            continue;
        };
        (sockets.entry(socket).or_default().entry(side).or_default()).insert(
            kind.into(),
            json!({ "description": "Described in prose only." }),
        );
    }
    let prose: Vec<String> = PROSE.iter().map(|key| templated(key)).collect();
    let prose_asks: Vec<String> = PROSE_ASKS.iter().map(|key| templated(key)).collect();
    let shared: String = (routes::shared_data_rules().into_iter())
        .map(|(name, rule)| {
            let heading = match name {
                "cursor" => "`cursor`: the next page",
                "hold" => "`hold`: stream instead",
                _ => "Every data read",
            };
            format!("\n\n#### {heading}\n\n{rule}")
        })
        .collect();
    let tags: Vec<Value> = (routes::AREAS.iter())
        .map(|(name, description, _)| {
            let description = match *name {
                "Market data" => format!("{description}{shared}"),
                _ => (*description).to_string(),
            };
            json!({ "name": name, "description": description })
        })
        .collect();
    json!({
        "openapi": "3.1.1",
        "info": {
            "title": "Taji wire",
            "version": routes::API,
            "description": INFO,
        },
        "servers": [{
            "url": "http://127.0.0.1:{port}",
            "variables": { "port": { "default": "7780" } },
        }],
        "security": [{ "token": [] }],
        "tags": tags,
        "paths": paths,
        "components": {
            "schemas": wire.schemas,
            "responses": {
                "Refusal": {
                    "description": "A refusal: `error` a code, `reason` what to change; a plugin's carries `plugin` and its own code.",
                    "headers": {
                        "x-taji-proof": {
                            "description": "On the 401 to a request carrying `x-taji-nonce` and no token of this run's: HMAC-SHA256 of `<port>:<nonce>` under the `local` token, then under the `agent` token, hex, `, ` between.",
                            "schema": { "type": "string" },
                        },
                    },
                    "content": {
                        "application/json": {
                            "schema": { "anyOf": [
                                { "$ref": "#/components/schemas/Refusal" },
                                { "$ref": "#/components/schemas/PluginRefusal" },
                            ] },
                        },
                    },
                },
            },
            "securitySchemes": {
                "token": { "type": "apiKey", "in": "header", "name": "x-taji-token" },
            },
        },
        "x-taji": {
            "prose": prose,
            "prose_asks": prose_asks,
            "words": words,
            "nodes": nodes,
            "fields": fields,
            "sockets": sockets,
        },
    })
}

/// The body components as the document holds them beside the answers'.
pub(crate) struct Asked {
    pub(crate) schemas: Map<String, Value>,
    /// The names a body holds as `<name>Ask`.
    pub(crate) renamed: BTreeSet<String>,
}

/// A body component whose schema differs from the answer of its name, as
/// one type's two contracts do (a `Decimal` read also from a number, a
/// defaulted member optional), is `<name>Ask`, every body `$ref` to it
/// renamed; a body equal to its answer is that answer's.
pub(crate) fn asked(answers: &Map<String, Value>, mut bodies: Map<String, Value>) -> Asked {
    let mut renamed = BTreeSet::new();
    loop {
        let differing: BTreeSet<String> = (bodies.iter())
            .filter(|(name, schema)| {
                !renamed.contains(*name) && answers.get(*name).is_some_and(|held| held != *schema)
            })
            .map(|(name, _)| name.clone())
            .collect();
        if differing.is_empty() {
            break;
        }
        bodies
            .values_mut()
            .for_each(|schema| renamed_refs(schema, &differing));
        renamed.extend(differing);
    }
    let schemas = (bodies.into_iter())
        .filter_map(|(name, schema)| match renamed.contains(&name) {
            true => Some((format!("{name}Ask"), schema)),
            false => (!answers.contains_key(&name)).then_some((name, schema)),
        })
        .collect();
    Asked { schemas, renamed }
}

/// Every `$ref` in `schema` to one of `names` pointed at its `<name>Ask`.
pub(crate) fn renamed_refs(schema: &mut Value, names: &BTreeSet<String>) {
    match schema {
        Value::Object(members) => {
            if let Some(Value::String(to)) = members.get_mut("$ref")
                && let Some(name) = to.strip_prefix("#/components/schemas/")
                && names.contains(name)
            {
                to.push_str("Ask");
            }
            members.values_mut().for_each(|v| renamed_refs(v, names));
        }
        Value::Array(items) => items.iter_mut().for_each(|v| renamed_refs(v, names)),
        _ => {}
    }
}

/// A route's JSON body: its [`ASKS`] row's, else a plugin verb's manifest
/// `schema`.
fn request_body(key: &str, row: &Value, wire: &WireSchemas) -> Option<Value> {
    let schema = match wire.asks.get(key) {
        Some(schema) => schema.clone(),
        None if row.get("plugin").is_some() && row["method"] == "POST" => {
            row.get("schema")?.clone()
        }
        None => return None,
    };
    let mut content = json!({ "schema": schema });
    if let Some((_, example)) = REQUESTS.iter().find(|(k, _)| *k == key) {
        content["example"] = serde_json::from_str(example).expect("a request example is JSON");
    }
    Some(json!({ "content": { "application/json": content } }))
}

/// A route's responses: its [`TYPED`] answer, else prose, Arrow or what
/// [`NOT_OURS`] names; then a [`Refusal`] per status the row's `refusals`
/// answer, naming their codes; every one's `default` the refusal.
fn responses(key: &str, route: &str, row: &Value, summary: &str, wire: &WireSchemas) -> Value {
    let plugin = row.get("plugin").is_some();
    let mut out = Map::new();
    let typed: Vec<&Typed> = TYPED.iter().filter(|t| t.key == key).collect();
    if !typed.is_empty() {
        for typed in typed {
            let (schema, description) = &wire.typed[&(typed.key, typed.status)];
            let mut content = json!({ "application/json": { "schema": schema } });
            if let Some((.., example)) =
                (RESPONSES.iter()).find(|(k, status, _)| *k == key && *status == typed.status)
            {
                content["application/json"]["example"] =
                    serde_json::from_str(example).expect("a response example is JSON");
            }
            if ALSO_ARROW.contains(&(key, typed.status)) {
                content[data::ARROW] = json!({});
            }
            out.insert(
                typed.status.to_string(),
                json!({
                    "description": description,
                    "content": content,
                }),
            );
        }
    } else if route.starts_with("/get/") {
        out.insert(
            "200".into(),
            json!({
                "description": "An Arrow IPC stream.",
                "content": { (data::ARROW): {} },
            }),
        );
    } else if plugin {
        out.insert(
            "200".into(),
            json!({ "description": "No schema declared." }),
        );
    } else if PROSE.contains(&key) {
        out.insert(
            "200".into(),
            json!({ "description": "Described in prose only." }),
        );
    } else if let Some((_, status, media)) = NOT_OURS.iter().find(|(not, ..)| *not == key) {
        let mut response = json!({ "description": summary });
        if let Some(media) = media {
            response["content"] = json!({ (*media): {} });
        }
        out.insert(status.to_string(), response);
    }
    let mut refused: BTreeMap<u64, Vec<&str>> = BTreeMap::new();
    for refusal in row["refusals"].as_array().into_iter().flatten() {
        if let (Some(status), Some(code)) = (refusal["status"].as_u64(), refusal["code"].as_str()) {
            refused.entry(status).or_default().push(code);
        }
    }
    for (status, codes) in refused {
        let codes: Vec<String> = codes.iter().map(|code| format!("`{code}`")).collect();
        out.insert(
            status.to_string(),
            json!({
                "description": codes.join(", "),
                "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Refusal" } } },
            }),
        );
    }
    out.insert(
        "default".into(),
        json!({ "$ref": "#/components/responses/Refusal" }),
    );
    Value::Object(out)
}

/// A typed response's description: its schema's own, else its component's name.
fn described(schema: &Value, generator: &SchemaGenerator) -> String {
    let name = (schema["$ref"].as_str()).and_then(|to| to.strip_prefix("#/components/schemas/"));
    let own = name.map_or(Some(schema), |name| generator.definitions().get(name));
    (own.and_then(|own| own["description"].as_str()).or(name))
        .unwrap_or("The answer.")
        .to_string()
}

/// Each `{x}` of `path`, required, its `enum` what `closed` lists for it,
/// then each query word, sorted by name; a string unless `typed`, a core data
/// read's words, types it, its sentence the parameter's and its `required` the
/// word's, its `example` its value in `query`. `{path}` is the rest of the path.
fn parameters(
    path: &str,
    words: &BTreeSet<String>,
    typed: Option<&Value>,
    closed: &BTreeMap<&str, Vec<&str>>,
    query: &str,
) -> Value {
    let bound: BTreeSet<&str> = (path.split('{').skip(1))
        .filter_map(|rest| Some(rest.split_once('}')?.0))
        .collect();
    let required = |name: &str| {
        typed.is_some_and(|typed| {
            (typed["required"].as_array().into_iter().flatten()).any(|w| w == name)
        })
    };
    let mut out: Vec<(&str, &str, bool)> = bound.iter().map(|name| (*name, "path", true)).collect();
    out.extend(
        words
            .iter()
            .map(|name| (name.as_str(), "query", required(name))),
    );
    out.sort();
    let out: Vec<Value> = (out.into_iter())
        .map(|(name, place, required)| {
            let mut parameter = json!({
                "name": name, "in": place, "required": required, "schema": { "type": "string" },
            });
            if place == "path" && name == "path" {
                parameter["description"] = json!("The rest of the tree path, slashes included.");
            }
            if let Some(values) = closed.get(name).filter(|_| place == "path") {
                parameter["schema"]["enum"] = json!(values);
            }
            if let Some(mut schema) = (typed.and_then(|typed| typed["properties"].get(name)))
                .filter(|_| place == "query")
                .cloned()
            {
                if let Some(said) = schema.as_object_mut().and_then(|s| s.remove("description")) {
                    parameter["description"] = said;
                }
                parameter["schema"] = schema;
            }
            if let Some((_, value)) = (query.split('&'))
                .filter_map(|pair| pair.split_once('='))
                .find(|(word, _)| place == "query" && *word == name)
            {
                parameter["example"] = json!(value);
            }
            parameter
        })
        .collect();
    Value::Array(out)
}

/// A product's `{classes, requires, only, columns}`: `requires` its one-of
/// groups (a word named alone is a `required` parameter), `only` each word
/// some providers honour and not every one, and the providers that do.
fn product_facts(product: &Value, vendors: &taji_trading::hub::Vendors) -> Map<String, Value> {
    let word = product["product"].as_str().unwrap_or_default();
    let mut only: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (provider, _) in vendors.capped() {
        for (of, _, honoured) in taji_trading::hub::products::words(provider) {
            if of.wire() == word {
                only.entry(honoured).or_default().insert(provider.wire());
            }
        }
    }
    let groups: Vec<&Value> = (product["requires"].as_array().into_iter().flatten())
        .filter(|need| need.is_array())
        .collect();
    let mut facts = Map::new();
    facts.insert("classes".into(), product["classes"].clone());
    facts.insert("requires".into(), json!(groups));
    facts.insert("only".into(), json!(only));
    if let Some(schema) =
        taji_brokerage::DataProduct::of_wire(word).and_then(taji_trading::hub::answer_schema)
    {
        facts.insert("columns".into(), columns(&schema));
    }
    facts
}

/// An Arrow schema as `x-taji.columns`: each field's name, its type's
/// display, its nullability.
pub(super) fn columns(schema: &arrow::datatypes::Schema) -> Value {
    (schema.fields().iter())
        .map(|f| {
            json!({
                "name": f.name(),
                "type": f.data_type().to_string(),
                "nullable": f.is_nullable(),
            })
        })
        .collect()
}

/// Every `TYPED` row's validator (by key and status), objects closed, the open
/// [`Refusal`]'s, and each [`ASKS`] row's, off the document's components.
#[cfg(test)]
struct Validators {
    components: Value,
    /// [`Self::components`], every object but the refusals' closed.
    closed: Value,
    answers: Vec<(&'static str, u16, Rooted)>,
    /// Each operation's key, `{x}` spelled, with the media types its responses declare by status.
    media: Vec<(String, Vec<(u16, String)>)>,
    refusal: Rooted,
    plugin_refusal: Rooted,
    bodies: Vec<(&'static str, Rooted)>,
    /// By socket, side and kind; a kernel's objects closed.
    frames: Vec<(&'static str, &'static str, &'static str, Rooted)>,
}

/// A component's validator, compiled on first use: compiling them all takes
/// seconds, which a test process that checks one should not pay.
#[cfg(test)]
struct Rooted {
    name: String,
    closed: bool,
    validator: std::sync::OnceLock<jsonschema::Validator>,
}

#[cfg(test)]
impl Rooted {
    fn new(name: String, closed: bool) -> Self {
        Self {
            name,
            closed,
            validator: std::sync::OnceLock::new(),
        }
    }
}

#[cfg(test)]
impl Validators {
    fn of<'a>(&'a self, rooted: &'a Rooted) -> &'a jsonschema::Validator {
        rooted.validator.get_or_init(|| {
            let schemas = if rooted.closed {
                &self.closed
            } else {
                &self.components
            };
            let root = json!({
                "$ref": format!("#/components/schemas/{}", rooted.name),
                "components": { "schemas": schemas },
            });
            jsonschema::validator_for(&root)
                .unwrap_or_else(|e| panic!("{}'s schema compiles: {e}", rooted.name))
        })
    }
}

#[cfg(test)]
static VALIDATORS: std::sync::LazyLock<Validators> = std::sync::LazyLock::new(|| {
    let document = document(&crate::plugin::Registry::default());
    let components = document["components"]["schemas"].clone();
    let mut closed = components.clone();
    for (name, schema) in closed.as_object_mut().into_iter().flatten() {
        if name != "Refusal" && name != "PluginRefusal" {
            close(schema, false);
        }
    }
    let mut generator = settings().for_serialize().into_generator();
    let named = |reference: &Value, key: &str| {
        (reference.get("$ref").and_then(Value::as_str))
            .and_then(|r| r.rsplit('/').next())
            .map(str::to_string)
            .unwrap_or_else(|| panic!("{key} is a $ref to a component"))
    };
    let bodies = (ASKS.iter())
        .map(|a| {
            let (method, route) = a
                .key
                .split_once(' ')
                .expect("a key is a method and a route");
            let body = &document["paths"][templated(route)][method.to_lowercase()]["requestBody"];
            let schema = &body["content"]["application/json"]["schema"];
            (a.key, Rooted::new(named(schema, a.key), false))
        })
        .collect();
    let frames = (FRAMES.iter())
        .map(|f| {
            let reference = &document["x-taji"]["sockets"][f.socket][f.side][f.kind];
            let name = named(reference, f.kind);
            (
                f.socket,
                f.side,
                f.kind,
                Rooted::new(name, f.side != "client"),
            )
        })
        .collect();
    let media = (document["paths"].as_object().into_iter().flatten())
        .flat_map(|(route, methods)| {
            (methods.as_object().into_iter().flatten()).map(move |(method, op)| {
                let held = (op["responses"].as_object().into_iter().flatten())
                    .filter_map(|(status, response)| Some((status.parse().ok()?, response)))
                    .flat_map(|(status, response)| {
                        (response["content"].as_object().into_iter().flatten())
                            .map(move |(media, _)| (status, media.clone()))
                    })
                    .collect();
                (format!("{} {route}", method.to_uppercase()), held)
            })
        })
        .collect();
    let answers = (TYPED.iter())
        .map(|t| {
            let name = named(&(t.schema)(&mut generator).to_value(), t.key);
            (t.key, t.status, Rooted::new(name, true))
        })
        .collect();
    Validators {
        components,
        closed,
        answers,
        media,
        bodies,
        frames,
        refusal: Rooted::new("Refusal".into(), false),
        plugin_refusal: Rooted::new("PluginRefusal".into(), false),
    }
});

/// `unevaluatedProperties: false` on every object schema under `schema` that
/// has `properties` and declares neither it nor `additionalProperties`,
/// unless it is a direct member of an `allOf`, `oneOf` or `anyOf`.
#[cfg(test)]
fn close(schema: &mut Value, in_combiner: bool) {
    let Some(object) = schema.as_object_mut() else {
        return;
    };
    if !in_combiner
        && object.get("properties").is_some_and(Value::is_object)
        && !object.contains_key("additionalProperties")
        && !object.contains_key("unevaluatedProperties")
    {
        object.insert("unevaluatedProperties".into(), json!(false));
    }
    for (keyword, value) in object.iter_mut() {
        match keyword.as_str() {
            "properties" | "patternProperties" | "$defs" | "dependentSchemas" => {
                for member in value.as_object_mut().into_iter().flat_map(Map::values_mut) {
                    close(member, false);
                }
            }
            "allOf" | "anyOf" | "oneOf" => {
                for member in value.as_array_mut().into_iter().flatten() {
                    close(member, true);
                }
            }
            "prefixItems" => {
                for member in value.as_array_mut().into_iter().flatten() {
                    close(member, false);
                }
            }
            "enum" | "const" | "default" | "examples" => {}
            _ => close(value, false),
        }
    }
}

/// Whether `status` and `code` are allowed on `method path`: either an
/// every-route refusal ([`routes::EVERY_ROUTE_REFUSALS`]) or listed on the
/// most-specific core catalog row binding `path`.
#[cfg(test)]
pub(crate) fn refusal_conforms(
    method: &str,
    path: &str,
    status: u16,
    code: &str,
) -> Result<(), String> {
    let Some(code) = Code::parse(code).filter(|code| code.status() == status) else {
        return Err(format!(
            "refusal {status} `{code}` is no code answered with {status}"
        ));
    };
    if routes::EVERY_ROUTE_REFUSALS.contains(&code) {
        return Ok(());
    }
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    let matches_row = |pattern: &str| {
        if taji_plugin::bind(&templated(pattern), route).is_some() {
            return true;
        }
        // A trailing `<path>` takes the rest of the path; any other trailing
        // parameter is answered by its route's handler even when the asked id
        // holds a `/` (a traversal it refuses), so both bind on their prefix.
        let Some((prefix, last)) = pattern.rsplit_once('/') else {
            return false;
        };
        if !last.starts_with('<') {
            return false;
        }
        let p_segs = prefix.split('/').count();
        let a_segs: Vec<&str> = route.split('/').collect();
        a_segs.len() > p_segs
            && taji_plugin::bind(&templated(prefix), &a_segs[..p_segs].join("/")).is_some()
    };
    let literal = |r: &str| r.split('/').filter(|s| !s.starts_with(['<', '{'])).count();
    let matched = (routes::core_rows().iter())
        .filter(|row| {
            let m = match row.method {
                routes::Method::Get => "GET",
                routes::Method::Post => "POST",
            };
            m == method && matches_row(&row.route)
        })
        .max_by_key(|row| (!row.route.ends_with("/<path>"), literal(&row.route)));
    let Some(row) = matched else {
        return Ok(());
    };
    if row
        .refusals
        .iter()
        .any(|r| r.status == status && r.code == code)
    {
        Ok(())
    } else {
        Err(format!(
            "refusal {status} `{code}` is neither an every-route code nor named on {method} {}",
            row.route
        ))
    }
}

/// A reply held to the contract, as `wire::tests::post` holds it.
#[cfg(test)]
pub fn held(method: &str, path: &str, sent: &str, reply: &Reply) {
    let body = String::from_utf8_lossy(&reply.body);
    conforms(method, path, sent, reply.status, reply.content_type, &body)
        .unwrap_or_else(|fault| panic!("{fault}"));
}

/// `Err` names the route and each violation: a 2xx JSON answer of a [`TYPED`]
/// row against the schema of its status (a status no row holds is a violation
/// too), objects closed but [`Refusal`]; a 2xx of another `media` type, that
/// type being declared on the route's response at its status; any non-2xx JSON
/// against [`Refusal`]; with a 2xx on an [`ASKS`] row, `sent` against its
/// schema (the kernel accepted a body its schema refuses); anything else is `Ok`.
///
/// # Errors
/// The route, its status and each place a body breaks its schema.
#[cfg(test)]
pub fn conforms(
    method: &str,
    path: &str,
    sent: &str,
    status: u16,
    media: &str,
    body: &str,
) -> Result<(), String> {
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    let ours = |key: &str| {
        (key.split_once(' '))
            .is_some_and(|(m, r)| m == method && taji_plugin::bind(&templated(r), route).is_some())
    };
    // The kernel answers a path by its most specific route, as here: a
    // `<path>` row binds `desk/<id>/instructions` too.
    let literal = |key: &str| {
        key.split('/')
            .filter(|s| !s.starts_with(['<', '{']))
            .count()
    };
    let mut faults = Vec::new();
    if (200..300).contains(&status)
        && let Some((key, validator)) = (VALIDATORS.bodies.iter())
            .filter(|(key, _)| ours(key))
            .max_by_key(|(key, _)| literal(key))
    {
        let sent = if sent.is_empty() { "{}" } else { sent };
        match serde_json::from_str::<Value>(sent) {
            Ok(sent) => faults.extend((VALIDATORS.of(validator).iter_errors(&sent)).map(|e| {
                format!(
                    "the body sent breaks {key}'s: {e} (at {})",
                    e.instance_path()
                )
            })),
            Err(e) => faults.push(format!("the body sent is not JSON: {e}")),
        }
    }
    let answer = if (200..300).contains(&status) && media != "application/json" {
        let declared = (VALIDATORS.media.iter())
            .filter(|(key, _)| ours(key))
            .max_by_key(|(key, _)| literal(key));
        if let Some((key, held)) = declared
            && !held.contains(&(status, media.to_string()))
        {
            faults.push(format!(
                "answered {media}, which {key} does not declare at {status}"
            ));
        }
        None
    } else if (200..300).contains(&status) {
        let routed: Vec<_> = (VALIDATORS.answers.iter())
            .filter(|(key, ..)| ours(key))
            .collect();
        let most = routed.iter().map(|(key, ..)| literal(key)).max();
        let routed: Vec<_> = (routed.into_iter())
            .filter(|(key, ..)| Some(literal(key)) == most)
            .collect();
        let found = routed.iter().find(|(_, held, _)| *held == status);
        if found.is_none() && !routed.is_empty() {
            let held: Vec<u16> = routed.iter().map(|(_, held, _)| *held).collect();
            faults.push(format!("answered {status}, its TYPED rows are {held:?}"));
        }
        found.map(|(key, _, validator)| (*key, validator))
    } else {
        Some(("Refusal", &VALIDATORS.refusal))
    };
    if let Some((name, validator)) = answer {
        match serde_json::from_str::<Value>(body) {
            Ok(body) => {
                let (name, validator) = if name == "Refusal" && body.get("plugin").is_some() {
                    ("PluginRefusal", &VALIDATORS.plugin_refusal)
                } else {
                    (name, validator)
                };
                faults.extend(
                    (VALIDATORS.of(validator).iter_errors(&body))
                        .map(|e| format!("breaks {name}: {e} (at {})", e.instance_path())),
                );
                if name == "Refusal"
                    && let Some(code) = body.get("error").and_then(Value::as_str)
                    && let Err(why) = refusal_conforms(method, route, status, code)
                {
                    faults.push(why);
                }
            }
            Err(_) if name == "Refusal" => {}
            Err(_) => faults.push(format!("not JSON, a {name} is")),
        }
    }
    if faults.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{method} {path} {status}:\n  {}",
            faults.join("\n  ")
        ))
    }
}

/// `Err` names the frame and each violation: a frame with a [`FRAMES`] row
/// against its schema, a kernel's objects closed; a kind with no row and not
/// in [`PROSE_FRAMES`] is a violation too.
///
/// # Errors
/// The socket, side and kind, and each place the frame breaks its schema.
#[cfg(test)]
pub fn frame_conforms(socket: &str, side: &str, header: &Value) -> Result<(), String> {
    let kind = header["type"].as_str().unwrap_or_default();
    let key = format!("{socket} {side} {kind}");
    let Some((.., validator)) =
        (VALIDATORS.frames.iter()).find(|(s, d, k, _)| *s == socket && *d == side && *k == kind)
    else {
        return if PROSE_FRAMES.contains(&key.as_str()) {
            Ok(())
        } else {
            Err(format!(
                "{key}: no FRAMES row and not in PROSE_FRAMES: {header}"
            ))
        };
    };
    let faults: Vec<String> = (VALIDATORS.of(validator).iter_errors(header))
        .map(|e| format!("{e} (at {})", e.instance_path()))
        .collect();
    if faults.is_empty() {
        Ok(())
    } else {
        Err(format!("{key}:\n  {}", faults.join("\n  ")))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// What an answer still leaves untyped, as (`<file> <path>`, why); each
    /// must still hit and nothing else may. A path matches itself and any
    /// longer one ending in `.<path>`; `column` is every Arrow fixture's
    /// `json` key, `wire.json` the document, the rest a `.schema` fixture.
    const UNTYPED: &[(&str, &str)] = &[
        (
            "wire.json Schema",
            "a JSON Schema document, its author's own: a chart or layout tool's input in `GET /read/routes`, a plugin verb's body there and in `GET /read/plugins`, an order door's `OrderKind`",
        ),
        (
            "wire.json OrderPreview.raw",
            "the venue's own preview document",
        ),
        (
            "wire.json BoundDefinition.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json BindingProvenance.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json IndicatorAnswer.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json IndicatorAnswerAsk.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json ArrangedPane.props",
            "a pane kind's own props, shaped by the schema its `GET /read/plugins` pane row publishes",
        ),
        (
            "wire.json ArrangedAnswer.props",
            "a pane kind's own props, shaped by the schema its `GET /read/plugins` pane row publishes",
        ),
        (
            "wire.json NewPane.props",
            "a pane kind's own props, shaped by the schema its `GET /read/plugins` pane row publishes",
        ),
        (
            "wire.json PropsSetting.props",
            "a pane kind's own props, shaped by the schema its `GET /read/plugins` pane row publishes",
        ),
        (
            "wire.json AddOperation.value",
            "a part of a pane kind's own props, as `PropsSetting.props` is",
        ),
        (
            "wire.json ReplaceOperation.value",
            "a part of a pane kind's own props, as `PropsSetting.props` is",
        ),
        (
            "wire.json TestOperation.value",
            "a part of a pane kind's own props, as `PropsSetting.props` is",
        ),
        (
            "wire.json ProductColumn.words",
            "a product's own words, as `GET /get/<product>` takes them",
        ),
        (
            "wire.json ProductColumnAsk.words",
            "a product's own words, as `GET /get/<product>` takes them",
        ),
        (
            "wire.json LeaseLayer.params",
            "a layer's own words and style, shaped by its `GET /read/plugins` row's product words and `style`",
        ),
        (
            "wire.json LeasedLayer.params",
            "a layer's own words and style, shaped by its `GET /read/plugins` row's product words and `style`",
        ),
        (
            "wire.json DeskSummary",
            "a plugin's `[[kernel.fields]]` keys, declared in its manifest",
        ),
        (
            "wire.json Node",
            "any node's answer; the node's own route row declares its type",
        ),
        (
            "wire.json ChatData",
            "a chat event's payload, as the agent's adapter gave it (ACP's own for `update`)",
        ),
        (
            "wire.json NumberedAnswered.body",
            "a JSON product's own answer, as `GET /get/<product>` gives it",
        ),
        (
            "wire.json ViewRow.body",
            "a positions view row, built as JSON by the views until they are typed",
        ),
        (
            "wire.json Setting.value",
            "a window setting's value is any JSON",
        ),
        (
            "wire.json Word.default",
            "a plugin word's default, of its own `type`: an int, a float, a bool or a string",
        ),
        (
            "wire.json SettingValues",
            "each window setting's value is any JSON, as `Setting.value` is",
        ),
        (
            "wire.json ChatStarted.config[]",
            "an option of the agent's own session, ACP's `configOptions`, shaped by the agent",
        ),
        (
            "wire.json ChatConfigured.config[]",
            "an option of the agent's own session, ACP's `configOptions`, shaped by the agent",
        ),
        (
            "wire.json QuestionAnswered.content",
            "a question's answer, keyed by the properties of the agent's own question schema",
        ),
        (
            "wire.json CardAnswer.content",
            "a question's answer, keyed by the properties of the agent's own question schema",
        ),
        (
            "wire.json Approval.body",
            "a held verb's body is any verb's body",
        ),
        (
            "wire.json Approval.preview",
            "a held order's preview is the `preview` answer, any verb's answer",
        ),
        (
            "wire.json Root",
            "the keys a build's plugins add to the root, each its plugin's own",
        ),
        (
            "wire.json Relayed",
            "an approved verb's answer, typed on that verb's own row",
        ),
        (
            "wire.json ApprovalResult.body",
            "an approved verb's answer is any verb's answer",
        ),
        (
            "wire.json Plot.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json PlotAsk.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json IndicatorBindingSnapshot.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json NewIndicator.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json IndicatorEdit.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json IndicatorEdit.was",
            "the params a recorded step returns to: the indicator's own parameter map",
        ),
        (
            "wire.json IndicatorEdit.expect",
            "the params the window believes the binding holds: the indicator's own parameter map",
        ),
        (
            "wire.json ViewPicks.settings",
            "a patch of the pane settings' own fields, only those it names (`ChartSettings` has all); `ChartSettings::patched` checks it",
        ),
        (
            "wire.json Indicator.defaults",
            "the indicator's own parameters at their defaults, shaped by the row's `schema`",
        ),
        ("wire.json VendorRow", "the vendor's own row, as given"),
        (
            "wire.json RecipeStep.read",
            "a recipe step's body, a `Read`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStep.study",
            "a recipe step's body, a study's `Spec`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStep.table",
            "a recipe step's body, a `TableSpec`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStep.rank",
            "a recipe step's body, a `RankSpec`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStepAsk.read",
            "a recipe step's body, a `Read`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStepAsk.study",
            "a recipe step's body, a study's `Spec`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStepAsk.table",
            "a recipe step's body, a `TableSpec`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json RecipeStepAsk.rank",
            "a recipe step's body, a `RankSpec`, any member of which may be a `$<name>` a param or an earlier read binds",
        ),
        (
            "wire.json PlotColumn.params",
            "an indicator's own parameters, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json StudyColumn.study",
            "a study's `Spec`, its events naming no symbols: each row's symbol is taken",
        ),
        (
            "wire.json TableUniverse[]",
            "a `read` step's rows as its product serves them, each naming its `item`",
        ),
        (
            "wire.json Param.default",
            "a recipe param's default, any value a step member it fills takes",
        ),
        (
            "wire.json ParamAsk.default",
            "a recipe param's default, any value a step member it fills takes",
        ),
        (
            "wire.json InlineRecipe.params",
            "each recipe param's value, any value a step member it fills takes",
        ),
        (
            "wire.json PlaybookParams.params",
            "each playbook param's value, any value a step member it fills takes",
        ),
        (
            "wire.json ComparedPlot.params",
            "one side's params: the indicator's own parameter map",
        ),
        (
            "wire.json FoundingPlaybook.params",
            "each playbook param's value, any value a desk member it fills takes",
        ),
        (
            "wire.json Recipe.card",
            "a recipe's card layout: its `layers` leased on the chart, the rest the window's to read",
        ),
        (
            "wire.json Playbook.card",
            "a playbook's card layout: its `layers` leased on the chart, the rest the window's to read",
        ),
        (
            "wire.json Written.card",
            "a playbook's card layout: its `layers` leased on the chart, the rest the window's to read",
        ),
        (
            "wire.json RecipePane.props",
            "a pane kind's own props, shaped by the schema its `GET /read/plugins` pane row publishes",
        ),
        (
            "wire.json RecipeIndicator.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json WrittenAsk.card",
            "a playbook's card layout: its `layers` leased on the chart, the rest the window's to read",
        ),
        (
            "wire.json RecipePaneAsk.props",
            "a pane kind's own props, shaped by the schema its `GET /read/plugins` pane row publishes",
        ),
        (
            "wire.json RecipeIndicatorAsk.params",
            "the indicator's own parameter map, shaped by its catalog row's `schema`",
        ),
        (
            "wire.json PlaybookRun.read",
            "each read step's value: a product's rows as objects, or one cell of the latest",
        ),
        (
            "wire.json ChainAnswer",
            "the chain read's `Answer`, its parts' rows the vendor's own chain, as given",
        ),
        (
            "data-read.schema gaps[]",
            "Deferred: the gaps spelled as a typed list",
        ),
        (
            "data-read.schema parts[].rows[]",
            "Deferred: the rows spelled as a typed list",
        ),
    ];

    /// A schema with no keyword but annotations admits any value.
    fn admits_any(schema: &Value) -> bool {
        const ANNOTATIONS: &[&str] = &[
            "$comment",
            "default",
            "deprecated",
            "description",
            "examples",
            "readOnly",
            "title",
            "writeOnly",
        ];
        match schema {
            Value::Bool(any) => *any,
            Value::Object(keywords) => keywords.keys().all(|k| ANNOTATIONS.contains(&k.as_str())),
            _ => false,
        }
    }

    fn joined(path: &str, member: &str) -> String {
        if path.is_empty() {
            member.to_string()
        } else {
            format!("{path}.{member}")
        }
    }

    /// Every open node under `schema` (the spec's §7 test), as its path: a
    /// schema admitting any value, one whose `additionalProperties` is
    /// stated and admits any value (an open map beside typed members), or an
    /// `object` with no `properties`, `oneOf`, `anyOf` or `$ref` whose
    /// `additionalProperties` is absent (a map of typed values is closed; its
    /// values are read as `*`). A `oneOf`, `anyOf` or `allOf`
    /// branch adds no segment.
    fn open_nodes(path: &str, schema: &Value, open: &mut BTreeSet<String>) {
        let Some(node) = schema.as_object() else {
            return;
        };
        let object = match node.get("type") {
            Some(Value::String(t)) => t == "object",
            Some(Value::Array(ts)) => ts.iter().any(|t| t == "object"),
            _ => false,
        };
        let bare = object
            && !["properties", "oneOf", "anyOf", "$ref"]
                .iter()
                .any(|k| node.contains_key(*k));
        let extra = node.get("additionalProperties");
        if admits_any(schema) || extra.is_some_and(admits_any) || (bare && extra.is_none()) {
            open.insert(path.to_string());
        }
        let mut member = |at: String, schema: &Value| {
            if admits_any(schema) {
                open.insert(at.clone());
            }
            open_nodes(&at, schema, open);
        };
        for (name, schema) in node
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            member(joined(path, name), schema);
        }
        match node.get("items") {
            Some(Value::Array(items)) => {
                items
                    .iter()
                    .for_each(|item| member(format!("{path}[]"), item));
            }
            Some(item) => member(format!("{path}[]"), item),
            None => {}
        }
        for item in (node.get("prefixItems").and_then(Value::as_array))
            .into_iter()
            .flatten()
        {
            member(format!("{path}[]"), item);
        }
        if let Some(values) = node.get("additionalProperties").filter(|v| v.is_object()) {
            open_nodes(&joined(path, "*"), values, open);
        }
        for keyword in ["allOf", "anyOf", "oneOf"] {
            for branch in node
                .get(keyword)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                open_nodes(path, branch, open);
            }
        }
        for (name, schema) in node
            .get("$defs")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            open_nodes(name, schema, open);
        }
    }

    /// Every `json` key an Arrow fixture records, at any depth.
    fn json_columns(fixture: &Value, columns: &mut BTreeSet<String>) {
        match fixture {
            Value::Object(members) => {
                for (key, value) in members {
                    match value.as_array() {
                        Some(names) if key == "json" => {
                            columns
                                .extend(names.iter().filter_map(Value::as_str).map(String::from));
                        }
                        _ => json_columns(value, columns),
                    }
                }
            }
            Value::Array(rows) => rows.iter().for_each(|row| json_columns(row, columns)),
            _ => {}
        }
    }

    /// No answer, body or recorded Arrow column admits untyped JSON but the
    /// ones [`UNTYPED`] names: not a schema of the document or a `.schema`
    /// fixture with an open node, not an Arrow text column holding a JSON
    /// object or array. An entry that stops hitting fails too.
    #[test]
    fn no_answer_admits_untyped_json() {
        let mut hits: BTreeSet<(String, String)> = BTreeSet::new();
        let mut at = |file: &str, path: &str, schema: &Value| {
            let mut open = BTreeSet::new();
            open_nodes(path, schema, &mut open);
            hits.extend(open.into_iter().map(|p| (file.to_string(), p)));
        };

        let document = document(&super::super::fixture::composed());
        for (name, schema) in document["components"]["schemas"]
            .as_object()
            .into_iter()
            .flatten()
        {
            at("wire.json", name, schema);
        }
        for (route, methods) in document["paths"].as_object().into_iter().flatten() {
            for (method, op) in methods.as_object().into_iter().flatten() {
                let here = format!("{} {route}", method.to_uppercase());
                for param in op["parameters"].as_array().into_iter().flatten() {
                    let name = param["name"].as_str().unwrap_or_default();
                    at("wire.json", &format!("{here}?{name}"), &param["schema"]);
                }
                let bodies = op["requestBody"]["content"].as_object().into_iter();
                let answers = (op["responses"].as_object().into_iter().flatten())
                    .filter_map(|(_, answer)| answer["content"].as_object());
                for content in bodies.chain(answers) {
                    for media in content.values() {
                        at("wire.json", &here, &media["schema"]);
                    }
                }
            }
        }

        let dir = super::super::fixture::path("x");
        let mut columns = BTreeSet::new();
        for entry in std::fs::read_dir(dir.parent().expect("the fixture dir")).expect("reads") {
            let file = entry.expect("an entry").path();
            let Some(name) = file.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let fixture: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("the fixture"))
                    .expect("json");
            if !name.ends_with(".schema") {
                json_columns(&fixture, &mut columns);
            } else if let Value::Array(doors) = &fixture {
                doors.iter().for_each(|door| at(name, "", &door["schema"]));
            } else {
                for (shape, schema) in fixture.as_object().into_iter().flatten() {
                    at(name, shape, schema);
                }
            }
        }
        hits.extend(columns.into_iter().map(|c| ("column".to_string(), c)));

        let holds = |what: &str, (file, path): &(String, String)| {
            what.split_once(' ')
                .is_some_and(|(f, p)| f == file && (p == path || path.ends_with(&format!(".{p}"))))
        };
        let unheld: Vec<String> = (hits.iter())
            .filter(|hit| !UNTYPED.iter().any(|(what, _)| holds(what, hit)))
            .map(|(file, path)| format!("{file} {path}"))
            .collect();
        assert!(
            unheld.is_empty(),
            "untyped JSON, not in UNTYPED: {unheld:?}"
        );
        let gone: Vec<&str> = (UNTYPED.iter())
            .filter(|(what, _)| !hits.iter().any(|hit| holds(what, hit)))
            .map(|(what, _)| *what)
            .collect();
        assert!(gone.is_empty(), "typed now, drop from UNTYPED: {gone:?}");
    }

    /// A schema's own description, or a `$ref`ed component's, or the one that a
    /// nullable `$ref`, a one-element `allOf` or an array's `items` resolves to.
    fn is_described(schema: &Value, components: &Value) -> bool {
        let Some(node) = schema.as_object() else {
            return false;
        };
        if node
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|d| !d.is_empty())
        {
            return true;
        }
        if let Some(target) = node.get("$ref").and_then(Value::as_str) {
            let name = target.rsplit('/').next().unwrap_or_default();
            return is_described(&components[name], components);
        }
        for keyword in ["anyOf", "allOf"] {
            let Some(branches) = node.get(keyword).and_then(Value::as_array) else {
                continue;
            };
            let mut live = branches.iter().filter(|b| b["type"] != "null");
            if let (Some(only), None) = (live.next(), live.next()) {
                return is_described(only, components);
            }
        }
        node.get("items")
            .is_some_and(|items| is_described(items, components))
    }

    /// Every member under `schema` with no description, as its path. A `const`
    /// tag member passes on its variant's description, and so, in a `branch`,
    /// does the member that wraps the variant: an externally tagged variant's
    /// one required member (its name), or an adjacently tagged one's sole
    /// member beside the tag holding the variant's members inline. Branches
    /// add no segment.
    fn undescribed_members(
        path: &str,
        schema: &Value,
        branch: bool,
        components: &Value,
        faults: &mut Vec<String>,
    ) {
        let Some(node) = schema.as_object() else {
            return;
        };
        let members = node.get("properties").and_then(Value::as_object);
        let described = node.contains_key("description");
        let untagged: Vec<&Value> = (members.into_iter().flatten())
            .map(|(_, member)| member)
            .filter(|member| member.get("const").is_none())
            .collect();
        let wrapper = |name: &str| {
            let sole = || members.is_some_and(|members| members.len() == 1);
            let content = || untagged.len() == 1 && untagged[0].get("properties").is_some();
            branch
                && ((sole() && node.get("required") == Some(&json!([name])))
                    || (content() && members.is_some_and(|members| members.len() == 2)))
        };
        for (name, member) in members.into_iter().flatten() {
            let at = joined(path, name);
            let named = described && (member.get("const").is_some() || wrapper(name));
            if !named && !is_described(member, components) {
                faults.push(at.clone());
            }
            undescribed_members(&at, member, false, components, faults);
        }
        if let Some(items) = node.get("items") {
            undescribed_members(&format!("{path}[]"), items, false, components, faults);
        }
        if let Some(values) = node.get("additionalProperties") {
            undescribed_members(&joined(path, "*"), values, false, components, faults);
        }
        for keyword in ["allOf", "anyOf", "oneOf"] {
            for one in (node.get(keyword).and_then(Value::as_array))
                .into_iter()
                .flatten()
            {
                undescribed_members(path, one, true, components, faults);
            }
        }
    }

    /// Every member of every component says what it means.
    #[test]
    fn every_member_is_described() {
        let document = document(&super::super::fixture::composed());
        let components = &document["components"]["schemas"];
        let mut failing = Vec::new();
        for (name, schema) in components.as_object().into_iter().flatten() {
            let mut faults = Vec::new();
            undescribed_members("", schema, false, components, &mut faults);
            if !faults.is_empty() {
                failing.push(format!("{name}: {}", faults.join(", ")));
            }
        }
        assert!(
            failing.is_empty(),
            "members with no description (write a `///`):\n{}",
            failing.join("\n")
        );
    }

    /// A core JSON route is typed or listed as prose, never both and never
    /// neither: a new route cannot land untyped without editing [`PROSE`].
    #[test]
    fn typed_and_prose_are_the_catalogs_json_rows() {
        let catalog = crate::wire::to_wire(routes::catalog(&crate::plugin::Registry::default()));
        let rows: BTreeSet<String> = (catalog["rows"].as_array().into_iter().flatten())
            .filter(|row| answers_json(row))
            .map(row_key)
            .collect();
        let typed: BTreeSet<&str> = TYPED.iter().map(|t| t.key).collect();
        let keys: Vec<&str> = (typed.iter().copied())
            .chain(PROSE.iter().copied())
            .collect();
        let held: BTreeSet<String> = keys.iter().map(ToString::to_string).collect();
        assert_eq!(held.len(), keys.len(), "a key in both TYPED and PROSE");
        let statuses: BTreeSet<(&str, u16)> = TYPED.iter().map(|t| (t.key, t.status)).collect();
        assert_eq!(
            statuses.len(),
            TYPED.len(),
            "a status twice on one TYPED key"
        );
        assert_eq!(
            rows.difference(&held).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "a core JSON route in neither TYPED nor PROSE"
        );
        assert_eq!(
            held.difference(&rows).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "in TYPED or PROSE, not a core JSON route"
        );
        assert!(PROSE.is_sorted(), "PROSE is sorted");
    }

    /// A core `POST` has an [`ASKS`] row or a [`PROSE_ASKS`] entry, exactly
    /// one: a new verb cannot land untyped without editing [`PROSE_ASKS`].
    #[test]
    fn asks_and_prose_asks_are_the_catalogs_posts() {
        let catalog = crate::wire::to_wire(routes::catalog(&crate::plugin::Registry::default()));
        let rows: BTreeSet<String> = (catalog["rows"].as_array().into_iter().flatten())
            .filter(|row| row.get("plugin").is_none() && row["method"] == "POST")
            .map(row_key)
            .collect();
        let keys: Vec<&str> = (ASKS.iter().map(|a| a.key))
            .chain(PROSE_ASKS.iter().copied())
            .collect();
        let held: BTreeSet<String> = keys.iter().map(ToString::to_string).collect();
        assert_eq!(held.len(), keys.len(), "a key twice in ASKS and PROSE_ASKS");
        assert_eq!(
            rows.difference(&held).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "a core POST in neither ASKS nor PROSE_ASKS"
        );
        assert_eq!(
            held.difference(&rows).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "in ASKS or PROSE_ASKS, not a core POST"
        );
        assert!(PROSE_ASKS.is_sorted(), "PROSE_ASKS is sorted");
    }

    /// A body component that differs from the answer of its name is
    /// `<name>Ask`: an order's `kind` reads a `Chase` without `then`, which
    /// every answer's `Chase` carries.
    #[test]
    fn a_body_unlike_its_answer_is_its_ask() {
        let document = document(&crate::plugin::Registry::default());
        let schemas = &document["components"]["schemas"];
        let required = |name: &str| schemas[name]["required"].clone();
        assert_eq!(
            required("Chase"),
            json!(["every_secs", "step", "cap", "then"])
        );
        assert_eq!(required("ChaseAsk"), json!(["every_secs", "step", "cap"]));
        let placing = &schemas["OrderPlacing"]["properties"]["kind"]["$ref"];
        assert_eq!(placing, "#/components/schemas/OrderKindAsk");
        assert!(
            schemas.get("OrderPlacingAsk").is_none(),
            "no answer is named OrderPlacing"
        );
    }

    /// Each kind that takes props has them as a component, as closed as the
    /// kernel holds them, so a change to one shows in `schema/wire.json`.
    #[test]
    fn a_stock_panes_props_are_a_component() {
        use crate::stock_panes::{CALENDAR, CARD, LEVELS, PROFILE, TABLE, VIEW, schema};
        let document = document(&crate::plugin::Registry::default());
        for kind in [TABLE, CARD, PROFILE, LEVELS, VIEW, CALENDAR] {
            let props = schema(kind).expect("a schema").to_value();
            let name = props["title"].as_str().expect("its name");
            let held = &document["components"]["schemas"][name];
            assert_eq!(held["description"], props["description"], "{kind}");
            assert_eq!(
                held.get("additionalProperties"),
                props.get("additionalProperties"),
                "{kind}"
            );
        }
    }

    /// Answers open, bodies closed: no schema reachable from a response
    /// says `additionalProperties: false`; every object with `properties`
    /// reachable from a body says it, but the maps checked after the parse
    /// and RFC 6902's operations, which ignore a member they do not name.
    #[test]
    fn answers_are_open_and_bodies_closed() {
        const OPEN_BODIES: &[&str] = &[
            "AddOperation",
            "ChannelLink",
            "CopyOperation",
            "Fetching",
            "MoveOperation",
            "RemoveOperation",
            "ReplaceOperation",
            "TestOperation",
            "VenueLink",
            "VoiceLink",
        ];
        let document = document(&crate::plugin::Registry::default());
        let schemas = &document["components"]["schemas"];
        let reached = |from: &str| {
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut todo: Vec<&Value> = (document["paths"].as_object().into_iter().flatten())
                .flat_map(|(_, methods)| methods.as_object().into_iter().flatten())
                .map(|(_, op)| &op[from])
                .collect();
            while let Some(node) = todo.pop() {
                match node {
                    Value::Object(members) => {
                        if let Some(name) = (members.get("$ref").and_then(Value::as_str))
                            .and_then(|r| r.strip_prefix("#/components/schemas/"))
                            && seen.insert(name.to_string())
                        {
                            todo.push(&schemas[name]);
                        }
                        todo.extend(members.values());
                    }
                    Value::Array(items) => todo.extend(items),
                    _ => {}
                }
            }
            seen
        };
        let closed = |name: &str| schemas[name]["additionalProperties"] == json!(false);
        let answered: Vec<String> = (reached("responses").into_iter())
            .filter(|name| closed(name))
            .collect();
        assert_eq!(answered, Vec::<String>::new(), "an answer closed");
        let open: Vec<String> = (reached("requestBody").into_iter())
            .filter(|name| {
                schemas[name.as_str()].get("properties").is_some()
                    && !closed(name)
                    && !OPEN_BODIES.contains(&name.as_str())
            })
            .collect();
        assert_eq!(open, Vec::<String>::new(), "a body open");
    }

    /// A `Secret` sent as a number is refused without the number.
    #[test]
    fn a_secret_of_the_wrong_type_is_not_repeated() {
        #[derive(Debug, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Key {
            key: Secret,
        }
        let refused = ask::<Key>(br#"{"key": 918273645}"#).expect_err("a number is no secret");
        let said: Value = serde_json::from_slice(&refused.body).expect("a refusal is JSON");
        assert_eq!((refused.status, &said["error"]), (400, &json!("bad_ask")));
        assert!(!said.to_string().contains("918273645"), "{said}");
        let key = ask::<Key>(br#"{"key": "918273645"}"#).expect("a string is a secret");
        assert_eq!(key.key.as_str(), "918273645");
        assert!(!format!("{key:?}").contains("918273645"));
    }

    /// The kernel answering 2xx to a body its schema refuses fails `conforms`.
    #[test]
    fn an_accepted_body_is_held_to_its_schema() {
        let sent = |sent: &str| {
            conforms(
                "POST",
                "/verb/flow/need",
                sent,
                200,
                "application/json",
                r#"{"needs":false}"#,
            )
        };
        assert_eq!(sent(r#"{"flow":"first","need":true}"#), Ok(()));
        for refused in [
            r#"{"flow":"first"}"#,
            r#"{"flow":"first","need":true,"extra":1}"#,
            "",
        ] {
            assert!(sent(refused).is_err(), "{refused}");
        }
    }

    /// An answer with a member its type lacks, or without one it requires, fails `conforms`.
    #[test]
    fn an_answer_unlike_its_type_fails() {
        let answered = |said: &str| {
            conforms(
                "GET",
                "/read/desk/d/instructions",
                "",
                200,
                "application/json",
                said,
            )
        };
        assert_eq!(answered(r#"{"text":"x"}"#), Ok(()));
        for unlike in [r#"{"text":"x","extra":1}"#, "{}"] {
            assert!(answered(unlike).is_err(), "{unlike}");
        }
    }

    /// A composed plugin's rows are its own operations, marked `x-taji.plugin`.
    #[test]
    fn heavy_a_composed_plugins_rows_are_marked_its() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = crate::plugin::Registry::new(&wake, None);
        registry.add(std::sync::Arc::new(::hello::Hello::default()), &wake, None);
        let document = document(&registry);
        let marked: BTreeSet<&str> = (document["paths"].as_object().into_iter())
            .flat_map(|paths| paths.iter())
            .filter(|(_, ops)| {
                (ops.as_object().into_iter().flatten())
                    .any(|(_, op)| op["x-taji"]["plugin"] == "hello")
            })
            .map(|(path, _)| path.as_str())
            .collect();
        assert_eq!(marked, BTreeSet::from(["/read/hello", "/verb/hello/wave"]));
    }

    /// Every socket's frames are typed or listed as prose, never both and each
    /// kind once: a new socket cannot land without editing [`PROSE_FRAMES`],
    /// and a kind in neither fails [`frame_conforms`].
    #[test]
    fn frames_and_prose_frames_are_the_catalogs_sockets() {
        let catalog = crate::wire::to_wire(routes::catalog(&crate::plugin::Registry::default()));
        let sockets: BTreeSet<&str> = (catalog["rows"].as_array().into_iter().flatten())
            .filter_map(|row| row["route"].as_str())
            .filter(|route| route.starts_with("/ws/"))
            .collect();
        let keys: Vec<String> = (FRAMES.iter())
            .map(|f| format!("{} {} {}", f.socket, f.side, f.kind))
            .chain(PROSE_FRAMES.iter().map(ToString::to_string))
            .collect();
        let held: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        assert_eq!(
            held.len(),
            keys.len(),
            "a frame twice in FRAMES and PROSE_FRAMES"
        );
        assert!(PROSE_FRAMES.is_sorted(), "PROSE_FRAMES is sorted");
        let named: BTreeSet<&str> = (held.iter())
            .filter_map(|key| key.split(' ').next())
            .collect();
        assert_eq!(named, sockets, "the sockets framed are the catalog's");
        for key in &held {
            let side = key.split(' ').nth(1);
            assert!(
                matches!(side, Some("kernel" | "client")),
                "{key}: a side is kernel or client"
            );
        }
        for socket in &sockets {
            for opens in [
                format!("{socket} kernel hello"),
                format!("{socket} client auth"),
            ] {
                assert!(held.contains(opens.as_str()), "{opens} is listed");
            }
        }
    }

    /// A frame is held to its kind's schema, a kernel's closed; a kind in
    /// neither list fails.
    #[test]
    fn a_frame_is_held_to_its_schema() {
        let live = |side, frame: &Value| frame_conforms("/ws/live", side, frame);
        let hello = json!({ "type": "hello", "client": "c", "seq": 1 });
        assert_eq!(live("kernel", &hello), Ok(()));
        let mut extra = hello.clone();
        extra["extra"] = 1.into();
        assert!(live("kernel", &extra).is_err(), "a member no type declares");
        assert!(live("kernel", &json!({ "type": "hello", "seq": 1 })).is_err());
        assert!(live("kernel", &json!({ "type": "unheard" })).is_err());
        let auth = json!({ "type": "auth", "token": "t", "extra": 1 });
        assert!(live("client", &auth).is_err(), "an auth is closed");
        let market = |frame: &Value| frame_conforms("/ws/market", "kernel", frame);
        let rows = json!({ "type": "rows", "id": "b1", "history": true, "seq": 1 });
        assert_eq!(market(&rows), Ok(()));
        assert!(
            market(&json!({ "type": "rows", "id": "b1" })).is_err(),
            "no seq"
        );
        let mut extra = rows;
        extra["extra"] = 1.into();
        assert!(market(&extra).is_err(), "a member no type declares");
    }

    /// Every data product is its own operation: each word it takes a typed
    /// query parameter, `required` where its `requires` names the word alone,
    /// its facts and columns in `x-taji`; no shared `/get/{product}`.
    #[test]
    fn every_product_is_its_own_operation() {
        let document = document(&crate::plugin::Registry::default());
        let paths = &document["paths"];
        assert!(
            paths.get("/get/{product}").is_none(),
            "/get/{{product}} left"
        );
        for product in taji_brokerage::DataProduct::ALL {
            let word = product.wire();
            let op = &paths[format!("/get/{word}")]["get"];
            assert!(op.is_object(), "no GET /get/{word}");
            let parameters: BTreeMap<&str, &Value> = (op["parameters"].as_array())
                .unwrap_or_else(|| panic!("{word}: no parameters"))
                .iter()
                .map(|p| (p["name"].as_str().unwrap_or_default(), p))
                .collect();
            for taken in product.takes() {
                let parameter = parameters
                    .get(taken)
                    .unwrap_or_else(|| panic!("{word}: no {taken}"));
                let schema = &parameter["schema"];
                assert!(
                    schema.get("type").is_some() || schema.get("enum").is_some(),
                    "{word}.{taken}: untyped {schema}"
                );
                assert!(
                    schema["description"].is_string() || parameter["description"].is_string(),
                    "{word}.{taken}: no sentence"
                );
            }
            for need in product.requires() {
                if let taji_brokerage::Need::Word(need) = need {
                    assert_eq!(parameters[need]["required"], json!(true), "{word}.{need}");
                }
            }
            assert_eq!(
                parameters["class"]["schema"]["enum"],
                document["x-taji"]["words"]["class"]
            );
            assert_eq!(parameters["refresh"]["schema"]["enum"], json!(["0", "1"]));
            if let Some(limit) = parameters.get("limit") {
                assert_eq!(limit["schema"]["type"], "integer", "{word}.limit");
            }
            let facts = &op["x-taji"];
            for fact in ["classes", "requires", "only"] {
                assert!(facts.get(fact).is_some(), "{word}: no x-taji.{fact}");
            }
            if taji_trading::hub::answer_schema(product).is_some() {
                assert!(facts["columns"].is_array(), "{word}: no columns");
            }
        }
        for route in [
            "/get/economic",
            "/get/ipos",
            "/get/series",
            "/get/calc",
            "/get/indicators",
        ] {
            let parameters = paths[route]["get"]["parameters"]
                .as_array()
                .unwrap_or_else(|| panic!("{route}"));
            assert!(
                parameters
                    .iter()
                    .any(|p| p["required"] == json!(true) && p["description"].is_string()),
                "{route}: untyped words"
            );
        }
    }

    /// Every path is an OpenAPI template: its names `[a-z_]+`, each once,
    /// and no `…` or space.
    #[test]
    fn every_path_is_a_valid_template() {
        let document = document(&crate::plugin::Registry::default());
        let mut faults = Vec::new();
        for path in document["paths"]
            .as_object()
            .into_iter()
            .flat_map(Map::keys)
        {
            let names: Vec<&str> = (path.split('{').skip(1))
                .filter_map(|rest| Some(rest.split_once('}')?.0))
                .collect();
            let unique: BTreeSet<&str> = names.iter().copied().collect();
            let named =
                |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            if unique.len() != names.len()
                || !names.iter().all(|n| named(n))
                || path.contains('…')
                || path.contains(' ')
            {
                faults.push(path.clone());
            }
        }
        assert!(
            faults.is_empty(),
            "not an OpenAPI path template: {faults:?}"
        );
    }

    /// Every operation's `operationId` is its own, the composed plugins' too.
    #[test]
    fn every_operation_id_is_unique() {
        let document = document(&super::super::fixture::composed());
        let mut seen = BTreeMap::new();
        for (path, ops) in document["paths"].as_object().expect("paths") {
            for (method, op) in ops.as_object().expect("operations") {
                let id = op["operationId"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{method} {path} has no operationId"));
                if let Some(held) = seen.insert(id.to_string(), format!("{method} {path}")) {
                    panic!("{id} is both {held} and {method} {path}");
                }
            }
        }
    }

    /// A row's refusals are its responses, by status, and a closed binding an `enum`.
    #[test]
    fn a_place_declares_its_refusals_and_its_classes() {
        let document = document(&crate::plugin::Registry::default());
        let place = &document["paths"]["/verb/trading/orders/{class}/place"]["post"];
        assert_eq!(place["operationId"], "verb.trading.orders.by_class.place");
        let conflict = place["responses"]["409"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(
            conflict.contains("`no_route`") && conflict.contains("`live_intent`"),
            "{conflict}"
        );
        assert_eq!(
            place["responses"]["400"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/Refusal"
        );
        let class = (place["parameters"].as_array().into_iter().flatten())
            .find(|p| p["name"] == "class")
            .expect("the class parameter");
        assert_eq!(
            class["schema"]["enum"],
            json!(["equity", "option", "future", "crypto", "future_option"])
        );
    }

    /// Every response example is an answer of its row's type at its status.
    #[test]
    fn every_response_example_is_its_answer() {
        let faults: Vec<String> = (RESPONSES.iter())
            .flat_map(|(key, status, example)| {
                let Some((.., rooted)) =
                    (VALIDATORS.answers.iter()).find(|(k, s, _)| k == key && s == status)
                else {
                    return vec![format!("{key} {status}: no TYPED row")];
                };
                let example: Value = serde_json::from_str(example).expect("an example is JSON");
                (VALIDATORS.of(rooted).iter_errors(&example))
                    .map(|e| format!("{key} {status}: {e} (at {})", e.instance_path()))
                    .collect()
            })
            .collect();
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }
}
