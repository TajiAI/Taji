//! The strategies registry. Each row lives in the kernel's own directory,
//! `<state>/strategies/<desk>/<plugin>/<name>/` (0700), as `row.json`,
//! with the program and parameters copied in `proposal/` at propose and
//! moved to `snapshot/` at arm, and the row's own writable `state/`; a
//! desk's whole directory goes with the desk ([`remove_desk`]).
//!
//! A row is signed with the vault's MAC over every member but `mac`. That
//! MAC alone would let an earlier signed `row.json` put back after a disarm
//! verify for ever, so a row is current only where the vault's one
//! [`INDEX`] record names its MAC for its key; the index also carries the
//! holds in force and the event-made Kernel conditions. Putting back any
//! file under `<state>/strategies/` therefore arms nothing and lifts no
//! hold; putting back an earlier vault, or that one record, is S2's gap.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use taji_brokerage::{DataProduct, InstrumentClass, OrderWord};
use taji_secrets::{ProviderId, SecretBytes, UnlockedVault, VaultError, VaultHandle};
use taji_trading::strategy::{Holder, SourceConfig};

use crate::desks_dir::valid_name;
use crate::install::hex;

// `MAC_LABEL`, `INDEX` and `DIR` keep the pre-rename word "automations": renaming any of them
// fails every armed row's check or loses it, disarming it.

/// What the vault derives a row's MAC key for.
pub const MAC_LABEL: &str = "taji-automations-1";
/// The vault record holding the [`Index`].
pub const INDEX: &str = "taji_automations";
/// The most keys the index names: at their longest, with every hold and
/// condition, they fit one vault record (64 KiB of ciphertext).
pub const MAX_ROWS: usize = 128;
/// A hold's reason as the index keeps it, in bytes, for [`MAX_ROWS`]' sake.
pub const REASON_BYTES: usize = 40;
/// What `verify` says of a row it cannot admit.
pub const FAILED: &str = "its row failed Taji's check: arm it again";

const DIR: &str = "automations";
const ROW: &str = "row.json";
pub(super) const PROPOSAL: &str = "proposal";
pub(super) const SNAPSHOT: &str = "snapshot";
pub(super) const STATE: &str = "state";
pub(super) const PROGRAM: &str = "program";
pub(super) const PARAMS: &str = "params.json";

/// Who arms or resumes a row, as the wire heard its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmBy {
    /// `local`, or the sheet's plain token.
    Plain,
    /// The by-hand sheet token, your phone's inside its by-hand window among them.
    Hand,
    /// Your agent.
    Agent,
    /// Your approval of an ask your agent parked.
    Approved,
}

impl ArmBy {
    /// Whether it is yours by hand: a by-hand row's arm or resume, and a lift
    /// of `approvals_on` or `live_grant`.
    #[must_use]
    pub const fn is_hand(self) -> bool {
        matches!(self, ArmBy::Hand | ArmBy::Approved)
    }
}

/// Why the registry refused.
#[derive(Debug)]
pub enum Refused {
    /// A desk, plugin id or name no path may be built from.
    BadAsk,
    /// No vault on this device: nothing can be signed.
    Unsealed,
    /// A vault this run holds locked.
    Locked,
    /// An arm past [`MAX_ROWS`] keys.
    Full,
    /// No proposal to arm.
    Proposal,
    /// The proposal's copies are not the ones the consented form was measured from.
    Consent,
    /// A key held `approvals_on` armed but on the by-hand sheet token.
    Hand,
    /// Your agent's arm of a key it disarmed while you held it: your hold's reason.
    Halted(String),
    /// The vault's index record would not read.
    Index,
    Vault(VaultError),
    Disk(io::Error),
}

impl Refused {
    /// Its wire word.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            Refused::BadAsk => "bad_ask",
            Refused::Unsealed => "unsealed",
            Refused::Locked => "locked",
            Refused::Full => "full",
            Refused::Proposal => "proposal",
            Refused::Consent => "consent",
            Refused::Hand | Refused::Halted(_) => "hand",
            Refused::Index | Refused::Vault(_) => "vault",
            Refused::Disk(_) => "disk",
        }
    }
}

impl From<io::Error> for Refused {
    fn from(e: io::Error) -> Self {
        Refused::Disk(e)
    }
}

impl From<VaultError> for Refused {
    fn from(e: VaultError) -> Self {
        match e {
            VaultError::Locked => Refused::Locked,
            e => Refused::Vault(e),
        }
    }
}

/// A strategy's key, `seat:<desk>/<plugin>/<name>`: each part one path
/// segment, so its directory is built from nothing else.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    desk: String,
    plugin: String,
    name: String,
}

impl Key {
    /// A desk id and a plugin id of `[a-z0-9_-]`, 1 to 64; a name matching
    /// `^[a-z][a-z0-9_]{0,31}$`.
    ///
    /// # Errors
    /// [`Refused::BadAsk`] for any other.
    pub fn new(desk: &str, plugin: &str, name: &str) -> Result<Self, Refused> {
        let named = name.len() <= 32
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && (name.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !(named && valid_name(desk) && valid_name(plugin)) {
            return Err(Refused::BadAsk);
        }
        Ok(Key {
            desk: desk.to_string(),
            plugin: plugin.to_string(),
            name: name.to_string(),
        })
    }

    /// Whether `row` names this key in every member that says it.
    fn names(&self, row: &Row) -> bool {
        row.key == self.source()
            && row.desk == self.desk
            && row.plugin == self.plugin
            && row.name == self.name
    }

    /// The key `source` ([`Self::source`]) names, where it names one.
    #[must_use]
    pub fn parse(source: &str) -> Option<Self> {
        let mut parts = source.strip_prefix("seat:")?.split('/');
        let (desk, plugin, name) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        Self::new(desk, plugin, name).ok()
    }

    #[must_use]
    pub fn desk(&self) -> &str {
        &self.desk
    }

    #[must_use]
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// `<desk>/<plugin>/<name>`.
    #[must_use]
    pub fn seat(&self) -> String {
        format!("{}/{}/{}", self.desk, self.plugin, self.name)
    }

    /// The order source's key, `seat:<desk>/<plugin>/<name>`.
    #[must_use]
    pub fn source(&self) -> String {
        format!("seat:{}", self.seat())
    }

    /// Its directory under `state_dir`.
    #[must_use]
    pub fn dir(&self, state_dir: &Path) -> PathBuf {
        state_dir
            .join(DIR)
            .join(&self.desk)
            .join(&self.plugin)
            .join(&self.name)
    }
}

/// Which side of the paper/live line a row was armed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StrategySide")]
pub enum Side {
    Paper,
    Sim,
    Live,
}

/// What trades a row: a program the kernel starts, or the plugin's own process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StrategyRunner")]
pub enum Runner {
    Child,
    Process,
}

/// What a row may place: its plugin's `[orders]`, or less, fixed at arm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declared {
    pub classes: BTreeSet<InstrumentClass>,
    pub kinds: BTreeSet<OrderWord>,
    pub reprice: bool,
}

/// An armed row, as `row.json` holds it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// `seat:<desk>/<plugin>/<name>` ([`Key::source`]).
    pub key: String,
    pub desk: String,
    pub plugin: String,
    /// An installed plugin's record `sha256`, else [`package_digest`] of its package.
    pub plugin_digest: String,
    pub plugin_version: String,
    pub name: String,
    pub account: String,
    pub side: Side,
    /// Armed where the account was live or its approvals on.
    pub by_hand: bool,
    pub runner: Runner,
    pub gate: SourceConfig,
    pub capital_usd: Decimal,
    pub reads: Vec<DataProduct>,
    pub orders: Declared,
    /// `snapshot/program`'s sha256; `None` for a `process` row.
    pub program_digest: Option<String>,
    /// `snapshot/params.json`'s sha256.
    pub params_digest: String,
    pub armed_at: Timestamp,
    /// [`MAC_LABEL`]'s MAC over every other member.
    pub mac: String,
}

impl Row {
    /// What its MAC is over: its JSON without `mac`.
    fn signed(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut body = serde_json::to_value(self)?;
        if let Value::Object(members) = &mut body {
            members.remove("mac");
        }
        serde_json::to_vec(&body)
    }
}

/// A condition Taji holds a strategy on, its one `Kernel` hold standing
/// while any remains. `crashed` and `plugin_off` are made by an event and
/// lifted by `resume`; `approvals_on` is made by an event too, and
/// `live_grant` by clearing its plugin's live grant and measured at every
/// load besides, each lifted only by an arm on the by-hand sheet token; the
/// rest are measured again at every load (`expired` against the wall clock),
/// and only arming it again lifts them.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StrategyCondition")]
pub enum KernelWhy {
    Crashed,
    PluginOff,
    VaultLocked,
    Sandbox,
    Side,
    ApprovalsOn,
    ProgramChanged,
    PluginChanged,
    Expired,
    Failed,
    LiveGrant,
}

/// The vault's [`INDEX`] record: each armed key's row MAC, its holds in
/// force and its event-made Kernel conditions, a key leaving it with its
/// row; and each plugin's live grant. A kernel that predates `live` reads a
/// record holding one as unreadable, and so loads every row disarmed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub rows: BTreeMap<String, Entry>,
    /// By plugin id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live: BTreeMap<String, LiveGrant>,
    /// By key: your hold's reason on a row your agent disarmed while you
    /// held it, kept apart from `rows` so [`Index::prune`] keeps it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub halted: BTreeMap<String, String>,
}

/// Your opt-in, made by hand in Taji's sheet, for a plugin to hold
/// strategies on a live account (owner call 49): kept in the vault's index
/// alone, so no file edit outside the vault makes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveGrant {
    /// The installed record's publisher when you opted it in.
    pub publisher: String,
    /// The installed record's `sha256` then.
    pub sha256: String,
    pub granted_at: Timestamp,
}

impl LiveGrant {
    /// Whether it holds for the plugin installed now from `publisher` as
    /// `sha256`: it lapses on any other artifact, an update by the same
    /// publisher included (W6's decision: every update is opted in again).
    #[must_use]
    pub fn holds(&self, publisher: &str, sha256: &str) -> bool {
        self.publisher == publisher && self.sha256 == sha256
    }
}

/// One key's line in the [`Index`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The MAC of the one `row.json` that is current.
    pub mac: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub holds: BTreeMap<Holder, String>,
    /// The event-made ones (`Crashed`, `PluginOff`, `ApprovalsOn`,
    /// `LiveGrant`): the measured ones are measured again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub kernel: BTreeSet<KernelWhy>,
}

impl Index {
    /// The vault's index; empty where none was written.
    ///
    /// # Errors
    /// [`Refused::Locked`], or [`Refused::Index`] for a record that will not read.
    pub fn read(vault: &UnlockedVault) -> Result<Self, Refused> {
        match vault.read(&record())? {
            None => Ok(Index::default()),
            Some(held) => serde_json::from_slice(held.expose()).map_err(|_| Refused::Index),
        }
    }

    /// Written to the vault whole.
    ///
    /// # Errors
    /// The vault's.
    pub fn write(&self, vault: &UnlockedVault) -> Result<(), Refused> {
        let body = serde_json::to_vec(self).map_err(|_| Refused::Index)?;
        Ok(vault.store(&record(), &SecretBytes::new(body))?)
    }

    /// `holder` holds `key` for `reason`, cut to [`REASON_BYTES`]; `false`
    /// where the index names no row for `key`.
    pub fn hold(&mut self, key: &str, holder: Holder, reason: &str) -> bool {
        let Some(entry) = self.rows.get_mut(key) else {
            return false;
        };
        let mut end = reason.len().min(REASON_BYTES);
        while !reason.is_char_boundary(end) {
            end -= 1;
        }
        entry.holds.insert(holder, reason[..end].to_string());
        true
    }

    /// `holder`'s hold on `key` lifted; whether there was one.
    pub fn release(&mut self, key: &str, holder: Holder) -> bool {
        (self.rows.get_mut(key)).is_some_and(|entry| entry.holds.remove(&holder).is_some())
    }

    /// Each key whose `row.json` under `state_dir` is gone taken out (a desk
    /// deleted under a locked vault): its row put back arms nothing. Whether
    /// any was.
    pub fn prune(&mut self, state_dir: &Path) -> bool {
        let before = self.rows.len();
        (self.rows).retain(|key, _| {
            Key::parse(key).is_some_and(|key| row_file(state_dir, &key).is_file())
        });
        self.rows.len() != before
    }
}

fn record() -> ProviderId {
    ProviderId::new(INDEX).expect("INDEX is a record id")
}

/// A plugin as it is now, to compare with what a row was armed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub digest: String,
    pub version: String,
    /// Its installed record's publisher.
    pub publisher: String,
    /// Its record turned off (disabled), or not seated (a boot refused
    /// it): its rows gain `plugin_off`.
    pub off: bool,
    /// Its own process turned off (its fifth exit in ten minutes, a start
    /// without its hello): its `process` rows gain `plugin_off`.
    pub down: bool,
}

/// What a load makes of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verified {
    Armed,
    Held(BTreeSet<KernelWhy>),
    /// Trades nothing until armed again.
    Disarmed(&'static str),
}

/// `row` under an open vault: `Armed` only where its MAC verifies AND is the
/// one `index` names for its key; then held on its event-made conditions,
/// and on `PluginChanged` where `plugin` (as it is now) is gone or is not
/// the digest and version it was armed with.
#[must_use]
pub fn verify(
    row: &Row,
    index: &Index,
    vault: &UnlockedVault,
    plugin: Option<&Plugin>,
) -> Verified {
    let signed = (row.signed()).is_ok_and(|body| vault.verifies(MAC_LABEL, &body, &row.mac));
    let Some(entry) = (index.rows.get(&row.key)).filter(|entry| signed && entry.mac == row.mac)
    else {
        return Verified::Disarmed(FAILED);
    };
    let mut why = entry.kernel.clone();
    if plugin.is_none_or(|p| p.digest != row.plugin_digest || p.version != row.plugin_version) {
        why.insert(KernelWhy::PluginChanged);
    }
    if why.is_empty() {
        Verified::Armed
    } else {
        Verified::Held(why)
    }
}

/// One `row.json` found on disk, as a load reads it.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub key: Key,
    /// `None` where the file will not parse.
    pub row: Option<Row>,
    pub verified: Verified,
    /// The index's holds on the key; none where no index was read.
    pub holds: BTreeMap<Holder, String>,
}

/// Every `row.json` under `state_dir`, verified. Under a locked vault each
/// row loads held `VaultLocked`; with no vault on this device, disarmed.
/// A key the index names whose `row.json` is gone is not listed: it trades
/// nothing.
#[must_use]
pub fn load(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    plugin: &dyn Fn(&str) -> Option<Plugin>,
) -> Vec<Loaded> {
    let open = vault.filter(|vault| !vault.is_locked());
    let index = open.map(|vault| (vault, Index::read(vault).ok()));
    let sealed = sealed(state_dir);
    row_files(state_dir)
        .into_iter()
        .map(|(key, path)| {
            let row =
                (fs::read(&path).ok()).and_then(|body| serde_json::from_slice::<Row>(&body).ok());
            let mut holds = BTreeMap::new();
            let verified = match (&row, &index) {
                (Some(row), Some((vault, Some(index)))) if key.names(row) => {
                    let verified = verify(row, index, vault, plugin(&row.plugin).as_ref());
                    if !matches!(verified, Verified::Disarmed(_)) {
                        holds.clone_from(&index.rows[&row.key].holds);
                    }
                    verified
                }
                (Some(row), None) if sealed && key.names(row) => {
                    Verified::Held(BTreeSet::from([KernelWhy::VaultLocked]))
                }
                _ => Verified::Disarmed(FAILED),
            };
            Loaded {
                key,
                row,
                verified,
                holds,
            }
        })
        .collect()
}

/// Each key with a directory under `state_dir`, a row's or a proposal's.
#[must_use]
pub fn keys(state_dir: &Path) -> Vec<Key> {
    (dirs(&state_dir.join(DIR)).into_iter())
        .flat_map(|desk| keys_under(state_dir, &desk))
        .collect()
}

/// Each key with a directory under desk `desk`'s, a row's or a proposal's.
#[must_use]
pub fn keys_under(state_dir: &Path, desk: &str) -> Vec<Key> {
    let root = state_dir.join(DIR).join(desk);
    (dirs(&root).into_iter())
        .flat_map(|plugin| {
            let names = dirs(&root.join(&plugin));
            names.into_iter().map(move |name| (plugin.clone(), name))
        })
        .filter_map(|(plugin, name)| Key::new(desk, &plugin, &name).ok())
        .collect()
}

/// Each `<desk>/<plugin>/<name>/row.json` under `state_dir` whose path is a key.
fn row_files(state_dir: &Path) -> Vec<(Key, PathBuf)> {
    let root = state_dir.join(DIR);
    let mut found = Vec::new();
    for desk in dirs(&root) {
        for plugin in dirs(&root.join(&desk)) {
            for name in dirs(&root.join(&desk).join(&plugin)) {
                let Ok(key) = Key::new(&desk, &plugin, &name) else {
                    continue;
                };
                let path = key.dir(state_dir).join(ROW);
                if path.is_file() {
                    found.push((key, path));
                }
            }
        }
    }
    found
}

/// The names of `dir`'s directories, sorted.
fn dirs(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = (entries.flatten())
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// Why nothing can be signed under `state_dir` without an open vault:
/// [`Refused::Locked`] where it holds one, else [`Refused::Unsealed`].
#[must_use]
pub fn closed(state_dir: &Path) -> Refused {
    if sealed(state_dir) {
        Refused::Locked
    } else {
        Refused::Unsealed
    }
}

/// `key`'s `row.json` under `state_dir`.
#[must_use]
pub fn row_file(state_dir: &Path, key: &Key) -> PathBuf {
    key.dir(state_dir).join(ROW)
}

/// Whether `state_dir` holds a vault, one that will not parse included.
pub(crate) fn sealed(state_dir: &Path) -> bool {
    VaultHandle::open(state_dir).map_or(true, |handle| handle.exists())
}

fn digest_of(path: &Path) -> io::Result<String> {
    Ok(crate::install::sha256(&fs::read(path)?))
}

/// `path` executable by its owner alone; elsewhere than Unix, the profile's ACL is the guard.
fn executable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// The digests of a proposal's copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub program_digest: Option<String>,
    pub params_digest: String,
}

/// `program` and `params` copied into `dir`'s `proposal/`, replacing any
/// earlier proposal, and hashed from those copies.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn propose(dir: &Path, program: Option<&Path>, params: &Value) -> Result<Measured, Refused> {
    // `strategies/` down to the key's own directory, each 0700.
    let levels: Vec<&Path> = dir.ancestors().take(4).collect();
    for level in levels.into_iter().rev() {
        taji_persist::private_dir(level)?;
    }
    let proposal = dir.join(PROPOSAL);
    if proposal.exists() {
        fs::remove_dir_all(&proposal)?;
    }
    taji_persist::private_dir(&proposal)?;
    let program_digest = match program {
        Some(from) => {
            let copy = proposal.join(PROGRAM);
            taji_persist::write_owner_only(&copy, &fs::read(from)?)?;
            executable(&copy)?;
            Some(digest_of(&copy)?)
        }
        None => None,
    };
    let copy = proposal.join(PARAMS);
    let body = serde_json::to_vec(params).map_err(io::Error::other)?;
    taji_persist::write_owner_only(&copy, &body)?;
    Ok(Measured {
        program_digest,
        params_digest: digest_of(&copy)?,
    })
}

/// `dir`'s `proposal/` moved to `snapshot/`, replacing the earlier one, its
/// `state/` made where absent, and the copies hashed: the program's digest
/// and the parameters'.
///
/// # Errors
/// [`Refused::Proposal`] with none; else the filesystem's.
pub fn arm(dir: &Path) -> Result<(Option<String>, String), Refused> {
    let proposal = dir.join(PROPOSAL);
    if !proposal.join(PARAMS).is_file() {
        return Err(Refused::Proposal);
    }
    let snapshot = dir.join(SNAPSHOT);
    if snapshot.exists() {
        fs::remove_dir_all(&snapshot)?;
    }
    fs::rename(&proposal, &snapshot)?;
    taji_persist::private_dir(&dir.join(STATE))?;
    Ok(copies(dir, SNAPSHOT)?)
}

/// The digests of `dir`'s `proposal/` copies, as [`commit`] binds them.
///
/// # Errors
/// Whatever the filesystem answered: no proposal included.
pub fn proposed_digests(dir: &Path) -> io::Result<(Option<String>, String)> {
    copies(dir, PROPOSAL)
}

/// `dir`'s `under/` copies hashed: the program's, where there is one, and
/// the parameters'.
fn copies(dir: &Path, under: &str) -> io::Result<(Option<String>, String)> {
    let at = dir.join(under);
    let program = at.join(PROGRAM);
    let program = if program.is_file() {
        Some(digest_of(&program)?)
    } else {
        None
    };
    Ok((program, digest_of(&at.join(PARAMS))?))
}

/// `row`'s proposal armed: its copies moved to `snapshot/`, their digests
/// bound into `row`, the row signed, written and named in the index. A key
/// already armed is armed again and keeps its holds and conditions. A row
/// naming its `params_digest` names the copies it was consented on: copies
/// hashing otherwise, before the move or after it, arm nothing. Not by hand:
/// [`commit_by`].
///
/// # Errors
/// [`commit_by`]'s.
pub fn commit(state_dir: &Path, vault: Option<&UnlockedVault>, row: Row) -> Result<Row, Refused> {
    commit_by(state_dir, vault, row, ArmBy::Plain)
}

/// [`commit`] by `by`: an arm by hand alone lifts the key's `approvals_on`
/// and `live_grant`, and any other of a key holding either arms nothing.
/// Your agent arms no key it disarmed while you held it; your own arm of
/// one, your approval of your agent's among them, clears that.
///
/// # Errors
/// [`admits`]'s; else the vault's or the filesystem's.
pub fn commit_by(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    row: Row,
    by: ArmBy,
) -> Result<Row, Refused> {
    let (vault, mut index, key) = admitted(state_dir, vault, &row, by)?;
    let source = key.source();
    let dir = key.dir(state_dir);
    let consented = (!row.params_digest.is_empty())
        .then(|| (row.program_digest.clone(), row.params_digest.clone()));
    let (program_digest, params_digest) = arm(&dir)?;
    // A write between the hash above and the move: what moved is not what was consented.
    if consented
        .is_some_and(|consented| consented != (program_digest.clone(), params_digest.clone()))
    {
        return Err(Refused::Consent);
    }
    let mut row = Row {
        key: source.clone(),
        program_digest,
        params_digest,
        mac: String::new(),
        ..row
    };
    row.mac = vault.mac(MAC_LABEL, &row.signed().map_err(io::Error::other)?)?;
    let body = serde_json::to_vec_pretty(&row).map_err(io::Error::other)?;
    // Written before the index names it: a failure between leaves no row current.
    taji_persist::write_owner_only(&dir.join(ROW), &body)?;
    if by != ArmBy::Agent {
        index.halted.remove(&source);
    }
    let entry = index.rows.entry(source).or_default();
    entry.mac.clone_from(&row.mac);
    if by.is_hand() {
        entry.kernel.retain(|why| !BY_HAND.contains(why));
    }
    index.write(vault)?;
    Ok(row)
}

/// Whether [`commit_by`] would arm `row` by `by` now, nothing written: what
/// your agent's ask is measured against before it parks for your approval.
///
/// # Errors
/// [`Refused::Unsealed`] or [`Refused::Locked`] without an open vault,
/// [`Refused::Full`] for a new key past [`MAX_ROWS`], [`Refused::Hand`],
/// [`Refused::Halted`], [`Refused::BadAsk`], [`Refused::Proposal`],
/// [`Refused::Consent`]; else the vault's.
pub fn admits(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    row: &Row,
    by: ArmBy,
) -> Result<(), Refused> {
    admitted(state_dir, vault, row, by).map(|_| ())
}

/// [`admits`], and the open vault, its index and `row`'s key it read.
fn admitted<'v>(
    state_dir: &Path,
    vault: Option<&'v UnlockedVault>,
    row: &Row,
    by: ArmBy,
) -> Result<(&'v UnlockedVault, Index, Key), Refused> {
    let key = Key::new(&row.desk, &row.plugin, &row.name)?;
    let Some(vault) = vault.filter(|vault| !vault.is_locked()) else {
        return Err(closed(state_dir));
    };
    let index = Index::read(vault)?;
    let source = key.source();
    if !index.rows.contains_key(&source) && index.rows.len() >= MAX_ROWS {
        return Err(Refused::Full);
    }
    if !by.is_hand()
        && (index.rows.get(&source))
            .is_some_and(|e| BY_HAND.iter().any(|why| e.kernel.contains(why)))
    {
        return Err(Refused::Hand);
    }
    if let (ArmBy::Agent, Some(reason)) = (by, index.halted.get(&source)) {
        return Err(Refused::Halted(reason.clone()));
    }
    let dir = key.dir(state_dir);
    if !row.params_digest.is_empty()
        && copies(&dir, PROPOSAL).ok()
            != Some((row.program_digest.clone(), row.params_digest.clone()))
    {
        return Err(if dir.join(PROPOSAL).join(PARAMS).is_file() {
            Refused::Consent
        } else {
            Refused::Proposal
        });
    }
    Ok((vault, index, key))
}

/// The conditions only an arm on the by-hand sheet token lifts.
const BY_HAND: [KernelWhy; 2] = [KernelWhy::ApprovalsOn, KernelWhy::LiveGrant];

/// `key` disarmed: out of the index with its holds and conditions, then its
/// `row.json` and `snapshot/` removed. Its `state/` stays. `halted`, your
/// hold's reason where your agent disarmed it while you held it, stays in
/// the index under the key until you arm it again.
///
/// # Errors
/// The vault's, nothing removed; else the filesystem's.
pub fn disarm(
    state_dir: &Path,
    vault: &UnlockedVault,
    key: &Key,
    halted: Option<&str>,
) -> Result<(), Refused> {
    let mut index = Index::read(vault)?;
    let removed = index.rows.remove(&key.source()).is_some();
    if let Some(reason) = halted {
        index.halted.insert(key.source(), reason.to_owned());
    }
    if removed || halted.is_some() {
        index.write(vault)?;
    }
    unfiled(&key.dir(state_dir))
}

/// Plugin `id`'s rows disarmed, as [`disarm`] disarms each: out of the
/// index (every key it names of `id`, a row's file gone or not) with its
/// live grant, then each `row.json` and `snapshot/` removed; `state/` and
/// any proposal stay. With no vault on this device no row of it can be
/// armed, and its files go. Under a locked vault with no row of it on disk
/// its grant stays in the index until the unlock's load drops it, unless
/// the same artifact is installed again by then (a known gap).
///
/// # Errors
/// [`Refused::Locked`] where a row of `id` is on disk and the vault is
/// locked, nothing removed; the vault's, nothing removed; else the
/// filesystem's.
pub fn disarm_plugin(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    id: &str,
) -> Result<(), Refused> {
    let keys: Vec<Key> = (row_files(state_dir).into_iter())
        .map(|(key, _)| key)
        .filter(|key| key.plugin == id)
        .collect();
    match vault.filter(|vault| !vault.is_locked()) {
        Some(vault) => {
            let mut index = Index::read(vault)?;
            let before = index.rows.len();
            (index.rows).retain(|key, _| Key::parse(key).is_none_or(|key| key.plugin != id));
            let ungranted = index.live.remove(id).is_some();
            if index.rows.len() != before || ungranted {
                index.write(vault)?;
            }
        }
        None if keys.is_empty() => return Ok(()),
        None if sealed(state_dir) => return Err(Refused::Locked),
        None => {}
    }
    for key in keys {
        unfiled(&key.dir(state_dir))?;
    }
    Ok(())
}

/// Desk `desk`'s strategies gone with it: every key of it out of the index
/// where `vault` is open (a locked one's are pruned at the unlock,
/// [`Index::prune`]), then `<state>/strategies/<desk>/` removed whole, each
/// row's proposal, snapshot and `state/` with it, so a later desk of the
/// same id inherits nothing.
///
/// # Errors
/// [`Refused::BadAsk`] for no desk id; else the vault's or the
/// filesystem's, the directory removed where it could be.
pub fn remove_desk(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    desk: &str,
) -> Result<(), Refused> {
    if !valid_name(desk) {
        return Err(Refused::BadAsk);
    }
    let indexed = vault.filter(|vault| !vault.is_locked()).map(|vault| {
        let mut index = Index::read(vault)?;
        let before = index.rows.len();
        (index.rows).retain(|key, _| Key::parse(key).is_none_or(|key| key.desk != desk));
        if index.rows.len() == before {
            return Ok(());
        }
        index.write(vault)
    });
    match fs::remove_dir_all(state_dir.join(DIR).join(desk)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    indexed.unwrap_or(Ok(()))
}

/// `dir`'s `row.json` and `snapshot/` removed.
fn unfiled(dir: &Path) -> Result<(), Refused> {
    match fs::remove_file(dir.join(ROW)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let snapshot = dir.join(SNAPSHOT);
    if snapshot.exists() {
        fs::remove_dir_all(snapshot)?;
    }
    Ok(())
}

/// A bundled or dev plugin's digest: sha256 over every file of its package
/// directory in sorted path order, each path and its bytes, so a change to
/// any of them is an update.
///
/// # Errors
/// Whatever the filesystem answered.
pub fn package_digest(dir: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    walk(dir, "", &mut files)?;
    files.sort();
    let mut hash = Sha256::new();
    for (path, at) in files {
        // A link is hashed as where it points, never followed.
        let (kind, bytes) = if fs::symlink_metadata(&at)?.file_type().is_symlink() {
            let link = fs::read_link(&at)?;
            (b'l', link.to_string_lossy().as_bytes().to_vec())
        } else {
            (b'f', fs::read(&at)?)
        };
        hash.update((path.len() as u64).to_le_bytes());
        hash.update(path.as_bytes());
        hash.update([kind]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    Ok(hex(&hash.finalize()))
}

/// Every file and link under `dir`, each with its path from the package root.
fn walk(dir: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            walk(&entry.path(), &format!("{path}/"), files)?;
        } else {
            files.push((path, entry.path()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PASSWORD: &[u8] = b"a throwaway test vault";

    fn minted(state: &Path) -> UnlockedVault {
        VaultHandle::open(state)
            .and_then(|handle| handle.unlock(&SecretBytes::from_slice(PASSWORD)))
            .expect("a vault minted for the test")
    }

    fn key() -> Key {
        Key::new("desk", "echo", "scheduled_buy").expect("a valid key")
    }

    fn plugin() -> Plugin {
        Plugin {
            digest: "a".repeat(64),
            version: "1.0.0".into(),
            publisher: "Acme".into(),
            off: false,
            down: false,
        }
    }

    fn now_is(plugin: Plugin) -> impl Fn(&str) -> Option<Plugin> {
        move |id| (id == "echo").then(|| plugin.clone())
    }

    /// A row on the sim account; `Side::Live` marks it live for the test
    /// alone (S-h), on no venue.
    fn row(key: &Key, side: Side) -> Row {
        let plugin = plugin();
        Row {
            key: key.source(),
            desk: key.desk.clone(),
            plugin: key.plugin.clone(),
            plugin_digest: plugin.digest,
            plugin_version: plugin.version,
            name: key.name.clone(),
            account: "sim".into(),
            side,
            by_hand: side == Side::Live,
            runner: Runner::Child,
            gate: SourceConfig {
                kill: false,
                expires: Some(taji_types::clock::now() + jiff::SignedDuration::from_hours(24)),
                max_intents_per_minute: 6,
                notional_cap: Decimal::new(1_000, 0),
                allow: vec!["sim/equity".into()],
                position_limits: [("sim/SPY".to_string(), Decimal::TEN)].into(),
                capped_only: true,
                hours: None,
                max_contracts: Decimal::ONE,
                max_future_contracts: Decimal::ONE,
                max_ref_price_age_ms: 5_000,
            },
            capital_usd: Decimal::new(500, 0),
            reads: vec![DataProduct::Bars],
            orders: Declared {
                classes: [InstrumentClass::Equity].into(),
                kinds: [OrderWord::Limit].into(),
                reprice: true,
            },
            program_digest: None,
            params_digest: String::new(),
            armed_at: taji_types::clock::now(),
            mac: String::new(),
        }
    }

    /// `key`'s proposal, its program copied from a plugin package beside the state.
    fn proposed(state: &Path, key: &Key) -> Measured {
        let package = state.join("package").join(&key.plugin);
        fs::create_dir_all(package.join("code")).expect("a package");
        let program = package.join("code").join("run");
        fs::write(&program, b"#!/bin/sh\necho buy\n").expect("a program");
        propose(&key.dir(state), Some(&program), &json!({"at": "10:00"})).expect("proposed")
    }

    /// `key` proposed and armed on `side`, its files at their modes.
    fn armed(state: &Path, vault: &UnlockedVault, key: &Key, side: Side) -> Row {
        let measured = proposed(state, key);
        let row = commit(state, Some(vault), row(key, side)).expect("armed");
        assert_eq!(row.program_digest, measured.program_digest);
        assert_eq!(row.params_digest, measured.params_digest);
        let dir = key.dir(state);
        assert!(!dir.join(PROPOSAL).exists());
        assert!(dir.join(STATE).is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: PathBuf| fs::metadata(p).expect("there").permissions().mode() & 0o777;
            assert_eq!(mode(state.join(DIR)), 0o700);
            assert_eq!(mode(dir.clone()), 0o700);
            assert_eq!(mode(dir.join(STATE)), 0o700);
            assert_eq!(mode(dir.join(ROW)), 0o600);
            assert_eq!(mode(dir.join(SNAPSHOT).join(PARAMS)), 0o600);
            assert_eq!(mode(dir.join(SNAPSHOT).join(PROGRAM)), 0o700);
        }
        row
    }

    fn one(state: &Path, vault: Option<&UnlockedVault>, now: Plugin, key: &Key) -> Loaded {
        let loaded = load(state, vault, &now_is(now));
        let mut of = loaded.into_iter().filter(|l| l.key == *key);
        let one = of.next().expect("the key's row loads");
        assert!(of.next().is_none());
        one
    }

    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).expect("a copy");
        for entry in fs::read_dir(from).expect("a dir") {
            let entry = entry.expect("an entry");
            let target = to.join(entry.file_name());
            if entry.file_type().expect("a type").is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).expect("copied");
            }
        }
    }

    #[test]
    fn an_edited_armed_row_loads_disarmed() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        armed(state.path(), &vault, &key, Side::Sim);
        let held = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(held.verified, Verified::Armed);

        let path = key.dir(state.path()).join(ROW);
        let mut edited: Value =
            serde_json::from_slice(&fs::read(&path).expect("a row")).expect("json");
        edited["gate"]["notional_cap"] = json!("1000000");
        fs::write(&path, serde_json::to_vec(&edited).expect("json")).expect("edited");

        let loaded = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(loaded.verified, Verified::Disarmed(FAILED));
        assert!(loaded.holds.is_empty());
    }

    #[test]
    fn a_locked_vault_holds_a_live_row() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        let row = armed(state.path(), &vault, &key, Side::Live);
        assert!(row.by_hand);
        vault.lock();

        let locked = BTreeSet::from([KernelWhy::VaultLocked]);
        for vault in [Some(&vault), None] {
            let loaded = one(state.path(), vault, plugin(), &key);
            assert_eq!(loaded.verified, Verified::Held(locked.clone()));
        }
        let unlocked = minted(state.path());
        let loaded = one(state.path(), Some(&unlocked), plugin(), &key);
        assert_eq!(loaded.verified, Verified::Armed);
    }

    #[test]
    fn an_added_row_file_arms_nothing() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        let signed = armed(state.path(), &vault, &key, Side::Sim);
        let other = Key::new("desk", "echo", "other").expect("a valid key");
        let at = other.dir(state.path());
        fs::create_dir_all(&at).expect("a dir");

        // Another key's signed row, copied whole.
        fs::copy(key.dir(state.path()).join(ROW), at.join(ROW)).expect("copied");
        let copied = one(state.path(), Some(&vault), plugin(), &other);
        assert_eq!(copied.verified, Verified::Disarmed(FAILED));

        // Renamed to this key, its MAC the other's or none.
        for mac in [signed.mac.clone(), String::new()] {
            let forged = Row {
                key: other.source(),
                name: other.name.clone(),
                mac,
                ..signed.clone()
            };
            fs::write(at.join(ROW), serde_json::to_vec(&forged).expect("json")).expect("written");
            let loaded = one(state.path(), Some(&vault), plugin(), &other);
            assert_eq!(loaded.verified, Verified::Disarmed(FAILED));
        }
        let armed = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(armed.verified, Verified::Armed);
    }

    /// A row naming the copies it was consented on arms only those: a
    /// proposal written again between the form and the move arms nothing.
    #[test]
    fn copies_not_as_consented_arm_nothing() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        proposed(state.path(), &key);
        let dir = key.dir(state.path());
        let (program, params) = proposed_digests(&dir).expect("its digests");
        let mut consented = row(&key, Side::Sim);
        (consented.program_digest, consented.params_digest) = (program, params);
        propose(&dir, None, &json!({"qty": 2})).expect("proposed again");
        let refused = commit(state.path(), Some(&vault), consented.clone());
        assert!(matches!(refused, Err(Refused::Consent)), "{refused:?}");
        assert!(!dir.join(ROW).exists() && !dir.join(SNAPSHOT).exists());
        assert!(dir.join(PROPOSAL).join(PARAMS).exists());

        let (program, params) = proposed_digests(&dir).expect("its digests");
        (consented.program_digest, consented.params_digest) = (program, params);
        commit(state.path(), Some(&vault), consented).expect("armed");
        assert!(dir.join(ROW).exists());
    }

    #[test]
    fn an_unsealed_vault_arms_nothing() {
        let state = tempfile::tempdir().expect("a state dir");
        let key = key();
        proposed(state.path(), &key);
        let refused = commit(state.path(), None, row(&key, Side::Sim));
        assert!(matches!(refused, Err(Refused::Unsealed)), "{refused:?}");
        let dir = key.dir(state.path());
        assert!(!dir.join(ROW).exists());
        assert!(!dir.join(SNAPSHOT).exists());
        assert!(dir.join(PROPOSAL).join(PARAMS).exists());

        // A row file written by hand, with no vault to sign it.
        fs::write(
            dir.join(ROW),
            serde_json::to_vec(&row(&key, Side::Sim)).expect("json"),
        )
        .expect("written");
        let loaded = one(state.path(), None, plugin(), &key);
        assert_eq!(loaded.verified, Verified::Disarmed(FAILED));

        // Sealed, but locked: still nothing.
        minted(state.path()).lock();
        let refused = commit(state.path(), None, row(&key, Side::Sim));
        assert!(matches!(refused, Err(Refused::Locked)), "{refused:?}");
    }

    /// An index written before the live grant reads as it was, its rows
    /// verify, and one with no grant is written back byte for byte.
    #[test]
    fn an_index_written_before_the_grant_reads_and_its_rows_verify() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        armed(state.path(), &vault, &key, Side::Sim);
        let index = Index::read(&vault).expect("the index");
        let mac = index.rows[&key.source()].mac.clone();
        let old = format!(r#"{{"rows":{{"{}":{{"mac":"{mac}"}}}}}}"#, key.source());
        vault
            .store(&record(), &SecretBytes::new(old.clone().into_bytes()))
            .expect("stored");
        let read = Index::read(&vault).expect("an old index reads");
        assert!(read.live.is_empty());
        assert_eq!(serde_json::to_string(&read).expect("JSON"), old);
        let loaded = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(loaded.verified, Verified::Armed);
    }

    #[test]
    fn a_plugin_update_holds_its_rows() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        armed(state.path(), &vault, &key, Side::Sim);
        let changed = BTreeSet::from([KernelWhy::PluginChanged]);

        let rebuilt = Plugin {
            digest: "b".repeat(64),
            ..plugin()
        };
        let bumped = Plugin {
            version: "1.0.1".into(),
            ..plugin()
        };
        for now in [rebuilt, bumped] {
            let loaded = one(state.path(), Some(&vault), now, &key);
            assert_eq!(loaded.verified, Verified::Held(changed.clone()));
        }
        let gone = load(state.path(), Some(&vault), &|_| None);
        assert_eq!(gone[0].verified, Verified::Held(changed));
        let same = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(same.verified, Verified::Armed);
    }

    #[test]
    fn a_restored_disarmed_row_arms_nothing() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        armed(state.path(), &vault, &key, Side::Sim);
        let dir = key.dir(state.path());
        let kept = state.path().join("kept");
        copy_tree(&dir, &kept);

        disarm(state.path(), &vault, &key, None).expect("disarmed");
        assert!(!dir.join(ROW).exists() && !dir.join(SNAPSHOT).exists());
        assert!(dir.join(STATE).is_dir());
        assert!(load(state.path(), Some(&vault), &now_is(plugin())).is_empty());
        assert!(
            !Index::read(&vault)
                .expect("an index")
                .rows
                .contains_key(&key.source())
        );

        copy_tree(&kept, &dir);
        let restored = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(restored.verified, Verified::Disarmed(FAILED));
    }

    #[test]
    fn a_restored_row_signed_before_a_halt_stays_held() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let key = key();
        armed(state.path(), &vault, &key, Side::Sim);
        let dir = key.dir(state.path());
        let kept = state.path().join("kept");
        copy_tree(&dir, &kept);

        let mut index = Index::read(&vault).expect("an index");
        assert!(index.hold(&key.source(), Holder::Person, "stop"));
        index.write(&vault).expect("written");

        copy_tree(&kept, &dir);
        let restored = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(
            restored.holds,
            BTreeMap::from([(Holder::Person, "stop".to_string())])
        );

        // A re-arm signs anew: the copy from before it is no longer current.
        proposed(state.path(), &key);
        let again = commit(state.path(), Some(&vault), row(&key, Side::Sim)).expect("armed again");
        let rearmed = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(
            rearmed.holds.get(&Holder::Person).map(String::as_str),
            Some("stop")
        );
        assert_ne!(again.mac, restored.row.expect("a row").mac);
        copy_tree(&kept, &dir);
        let restored = one(state.path(), Some(&vault), plugin(), &key);
        assert_eq!(restored.verified, Verified::Disarmed(FAILED));
    }

    #[test]
    fn a_dev_plugins_digest_covers_every_file_of_its_package() {
        let package = tempfile::tempdir().expect("a package");
        let at = |p: &str| package.path().join(p);
        fs::create_dir_all(at("code/lib")).expect("dirs");
        fs::write(at("taji-plugin.toml"), b"id = \"echo\"\n").expect("a manifest");
        fs::write(at("code/run"), b"#!/bin/sh\n").expect("a program");
        fs::write(at("code/lib/a.py"), b"x = 1\n").expect("a module");
        let digest = || package_digest(package.path()).expect("a digest");
        let first = digest();
        assert_eq!(first.len(), 64);
        assert_eq!(digest(), first);

        fs::write(at("code/lib/a.py"), b"x = 2\n").expect("edited");
        assert_ne!(digest(), first, "a nested file's bytes");
        fs::write(at("code/lib/a.py"), b"x = 1\n").expect("put back");
        assert_eq!(digest(), first);

        fs::write(at("code/lib/b.py"), b"").expect("added");
        assert_ne!(digest(), first, "an added file, empty");
        fs::remove_file(at("code/lib/b.py")).expect("removed");
        assert_eq!(digest(), first);

        fs::rename(at("code/lib/a.py"), at("code/lib/c.py")).expect("renamed");
        assert_ne!(digest(), first, "a renamed file");
    }

    #[test]
    fn the_index_fits_one_record_at_its_cap() {
        let state = tempfile::tempdir().expect("a state dir");
        let vault = minted(state.path());
        let longest = |i: usize| {
            Key::new(
                &format!("{i:0>64}"),
                &"p".repeat(64),
                &format!("n{}", "x".repeat(31)),
            )
            .expect("a key at its longest")
        };
        let reason = "é".repeat(200);
        let mut index = Index::default();
        for i in 0..MAX_ROWS {
            let key = longest(i).source();
            let mac = vault.mac(MAC_LABEL, key.as_bytes()).expect("a mac");
            index.rows.insert(
                key.clone(),
                Entry {
                    mac,
                    holds: BTreeMap::new(),
                    kernel: [KernelWhy::Crashed, KernelWhy::PluginOff].into(),
                },
            );
            for holder in [
                Holder::Person,
                Holder::Agent,
                Holder::Source,
                Holder::Kernel,
            ] {
                assert!(index.hold(&key, holder, &reason));
            }
        }
        let cut = &index.rows[&longest(0).source()].holds[&Holder::Person];
        assert!(cut.len() <= REASON_BYTES && reason.starts_with(cut.as_str()));
        index
            .write(&vault)
            .expect("the index at its cap fits one record");
        assert_eq!(Index::read(&vault).expect("read back"), index);

        let one_more = Key::new("desk", "echo", "one_more").expect("a valid key");
        proposed(state.path(), &one_more);
        let refused = commit(state.path(), Some(&vault), row(&one_more, Side::Sim));
        assert!(matches!(refused, Err(Refused::Full)), "{refused:?}");
        assert!(one_more.dir(state.path()).join(PROPOSAL).exists());
        assert!(!one_more.dir(state.path()).join(SNAPSHOT).exists());
    }
}
