//! What is linked, as the records themselves answer it — the one node a
//! headless client reads to know whether the vault is open and whether this
//! Taji can reach a venue.
//!
//! Every part is promptless: the vault's state is a marker stat plus this
//! run's session, a venue entry is [`taji_secrets::pair::source`]'s
//! record-index read of the records [`taji_trading::config::key_record`]
//! names plus the tier off the venue's Sources marker
//! `<state_dir>/sources/<venue>.json`, the accounts
//! are the rows under `<state_dir>/accounts/`, and the data half is the vault
//! header's record index. Nothing here unlocks a vault or touches a token.
//! The disk half is a [`Skeleton`](crate::entitlements::link::Skeleton) the kernel holds until a writer dirties it;
//! [`overlay`](crate::entitlements::link::overlay) reads the rest live per request.

use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::ProviderId;
use taji_brokerage::data_request::Ties;
use taji_plugin::vendor::{LinkMethod, Seat, SourceOption};
use taji_trading::Env;
use taji_trading::hub::source::Fares;
use taji_types::Venue;

use super::ceremony::{self, state_dir};
use super::{data_key, vault};
use crate::wire::strategies::Row as Strategy;
use crate::wire::to_wire;

/// Every venue the build lists, in its `Ties.listed` order.
#[must_use]
pub fn venues() -> Vec<Venue> {
    taji_trading::hub::ties::build()
        .listed
        .iter()
        .filter_map(|id| Venue::from_wire(id))
        .collect()
}

/// Each bound account and the classes its adapter declares it trades.
pub type Bound = BTreeMap<String, Vec<taji_brokerage::InstrumentClass>>;

/// How long before a lapsing sign-in dies the link node says `relink`.
const RELINK_WARNING_SECS: i64 = 86_400;

/// The vault as the `link` node reads it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Vault {
    pub state: vault::VaultState,
    /// The Unix second the open vault locks, `null` when locked or the TTL is off.
    pub locks_at: Option<i64>,
    pub device: VaultDevice,
    /// Hours the vault stays open after an unlock, never extended: `12` or `null` for none (`vault/ttl`).
    pub ttl_hours: Option<u64>,
}

/// The device slot of the vault.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct VaultDevice {
    /// `touchid` (macOS, `taji-unlock` beside the kernel binary) or `hello` (Windows Hello, Windows 11 24H2 or later), where this device can seal and open the vault (probed once at boot); `null` before then, on Linux, or with no sensor or helper.
    pub kind: Option<&'static str>,
    /// Whether the vault holds a device slot, read without a prompt.
    pub enrolled: bool,
    /// Whether this build's device slot is bound to Taji's signature.
    pub bound: bool,
}

/// A venue this device has linked, as the `link` node keys it by the venue's own word.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LinkedVenue {
    /// The venue's own word.
    pub provider: &'static str,
    /// How it was linked: `key` (a pasted key pair) or `oauth` (a sign-in this device holds a refresh token for).
    pub method: &'static str,
    /// Where its record is held, `vault` or `env`, `null` with none.
    pub source: Option<&'static str>,
    /// Whether each env's record is sealed.
    pub sealed: Sealed,
    /// The plan a key buys or what a sign-in serves, `null` until detected or probed.
    pub tier: Option<Tier>,
    /// A sign-in that lapses carries its lapse; a key does not.
    #[serde(flatten)]
    pub lapse: Option<Lapse>,
}

/// Which env records of a venue are held.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sealed {
    /// Whether the paper env's record is sealed.
    pub paper: bool,
    /// Whether the live env's record is sealed.
    pub live: bool,
}

/// What a venue's link buys: its plan, or per class what its sign-in lets it read.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Tier {
    /// The tier word: a venue's off its Sources marker (`basic`, `atp`), a source's its own (`Source::link_tier`).
    Plan(String),
    /// Each class the venue serves bars of and its access, `null` until its bind probe says.
    Classes(Classes),
}

/// Each class a provider serves bars of and what its plan grants, `null` where unknown.
pub type Classes = BTreeMap<String, Option<Access>>;

/// `p`'s [`Classes`] off the hub's grants.
pub fn classes(
    grants: &taji_trading::hub::grants::Grants,
    p: taji_brokerage::ProviderId,
) -> Classes {
    (grants.classes(p).into_iter())
        .map(|(class, access)| (class.wire().to_string(), access.map(Access::from)))
        .collect()
}

/// What a plan lets a provider do with a class.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Realtime,
    /// Streams late.
    Delayed,
    /// History served, nothing streams.
    History,
    Refused,
}

impl From<taji_brokerage::data_request::Access> for Access {
    fn from(access: taji_brokerage::data_request::Access) -> Self {
        use taji_brokerage::data_request::Access as Held;
        match access {
            Held::Realtime => Self::Realtime,
            Held::Delayed { .. } => Self::Delayed,
            Held::History => Self::History,
            Held::Refused => Self::Refused,
        }
    }
}

/// When a lapsing sign-in dies and whether to sign in again.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Lapse {
    /// The Unix second the sign-in dies, 7 days after the code exchange, `null` without a marker.
    pub refresh_by_utc: Option<i64>,
    /// True from a day before that, or once a refresh was refused as dead, when `taji link <venue>` signs in again.
    pub relink: bool,
    /// Whether a refresh was refused as spent.
    pub expired: bool,
    /// Whether a refresh this run answered a new refresh token.
    pub rotated: bool,
}

/// The venues this device has linked, by the venue's own word.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Venues(pub BTreeMap<String, LinkedVenue>);

/// A data source this device has linked, as `link.data` keys it by the provider's word.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LinkedSource {
    /// Whether Taji reads its data (`data.<provider>`, `ui/settings/set`); off leaves its accounts linked and tradable.
    pub enabled: bool,
    /// What the link buys: the provider's own tier word, else each class's access where its plan decides any, else `null`.
    pub tier: Option<Tier>,
    /// Whether its sign-in was refused as spent, which only a new link repairs; `false` for a key.
    pub expired: bool,
    /// Its settings below the provider; absent where it declares none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<LinkedOption>,
}

/// A setting below a provider, as `link.data` lists it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LinkedOption {
    /// Its key: `data.<provider>.<key>` switches it (`ui/settings/set`).
    pub key: &'static str,
    /// Its name to the person.
    pub label: &'static str,
    /// What it adds.
    pub caption: &'static str,
    /// Whether `data.<provider>.<key>` is `true`.
    pub on: bool,
    /// How it fares while on: down as `data/liveness` names a provider, or its health sentence; `null` where it says nothing.
    pub state: Option<LinkedOptionState>,
    /// Whether its source keeps a sign-in for it, on or off, which `link/data/sign_out` forgets.
    pub signed_in: bool,
}

/// How an option that is on fares.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum LinkedOptionState {
    Down(crate::wire::ws::DownProvider),
    /// Its health sentence.
    Note(String),
}

/// Each provider that links a record of its own, `null` with none held; any other linked provider is here while its data is switched off or while it declares options.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sources(pub BTreeMap<String, Option<LinkedSource>>);

/// `GET /read/link`: what this device has linked.
#[derive(Serialize, JsonSchema)]
pub struct Link {
    pub vault: Vault,
    pub prefer: super::prefer::Prefer,
    pub venues: Venues,
    pub accounts: Accounts,
    pub data: Sources,
    /// The device's data budget (`link/data/budget`), a decimal string, `null` until set.
    pub data_budget: Option<String>,
    /// The providers that do not link before the budget is set.
    pub metered: Vec<String>,
    pub linking: super::linking::LinkInFlight,
    pub last: super::linking::LastLink,
}

/// Where a linked account stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    /// The running root brought it up.
    Bound,
    /// A boot is bringing it up.
    Connecting,
    /// Its record is sealed in the locked vault.
    Locked,
    /// Its venue arm would not bind or its boot check failed; retried.
    Failed,
    /// Nothing has brought it up.
    Unbound,
}

/// An account this device has linked.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkedAccount {
    /// The handle, `<venue>_<paper|live>_<last four>` lowercase (`taji_sim` for the in-process book), minted once at link; what `trading/<acct>/…` and a seat's gate name.
    pub id: String,
    /// The venue's own word, `sim` for the in-process book.
    pub brokerage: String,
    /// Whether it is a live account, not a paper one.
    pub live: bool,
    /// What the user reads the account as, renamed whenever they like; nothing routes by it.
    pub alias: String,
    /// The last four of the venue's own account number, which is all of it this device keeps.
    pub tail: String,
    /// The venue's own word for the kind of account (`margin`, `futures`), empty where it has none.
    pub kind: String,
    /// The vault record holding its credential, empty for the sim.
    pub record: String,
    /// When the account was linked, an ISO 8601 UTC time.
    pub linked_at: String,
    pub arm: taji_trading::ArmWord,
    pub state: AccountState,
    /// Whether `state` is `bound`.
    pub bound: bool,
    /// True on a bound row the root it replaces held while a carry reboot flies: its reads answer off its model, then its rendered book, and every other verb on it is 409 `settling`.
    pub settling: bool,
    /// The classes the row's own venue declares it trades, `equity`, `option`, `future`, `crypto`, `future_option`; empty on a row the root did not bring up.
    pub classes: Vec<String>,
    /// Why the row is not bound, one line (`connecting to <brokerage>`, `vault locked: unlock in Taji's window`, `no credential`, `bind: …; retries after <UTC second>`, `journal: <path> line <n>: <why>`, `reconcile: …`, `boot: …`); `null` when it is.
    pub reason: Option<String>,
    /// Whether the router may choose the row for an order that names no account (`link/accounts/<handle>/approve`).
    pub approved: bool,
    /// The capital its strategies in force set aside (`strategies` whose `state` is `armed`), summed, dollars as a decimal string.
    pub allocated_usd: String,
    /// Its strategies as `GET /read/strategies` lists them: each row armed on it, then each proposal awaiting an arm on it.
    pub strategies: Vec<crate::wire::strategies::Row>,
    /// Whether the `agent` token's trading verbs that can send an order on the row wait for the user's approval (`link/accounts/<handle>/approvals`).
    pub approvals: bool,
}

/// The accounts this device has linked, in link order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Accounts(pub Vec<LinkedAccount>);

/// What the vault verbs `unlock`, `lock`, `forget`, `unlock_device`, `enroll_device`, `rekey` and `prove` answer: where the vault stands.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VaultStanding {
    pub state: vault::VaultState,
}

/// What `vault/mint` answers: the backup password, the one answer that ever carries a secret.
#[derive(Serialize, JsonSchema)]
pub struct VaultMinted {
    /// The password the vault is sealed under, shown once.
    pub password: String,
}

/// What `vault/ttl` answers: the absolute lock after an unlock.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VaultTtl {
    /// `12`, or `null` for none.
    pub ttl_hours: Option<u64>,
}

/// What `link/prefer` answers: the node and the preference as it stands.
#[derive(Serialize, JsonSchema)]
pub struct Preferred {
    #[serde(flatten)]
    pub changed: crate::wire::Changed,
    pub prefer: super::prefer::Prefer,
}

/// What `link/data/budget` answers: the budget as written.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BudgetSet {
    /// The device's data budget in USD, a decimal string.
    pub data_budget: String,
}

/// What `link/data/link` answers: the node, and for a keyed source its plan per class.
#[derive(Serialize, JsonSchema)]
pub struct DataLinked {
    #[serde(flatten)]
    pub changed: crate::wire::Changed,
    /// Per class `realtime`, `delayed`, `history`, `refused` or `null`; absent for a source that is not keyed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<Classes>,
}

/// What `link/data/unlink` answers.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DataUnlinked {
    /// Always `null`: the key has left the vault.
    pub provider: (),
}

/// What `link/data/reopen` answers: the provider whose source is starting again.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DataReopened {
    /// The provider's word.
    pub reopened: String,
}

/// What `link/data/sign_out` answers: the option whose kept sign-in was forgotten.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DataSignedOut {
    /// The provider's word.
    pub provider: String,
    /// The option's key, now off.
    pub option: &'static str,
}

/// What `link/venue/unlink` answers.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VenueUnlinked {
    /// Always `null`: the key has left the vault.
    pub venue: (),
}

/// What `link/venue/redirect` answers: the pasted URL was handed to the sign-in in flight.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RedirectHanded {
    /// Always `true`.
    pub redirect: bool,
}

/// What `link/venue/cancel` answers: the link in flight ended.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LinkCancelled {
    /// The record the link in flight was for.
    pub cancelled: String,
}

/// What `link/venue/start` answers: a public client's sign-in sealed as `link/venue/link` seals a record, or a captured provider's `taji-link` running.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum VenueStart {
    Signed(VenueLinked),
    Captured(WebStarted),
}

/// A captured provider's `taji-link`, running.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WebStarted {
    /// The provider's word.
    pub started: String,
}

/// What `link/plugin/oauth` answers once a plugin's sign-in is sealed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PluginSignedIn {
    /// The record the sign-in is sealed under, the plugin's id.
    pub record: String,
    /// The plugin's provider word.
    pub provider: String,
}

/// An account row a link just sealed, as `link.accounts` reads it now.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SealedAccount {
    /// The handle, as `link.accounts` names the row.
    pub id: String,
    pub state: AccountState,
    /// Whether `state` is `bound`.
    pub bound: bool,
    /// Why the row is not bound, one line; `null` when it is.
    pub reason: Option<String>,
    /// True on a bound row the root it replaces held while a carry reboot flies.
    pub settling: bool,
}

/// What `link/venue/{link,oauth,start,redetect}` answer once the record is sealed and its rows minted, before the boot that binds them.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VenueLinked {
    /// The record sealed.
    pub record: String,
    /// The venue's word.
    pub venue: String,
    /// The rows that record seals.
    pub accounts: Vec<SealedAccount>,
    /// The plan or per-class access `link.venues` reads for the venue, `null` until detected or probed.
    pub tier: Option<Tier>,
}

/// What `link/accounts/<handle>/{approve,approvals}` answer: the row as `link.accounts` reads it, else the node when no trusted row lists it.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum AccountChanged {
    Row(Box<LinkedAccount>),
    Node(crate::wire::Changed),
}

impl AccountChanged {
    /// The row `id` in `link`, else the node.
    #[must_use]
    pub fn of(link: &Value, id: &str) -> Self {
        accounts(link)
            .0
            .into_iter()
            .find(|row| row.id == id)
            .map_or_else(
                || Self::Node(crate::wire::Changed::at("link")),
                |row| Self::Row(Box::new(row)),
            )
    }
}

/// `link`'s `accounts`, off a [`Link`] printed.
#[must_use]
pub fn accounts(link: &Value) -> Accounts {
    serde_json::from_value(link["accounts"].clone()).expect("link.accounts prints Accounts")
}

/// `link.venues.<venue>.tier`, off a [`Link`] printed.
#[must_use]
pub fn venue_tier(link: &Value, venue: &str) -> Option<Tier> {
    serde_json::from_value(link["venues"][venue]["tier"].clone())
        .expect("link.venues.<venue>.tier prints a Tier")
}

/// [`linked_at`] with where its time went, the rows read included.
#[cfg(test)]
pub(crate) fn linked_timed_at(
    state_dir: &Path,
    strategies: impl FnOnce() -> Vec<Strategy>,
    bound: &Bound,
    unbound: &BTreeMap<String, String>,
    states: &BTreeMap<String, AccountState>,
) -> (Value, LinkedTiming) {
    timed(|| {
        let rows = span(Slot::Accounts, || trusted_rows(state_dir));
        let vendors = taji_trading::hub::Vendors::default();
        linked_at(
            state_dir, &rows, &vendors, strategies, bound, unbound, states,
        )
    })
}

/// What one `App::linked` spent where, each family's own time with what it calls
/// that has its own family taken out, so the families sum to `linked_ms`.
/// `other_disk_ms` is the rest: the vault's state, `prefer`, the device
/// budget, and building the value.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct LinkedTiming {
    pub linked_ms: f64,
    pub accounts_ms: f64,
    pub vault_venues_ms: f64,
    pub grants_ms: f64,
    pub grants_calls: usize,
    pub settings_ms: f64,
    pub capital_ms: f64,
    /// Strategy listings: one per link with rows, however many rows.
    pub capital_calls: usize,
    pub markers_ms: f64,
    pub data_keys_ms: f64,
    pub other_disk_ms: f64,
}

impl LinkedTiming {
    /// The families, which sum to `linked_ms`.
    #[must_use]
    pub fn families_ms(&self) -> f64 {
        self.accounts_ms
            + self.vault_venues_ms
            + self.grants_ms
            + self.settings_ms
            + self.capital_ms
            + self.markers_ms
            + self.data_keys_ms
            + self.other_disk_ms
    }
}

impl std::fmt::Display for LinkedTiming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "linked={:.2} [accounts={:.2} vault_venues={:.2} grants={:.2}x{} settings={:.2} capital={:.2}x{} markers={:.2} data_keys={:.2} other={:.2}]",
            self.linked_ms,
            self.accounts_ms,
            self.vault_venues_ms,
            self.grants_ms,
            self.grants_calls,
            self.settings_ms,
            self.capital_ms,
            self.capital_calls,
            self.markers_ms,
            self.data_keys_ms,
            self.other_disk_ms,
        )
    }
}

/// A family [`span`] times.
#[derive(Clone, Copy)]
enum Slot {
    Accounts,
    VaultVenues,
    Grants,
    Settings,
    Capital,
    Markers,
    DataKeys,
}

/// The tally a [`timed`] call fills: each family's own time, the time the
/// span now open has spent in spans under it, and the counts.
#[derive(Default)]
struct Tally {
    own: [std::time::Duration; 7],
    under: std::time::Duration,
    grants_calls: usize,
    capital_calls: usize,
}

thread_local! {
    /// `Some` only inside [`timed`], so a `linked_at` called on its own spans nothing.
    static TALLY: std::cell::RefCell<Option<Tally>> = const { std::cell::RefCell::new(None) };
}

/// `work`, and where its time went.
fn timed<R>(work: impl FnOnce() -> R) -> (R, LinkedTiming) {
    TALLY.with(|tally| *tally.borrow_mut() = Some(Tally::default()));
    let started = std::time::Instant::now();
    let out = work();
    let total = started.elapsed();
    let tally = TALLY
        .with(|tally| tally.borrow_mut().take())
        .unwrap_or_default();
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let at = |slot: Slot| ms(tally.own[slot as usize]);
    let timing = LinkedTiming {
        linked_ms: ms(total),
        accounts_ms: at(Slot::Accounts),
        vault_venues_ms: at(Slot::VaultVenues),
        grants_ms: at(Slot::Grants),
        grants_calls: tally.grants_calls,
        settings_ms: at(Slot::Settings),
        capital_ms: at(Slot::Capital),
        capital_calls: tally.capital_calls,
        markers_ms: at(Slot::Markers),
        data_keys_ms: at(Slot::DataKeys),
        other_disk_ms: ms(total.saturating_sub(tally.own.iter().sum())),
    };
    (out, timing)
}

/// `work` under `slot`: its time less its inner spans' goes to `slot`, and all
/// of it to the span around it as time spent under that one.
fn span<R>(slot: Slot, work: impl FnOnce() -> R) -> R {
    let Some(outer) = TALLY.with(|tally| {
        tally
            .borrow_mut()
            .as_mut()
            .map(|tally| std::mem::take(&mut tally.under))
    }) else {
        return work();
    };
    let started = std::time::Instant::now();
    let out = work();
    let spent = started.elapsed();
    TALLY.with(|tally| {
        if let Some(tally) = tally.borrow_mut().as_mut() {
            tally.own[slot as usize] += spent.saturating_sub(tally.under);
            tally.under = outer + spent;
            match slot {
                Slot::Grants => tally.grants_calls += 1,
                Slot::Capital => tally.capital_calls += 1,
                _ => {}
            }
        }
    });
    out
}

/// `GET /read/link`'s body: the vault's state, one entry per linked venue, one
/// row per linked account, and the bars providers — [`overlay`] over
/// [`skeleton_at`], grants and switches off the files.
///
/// `bound` is the accounts the running root brought up, each with the classes
/// its adapter declares it trades, `unbound` why
/// each other row did not come up, and `states` each row's state where it is
/// not the root's answer (`connecting`, `locked`, `failed`), all passed
/// because only the caller knows what booted.
/// A venue's `tier` is the last detection's plan tier, `null` until one lands.
/// `sealed` answers each env's record apart, so a link client waits on the one
/// it sent rather than on any change. `strategies` lists every strategy
/// (`TradingState::strategies_listed`), read once for all rows and not at
/// all with none. The kernel's is `App::linked`, over its memo.
#[cfg(any(test, feature = "test-support"))]
pub fn linked_at(
    state_dir: &Path,
    rows: &[taji_trading::Account],
    vendors: &taji_trading::hub::Vendors,
    strategies: impl FnOnce() -> Vec<Strategy>,
    bound: &Bound,
    unbound: &BTreeMap<String, String>,
    states: &BTreeMap<String, AccountState>,
) -> Value {
    overlay(
        &skeleton_at(state_dir, rows, vendors, strategies),
        bound,
        unbound,
        states,
        &std::collections::BTreeSet::new(),
        vendors,
        || taji_trading::hub::grants::Grants::load(state_dir),
        || crate::wire::settings::data_off(state_dir),
        |_| false,
        |_| false,
        |_, _| None,
        |p| options_at(state_dir, p, None),
    )
}

/// What `link` reads off disk, which only a writer on the kernel loop moves:
/// the node with every live field held at its place, and what [`overlay`]
/// needs to fill them. The kernel memoizes it (`App::link_memo`).
#[derive(Debug, Clone)]
pub struct Skeleton {
    /// `prefer`, `data_budget` and `metered`, which the overlay leaves as they are.
    node: Value,
    device: VaultDevice,
    venues: Venues,
    accounts: Accounts,
    /// The vault's marker is on disk.
    sealed: bool,
    ttl_hours: Option<u64>,
    /// Each row's id and its venue's word, in `accounts`' order.
    rows: Vec<(String, &'static str)>,
    /// Each of the app's providers seated on a record of its own, and each
    /// plugin that signs in, and whether that record is held.
    keyed: Vec<(ProviderId, bool)>,
    /// [`data_linked`], whose switched-off providers `data` carries.
    data_linked: Vec<ProviderId>,
}

/// What `account`'s strategies in force set aside: the `capital_usd` of
/// each `armed`, the rows whose orders the gate takes now.
fn allocated(strategies: &[Strategy], account: &str) -> String {
    let armed = (strategies.iter()).filter(|strategy| {
        strategy.account == account && strategy.state == crate::wire::strategies::RowState::Armed
    });
    let sum: rust_decimal::Decimal = armed.map(|strategy| strategy.capital_usd).sum();
    sum.normalize().to_string()
}

/// [`Skeleton`] off this state dir's rows.
#[must_use]
pub fn skeleton(
    vendors: &taji_trading::hub::Vendors,
    strategies: impl FnOnce() -> Vec<Strategy>,
) -> Skeleton {
    let state_dir = state_dir();
    let rows = span(Slot::Accounts, || trusted_rows(&state_dir));
    skeleton_at(&state_dir, &rows, vendors, strategies)
}

/// `state_dir`'s rows as the session's vault trusts them
/// ([`taji_trading::accounts::trusted`]).
#[must_use]
pub fn trusted_rows(state_dir: &Path) -> Vec<taji_trading::Account> {
    let rows = taji_trading::accounts::read_all(state_dir);
    taji_trading::accounts::trusted(state_dir, vault::session().as_deref(), rows)
}

pub(crate) fn skeleton_at(
    state_dir: &Path,
    rows: &[taji_trading::Account],
    vendors: &taji_trading::hub::Vendors,
    strategies: impl FnOnce() -> Vec<Strategy>,
) -> Skeleton {
    // One read for every row; no row, no read.
    let strategies = if rows.is_empty() {
        Vec::new()
    } else {
        span(Slot::Capital, strategies)
    };
    let record = |venue: Venue, env: Env| {
        taji_trading::config::key_record(env, venue).and_then(|record| {
            let env_pair = taji_trading::config::env_pair(env, venue);
            taji_secrets::pair::source(state_dir, record, env_pair)
        })
    };
    let sealed = |venue: Venue, env: Env| record(venue, env).is_some();
    let venue_node = |venue: Venue| {
        let marker = span(Slot::Markers, || ceremony::marker_at(state_dir, venue));
        if !is_linked(state_dir, venue) {
            return None;
        }
        let refresh_by = marker.as_ref().and_then(|marker| marker.refresh_by_utc);
        let facts = taji_trading::venues::facts(venue).link;
        Some(LinkedVenue {
            provider: venue.wire(),
            method: marker
                .as_ref()
                .map_or(LinkMethod::Key, |marker| marker.method)
                .wire(),
            source: record(venue, Env::Paper)
                .or_else(|| record(venue, Env::Live))
                .map(taji_secrets::pair::Source::wire),
            sealed: Sealed {
                paper: sealed(venue, Env::Paper),
                live: sealed(venue, Env::Live),
            },
            // Per-class venues read their tier from the grants in the overlay.
            tier: if facts.is_some_and(|l| l.tier_by_class) {
                None
            } else {
                marker
                    .and_then(|marker| marker.tier)
                    .and_then(ceremony::tier_wire)
                    .map(|word| Tier::Plan(word.to_string()))
            },
            lapse: facts
                .is_some_and(|l| l.lapses_s.is_some())
                .then_some(Lapse {
                    refresh_by_utc: refresh_by,
                    relink: false,
                    expired: false,
                    rotated: false,
                }),
        })
    };
    let mut venues = BTreeMap::new();
    span(Slot::VaultVenues, || {
        for venue in self::venues() {
            if let Some(node) = venue_node(venue) {
                venues.insert(venue.wire().to_string(), node);
            }
        }
    });
    let ttl_hours = vault::ttl_hours_at(state_dir);
    // Every account this device has linked, in link order: a row whose vault
    // record is gone keeps its place and binds nothing. The row's `hash` stays
    // off the wire — a client reads an account by its id and shows it by
    // `alias`, `kind` and `tail`. `state`, `bound`, `settling`, `classes` and
    // `reason` are the overlay's.
    let accounts = rows
        .iter()
        .map(|row| LinkedAccount {
            id: row.key(),
            brokerage: row.brokerage.wire().to_string(),
            live: row.live,
            alias: row.alias.clone(),
            tail: row.tail.clone(),
            kind: row.kind.clone(),
            record: row.record.clone(),
            linked_at: row.linked_at.clone(),
            arm: taji_trading::ArmWord::of(row.arm()),
            state: AccountState::Unbound,
            bound: false,
            settling: false,
            classes: Vec::new(),
            reason: None,
            // A paper row is approved by what it is (`accounts::approve`).
            approved: row.approved || !row.live,
            allocated_usd: allocated(&strategies, &row.id),
            strategies: (strategies.iter())
                .filter(|strategy| strategy.account == row.id)
                .cloned()
                .collect(),
            approvals: taji_trading::accounts::approvals_on(row),
        })
        .collect();
    let node = json!({
        // The standing per-class answer to "which account, which provider".
        // `intelligent` is the rule's, and a handle is taken only where it is
        // on the order's side and capable (`taji_trading::route`).
        "prefer": to_wire(super::prefer::read_at(state_dir)),
        // The device's default data budget, `null` until set; a provider in
        // `metered` does not link before it is.
        "data_budget": crate::data::budget::device_at(state_dir)
            .map(taji_brokerage::read::usd_string::text),
        "metered": (vendors.capped().into_iter())
            .filter(|(_, cap)| cap.cost == taji_brokerage::CostClass::Metered)
            .map(|(p, _)| p.wire())
            .collect::<Vec<_>>(),
    });
    Skeleton {
        node,
        device: VaultDevice {
            kind: super::device::kind().map(super::device::Kind::wire),
            enrolled: vault::device_at(state_dir),
            bound: super::device::BOUND,
        },
        venues: Venues(venues),
        accounts: Accounts(accounts),
        sealed: vault::sealed_at(state_dir),
        ttl_hours,
        rows: (rows.iter())
            .map(|row| (row.id.clone(), row.brokerage.wire()))
            .collect(),
        keyed: span(Slot::DataKeys, || {
            (vendors.seats().into_iter())
                .filter(|&(p, seat)| seat.record() || crate::plugin::signs_in(p).is_some())
                .map(|(p, _)| (p, data_key::present_at(state_dir, p)))
                .collect()
        }),
        data_linked: span(Slot::DataKeys, || {
            data_linked_over(state_dir, taji_trading::hub::ties::build(), vendors.seats())
        }),
    }
}

/// `GET /read/link`'s body: `skeleton` with what moves off the loop read now —
/// the vault's session, each row's state off what booted (`bound`,
/// `unbound`, `states`; `settling` the bound rows a carry reboot's flight
/// keeps, read off their models and then their rendered books), each row's
/// venue's reason it is down (`vendors`' arm), a lapsing sign-in's relink
/// clock and rotation, `grants` (the hub's in memory, else the file),
/// `data_off` (the installed `Settings`), `expired` (a provider's seated
/// sign-in refused as spent), `rotated` (its refresh answered a new refresh
/// token) and `tier` (a source's own `link.data` tier word off
/// the grants, `hub::link_tier`). None of these
/// is memoized: each has a writer the loop never hears.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn overlay(
    skeleton: &Skeleton,
    bound: &Bound,
    unbound: &BTreeMap<String, String>,
    states: &BTreeMap<String, AccountState>,
    settling: &std::collections::BTreeSet<String>,
    vendors: &taji_trading::hub::Vendors,
    grants: impl FnOnce() -> taji_trading::hub::grants::Grants,
    data_off: impl FnOnce() -> Vec<ProviderId>,
    expired: impl Fn(ProviderId) -> bool,
    rotated: impl Fn(ProviderId) -> bool,
    tier: impl Fn(ProviderId, &taji_trading::hub::grants::Grants) -> Option<&'static str>,
    options: impl Fn(ProviderId) -> Vec<LinkedOption>,
) -> Value {
    let grants = span(Slot::Grants, grants);
    let mut node = skeleton.node.clone();
    node["vault"] = to_wire(Vault {
        state: vault::state_of(skeleton.sealed),
        locks_at: vault::locks_at_with(skeleton.ttl_hours),
        device: skeleton.device.clone(),
        ttl_hours: skeleton.ttl_hours,
    });
    let mut venues = skeleton.venues.clone();
    for (id, entry) in &mut venues.0 {
        let Some(venue) = Venue::from_wire(id) else {
            continue;
        };
        let link = taji_trading::venues::facts(venue).link;
        let provider = taji_trading::venues::provider(venue);
        // Per-class venues read their tier off the grants.
        if link.is_some_and(|l| l.tier_by_class) {
            entry.tier = provider.map(|p| Tier::Classes(classes(&grants, p)));
        }
        // A lapsing sign-in says `relink` within `RELINK_WARNING_SECS` of
        // expiry, or once a refresh was refused as dead.
        if let Some(lapse) = &mut entry.lapse {
            let dead = provider.is_some_and(&expired);
            lapse.expired = dead;
            lapse.relink = dead
                || lapse.refresh_by_utc.is_some_and(|by| {
                    taji_types::clock::now().as_second() >= by - RELINK_WARNING_SECS
                });
            lapse.rotated = provider.is_some_and(&rotated);
        }
    }
    node["venues"] = to_wire(venues);
    let mut accounts = skeleton.accounts.clone();
    for (row, (id, venue)) in accounts.0.iter_mut().zip(&skeleton.rows) {
        let reason = || (vendors.venue(venue)).and_then(|arm| arm.reason(id));
        // A bound row whose venue is down (e.g. a gateway that lost its upstream)
        // reads unbound with the venue's own reason until it is back.
        let state =
            states
                .get(id)
                .copied()
                .unwrap_or(if bound.contains_key(id) && reason().is_none() {
                    AccountState::Bound
                } else {
                    AccountState::Unbound
                });
        row.state = state;
        row.bound = state == AccountState::Bound;
        // Bound through the flight: a read answers off its model, then
        // its rendered book; a verb is refused `settling`.
        row.settling = state == AccountState::Bound && settling.contains(id);
        // What the row's own adapter declares it trades, the one
        // source a route reads; `[]` on a row the root did not bring up.
        row.classes = (bound.get(id).into_iter().flatten())
            .map(|class| class.wire().to_string())
            .collect();
        row.reason = unbound.get(id).cloned().or_else(reason);
    }
    node["accounts"] = to_wire(accounts);
    // A provider's own record, which links no venue: `null` where none is
    // held, else its row. Any linked provider whose data is switched off, or
    // that declares options, is a row too.
    let off = span(Slot::Settings, data_off);
    let source = |p: ProviderId| LinkedSource {
        enabled: !off.contains(&p),
        tier: tier(p, &grants)
            .map(|word| Tier::Plan(word.to_string()))
            .or_else(|| {
                taji_trading::hub::grants::gated(p).then(|| Tier::Classes(classes(&grants, p)))
            }),
        expired: expired(p),
        options: options(p),
    };
    let mut data: BTreeMap<_, _> = (skeleton.keyed.iter())
        .map(|&(p, held)| (p.wire().to_string(), held.then(|| source(p))))
        .collect();
    for &p in &skeleton.data_linked {
        let row = source(p);
        if !row.enabled || !row.options.is_empty() {
            data.insert(p.wire().to_string(), Some(row));
        }
    }
    node["data"] = to_wire(Sources(data));
    node
}

/// `options` as `link.data` lists them: each `on` where `on` says its key is, how it `fares` while
/// on, and whether its source keeps a sign-in for it.
#[must_use]
pub fn linked_options(
    options: &'static [SourceOption],
    on: impl Fn(&str) -> bool,
    fares: impl Fn(&'static SourceOption) -> Option<Fares>,
    signed_in: impl Fn(&str) -> bool,
) -> Vec<LinkedOption> {
    (options.iter())
        .map(|option| {
            let on = on(option.key);
            LinkedOption {
                key: option.key,
                label: option.label,
                caption: option.caption,
                on,
                state: (on.then(|| fares(option)).flatten()).map(|fares| match fares {
                    Fares::Down(down) => LinkedOptionState::Down(crate::wire::ws::down(&down)),
                    Fares::Note(note) => LinkedOptionState::Note(note),
                }),
                signed_in: signed_in(option.key),
            }
        })
        .collect()
}

/// `p`'s options ([`taji_trading::hub::options`]) with their switches in the settings in `state`,
/// as `hub`'s source fares and keeps a sign-in for each; none of either with no hub.
#[must_use]
pub fn options_at(
    state: &Path,
    p: ProviderId,
    hub: Option<&taji_trading::hub::Hub>,
) -> Vec<LinkedOption> {
    let set = crate::wire::settings::options_on(state);
    let on = |key: &str| set.iter().any(|&(q, k)| q == p && k == key);
    linked_options(
        taji_trading::hub::options(p),
        on,
        |option| hub?.option_fares(p, option),
        |key| hub.is_some_and(|hub| hub.option_signed_in(p, key)),
    )
}

/// [`timed`] for a caller that fills a [`Skeleton`] or overlays one.
pub fn timed_linked<R>(work: impl FnOnce() -> R) -> (R, LinkedTiming) {
    timed(work)
}

/// Linked is a credential or a marker: a sign-in writes the marker, a pasted
/// pair writes the record, and either one is a venue this device can reach.
fn is_linked(state_dir: &Path, venue: Venue) -> bool {
    span(Slot::Markers, || ceremony::marker_at(state_dir, venue)).is_some()
        || [Env::Paper, Env::Live].into_iter().any(|env| {
            taji_trading::config::key_record(env, venue)
                .and_then(|record| {
                    let env_pair = taji_trading::config::env_pair(env, venue);
                    taji_secrets::pair::source(state_dir, record, env_pair)
                })
                .is_some()
        })
}

/// Every venue this device can reach, in the order the coverage map lists them.
#[must_use]
pub fn linked_venues() -> Vec<Venue> {
    linked_venues_at(&state_dir())
}

fn linked_venues_at(state_dir: &Path) -> Vec<Venue> {
    venues()
        .into_iter()
        .filter(|venue| is_linked(state_dir, *venue))
        .collect()
}

/// The data providers Taji reads: each [`data_linked`] one whose data is not
/// switched off (`data.<provider>`, [`crate::wire::settings::data_on`]).
#[must_use]
pub fn data_providers() -> Vec<ProviderId> {
    data_providers_at(&state_dir())
}

pub(crate) fn data_providers_at(state_dir: &Path) -> Vec<ProviderId> {
    let off = crate::wire::settings::data_off(state_dir);
    let mut linked = data_linked_at(state_dir);
    linked.retain(|p| !off.contains(p));
    linked
}

/// The data providers this device holds a credential for, off the same
/// promptless record reads as `App::linked`: a venue's vault (or `.env`) record
/// and a data key or sign-in under the source's id, each keyless
/// source, and each registered source ([`taji_trading::hub::seats`]), which
/// the hub refuses `not_linked` where it did not seat; one that signs in only
/// while it holds its record. Nothing is unlocked;
/// `fetch` reads the one key it uses.
#[must_use]
pub fn data_linked() -> Vec<ProviderId> {
    data_linked_at(&state_dir())
}

fn data_linked_at(state_dir: &Path) -> Vec<ProviderId> {
    data_linked_over(
        state_dir,
        taji_trading::hub::ties::build(),
        taji_trading::hub::seats(),
    )
}

/// `seats` as a device holds them, in `ties`' listed order, a provider it does
/// not name after every one it names, in `seats`' order. Taken as an argument
/// so a test lists sources of its own without admitting them process-wide.
fn data_linked_over(
    state_dir: &Path,
    ties: &Ties,
    mut seats: Vec<(ProviderId, Seat)>,
) -> Vec<ProviderId> {
    seats.sort_by_key(|(p, _)| ties.listed(p.wire()));
    (seats.into_iter())
        .filter(|&(p, seat)| match seat {
            // Either record serves bars: a device that linked only a funded
            // key still reads history off it.
            Seat::Venue | Seat::Session => Venue::from_wire(p.wire()).is_some_and(|venue| {
                [Env::Paper, Env::Live].into_iter().any(|env| {
                    taji_trading::config::key_record(env, venue)
                        .and_then(|record| {
                            let env_pair = taji_trading::config::env_pair(env, venue);
                            taji_secrets::pair::source(state_dir, record, env_pair)
                        })
                        .is_some()
                })
            }),
            Seat::Key { .. } | Seat::Captured => data_key::present_at(state_dir, p),
            Seat::Keyless | Seat::Asked => {
                crate::plugin::signs_in(p).is_none() || data_key::present_at(state_dir, p)
            }
        })
        .map(|(p, _)| p)
        .collect()
}

/// The providers `ties` names that need no key, so every device reads them,
/// in the order its link lists them.
#[must_use]
pub fn keyless(ties: &Ties) -> Vec<ProviderId> {
    let mut seats = taji_trading::hub::seats();
    seats.retain(|(p, seat)| seat.keyless() && ties.names(p.wire()));
    seats.sort_by_key(|(p, _)| ties.listed(p.wire()));
    seats.into_iter().map(|(p, _)| p).collect()
}

/// Why a provider an ask names is not one Taji reads: its data switched off
/// where it is linked, else [`taji_trading::hub::source::not_linked`]. A
/// refused plugin's source is the hub's to answer ([`taji_trading::hub::Vendors::refuse`]).
#[must_use]
pub fn not_read(provider: ProviderId) -> taji_brokerage::ReadError {
    not_read_at(&state_dir(), provider)
}

pub(crate) fn not_read_at(state_dir: &Path, provider: ProviderId) -> taji_brokerage::ReadError {
    if data_linked_at(state_dir).contains(&provider)
        && !crate::wire::settings::data_on(state_dir, provider)
    {
        return taji_trading::hub::source::off(provider);
    }
    taji_trading::hub::source::not_linked(provider, &locked_providers_at(state_dir))
}

/// The data providers whose credential the locked vault holds back: each
/// venue [`data_providers`] lists off a vault record and each data key the
/// header names. Empty while the vault is open or unsealed.
#[must_use]
pub fn locked_providers() -> Vec<ProviderId> {
    locked_providers_at(&state_dir())
}

pub(crate) fn locked_providers_at(state_dir: &Path) -> Vec<ProviderId> {
    if vault::state_at(state_dir) != vault::VaultState::Locked {
        return Vec::new();
    }
    let sealed = |provider: ProviderId| {
        let records: Vec<&str> = match venues()
            .into_iter()
            .find(|venue| taji_trading::venues::provider(*venue) == Some(provider))
        {
            Some(venue) => [Env::Paper, Env::Live]
                .into_iter()
                .filter_map(|env| taji_trading::config::key_record(env, venue))
                .collect(),
            // One that signs in reads on its admitted login while locked.
            None if crate::plugin::signs_in(provider).is_some() => Vec::new(),
            None => vec![provider.wire()],
        };
        records.into_iter().any(|record| {
            taji_secrets::pair::source(state_dir, record, None)
                == Some(taji_secrets::pair::Source::Vault)
        })
    };
    data_providers_at(state_dir)
        .into_iter()
        .filter(|provider| sealed(*provider))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, PoisonError};

    use taji_brokerage::InstrumentClass;
    use taji_plugin::Cx;
    use taji_plugin::vendor::{Facts, Make, Plan, Seated, Source, Unit};
    use taji_trading::Brokerage;
    use taji_trading::accounts;

    use super::*;
    use crate::entitlements::PlanTier;

    static_assertions::assert_not_impl_any!(VaultMinted: std::fmt::Debug);

    fn link(dir: &Path) -> Value {
        let plugins = crate::wire::fixture::composed();
        linked_at(
            dir,
            &accounts::read_all(dir),
            plugins.vendors(),
            Vec::new,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        )
    }

    /// The vault's state is the first thing `link` says, because nothing under
    /// it can be read while it is locked — and a headless client has no
    /// Sources surface to see it on.
    #[test]
    fn the_vault_state_is_the_first_word() {
        let _guard = vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        vault::lock_session();
        let dir = tempfile::tempdir().unwrap();
        let state = |dir: &Path| link(dir)["vault"]["state"].clone();

        assert_eq!(state(dir.path()), "unsealed");

        vault::seal_at(dir.path(), None, None, None).expect("seal");
        assert_eq!(state(dir.path()), "unlocked");

        vault::lock_session();
        assert_eq!(state(dir.path()), "locked");

        vault::forget_at(dir.path()).unwrap();
        assert_eq!(state(dir.path()), "unsealed");
    }

    /// After a restart the vault is locked: a row whose record it seals reads
    /// `locked` with the words that fix it, and its venue is a locked
    /// provider. With no vault minted the same row has no credential.
    #[test]
    fn a_sealed_row_under_a_locked_vault_reads_locked() {
        let _guard = vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        vault::lock_session();
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let prepared = |dir: &Path| {
            let rows = accounts::read_all(dir);
            let carry = taji_trading::config::Carry::hub(taji_trading::hub::Hub::quiet(
                rt.handle().clone(),
            ));
            let prepared = crate::trading::bridge::prepare(
                &rows,
                rt.handle(),
                dir.to_path_buf(),
                None,
                Some(carry),
                (Vec::new(), Vec::new()),
                crate::wire::fixture::composed().vendors(),
            );
            let states: BTreeMap<String, AccountState> = prepared
                .locked
                .iter()
                .map(|id| (id.clone(), AccountState::Locked))
                .collect();
            linked_at(
                dir,
                &rows,
                &taji_trading::hub::Vendors::default(),
                Vec::new,
                &BTreeMap::new(),
                &prepared.unbound,
                &states,
            )
        };

        let dir = tempfile::tempdir().unwrap();
        let paper = accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let link = prepared(dir.path());
        assert_eq!(link["accounts"][0]["id"], paper.key(), "{link}");
        assert_eq!(link["accounts"][0]["state"], "unbound", "{link}");
        assert_eq!(link["accounts"][0]["reason"], "no credential", "{link}");
        assert_eq!(locked_providers_at(dir.path()), []);

        vault::seal_at(dir.path(), None, Some("a vault password"), None).expect("seal");
        let open = vault::session().expect("the session vault");
        assert!(taji_secrets::pair::store(Some(&open), "alpaca", "PK", "SK"));
        assert_eq!(locked_providers_at(dir.path()), []);
        vault::lock_session();
        let link = prepared(dir.path());
        assert_eq!(link["vault"]["state"], "locked", "{link}");
        assert_eq!(link["accounts"][0]["state"], "locked", "{link}");
        assert_eq!(link["accounts"][0]["bound"], false, "{link}");
        assert_eq!(
            link["accounts"][0]["reason"], "vault locked: unlock in Taji's window",
            "{link}"
        );
        assert_eq!(locked_providers_at(dir.path()), [taji_alpaca::provider()]);
    }

    /// A run with nothing linked: no venue entry, no account row, each
    /// provider seated on its own record `null` rather than absent, and an
    /// opt-in keyless provider off.
    #[test]
    fn nothing_linked_is_an_empty_venues_map() {
        let dir = tempfile::tempdir().unwrap();
        let link = link(dir.path());
        assert_eq!(link["venues"], json!({}), "{link}");
        assert_eq!(link["accounts"], json!([]), "{link}");
        assert_eq!(
            link["data"],
            json!({
                "databento": null,
                "fred": null,
                "massive": null,
                "unusual-whales": null
            }),
            "{link}"
        );
        assert_eq!(link["data_budget"], Value::Null, "{link}");
        assert_eq!(link["metered"], json!(["databento"]), "{link}");
    }

    #[test]
    fn a_venue_entry_is_the_records_it_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sources")).unwrap();
        std::fs::write(
            dir.path().join(".env"),
            "ALPACA_API_KEY=k
ALPACA_API_SECRET=s
",
        )
        .unwrap();

        let link = link(dir.path());
        let alpaca = &link["venues"]["alpaca"];
        assert_eq!(alpaca["provider"], "alpaca", "{link}");
        assert_eq!(alpaca["source"], "env", "{link}");
        assert_eq!(alpaca["method"], "key", "{link}");
        assert_eq!(
            alpaca["sealed"],
            json!({ "paper": true, "live": false }),
            "{link}"
        );
    }

    /// Every linked account is a row, and `bound` is the root's own answer
    /// about it: a row whose record is gone keeps its place and binds nothing.
    #[test]
    fn every_account_is_a_row_and_bound_is_the_roots_answer() {
        let dir = tempfile::tempdir().unwrap();
        let sim = accounts::ensure_sim(dir.path()).unwrap();
        let paper = accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1EXAMPLE01",
            "",
            "alpaca",
        )
        .unwrap();

        let rows = accounts::read_all(dir.path());
        let unbound = BTreeMap::from([(paper.key(), "bind: venue down".to_string())]);
        let link = linked_at(
            dir.path(),
            &rows,
            &taji_trading::hub::Vendors::default(),
            Vec::new,
            &BTreeMap::from([(sim.id.clone(), vec![InstrumentClass::Equity])]),
            &unbound,
            &BTreeMap::new(),
        );
        let listed = link["accounts"].as_array().expect("rows").clone();
        assert_eq!(listed.len(), 2, "{link}");
        assert_eq!(listed[0]["id"], sim.key(), "{link}");
        assert_eq!(listed[0]["alias"], "sim", "{link}");
        assert_eq!(listed[0]["arm"], "sim", "{link}");
        assert_eq!(listed[0]["state"], "bound", "{link}");
        assert_eq!(listed[0]["bound"], true, "{link}");
        assert_eq!(listed[0]["reason"], Value::Null, "{link}");
        assert_eq!(listed[0]["classes"], json!(["equity"]), "{link}");
        assert_eq!(listed[1]["id"], paper.key(), "{link}");
        assert_eq!(listed[1]["brokerage"], "alpaca", "{link}");
        assert_eq!(listed[1]["tail"], "LE01", "{link}");
        assert!(listed[1].get("hash").is_none(), "{link}");
        assert_eq!(listed[1]["record"], "alpaca", "{link}");
        assert_eq!(listed[1]["live"], false, "{link}");
        assert_eq!(listed[1]["arm"], "paper", "{link}");
        assert_eq!(listed[1]["state"], "unbound", "{link}");
        assert_eq!(
            listed[1]["bound"], false,
            "the root did not bring this row up: {link}"
        );
        assert_eq!(listed[1]["reason"], "bind: venue down", "{link}");
        assert_eq!(listed[1]["classes"], json!([]), "{link}");

        // While a boot brings both up, neither is bound.
        let link = linked_at(
            dir.path(),
            &rows,
            &taji_trading::hub::Vendors::default(),
            Vec::new,
            &BTreeMap::new(),
            &BTreeMap::from([
                (sim.key(), "connecting to sim".to_string()),
                (paper.key(), "connecting to alpaca".to_string()),
            ]),
            &BTreeMap::from([
                (sim.key(), AccountState::Connecting),
                (paper.key(), AccountState::Connecting),
            ]),
        );
        let listed = link["accounts"].as_array().expect("rows").clone();
        for (row, venue) in listed.iter().zip(["sim", "alpaca"]) {
            assert_eq!(row["state"], "connecting", "{link}");
            assert_eq!(row["bound"], false, "{link}");
            assert_eq!(row["reason"], format!("connecting to {venue}"), "{link}");
        }

        // A row waiting to be retried says so, and when.
        let why = "reconcile: down; retries after 2026-10-27T05:00:00Z";
        let link = linked_at(
            dir.path(),
            &rows,
            &taji_trading::hub::Vendors::default(),
            Vec::new,
            &BTreeMap::new(),
            &BTreeMap::from([(paper.key(), why.to_string())]),
            &BTreeMap::from([(paper.key(), AccountState::Failed)]),
        );
        let row = &link["accounts"][1];
        assert_eq!(row["state"], "failed", "{link}");
        assert_eq!(row["bound"], false, "{link}");
        assert_eq!(row["reason"], why, "{link}");
    }

    /// Linked providers read off records, never a key: an empty state dir has
    /// EDGAR, Yahoo, Cboe, SSGA, Coinbase and Kraken, which need none, and Alpaca's `.env` is one.
    #[test]
    fn data_providers_read_the_records() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            data_providers_at(dir.path()),
            [
                taji_edgar::provider(),
                cboe_daily::provider(),
                ssga::provider(),
                taji_coinbase::provider(),
                taji_kraken::provider(),
                taji_bitstamp::provider(),
                taji_yahoo::provider(),
                crate::sessions::provider()
            ]
        );
        std::fs::write(
            dir.path().join(".env"),
            "ALPACA_API_KEY=k
ALPACA_API_SECRET=s
",
        )
        .unwrap();
        assert_eq!(
            data_providers_at(dir.path()),
            [
                taji_alpaca::provider(),
                taji_edgar::provider(),
                cboe_daily::provider(),
                ssga::provider(),
                taji_coinbase::provider(),
                taji_kraken::provider(),
                taji_bitstamp::provider(),
                taji_yahoo::provider(),
                crate::sessions::provider()
            ]
        );
    }

    /// A linked provider whose data is switched off stays linked and says
    /// `enabled: false`, is not one Taji reads, and an ask naming it is
    /// refused naming the fix; an unlinked one switched off says nothing and
    /// is refused as unlinked; on again, absent.
    #[test]
    fn an_off_provider_stays_linked_and_says_enabled_false() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".env"),
            "ALPACA_API_KEY=k\nALPACA_API_SECRET=s\n",
        )
        .unwrap();
        let switch = |off: bool| {
            std::fs::write(
                dir.path().join("settings.json"),
                json!({"data.alpaca": !off, "data.yahoo": !off, "data.massive": !off}).to_string(),
            )
            .unwrap();
        };
        switch(true);
        assert_eq!(
            data_providers_at(dir.path()),
            [
                taji_edgar::provider(),
                cboe_daily::provider(),
                ssga::provider(),
                taji_coinbase::provider(),
                taji_kraken::provider(),
                taji_bitstamp::provider(),
                crate::sessions::provider()
            ]
        );
        assert_eq!(
            data_linked_at(dir.path()),
            [
                taji_alpaca::provider(),
                taji_edgar::provider(),
                cboe_daily::provider(),
                ssga::provider(),
                taji_coinbase::provider(),
                taji_kraken::provider(),
                taji_bitstamp::provider(),
                taji_yahoo::provider(),
                crate::sessions::provider()
            ]
        );
        let data = link(dir.path())["data"].clone();
        assert_eq!(data["alpaca"]["enabled"], false, "{data}");
        assert_eq!(data["yahoo"]["enabled"], false, "{data}");
        assert_eq!(data["massive"], Value::Null, "{data}");
        let reason = |provider| match not_read_at(dir.path(), provider) {
            taji_brokerage::ReadError::NotLinked { reason, .. } => reason,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            reason(taji_alpaca::provider()),
            "alpaca data is off: turn it on in Connections"
        );
        assert_eq!(
            reason(taji_massive::provider()),
            "massive is not linked; run taji-link"
        );
        switch(false);
        assert_eq!(
            data_providers_at(dir.path()),
            [
                taji_alpaca::provider(),
                taji_edgar::provider(),
                cboe_daily::provider(),
                ssga::provider(),
                taji_coinbase::provider(),
                taji_kraken::provider(),
                taji_bitstamp::provider(),
                taji_yahoo::provider(),
                crate::sessions::provider()
            ]
        );
        let data = link(dir.path())["data"].clone();
        assert!(
            data.get("alpaca").is_none() && data.get("yahoo").is_none(),
            "{data}"
        );
    }

    /// A sealed captured sign-in's row has no tier, and is not expired while
    /// no seated chain was refused as spent.
    #[test]
    fn a_captured_sign_in_reads_its_sources_row() {
        static CAPTURED: Facts = Facts {
            id: "row-captured",
            seat: Seat::Captured,
            ..Facts::NONE
        };
        static VENDORS: std::sync::OnceLock<taji_trading::hub::Vendors> =
            std::sync::OnceLock::new();
        let vendors = VENDORS.get_or_init(|| {
            let make: Make = Arc::new(|| Arc::new(Declared(&CAPTURED)) as Arc<dyn Source>);
            let mut vendors = taji_trading::hub::Vendors::default();
            vendors
                .add(vec![make], Vec::new(), Vec::new())
                .expect("admitted");
            vendors
        });
        let dir = tempfile::tempdir().unwrap();
        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| {
                h.unlock(&taji_secrets::SecretBytes::from_slice(
                    b"captured-link-test",
                ))
            })
            .unwrap();
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "row-captured",
            "refresh-FAKE",
            "device-FAKE"
        ));
        let row = overlay(
            &skeleton_at(dir.path(), &[], vendors, Vec::new),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &std::collections::BTreeSet::new(),
            vendors,
            taji_trading::hub::grants::Grants::default,
            Vec::new,
            |_| false,
            |_| false,
            |_, _| None,
            |_| Vec::new(),
        )["data"]["row-captured"]
            .clone();
        assert_eq!(
            row,
            json!({"enabled": true, "tier": null, "expired": false})
        );
    }

    /// A source that declares its facts and reads nothing.
    /// A linked provider that declares options is a `link.data` row while its data is on, each
    /// option with its switch and its state; one that declares none is not.
    #[test]
    fn a_provider_with_options_is_always_a_link_row() {
        static WINDOW: [taji_plugin::vendor::SourceOption; 1] =
            [taji_plugin::vendor::SourceOption {
                key: "window",
                label: "The window",
                caption: "Futures bars from the window.",
                products: &[(
                    taji_brokerage::InstrumentClass::Future,
                    taji_brokerage::DataProduct::Bars,
                )],
            }];
        let optioned = ProviderId::register("row-optioned").unwrap();
        let plain = ProviderId::register("row-plain").unwrap();
        let vendors = taji_trading::hub::Vendors::default();
        let dir = tempfile::tempdir().unwrap();
        let mut skeleton = skeleton_at(dir.path(), &[], &vendors, Vec::new);
        skeleton.data_linked = vec![optioned, plain];
        let data = overlay(
            &skeleton,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &std::collections::BTreeSet::new(),
            &vendors,
            taji_trading::hub::grants::Grants::default,
            Vec::new,
            |_| false,
            |_| false,
            |_, _| None,
            |p| {
                if p != optioned {
                    return Vec::new();
                }
                linked_options(
                    &WINDOW,
                    |key| key == "window",
                    |option| {
                        Some(Fares::Down(taji_trading::hub::source::Down {
                            provider: p,
                            state: taji_plugin::vendor::DownState::SignIn,
                            reason: "Sign in to the window".into(),
                            reopen: true,
                            products: Some(option.products),
                        }))
                    },
                    |_| false,
                )
            },
        )["data"]
            .clone();
        assert_eq!(
            data["row-optioned"],
            json!({"enabled": true, "tier": null, "expired": false, "options": [{
                "key": "window",
                "label": "The window",
                "caption": "Futures bars from the window.",
                "on": true,
                "state": {"provider": "row-optioned", "state": "sign_in", "reason": "Sign in to the window", "reopen": true},
                "signed_in": false,
            }]}),
            "{data}"
        );
        assert_eq!(data.get("row-plain"), None, "{data}");
    }

    /// An option that is off says nothing of how it fares, whatever its source says, and still
    /// says whether its source keeps a sign-in for it.
    #[test]
    fn an_option_off_has_no_state() {
        static WINDOW: [taji_plugin::vendor::SourceOption; 1] =
            [taji_plugin::vendor::SourceOption {
                key: "window",
                label: "The window",
                caption: "Futures bars from the window.",
                products: &[],
            }];
        let listed = linked_options(
            &WINDOW,
            |_| false,
            |_| Some(Fares::Note("Ready".into())),
            |key| key == "window",
        );
        assert_eq!(
            to_wire(&listed),
            json!([{
                "key": "window",
                "label": "The window",
                "caption": "Futures bars from the window.",
                "on": false,
                "state": null,
                "signed_in": true,
            }])
        );
    }

    struct Declared(&'static Facts);

    #[async_trait::async_trait]
    impl Source for Declared {
        fn facts(&self) -> &'static Facts {
            self.0
        }
        fn seat(&self, _: &Cx) -> Option<Seated> {
            None
        }
        async fn probe(&self, _: &Cx) -> Option<Plan> {
            None
        }
        async fn read(&self, _: &Cx, _: &Unit) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource(
                "declared".into(),
            ))
        }
    }

    /// An installed key source is a locked provider while the locked vault
    /// holds its record, as a compiled-in one is: its read says to unlock.
    #[test]
    fn an_installed_key_source_under_a_locked_vault_is_locked() {
        static KEY: Facts = Facts {
            id: "locked-key",
            seat: Seat::Key { anew: false },
            ..Facts::NONE
        };
        let _guard = vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let make: Make = Arc::new(|| Arc::new(Declared(&KEY)) as Arc<dyn Source>);
        (taji_trading::hub::Vendors::default().add(vec![make], Vec::new(), Vec::new()))
            .expect("admitted");
        let p = ProviderId::register("locked-key").expect("an id");
        assert!(!taji_trading::hub::ties::build().names(p.wire()));

        let dir = tempfile::tempdir().unwrap();
        vault::lock_session();
        vault::seal_at(dir.path(), None, Some("a vault password"), None).expect("seal");
        let open = vault::session().expect("the session vault");
        let id = taji_secrets::ProviderId::new("locked-key").expect("an id");
        (open.store(&id, &taji_secrets::SecretBytes::from_slice(b"k"))).expect("sealed");
        assert_eq!(locked_providers_at(dir.path()), []);
        vault::lock_session();
        assert_eq!(locked_providers_at(dir.path()), [p]);
    }

    /// Each source is listed on what its seat declares, in `ties`' listed order
    /// and, past it, in `seats`' order: a keyless or asked one always, a venue's
    /// or session's on a record of its venue, a key's or capture's on a record
    /// under its id.
    #[test]
    fn data_linked_reads_each_sources_seat() {
        use taji_plugin::vendor::VenueFacts;

        static KEY: Facts = Facts {
            id: "seat-key",
            seat: Seat::Key { anew: false },
            ..Facts::NONE
        };
        static ANEW: Facts = Facts {
            id: "seat-anew",
            seat: Seat::Key { anew: true },
            ..Facts::NONE
        };
        static CAPTURED: Facts = Facts {
            id: "seat-captured",
            seat: Seat::Captured,
            ..Facts::NONE
        };
        static VENUE: VenueFacts = VenueFacts {
            name: "Seat venue",
            handle: "seatvenue",
            records: &[(Env::Paper, "seat-venue"), (Env::Live, "seat-venue-live")],
            ..VenueFacts::NONE
        };
        static SESSION: VenueFacts = VenueFacts {
            name: "Seat session",
            handle: "seatsession",
            records: &[(Env::Paper, "seat-session")],
            ..VenueFacts::NONE
        };
        // Only the sources a record decides are admitted: a keyless one admitted
        // would be linked on every device in this process's tests.
        let makers: Vec<Make> = [&KEY, &ANEW, &CAPTURED]
            .into_iter()
            .map(|facts| Arc::new(move || Arc::new(Declared(facts)) as Arc<dyn Source>) as Make)
            .collect();
        static ADMIT: std::sync::Once = std::sync::Once::new();
        ADMIT.call_once(|| {
            let mut vendors = taji_trading::hub::Vendors::default();
            vendors
                .add(makers, Vec::new(), Vec::new())
                .expect("admitted");
        });
        let _ = taji_trading::venues::standin::venue("seat-venue", &VENUE);
        let _ = taji_trading::venues::standin::venue("seat-session", &SESSION);
        let of = |id: &str, seat| (ProviderId::register(id).expect("an id"), seat);
        let seats = || {
            vec![
                of("seat-asked", Seat::Asked),
                of("seat-anew", Seat::Key { anew: true }),
                of("seat-session", Seat::Session),
                of("seat-key", Seat::Key { anew: false }),
                of("seat-venue", Seat::Venue),
                of("seat-captured", Seat::Captured),
                of("seat-keyless", Seat::Keyless),
            ]
        };
        let ties = Ties {
            listed: &["seat-keyless", "seat-captured", "seat-venue", "seat-key"],
            ..Ties::NONE
        };
        let linked = |dir: &Path| {
            data_linked_over(dir, &ties, seats())
                .into_iter()
                .map(ProviderId::wire)
                .collect::<Vec<_>>()
        };

        let dir = tempfile::tempdir().unwrap();
        assert_eq!(linked(dir.path()), ["seat-keyless", "seat-asked"]);

        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"seat-test")))
            .unwrap();
        // The live record serves as the paper one does.
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "seat-venue-live",
            "k",
            "s"
        ));
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "seat-session",
            "k",
            "s"
        ));
        for id in ["seat-key", "seat-anew", "seat-captured"] {
            let id = taji_secrets::ProviderId::new(id).expect("an id");
            vault
                .store(&id, &taji_secrets::SecretBytes::from_slice(b"k"))
                .expect("sealed");
        }
        assert_eq!(
            linked(dir.path()),
            [
                "seat-keyless",
                "seat-captured",
                "seat-venue",
                "seat-key",
                "seat-asked",
                "seat-anew",
                "seat-session",
            ]
        );
    }

    /// A sealed Databento key's tier is its source's word ([`overlay`]'s
    /// `tier`), and the grants' per-class access where the source says none.
    #[test]
    fn a_databento_key_reads_its_sources_row() {
        let plugins = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| {
                h.unlock(&taji_secrets::SecretBytes::from_slice(
                    b"databento-link-test",
                ))
            })
            .unwrap();
        data_key::link_at(&vault, taji_databento::provider(), "db-FAKE", |_| {
            taji_trading::hub::KeyVerdict::Accepted
        })
        .expect("sealed");
        let databento = |word: Option<&'static str>| {
            overlay(
                &skeleton_at(dir.path(), &[], plugins.vendors(), Vec::new),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &std::collections::BTreeSet::new(),
                plugins.vendors(),
                taji_trading::hub::grants::Grants::default,
                Vec::new,
                |_| false,
                |_| false,
                |_, _| word,
                |_| Vec::new(),
            )["data"]["databento"]
                .clone()
        };
        assert_eq!(
            databento(Some("plan")),
            json!({"enabled": true, "tier": "plan", "expired": false})
        );
        let unprobed = databento(None);
        assert_eq!(unprobed["enabled"], true, "{unprobed}");
        for gated in ["equity", "future"] {
            assert_eq!(unprobed["tier"][gated], Value::Null, "{unprobed}");
        }
    }

    /// A sealed Massive key is a bars provider, read per class off the grants
    /// the hub wrote: each class `realtime`, `delayed`, `history`, `refused`,
    /// or `null` until a probe says.
    #[test]
    fn a_massive_key_reads_its_tier_per_class() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"massive-link-test")))
            .unwrap();
        data_key::link_at(&vault, taji_massive::provider(), "mk-FAKE", |_| {
            taji_trading::hub::KeyVerdict::Accepted
        })
        .expect("sealed");
        assert_eq!(
            data_providers_at(dir.path()),
            [
                taji_massive::provider(),
                taji_edgar::provider(),
                cboe_daily::provider(),
                ssga::provider(),
                taji_coinbase::provider(),
                taji_kraken::provider(),
                taji_bitstamp::provider(),
                taji_yahoo::provider(),
                crate::sessions::provider()
            ]
        );
        let unprobed = &link(dir.path())["data"]["massive"];
        assert!(
            unprobed["tier"]
                .as_object()
                .is_some_and(|tier| tier.values().all(Value::is_null)),
            "{unprobed}"
        );
        assert_eq!(unprobed["expired"], false, "{unprobed}");
        std::fs::create_dir_all(dir.path().join("sources")).expect("sources");
        std::fs::write(
            dir.path().join("sources").join("grants.json"),
            r#"{"massive":{"equity":{"access":"realtime"},"option":{"access":"refused"}}}"#,
        )
        .expect("written");
        let massive = &link(dir.path())["data"]["massive"];
        let tier = massive["tier"].as_object().expect("a tier per class");
        assert_eq!(
            tier.keys().map(String::as_str).collect::<Vec<_>>(),
            ["crypto", "equity", "forex", "future", "index", "option"]
        );
        assert_eq!(tier["equity"], "realtime", "{massive}");
        assert_eq!(tier["option"], "refused", "{massive}");
        assert_eq!(tier["index"], Value::Null, "{massive}");
    }

    /// The read beside the venue entry: the last detection's plan tier.
    #[test]
    fn the_tier_reads_beside_the_venue_entry() {
        let dir = tempfile::tempdir().unwrap();
        ceremony::write_marker_at(
            &dir.path()
                .join("sources")
                .join(format!("{}.json", taji_alpaca::venue().wire())),
            None,
            Some("2026-09-11"),
            LinkMethod::Key,
            None,
        )
        .unwrap();
        assert_eq!(
            link(dir.path())["venues"]["alpaca"].get("tier"),
            Some(&Value::Null)
        );

        ceremony::write_marker_at(
            &dir.path()
                .join("sources")
                .join(format!("{}.json", taji_alpaca::venue().wire())),
            Some(PlanTier::AlgoTraderPlus),
            Some("2026-09-11"),
            LinkMethod::Key,
            None,
        )
        .unwrap();

        let link = link(dir.path());
        assert_eq!(link["venues"]["alpaca"]["tier"], "atp", "{link}");
    }

    /// A venue linked by a sign-in has no key record, so the marker is what
    /// says it is linked.
    #[test]
    fn a_signed_in_venue_reads_off_its_marker() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        ceremony::write_marker_at(
            &dir.path()
                .join("sources")
                .join(format!("{}.json", taji_tradestation::venue().wire())),
            None,
            Some("2026-09-13"),
            LinkMethod::Oauth,
            None,
        )
        .unwrap();

        let link = link(dir.path());
        let ts = &link["venues"]["tradestation"];
        assert_eq!(ts["provider"], "tradestation", "{link}");
        assert_eq!(ts["method"], "oauth", "{link}");
        assert_eq!(
            ts["tier"],
            json!({
                "crypto": "realtime",
                "equity": null,
                "forex": "realtime",
                "future": null,
                "future_option": "realtime",
                "index": null,
                "option": null
            }),
            "{link}"
        );
        assert_eq!(link["venues"].get("alpaca"), None, "{link}");
    }

    #[test]
    fn tradestation_tier_reads_per_class_from_grants() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        ceremony::write_marker_at(
            &dir.path()
                .join("sources")
                .join(format!("{}.json", taji_tradestation::venue().wire())),
            None,
            Some("2026-09-13"),
            LinkMethod::Oauth,
            None,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("sources").join("grants.json"),
            r#"{"tradestation":{"equity":{"access":"realtime"},"option":{"access":"delayed","late_s":900}}}"#,
        )
        .unwrap();
        let link = link(dir.path());
        let tier = &link["venues"]["tradestation"]["tier"];
        assert_eq!(tier["equity"], "realtime", "{link}");
        assert_eq!(tier["option"], "delayed", "{link}");
        assert_eq!(tier["future"], Value::Null, "{link}");
    }

    /// A Schwab sign-in says when its 7 days end, and `relink` from a day
    /// before; its rows are live `schwab` rows.
    #[test]
    fn a_schwab_sign_in_reads_its_refresh_by_and_relink() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let marker = |refresh_by: i64| {
            ceremony::write_marker_at(
                &dir.path()
                    .join("sources")
                    .join(format!("{}.json", taji_schwab::venue().wire())),
                None,
                Some("2026-10-01"),
                LinkMethod::Oauth,
                Some(refresh_by),
            )
            .unwrap();
        };
        let now = taji_types::clock::now().as_second();
        marker(now + 6 * 86_400);
        accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_schwab::venue()),
            true,
            "00000000",
            "",
            "schwab",
        )
        .unwrap();
        let node = link(dir.path());
        let schwab = &node["venues"]["schwab"];
        assert_eq!(schwab["method"], "oauth", "{node}");
        assert_eq!(schwab["refresh_by_utc"], now + 6 * 86_400, "{node}");
        assert_eq!(schwab["relink"], false, "{node}");
        assert_eq!(schwab["rotated"], false, "{node}");
        assert_eq!(
            schwab["tier"],
            json!({"equity": null, "index": null, "future": null, "option": null}),
            "{node}"
        );
        assert_eq!(node["accounts"][0]["id"], "schwab_live_0000", "{node}");
        assert_eq!(node["accounts"][0]["live"], true, "{node}");
        assert_eq!(node["venues"].get("tradestation"), None, "{node}");

        marker(now + 3_600);
        assert_eq!(link(dir.path())["venues"]["schwab"]["relink"], true);
    }

    /// A linked Gateway reads `method: gateway` and a tier per class it serves
    /// bars of, each the probe's word or `null`, and its rows are `ibkr` rows.
    #[test]
    fn a_gateway_reads_its_method_and_a_tier_per_class() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        ceremony::write_marker_at(
            &dir.path()
                .join("sources")
                .join(format!("{}.json", taji_ibkr::venue().wire())),
            None,
            Some("2026-09-28"),
            LinkMethod::Gateway,
            None,
        )
        .unwrap();
        let row = accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_ibkr::venue()),
            false,
            "DU0000000",
            "individual",
            "ibkr",
        )
        .unwrap();

        let link = link(dir.path());
        let ibkr = &link["venues"]["ibkr"];
        assert_eq!(ibkr["method"], "gateway", "{link}");
        let tier = ibkr["tier"].as_object().expect("a tier per class");
        let served = taji_trading::hub::bars_cap(taji_ibkr::provider())
            .expect("an ibkr row")
            .classes
            .len();
        assert_eq!(tier.len(), served);
        assert!(
            tier.values().all(|word| word.is_null()
                || ["realtime", "delayed", "refused"].contains(&word.as_str().unwrap_or_default())),
            "{link}"
        );
        let rows = link["accounts"].as_array().expect("rows");
        assert_eq!(rows.len(), 1, "{link}");
        assert_eq!(rows[0]["id"], row.key(), "{link}");
        assert_eq!(rows[0]["id"], "ibkr_paper_0000", "{link}");
        assert_eq!(rows[0]["brokerage"], "ibkr", "{link}");
        assert_eq!(rows[0]["alias"], "IBKR paper individual ····0000", "{link}");
    }

    /// A Tradovate login links against its REST: the ceremony logs in and
    /// lists the accounts, the commit seals the login and
    /// mints one `tradovate_paper_` row, and a relink keeps the device id.
    #[tokio::test]
    async fn a_tradovate_login_links_and_lists_a_paper_row() {
        let composed = crate::wire::fixture::composed();
        use taji_plugin::FieldKind;
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let all = crate::entitlements::forms::forms(&composed);
        for id in ["tradovate-demo", "tradovate-live"] {
            let form = all.iter().find(|f| f.decl.form == id).expect(id);
            let kinds: Vec<(&str, FieldKind)> = (form.decl.fields.iter())
                .map(|f| (f.name.as_str(), f.kind))
                .collect();
            assert_eq!(
                kinds,
                [
                    ("name", FieldKind::Text),
                    ("password", FieldKind::Secret),
                    ("cid", FieldKind::Secret),
                    ("sec", FieldKind::Secret),
                ],
                "{id}"
            );
        }

        let server = MockServer::start().await;
        let expires = (chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
            + chrono::Duration::minutes(90))
        .to_rfc3339();
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .and(body_partial_json(
                json!({"name": "u", "password": "p", "cid": "7", "sec": "s"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "accessToken": "t1", "expirationTime": expires, "userId": 10000,
                "name": "u", "userStatus": "Active", "hasLive": false,
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/account/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {
                    "id": 41, "name": "DEMO0000000", "userId": 10000, "accountType": "Customer",
                    "active": true, "clearingHouseId": 2, "riskCategoryId": 2,
                    "autoLiqProfileId": 2, "marginAccountType": "Speculator",
                    "legalStatus": "Individual", "timestamp": "2026-09-30T14:00:00Z",
                },
            ])))
            .mount(&server)
            .await;
        let base = format!("{}/v1", server.uri());
        let demo = all
            .iter()
            .find(|f| f.decl.form == "tradovate-demo")
            .expect("tradovate-demo");
        let mut body = serde_json::to_value(&demo.post.as_ref().expect("post").body).unwrap();
        for f in &demo.decl.fields {
            let value = match (f.kind, f.name.as_str()) {
                (FieldKind::Text, "name") => "u",
                (FieldKind::Secret, "password") => "p",
                (FieldKind::Secret, "cid") => "7",
                (FieldKind::Secret, "sec") => "s",
                _ => unreachable!(),
            };
            body[&f.name] = json!(value);
        }
        let Some(Ok(crate::wire::LinkVerb::Venue { typed, .. })) =
            crate::wire::link_verb("venue", "link", &serde_json::to_vec(&body).unwrap())
        else {
            panic!("venue/link parses the form's post");
        };
        let words: Vec<(&str, &str)> = (typed.0.iter())
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let record = ceremony::LoginRecord(accounts::login_record(&words, None));
        let holds = tempfile::tempdir().unwrap();
        let ceremony::CeremonyOutcome::Linked(ceremony::Linked {
            env,
            as_of,
            seal: Some(ceremony::Seal::Login(record)),
            accounts: listed,
            checked: _checked,
            ..
        }) = ceremony::link_at(
            taji_tradovate::venue(),
            Env::Paper,
            std::sync::Arc::new(taji_tradovate::link::Auth::at(&base)),
            ceremony::Proving::Login(record),
            holds.path(),
        )
        .await
        else {
            panic!("the login lists its accounts");
        };

        // The commit, as `kernel.rs` runs it.
        let dir = tempfile::tempdir().unwrap();
        let vault = taji_secrets::VaultHandle::open(dir.path())
            .and_then(|h| h.unlock(&taji_secrets::mint_passphrase().unwrap()))
            .unwrap();
        ceremony::store_login_at(&vault, taji_tradovate::venue(), env, &record).unwrap();
        ceremony::write_marker_at(
            &dir.path().join("sources").join("tradovate.json"),
            None,
            Some(&as_of),
            LinkMethod::Login,
            None,
        )
        .unwrap();
        for (number, live, kind) in listed {
            accounts::mint(
                dir.path(),
                None,
                Brokerage::of(taji_tradovate::venue()),
                live,
                &number,
                &kind,
                "tradovate",
            )
            .unwrap();
        }

        let link = link(dir.path());
        let tradovate = &link["venues"]["tradovate"];
        assert_eq!(tradovate["method"], "login", "{link}");
        assert_eq!(
            tradovate["sealed"],
            json!({"paper": true, "live": false}),
            "{link}"
        );
        let rows = link["accounts"].as_array().expect("rows");
        assert_eq!(rows.len(), 1, "{link}");
        assert_eq!(rows[0]["id"], "tradovate_paper_0000", "{link}");
        assert_eq!(rows[0]["brokerage"], "tradovate", "{link}");
        assert_eq!(
            rows[0]["alias"], "Tradovate paper customer ····0000",
            "{link}"
        );

        let sealed =
            ceremony::read_sealed_at(dir.path(), taji_tradovate::venue(), Env::Paper, &vault)
                .expect("sealed");
        let rested: Value = serde_json::from_str(&sealed).unwrap();
        assert_eq!(rested["method"], "login");
        assert_eq!(rested["cid"], json!("7"));
        let relinked: Value = serde_json::from_str(&accounts::login_record(
            &[
                ("name", "u"),
                ("password", "p2"),
                ("cid", "7"),
                ("sec", "s"),
            ],
            Some(&sealed),
        ))
        .unwrap();
        assert_eq!(relinked["device_id"], rested["device_id"]);
    }

    /// A refused login is Tradovate's own words, and nothing to seal.
    #[tokio::test]
    async fn a_refused_tradovate_login_is_denied_in_its_words() {
        let _vendors = crate::wire::fixture::composed();
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"errorText": "Incorrect username or password. Please try again."}),
            ))
            .mount(&server)
            .await;
        let typed = [("name", "u"), ("password", "p"), ("cid", "7"), ("sec", "s")];
        let record = ceremony::LoginRecord(accounts::login_record(&typed, None));
        let outcome = ceremony::link_at(
            taji_tradovate::venue(),
            Env::Paper,
            std::sync::Arc::new(taji_tradovate::link::Auth::at(&format!(
                "{}/v1",
                server.uri()
            ))),
            ceremony::Proving::Login(record),
            tempfile::tempdir().unwrap().path(),
        )
        .await;
        assert!(
            matches!(&outcome, ceremony::CeremonyOutcome::Denied(reason) if reason.starts_with("Incorrect")),
            "{outcome:?}"
        );
    }

    /// A row's `approvals` reads in effect: the sim's off, then the user's choice.
    #[test]
    fn a_rows_approvals_read_in_effect() {
        let dir = tempfile::tempdir().unwrap();
        let sim = accounts::ensure_sim(dir.path()).unwrap();
        let approvals = || {
            linked_at(
                dir.path(),
                &accounts::read_all(dir.path()),
                &taji_trading::hub::Vendors::default(),
                Vec::new,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
            )["accounts"][0]["approvals"]
                .clone()
        };
        assert_eq!(approvals(), json!(false));
        accounts::set_approvals(dir.path(), None, &sim.id, true).unwrap();
        assert_eq!(approvals(), json!(true));
    }

    /// With no strategy a row lists none and sets nothing aside, and the
    /// book's total allocates nothing.
    #[test]
    fn no_strategy_allocates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        accounts::ensure_sim(dir.path()).unwrap();
        let link = linked_at(
            dir.path(),
            &accounts::read_all(dir.path()),
            &taji_trading::hub::Vendors::default(),
            Vec::new,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(link["accounts"][0]["allocated_usd"], json!("0"));
        assert_eq!(link["accounts"][0]["strategies"], json!([]));
        let book = crate::wire::book::read(
            "trading/book?stage=paper",
            &link,
            crate::wire::Stage::Paper,
            &|_| None,
        )
        .expect("the book");
        assert_eq!(
            book["totals"]["capital_allocated_usd"],
            json!("0"),
            "{book}"
        );
    }

    /// A strategy of `name` on `account` in `state`, setting `capital` aside.
    pub(crate) fn strategy(
        account: &str,
        name: &str,
        state: crate::wire::strategies::RowState,
        capital: i64,
    ) -> Strategy {
        Strategy {
            key: format!("seat:desk/echo/{name}"),
            desk: "desk".into(),
            plugin: "echo".into(),
            name: name.into(),
            account: account.into(),
            side: crate::strategies::registry::Side::Paper,
            runner: crate::strategies::registry::Runner::Process,
            state,
            holds: crate::wire::strategies::RowHolds::default(),
            conditions: Vec::new(),
            by_hand: false,
            caps: crate::strategies::lines::Caps {
                notional_cap: rust_decimal::Decimal::ONE_HUNDRED,
                max_contracts: rust_decimal::Decimal::ONE,
                max_future_contracts: rust_decimal::Decimal::ONE,
                max_intents_per_minute: 1,
                max_ref_price_age_ms: 1000,
                position_limits: BTreeMap::new(),
            },
            orders: crate::strategies::lines::Orders {
                classes: vec!["equity".into()],
                kinds: vec![taji_brokerage::OrderWord::Limit],
                reprice: false,
            },
            capital_usd: rust_decimal::Decimal::from(capital),
            expires: None,
            program_digest: None,
            armed_at: None,
            plugin_live: None,
        }
    }

    /// Two linked accounts: each row lists its own strategies alone, in the
    /// order they were listed, a proposal among them, and never the other's.
    #[test]
    fn an_accounts_row_lists_its_strategies() {
        use crate::wire::strategies::RowState::{Armed, Held, Proposed};
        let dir = tempfile::tempdir().unwrap();
        let sim = accounts::ensure_sim(dir.path()).unwrap().id;
        let paper = accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1EXAMPLE01",
            "",
            "alpaca",
        )
        .unwrap()
        .id;
        let listed = vec![
            strategy(&sim, "buyer", Armed, 500),
            strategy(&paper, "seller", Held, 300),
            strategy(&sim, "later", Proposed, 200),
        ];
        let link = linked_at(
            dir.path(),
            &accounts::read_all(dir.path()),
            &taji_trading::hub::Vendors::default(),
            || listed.clone(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        let rows = accounts(&link).0;
        let names = |id: &str| -> Vec<String> {
            let row = rows.iter().find(|row| row.id == id).expect("its row");
            row.strategies.iter().map(|a| a.name.clone()).collect()
        };
        assert_eq!(names(&sim), ["buyer", "later"]);
        assert_eq!(names(&paper), ["seller"]);
        let sim_row = rows.iter().find(|row| row.id == sim).expect("the sim");
        assert_eq!(sim_row.strategies[0], listed[0], "the list's own row");
    }

    /// `allocated_usd` sums the capital of a row's strategies in force,
    /// `armed`, alone: a held, expired or proposed one sets nothing aside,
    /// nor does another account's; the book's total sums the rows'.
    #[test]
    fn allocated_usd_sums_armed_rows_capital() {
        use crate::wire::strategies::RowState::{Armed, Expired, Held, Proposed};
        let dir = tempfile::tempdir().unwrap();
        let sim = accounts::ensure_sim(dir.path()).unwrap().id;
        let listed = vec![
            strategy(&sim, "one", Armed, 500),
            strategy(&sim, "two", Armed, 250),
            strategy(&sim, "halted", Held, 1000),
            strategy(&sim, "late", Expired, 2000),
            strategy(&sim, "asked", Proposed, 4000),
            strategy("alpaca_paper_0000", "theirs", Armed, 8000),
        ];
        let link = linked_at(
            dir.path(),
            &accounts::read_all(dir.path()),
            &taji_trading::hub::Vendors::default(),
            || listed.clone(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(link["accounts"][0]["allocated_usd"], json!("750"));
        let book = crate::wire::book::read(
            "trading/book?stage=paper",
            &link,
            crate::wire::Stage::Paper,
            &|_| None,
        )
        .expect("the book");
        assert_eq!(
            book["totals"]["capital_allocated_usd"],
            json!("750"),
            "{book}"
        );
    }

    /// A wire answer's root split, as data: `linked()` lists the
    /// strategies once, and its families sum to its whole; the value is the
    /// one an untimed read answers.
    #[test]
    fn a_wire_answer_logs_its_split() {
        let dir = tempfile::tempdir().unwrap();
        accounts::ensure_sim(dir.path()).unwrap();
        for tail in ["PA1EXAMPLE01", "PA1EXAMPLE02"] {
            accounts::mint(
                dir.path(),
                None,
                Brokerage::of(taji_alpaca::venue()),
                false,
                tail,
                "",
                "alpaca",
            )
            .unwrap();
        }
        let rows = accounts::read_all(dir.path());
        assert_eq!(rows.len(), 3);
        let reads = std::cell::Cell::new(0);
        let listed = || {
            reads.set(reads.get() + 1);
            vec![strategy(
                &rows[0].id,
                "buyer",
                crate::wire::strategies::RowState::Armed,
                7,
            )]
        };

        let none = BTreeMap::new();
        let (value, timing) = linked_timed_at(
            dir.path(),
            listed,
            &BTreeMap::new(),
            &none,
            &BTreeMap::new(),
        );

        assert_eq!(timing.capital_calls, 1, "{timing:?}");
        assert_eq!(reads.get(), 1, "one read for three rows");
        assert_eq!(value["accounts"][0]["allocated_usd"], "7");
        assert!(timing.linked_ms > 0.0, "{timing:?}");
        assert!(
            (timing.families_ms() - timing.linked_ms).abs() < 1e-6,
            "{timing:?}: the families sum to {}",
            timing.families_ms()
        );
        let untimed = linked_at(
            dir.path(),
            &rows,
            &taji_trading::hub::Vendors::default(),
            listed,
            &BTreeMap::new(),
            &none,
            &BTreeMap::new(),
        );
        assert_eq!(value["accounts"], untimed["accounts"]);
        // A timed call with rows makes one capital pass, a strategy listed or not.
        assert_eq!(
            linked_timed_at(
                dir.path(),
                Vec::new,
                &BTreeMap::new(),
                &none,
                &BTreeMap::new()
            )
            .1
            .capital_calls,
            1
        );
    }

    #[test]
    fn the_listed_venues_are_the_builds() {
        let _vendors = crate::wire::fixture::composed();
        assert_eq!(
            venues(),
            [
                taji_alpaca::venue(),
                taji_tradestation::venue(),
                taji_robinhood::venue(),
                taji_ibkr::venue(),
                taji_schwab::venue(),
                taji_tradovate::venue(),
            ]
        );
    }
}
