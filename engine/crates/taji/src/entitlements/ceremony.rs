//! The link ceremonies' host half: a pasted pair checked by its venue's
//! `Auth` on a candidate login, the secret's at-rest storage and the
//! non-secret presence marker.
//!
//! **Secret storage = the device-local vault.** The credential is
//! stored/read/deleted on `taji-secrets` — a random per-vault DEK
//! AEAD-sealed record, the DEK wrapped by the minted vault password and nothing else. Each op
//! reads through the session's open vault (`vault::session`). Every vault *write* runs
//! on the main thread: the Connect store rides back to the token-gated
//! `LinkCeremonyResult` commit (`store_venue_credential`, `kernel.rs`) and the Disconnect
//! delete is already synchronous there, so no spawned check can resurrect a deleted secret.
//! Only Re-detect's read runs off-session (read-only).
//!
//! **The secret's lifecycle.** [`Credentials`] is the ONLY place the
//! pasted key+secret lives; its `Debug` impl is hand-written and prints
//! `Credentials(<redacted>)`, and the type derives no `Serialize`. A venue's
//! check sees a login holding markers, never the pair.

use crate::wire::Code;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use taji_plugin::vendor::{Auth, Candidate, LinkMethod, LinkVerdict};
use taji_secrets::{SecretBytes, UnlockedVault, VaultHandle};
use taji_types::Venue;

use super::PlanTier;

// ── Credentials ──────────────────────────────────────────────────────────

/// The pasted (or vault-read) key+secret pair. NEVER `Serialize`,
/// NEVER a derived `Debug` — see the module doc's secret-lifecycle paragraph. Not `Clone`:
/// every call site that needs the value takes it by reference or moves it
/// exactly once (into the spawned ceremony task, `kernel.rs`).
pub struct Credentials {
    key: String,
    secret: String,
}

impl Credentials {
    /// `kernel.rs` is the one place a pasted key+secret is born; the fields
    /// stay private, so nothing outside this module reads them back.
    pub fn new(key: String, secret: String) -> Self {
        Self { key, secret }
    }
}

/// Manual, redacted `Debug` (a derived
/// `Debug` would print both fields verbatim; `UserEvent` derives `Debug`,
/// so ANY value that flows near that enum must be
/// safe to format by construction, not by reviewer discipline).
impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credentials(<redacted>)")
    }
}

#[cfg(test)]
impl Credentials {
    /// Test-only accessor — production code never calls this (there is no
    /// legitimate reason to read the fields back out except to verify the
    /// JSON round-trip / the redacted `Debug`).
    fn expose_for_test(&self) -> (&str, &str) {
        (&self.key, &self.secret)
    }
}

// ── LinkError ────────────────────────────────────────────────────────────

/// Every variant is a bare tag — no payload from the failed call is ever
/// captured, so a `{e}`/`{e:?}` of a `LinkError` can never echo the vault's
/// internals or a stray credential fragment. `taji_secrets::VaultError` is itself payload-free,
/// but we still collapse it to a bare tag rather than propagate it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(in crate::entitlements) enum LinkError {
    #[error("writing the credential to the secure vault failed")]
    StorageWrite,
}

// ── Vault storage (the secret) ──

fn credentials_to_json(creds: &Credentials) -> String {
    serde_json::json!({ "key": creds.key, "secret": creds.secret }).to_string()
}

fn credentials_from_json(payload: &str) -> Option<Credentials> {
    let value: Value = serde_json::from_str(payload).ok()?;
    let key = value.get("key").and_then(Value::as_str)?;
    let secret = value.get("secret").and_then(Value::as_str)?;
    Some(Credentials::new(key.to_string(), secret.to_string()))
}

/// The vault record key: the venue's own wire word, which is a compile-time-
/// valid provider id (`[a-z0-9_-]`, ≤64), so this never fails in practice; a
/// bare [`LinkError`] on the impossible branch keeps the error surface
/// payload-free without an `unwrap`/`expect`.
fn provider_id(venue: Venue) -> Result<taji_secrets::ProviderId, LinkError> {
    taji_secrets::ProviderId::new(venue.wire()).map_err(|_| LinkError::StorageWrite)
}

/// The record a pasted pair is sealed under: [`taji_trading::config::key_record`]'s,
/// the same record every read in that env takes.
fn record_id(venue: Venue, env: taji_trading::Env) -> Result<taji_secrets::ProviderId, LinkError> {
    taji_trading::config::key_record(env, venue)
        .and_then(|record| taji_secrets::ProviderId::new(record).ok())
        .ok_or(LinkError::StorageWrite)
}

// Every error path below collapses to a bare [`LinkError`] variant — the
// underlying `taji_secrets::VaultError` (already payload-free) is
// still never formatted into ours. Each op reads through the session's open vault. `_at` cores
// take an explicit vault so unit tests seal one in a `tempfile::tempdir()`; the
// public wrappers use the session's.

fn store_credentials_vault_at(
    vault: &UnlockedVault,
    venue: Venue,
    env: taji_trading::Env,
    creds: &Credentials,
) -> Result<(), LinkError> {
    let secret = SecretBytes::new(credentials_to_json(creds).into_bytes());
    vault
        .store(&record_id(venue, env)?, &secret)
        .map_err(|_| LinkError::StorageWrite)
}

// Public wrappers (production): this session's open vault, so a locked vault
// refuses the op instead of opening one.
fn store_credentials_vault(
    venue: Venue,
    env: taji_trading::Env,
    creds: &Credentials,
) -> Result<(), LinkError> {
    let vault = super::vault::session().ok_or(LinkError::StorageWrite)?;
    store_credentials_vault_at(&vault, venue, env, creds)
}

/// The pair sealed under the first of `venue`'s declared records that holds
/// one, with that record's env, through this session's vault; `None` where
/// none is sealed. Only a user-initiated ceremony (Re-detect) reads it, never
/// boot.
#[must_use]
pub fn read_sealed_pair(venue: Venue) -> Option<(taji_trading::Env, Credentials)> {
    let vault = super::vault::session()?;
    sealed_pair_at(&super::vault::dir(), venue, &vault)
}

fn sealed_pair_at(
    state_dir: &Path,
    venue: Venue,
    vault: &UnlockedVault,
) -> Option<(taji_trading::Env, Credentials)> {
    (taji_trading::venues::facts(venue).records.iter()).find_map(|(env, _)| {
        let sealed = read_sealed_at(state_dir, venue, *env, vault)?;
        Some((*env, credentials_from_json(&sealed)?))
    })
}

// ── Presence marker (non-secret, plain-stat) ──

const MARKER_SUBDIR: &str = "sources";

/// The app-wide state root, re-exported at the path this module already
/// calls it by.
pub(in crate::entitlements) use taji_persist::state_dir;

/// `<state_dir>/sources/<venue>.json` — one marker per venue, named by the
/// venue's own wire word.
fn marker_path_at(state_dir: &Path, venue: Venue) -> PathBuf {
    state_dir
        .join(MARKER_SUBDIR)
        .join(format!("{}.json", venue.wire()))
}

pub(in crate::entitlements) fn tier_wire(tier: PlanTier) -> Option<&'static str> {
    match tier {
        PlanTier::Basic => Some("basic"),
        PlanTier::AlgoTraderPlus => Some("atp"),
        PlanTier::Undetected => None,
    }
}

fn tier_from_wire(wire: Option<&str>) -> Option<PlanTier> {
    match wire {
        Some("basic") => Some(PlanTier::Basic),
        Some("atp") => Some(PlanTier::AlgoTraderPlus),
        _ => None,
    }
}

/// Testable core — takes an explicit path so unit tests write into a
/// `tempfile::tempdir()` instead of the real state dir (the
/// testable-core-takes-an-explicit-path pattern used across the entitlements
/// modules).
pub(in crate::entitlements) fn write_marker_at(
    path: &Path,
    tier: Option<PlanTier>,
    as_of: Option<&str>,
    method: LinkMethod,
    refresh_by_utc: Option<i64>,
) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let marker = serde_json::json!({
        "linked": true,
        "tier": tier.and_then(tier_wire),
        "asOf": as_of,
        "method": method.wire(),
        "refreshByUtc": refresh_by_utc,
    });
    std::fs::write(path, marker.to_string())
}

/// The marker under an explicit state dir — what the `link` node reads the
/// last detection's tier off: `linked:true` + the detected tier/as-of, or
/// `None` if the marker is absent, unreadable, or malformed — fails soft
/// (never panics on a foreign or corrupt file at this path).
pub(in crate::entitlements) fn marker_at(state_dir: &Path, venue: Venue) -> Option<MarkerState> {
    let text = std::fs::read_to_string(marker_path_at(state_dir, venue)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    if value.get("linked").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    Some(MarkerState {
        tier: tier_from_wire(value.get("tier").and_then(Value::as_str)),
        as_of: value
            .get("asOf")
            .and_then(Value::as_str)
            .map(str::to_string),
        // A marker written before the sign-in ceremony existed carries no
        // method, and a key pair is what it was.
        method: LinkMethod::from_wire(value.get("method").and_then(Value::as_str)),
        refresh_by_utc: value.get("refreshByUtc").and_then(Value::as_i64),
    })
}

/// The marker's decoded contents (the "as-of stamp of the last
/// successful detection if any"). It names no account: the venue's number is
/// sealed in the vault, and a row keeps only its tail.
pub struct MarkerState {
    pub tier: Option<PlanTier>,
    pub as_of: Option<String>,
    /// How the venue was linked — a pasted key pair, or a sign-in.
    pub method: LinkMethod,
    /// When the sign-in's refresh token dies, Unix seconds, where the venue
    /// bounds it (a fixed number of days from the code exchange).
    pub refresh_by_utc: Option<i64>,
}

/// Persist a link's marker — the ONE marker writer on the ceremony success
/// path. Called from the main-thread, token-gated `LinkCeremonyResult` commit
/// (`kernel.rs`), NEVER from a spawned ceremony task: keeping the write on the
/// single main thread serializes it with [`disconnect_ceremony`], and gates it
/// behind the staleness token — a superseded-or-disconnected ceremony's result
/// is dropped before it reaches this call, so a stale in-flight probe cannot
/// resurrect the marker after a Disconnect already removed it. The method is the venue's declared one, a key
/// pair where it declares none. Stateless-aware; non-fatal on failure (the caller
/// logs — only cross-boot persistence degrades).
pub fn persist_link(
    venue: Venue,
    tier: Option<PlanTier>,
    as_of: &str,
    refresh_by_utc: Option<i64>,
) -> io::Result<()> {
    if taji_persist::stateless() {
        return Ok(());
    }
    persist_link_at(&state_dir(), venue, tier, as_of, refresh_by_utc)
}

/// [`persist_link`] under an explicit state dir.
pub(in crate::entitlements) fn persist_link_at(
    state_dir: &Path,
    venue: Venue,
    tier: Option<PlanTier>,
    as_of: &str,
    refresh_by_utc: Option<i64>,
) -> io::Result<()> {
    let method =
        (taji_trading::venues::facts(venue).link).map_or(LinkMethod::Key, |link| link.method);
    write_marker_at(
        &marker_path_at(state_dir, venue),
        tier,
        Some(as_of),
        method,
        refresh_by_utc,
    )
}

/// The venue this device holds a marker for, or `None`. The promptless answer
/// to "which venue is linked" for a venue whose arm did not come up — a
/// sign-in links before any arm reaches it.
#[must_use]
pub fn linked_venue() -> Option<Venue> {
    linked_venue_at(&state_dir())
}

fn linked_venue_at(state_dir: &Path) -> Option<Venue> {
    (super::link::venues().into_iter()).find(|venue| marker_path_at(state_dir, *venue).exists())
}

// ── Ceremony orchestrators ───────────────────────────────────────────────

fn today_rfc3339_date() -> String {
    chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
        .format("%Y-%m-%d")
        .to_string()
}

/// The date a marker stamps, for the ceremonies that run outside this module.
#[must_use]
pub fn today() -> String {
    today_rfc3339_date()
}

/// What a ceremony hands the main-thread commit. Re-exported from [`super`].
#[derive(Debug, Clone)]
pub enum CeremonyOutcome {
    /// A venue accepted the link, or its re-detect.
    Linked(Linked),
    /// A process plugin's `[sign_in]` landed: the record the main thread
    /// seals under its id.
    PluginLinked {
        provider: taji_brokerage::ProviderId,
        record: Arc<taji_secrets::oauth::OAuthRecord>,
    },
    /// The venue refused the login, in its own words. Nothing was written.
    Denied(String),
    /// The link did not land, in one word of the link's vocabulary
    /// (`invalid_key`, `unreachable`, `timeout`, ...). Nothing was written.
    Failed(Code),
}

/// A link a venue accepted, as the main-thread commit writes it.
#[derive(Debug, Clone)]
pub struct Linked {
    pub venue: Venue,
    /// The env whose record `seal` is sealed under.
    pub env: taji_trading::Env,
    pub as_of: String,
    /// What the main thread seals; `None`: a re-detect, the sealed
    /// record unchanged.
    pub seal: Option<Seal>,
    /// Every account the venue listed — its number, whether it is funded, and
    /// the kind the venue calls it: one row each. Empty on a re-detect.
    pub accounts: Vec<(String, bool, String)>,
    pub tier: Option<PlanTier>,
    /// When the refresh token dies, where the venue bounds it.
    pub refresh_by_utc: Option<i64>,
    /// The check's login, held until the seal admits the same login, so what
    /// its listing rotated is kept.
    pub checked: Option<Arc<taji_trading::hub::Checked>>,
}

/// What a link seals, each `Arc` so the outcome clones as a refcount bump,
/// never a secret copy; each `Debug` is redacted.
#[derive(Debug, Clone)]
pub enum Seal {
    Pair(Arc<Credentials>),
    Login(Arc<LoginRecord>),
    Oauth(Arc<taji_secrets::oauth::OAuthRecord>),
}

/// The env a venue's one OAuth record is sealed under: paper where it
/// declares a paper record, else live.
#[must_use]
pub fn record_env(venue: Venue) -> taji_trading::Env {
    if taji_trading::config::key_record(taji_trading::Env::Paper, venue).is_some() {
        taji_trading::Env::Paper
    } else {
        taji_trading::Env::Live
    }
}

/// What a link is proving, built on the loop from the typed words or the
/// sealed record.
pub enum Proving {
    Pair(Credentials),
    /// A Gateway's typed `host:port` and client id, neither a secret; `None`:
    /// found on this machine.
    Gateway(Option<Credentials>),
    Login(LoginRecord),
    Tokens(super::oauth::Tokens),
}

impl Proving {
    /// A grant given as a pair, `key` the refresh token and `secret` the
    /// client id, issued now.
    #[must_use]
    pub fn grant_given(pair: Credentials) -> Self {
        Self::Tokens(super::oauth::Tokens {
            client_id: pair.secret,
            client_secret: String::new(),
            refresh_token: pair.key,
            access_token: String::new(),
            expires_at_unix: 0,
            issued_at_unix: taji_types::clock::now().as_second(),
            redirect_uri: String::new(),
        })
    }

    /// The login `self` is checked on, toward `hosts`: a pair, which never
    /// rotates, in a table of its own; a login or a sign-in, whose check may
    /// mint or rotate what the bind needs, in the kernel's table, held by the
    /// [`Checked`](taji_trading::hub::Checked) returned until the seal admits
    /// the same identity. A `Gateway` has none.
    fn login(
        &self,
        venue: Venue,
        env: taji_trading::Env,
        hosts: &[String],
    ) -> (
        Option<taji_brokerage::egress::Login>,
        Option<taji_trading::hub::Checked>,
    ) {
        use taji_trading::accounts::{kept_check, oauth_check, pair_check};
        match self {
            Self::Pair(creds) => (
                Some(pair_check(venue, env, &creds.key, &creds.secret, hosts)),
                None,
            ),
            Self::Gateway(_) => (None, None),
            Self::Login(record) => {
                let facts = taji_trading::venues::facts(venue);
                let Some(fields) = taji_trading::accounts::login_fields(venue, env, &record.0)
                else {
                    return (None, None);
                };
                let fields: Vec<(&str, &str)> = (fields.iter())
                    .map(|(name, value)| (*name, value.as_str()))
                    .collect();
                let reveal = facts.link.map_or(&[][..], |link| link.reveal);
                let (login, checked) =
                    kept_check(&super::vault::egress(), venue, &fields, hosts, reveal);
                (Some(login), Some(checked))
            }
            Self::Tokens(tokens) => {
                let access = Some(tokens.access_token.as_str()).filter(|a| !a.is_empty());
                let (login, checked) = oauth_check(
                    &super::vault::egress(),
                    venue,
                    &tokens.client_id,
                    &tokens.client_secret,
                    &tokens.refresh_token,
                    access,
                    hosts,
                );
                (Some(login), Some(checked))
            }
        }
    }

    fn candidate<'a>(
        &'a self,
        env: taji_trading::Env,
        login: Option<&'a taji_brokerage::egress::Login>,
        home: &'a Path,
    ) -> Candidate<'a> {
        Candidate {
            env,
            login,
            gateway: match self {
                Self::Gateway(typed) => typed.as_ref().map(|c| (c.key.as_str(), c.secret.as_str())),
                _ => None,
            },
            expires_at_unix: match self {
                Self::Tokens(tokens) => tokens.expires_at_unix,
                _ => 0,
            },
            home,
        }
    }
}

/// The one place a [`Candidate`] is built: `proving` admitted toward
/// `auth.hosts(env)`, `auth.check` on it, and what the main-thread commit
/// seals: the store and the marker run there, behind the staleness
/// token, so a cancelled check writes nothing.
pub async fn link(
    venue: Venue,
    env: taji_trading::Env,
    auth: Arc<dyn Auth>,
    proving: Proving,
) -> CeremonyOutcome {
    let home = taji_trading::hub::plugin_home(&state_dir(), venue.wire());
    link_at(venue, env, auth, proving, &home).await
}

/// [`link`] keeping what the venue keeps across runs under `home`.
pub(in crate::entitlements) async fn link_at(
    venue: Venue,
    env: taji_trading::Env,
    auth: Arc<dyn Auth>,
    proving: Proving,
    home: &Path,
) -> CeremonyOutcome {
    let (login, checked) = proving.login(venue, env, &auth.hosts(env));
    let verdict = auth
        .check(proving.candidate(env, login.as_ref(), home))
        .await;
    let accepted = match verdict {
        LinkVerdict::Accepted(accepted) => accepted,
        LinkVerdict::Refused(word) => return CeremonyOutcome::Failed(word.into()),
        LinkVerdict::Denied(reason) => return CeremonyOutcome::Denied(reason),
    };
    super::linking::stage("accounts listed");
    // A venue that bounds a sign-in's life signs in again on its callback.
    let lapses_s = taji_trading::venues::facts(venue)
        .link
        .and_then(|link| link.lapses_s);
    let refresh_by_utc = match (&proving, lapses_s) {
        (Proving::Tokens(tokens), Some(life)) => Some(tokens.issued_at_unix + life),
        _ => None,
    };
    let seal = match proving {
        Proving::Pair(creds) => Seal::Pair(Arc::new(creds)),
        // What the Gateway answered from, so boot binds that one.
        Proving::Gateway(_) => match accepted.found {
            Some((key, secret)) => Seal::Pair(Arc::new(Credentials::new(key, secret))),
            None => return CeremonyOutcome::Failed(Code::Gateway),
        },
        Proving::Login(record) => Seal::Login(Arc::new(record)),
        Proving::Tokens(tokens) => Seal::Oauth(Arc::new(taji_secrets::oauth::OAuthRecord {
            env: record_env(venue).wire().to_string(),
            client_id: tokens.client_id,
            client_secret: tokens.client_secret,
            refresh_token: tokens.refresh_token,
            access_token: tokens.access_token,
            expires_at_unix: tokens.expires_at_unix,
            account: accepted.named.unwrap_or_default(),
            redirect_uri: if lapses_s.is_some() {
                tokens.redirect_uri
            } else {
                String::new()
            },
            issued_at_unix: tokens.issued_at_unix,
        })),
    };
    CeremonyOutcome::Linked(Linked {
        venue,
        env,
        as_of: today_rfc3339_date(),
        seal: Some(seal),
        accounts: accepted.accounts,
        tier: tier_from_wire(accepted.tier),
        refresh_by_utc,
        checked: checked.map(Arc::new),
    })
}

/// [`link`] on a sealed credential: `auth.again` on the seated login, so what
/// it rotates is kept, and nothing to seal. A venue that re-detects nothing is
/// `method`.
pub async fn redetect(
    venue: Venue,
    env: taji_trading::Env,
    auth: Arc<dyn Auth>,
    proving: Proving,
) -> CeremonyOutcome {
    let (login, _checked) = proving.login(venue, env, &auth.hosts(env));
    let home = taji_trading::hub::plugin_home(&state_dir(), venue.wire());
    let again = auth
        .again(proving.candidate(env, login.as_ref(), &home))
        .await;
    let accepted = match again {
        Some(LinkVerdict::Accepted(accepted)) => accepted,
        Some(LinkVerdict::Refused(word)) => return CeremonyOutcome::Failed(word.into()),
        Some(LinkVerdict::Denied(reason)) => return CeremonyOutcome::Denied(reason),
        None => return CeremonyOutcome::Failed(Code::Method),
    };
    CeremonyOutcome::Linked(Linked {
        venue,
        env,
        as_of: today_rfc3339_date(),
        seal: None,
        accounts: Vec::new(),
        tier: tier_from_wire(accepted.tier),
        refresh_by_utc: None,
        checked: None,
    })
}

/// How long an unlink waits on a venue's revoke: the sign-in's request budget.
const REVOKE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Best effort at an unlink: `auth.revoke` on the sealed sign-in's login,
/// bounded. What it answers changes nothing: the record is deleted already.
pub async fn revoke(venue: Venue, auth: Arc<dyn Auth>, tokens: super::oauth::Tokens) {
    let env = record_env(venue);
    let proving = Proving::Tokens(tokens);
    let (login, _checked) = proving.login(venue, env, &auth.hosts(env));
    let home = taji_trading::hub::plugin_home(&state_dir(), venue.wire());
    let asked = auth.revoke(proving.candidate(env, login.as_ref(), &home));
    if tokio::time::timeout(REVOKE_WAIT, asked).await.is_err() {
        log::info!("{} revoke: no answer in time", venue.wire());
    }
}

/// A typed login as it will be sealed (`taji_trading::accounts::login_record`).
/// Its `Debug` is redacted: it holds the password and the key's secret.
pub struct LoginRecord(pub(in crate::entitlements) String);

impl std::fmt::Debug for LoginRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoginRecord(<redacted>)")
    }
}

/// `venue`'s typed login as its record, keeping the device id already sealed
/// on this state dir (this env's record first, then the other env's), so a
/// relink is the same device to the venue.
#[must_use]
pub fn login_record(venue: Venue, env: taji_trading::Env, typed: &[(&str, &str)]) -> LoginRecord {
    let vault = super::vault::session();
    let previous = [env, taji_trading::Env::Paper, taji_trading::Env::Live]
        .into_iter()
        .find_map(|env| read_sealed_at(&super::vault::dir(), venue, env, vault.as_deref()?));
    LoginRecord(taji_trading::accounts::login_record(
        typed,
        previous.as_deref(),
    ))
}

/// The record sealed under `venue`'s `env` record, as text.
pub(in crate::entitlements) fn read_sealed_at(
    state_dir: &Path,
    venue: Venue,
    env: taji_trading::Env,
    vault: &UnlockedVault,
) -> Option<String> {
    let id = record_id(venue, env).ok()?;
    if !VaultHandle::open(state_dir).ok()?.present(&id) {
        return None;
    }
    let sealed = vault.read(&id).ok()??;
    String::from_utf8(sealed.expose().to_vec()).ok()
}

/// Seal the login under `venue`'s `env` record — on the main thread, as
/// [`store_venue_credential`] is — and admit it there into the egress table
/// toward `hosts`, so the bind the link boots finds the token its check
/// signed in.
pub fn store_venue_login(
    venue: Venue,
    env: taji_trading::Env,
    record: &LoginRecord,
    hosts: &[String],
) -> Result<(), CredentialStorageError> {
    let vault = super::vault::session().ok_or(CredentialStorageError)?;
    store_login_at(&vault, venue, env, record).map_err(|_| CredentialStorageError)?;
    taji_trading::accounts::admit_login_link(&super::vault::egress(), venue, env, &record.0, hosts);
    Ok(())
}

pub(in crate::entitlements) fn store_login_at(
    vault: &UnlockedVault,
    venue: Venue,
    env: taji_trading::Env,
    record: &LoginRecord,
) -> Result<(), LinkError> {
    vault
        .store(
            &record_id(venue, env)?,
            &SecretBytes::new(record.0.clone().into_bytes()),
        )
        .map_err(|_| LinkError::StorageWrite)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectOutcome {
    Disconnected,
    /// No record of that venue (in that env) is sealed; nothing was deleted.
    Unlinked,
    /// A vault delete failed/was denied — the
    /// caller MUST keep the row connected-with-error (never "not
    /// connected" while the secret persists at rest); the marker is
    /// untouched. Carries the records deleted before it, already forgotten
    /// here, whose arms the caller still brings down.
    Failed(Vec<&'static str>),
}

/// Deletes the vault records FIRST, each forgotten in `egress` and in
/// `link.prefer` once deleted, even where a later delete fails; the marker is removed ONLY once no record of the venue is left. `env` names the one record to delete, `None`
/// every env's. Runs on the main thread (where every vault *write* runs) — a local vault delete is a bounded blocking op, no network.
pub fn disconnect_ceremony(venue: Venue, env: Option<taji_trading::Env>) -> DisconnectOutcome {
    let vault = super::vault::session();
    disconnect_at(
        &state_dir(),
        (vault.as_deref()).map(|vault| |id: &taji_secrets::ProviderId| vault.delete(id).is_ok()),
        &super::vault::egress(),
        venue,
        env,
    )
}

/// Presence is the promptless `present()`, so an absent record never
/// reaches `unlock` (which would *create* a vault). A stray marker with no
/// record behind it is cleared even on `Unlinked`, so the venue leaves `link`.
fn disconnect_at(
    state_dir: &Path,
    delete: Option<impl Fn(&taji_secrets::ProviderId) -> bool>,
    egress: &taji_brokerage::egress::Egress,
    venue: Venue,
    env: Option<taji_trading::Env>,
) -> DisconnectOutcome {
    use taji_secrets::ProviderId;
    use taji_trading::Env;
    let records = |envs: &[Env]| {
        let handle = VaultHandle::open(state_dir).ok();
        let present = |record: &&str| {
            let id = ProviderId::new(record).ok();
            (handle.as_ref()).is_some_and(|handle| id.is_some_and(|id| handle.present(&id)))
        };
        let mut records: Vec<&'static str> = envs
            .iter()
            .filter_map(|env| taji_trading::config::key_record(*env, venue))
            .filter(present)
            .collect();
        records.dedup();
        records
    };
    let sealed = records(
        env.as_ref()
            .map_or(&[Env::Paper, Env::Live][..], std::slice::from_ref),
    );
    let outcome = if sealed.is_empty() {
        DisconnectOutcome::Unlinked
    } else {
        let Some(delete) = delete else {
            return DisconnectOutcome::Failed(Vec::new());
        };
        let deleted: Vec<&'static str> = (sealed.iter().copied())
            .filter(|record| ProviderId::new(record).is_ok_and(|id| delete(&id)))
            .collect();
        // The login a deleted record named leaves the table here, not at a
        // later bind or relink that may never run; an arm still holding it
        // keeps it until that arm drops. A handle routing to a row on it goes
        // too: a relink keeps the row's handle, and the route would return.
        taji_trading::accounts::forget_unlinked(egress, state_dir, venue, &deleted);
        for row in taji_trading::accounts::read_all(state_dir) {
            if deleted.contains(&row.record.as_str()) {
                super::prefer::forget_at(state_dir, &row.id);
            }
        }
        if deleted.len() == sealed.len() {
            DisconnectOutcome::Disconnected
        } else {
            DisconnectOutcome::Failed(deleted)
        }
    };
    if records(&[Env::Paper, Env::Live]).is_empty() {
        let _ = std::fs::remove_file(marker_path_at(state_dir, venue));
        if let Some(provider) = taji_trading::venues::provider(venue) {
            super::prefer::forget_at(state_dir, provider.wire());
        }
    }
    outcome
}

/// Store the freshly-validated key-pair credential in the vault — called from the
/// **main-thread, staleness-token-gated** `LinkCeremonyResult::Connected`
/// commit in `kernel.rs`, NEVER from the spawned
/// probe task. Keeping every vault WRITE on the single main thread
/// serializes it with [`disconnect_ceremony`]'s delete and, together with the
/// token gate, structurally prevents a superseded probe from resurrecting a
/// deleted secret. Store before marker: the caller writes the presence
/// marker ONLY after this returns `Ok`. The error is a payload-free
/// marker — no credential material crosses this module's boundary to `kernel.rs`.
pub fn store_venue_credential(
    venue: Venue,
    env: taji_trading::Env,
    creds: &Credentials,
) -> Result<(), CredentialStorageError> {
    store_credentials_vault(venue, env, creds).map_err(|_| CredentialStorageError)
}

/// Seal the sign-in's record under the venue's id — the OAuth twin of
/// [`store_venue_credential`], on the same main thread and for the same reason
/// — then admit it, so a login its check holds keeps what it rotated in it.
/// A run that holds no open vault stores nothing.
pub fn store_venue_oauth(
    venue: Venue,
    record: &taji_secrets::oauth::OAuthRecord,
) -> Result<(), CredentialStorageError> {
    let vault = super::vault::session().ok_or(CredentialStorageError)?;
    let id = provider_id(venue).map_err(|_| CredentialStorageError)?;
    if !taji_secrets::oauth::store(Some(&vault), &id, record) {
        return Err(CredentialStorageError);
    }
    taji_trading::accounts::admit_oauth_link(&super::vault::egress(), venue, record);
    Ok(())
}

/// The stored sign-in, or `None` — what `venue/redetect` refreshes on.
#[must_use]
pub fn read_venue_oauth(venue: Venue) -> Option<taji_secrets::oauth::OAuthRecord> {
    let vault = super::vault::session()?;
    taji_secrets::oauth::read(
        &super::vault::dir(),
        &provider_id(venue).ok()?,
        Some(&vault),
    )
}

/// The stored sign-in as the tokens a ceremony proves on, or `None`.
pub fn read_sealed_tokens(venue: Venue) -> Option<super::oauth::Tokens> {
    let record = read_venue_oauth(venue)?;
    Some(super::oauth::Tokens {
        client_id: record.client_id,
        client_secret: record.client_secret,
        refresh_token: record.refresh_token,
        access_token: String::new(),
        expires_at_unix: 0,
        issued_at_unix: record.issued_at_unix,
        redirect_uri: record.redirect_uri,
    })
}

/// The one link ceremony in flight (`linking::Linking` holds the lock), with the
/// token its result must still hold to land: a cancel aborts it, and a result
/// that raced the abort drops on the token. The abort only stops a wasted
/// probe: past the task's last `.await` it is a no-op.
#[derive(Default)]
pub struct LinkSlots {
    last: u64,
    held: Option<(u64, tokio::task::JoinHandle<()>)>,
}

impl LinkSlots {
    /// Aborts the ceremony in flight, whose result then drops.
    pub fn abort(&mut self) {
        if let Some((_, task)) = self.held.take() {
            task.abort();
        }
    }

    /// Runs `ceremony(token)` on `runtime`. The verb checked the lock first,
    /// so the slot is free.
    pub fn spawn<F>(&mut self, runtime: &tokio::runtime::Handle, ceremony: impl FnOnce(u64) -> F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        debug_assert!(self.held.is_none(), "a link spawned over one in flight");
        self.last += 1;
        let task = runtime.spawn(ceremony(self.last));
        self.held = Some((self.last, task));
    }

    /// Whether a result under `token` is the one in flight, freeing the slot.
    pub fn settle(&mut self, token: u64) -> bool {
        if self.held.as_ref().is_some_and(|(held, _)| *held == token) {
            self.held = None;
            return true;
        }
        false
    }
}

/// Payload-free storage-failure marker for the main-thread commit.
/// `kernel.rs` branches on `Ok`/`Err` only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CredentialStorageError;

#[cfg(test)]
mod tests {
    use super::*;
    use taji_brokerage::egress::Egress;

    // ── The secret never leaks through Debug ────────────────────────────

    #[test]
    fn credentials_debug_never_prints_the_secret() {
        let creds = Credentials::new(
            "AKIA_TEST_KEY".to_string(),
            "super-secret-value".to_string(),
        );
        let debug = format!("{creds:?}");
        assert_eq!(debug, "Credentials(<redacted>)");
        assert!(!debug.contains("AKIA_TEST_KEY"));
        assert!(!debug.contains("super-secret-value"));
    }

    #[test]
    fn credentials_json_round_trips() {
        let creds = Credentials::new("key-123".to_string(), "secret-456".to_string());
        let json = credentials_to_json(&creds);
        assert!(!json.is_empty());
        let parsed = credentials_from_json(&json).expect("round trip parses");
        assert_eq!(parsed.expose_for_test(), ("key-123", "secret-456"));
    }

    #[test]
    fn credentials_from_json_rejects_malformed_payloads() {
        assert!(credentials_from_json("not json").is_none());
        assert!(credentials_from_json(r#"{"key":"only-key"}"#).is_none());
        assert!(credentials_from_json("{}").is_none());
    }

    // ── Vault storage round-trip (tempdir, CI-safe) ──────────────────────

    fn test_vault(dir: &Path) -> UnlockedVault {
        let _vendors = crate::wire::fixture::composed();
        VaultHandle::open(dir)
            .and_then(|h| h.unlock(&SecretBytes::from_slice(b"ceremony-vault-test-pass")))
            .expect("the test vault opens")
    }

    fn deletes(vault: &UnlockedVault) -> impl Fn(&taji_secrets::ProviderId) -> bool + '_ {
        |id| vault.delete(id).is_ok()
    }

    #[test]
    fn alpaca_credential_round_trips_through_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let creds = Credentials::new(
            "AKIA_TEST_KEY".to_string(),
            "super-secret-value".to_string(),
        );

        // Store creates the vault and writes the "alpaca" record.
        let vault = test_vault(dir.path());
        store_credentials_vault_at(
            &vault,
            taji_alpaca::venue(),
            taji_trading::Env::Paper,
            &creds,
        )
        .expect("store");

        // Read back the exact key+secret.
        let (env, read) = sealed_pair_at(dir.path(), taji_alpaca::venue(), &vault).expect("read");
        assert_eq!(env, taji_trading::Env::Paper);
        assert_eq!(
            read.expose_for_test(),
            ("AKIA_TEST_KEY", "super-secret-value")
        );

        // Delete removes the record; a further read finds none (the vault
        // file still exists, the record is gone).
        assert_eq!(
            disconnect_at(
                dir.path(),
                Some(deletes(&vault)),
                &Egress::new(),
                taji_alpaca::venue(),
                None
            ),
            DisconnectOutcome::Disconnected
        );
        assert!(
            sealed_pair_at(dir.path(), taji_alpaca::venue(), &vault).is_none(),
            "absent after delete"
        );
    }

    /// A live pair is sealed under `alpaca-live`, which the live arm reads, and
    /// never under the paper record.
    #[test]
    fn a_live_pair_is_sealed_under_its_own_record() {
        let dir = tempfile::tempdir().unwrap();
        let creds = Credentials::new("AK_FAKE_LIVE".to_string(), "fake-live-secret".to_string());
        let vault = test_vault(dir.path());
        store_credentials_vault_at(
            &vault,
            taji_alpaca::venue(),
            taji_trading::Env::Live,
            &creds,
        )
        .expect("store");
        let paper = taji_trading::Env::Paper;
        assert!(
            read_sealed_at(dir.path(), taji_alpaca::venue(), paper, &vault).is_none(),
            "the paper record stays absent"
        );
        let live = taji_secrets::pair::read(dir.path(), "alpaca-live", None, Some(&vault))
            .expect("the live record reads");
        assert_eq!(live.key(), "AK_FAKE_LIVE");
    }

    /// A pair linked live alone is the one a re-detect reads, with its env.
    #[test]
    fn a_live_only_pair_reads_back_under_its_env() {
        let dir = tempfile::tempdir().unwrap();
        let vault = test_vault(dir.path());
        let creds = Credentials::new("AK_FAKE_LIVE".to_string(), "fake-live-secret".to_string());
        let live = taji_trading::Env::Live;
        store_credentials_vault_at(&vault, taji_alpaca::venue(), live, &creds).expect("store");
        let (env, read) =
            sealed_pair_at(dir.path(), taji_alpaca::venue(), &vault).expect("the live pair");
        assert_eq!(env, live);
        assert_eq!(read.expose_for_test(), ("AK_FAKE_LIVE", "fake-live-secret"));
    }

    /// The unlink names its venue: a second venue's record goes and Alpaca's
    /// stays; an env deletes that env's record alone; nothing left is `Unlinked`.
    #[test]
    fn an_unlink_deletes_the_named_venue_and_env_only() {
        use taji_brokerage::InstrumentClass;
        use taji_trading::Env;
        use taji_trading::route::INTELLIGENT;
        let dir = tempfile::tempdir().unwrap();
        let vault = test_vault(dir.path());
        let pair = || Credentials::new("AK_FAKE".to_string(), "fake-secret".to_string());
        for (venue, env) in [
            (taji_alpaca::venue(), Env::Paper),
            (taji_alpaca::venue(), Env::Live),
            (taji_ibkr::venue(), Env::Paper),
        ] {
            store_credentials_vault_at(&vault, venue, env, &pair()).expect("store");
        }
        let sealed = |record: &str| {
            VaultHandle::open(dir.path())
                .is_ok_and(|handle| handle.present(&taji_secrets::ProviderId::new(record).unwrap()))
        };
        let prefer = super::super::prefer::write_at;
        let equity = Some(InstrumentClass::Equity);
        prefer(dir.path(), "data", equity, &serde_json::json!(["ibkr"])).expect("pin");
        let option = serde_json::json!(["alpaca"]);
        prefer(dir.path(), "data", Some(InstrumentClass::Option), &option).expect("pin");
        let pinned = |class: &str| super::super::prefer::read_at(dir.path()).data[class].clone();
        let row = |venue, live, number: &str, record| {
            let brokerage = taji_trading::Brokerage::of(venue);
            let row = taji_trading::accounts::mint(
                dir.path(),
                Some(&vault),
                brokerage,
                live,
                number,
                "",
                record,
            );
            row.expect("a row").id
        };
        let ibkr = row(taji_ibkr::venue(), false, "DU0000001", "ibkr");
        let alpaca_paper = row(taji_alpaca::venue(), false, "PA0000002", "alpaca");
        let alpaca_live = row(taji_alpaca::venue(), true, "LA0000003", "alpaca-live");
        prefer(dir.path(), "orders", equity, &serde_json::json!(ibkr)).expect("route");
        let future = Some(InstrumentClass::Future);
        prefer(
            dir.path(),
            "orders",
            future,
            &serde_json::json!(alpaca_live),
        )
        .expect("route");
        let crypto = Some(InstrumentClass::Crypto);
        prefer(
            dir.path(),
            "orders",
            crypto,
            &serde_json::json!(alpaca_paper),
        )
        .expect("route");
        let routed = |class: &str| super::super::prefer::read_at(dir.path()).orders[class].clone();

        assert_eq!(
            disconnect_at(
                dir.path(),
                Some(deletes(&vault)),
                &Egress::new(),
                taji_ibkr::venue(),
                None
            ),
            DisconnectOutcome::Disconnected
        );
        assert!(!sealed("ibkr"));
        assert_eq!(
            pinned("equity"),
            Vec::<String>::new(),
            "the venue's word leaves the list"
        );
        assert_eq!(
            routed("equity"),
            INTELLIGENT,
            "the unlinked row's handle goes"
        );
        assert!(sealed("alpaca") && sealed("alpaca-live"));
        assert_eq!(
            disconnect_at(
                dir.path(),
                Some(deletes(&vault)),
                &Egress::new(),
                taji_ibkr::venue(),
                None
            ),
            DisconnectOutcome::Unlinked
        );

        assert_eq!(
            disconnect_at(
                dir.path(),
                Some(deletes(&vault)),
                &Egress::new(),
                taji_alpaca::venue(),
                Some(Env::Live)
            ),
            DisconnectOutcome::Disconnected
        );
        assert!(sealed("alpaca") && !sealed("alpaca-live"));
        assert_eq!(
            pinned("option"),
            ["alpaca"],
            "Alpaca's paper record still serves"
        );
        assert_eq!(routed("future"), INTELLIGENT, "the live row's handle goes");
        assert_eq!(routed("crypto"), alpaca_paper, "the paper row still routes");
        assert_eq!(
            disconnect_at(
                dir.path(),
                None::<fn(&taji_secrets::ProviderId) -> bool>,
                &Egress::new(),
                taji_alpaca::venue(),
                Some(Env::Paper)
            ),
            DisconnectOutcome::Failed(Vec::new()),
            "a locked vault refuses, and the record stays"
        );
        assert!(sealed("alpaca"));
    }

    /// An unlink forgets each deleted record in the egress table, with no
    /// hub, boot or arm behind it: the Tradovate login the link's commit
    /// admitted leaves the table, so admitting it again is a new login, and
    /// the other env's stays.
    #[test]
    fn an_unlink_forgets_each_deleted_record_in_the_egress_table() {
        use taji_trading::Env;
        let dir = tempfile::tempdir().unwrap();
        let vault = test_vault(dir.path());
        let egress = Egress::new();
        let typed = [
            ("name", "name-test"),
            ("password", "pw-test"),
            ("cid", "cid-test"),
            ("sec", "sec-test"),
        ];
        let record = LoginRecord(taji_trading::accounts::login_record(&typed, None));
        let auth = crate::wire::fixture::composed()
            .vendors()
            .auth(taji_tradovate::venue().wire());
        let auth = auth.expect("tradovate's auth");
        let admit = |env| {
            let hosts = auth.hosts(env);
            taji_trading::accounts::admit_login_link(
                &egress,
                taji_tradovate::venue(),
                env,
                &record.0,
                &hosts,
            );
        };
        for env in [Env::Paper, Env::Live] {
            store_login_at(&vault, taji_tradovate::venue(), env, &record).unwrap();
            admit(env);
        }
        let login = |env| {
            let name = taji_trading::config::key_record(env, taji_tradovate::venue()).unwrap();
            egress.login(taji_tradovate::venue().wire(), name)
        };
        let linked = login(Env::Paper)
            .expect("admitted at the commit")
            .id()
            .clone();
        assert_eq!(
            disconnect_at(
                dir.path(),
                Some(deletes(&vault)),
                &egress,
                taji_tradovate::venue(),
                Some(Env::Paper)
            ),
            DisconnectOutcome::Disconnected
        );
        assert!(
            login(Env::Paper).is_none(),
            "the unlinked login is still in the table"
        );
        assert!(login(Env::Live).is_some(), "the live login stays");
        admit(Env::Paper);
        assert_ne!(login(Env::Paper).expect("admitted again").id(), &linked);
    }

    /// A delete that fails after another landed still forgets the one that
    /// landed: its login leaves the table and its row's handle stops routing,
    /// and the unlink answers `Failed` with the record that did go.
    #[test]
    fn an_unlink_that_fails_partway_forgets_what_it_deleted() {
        use taji_brokerage::InstrumentClass;
        use taji_trading::Env;
        let dir = tempfile::tempdir().unwrap();
        let vault = test_vault(dir.path());
        let egress = Egress::new();
        let venue = taji_tradovate::venue();
        let typed = [
            ("name", "name-test"),
            ("password", "pw-test"),
            ("cid", "cid-test"),
            ("sec", "sec-test"),
        ];
        let record = LoginRecord(taji_trading::accounts::login_record(&typed, None));
        let hosts = |env| {
            let auth = crate::wire::fixture::composed()
                .vendors()
                .auth(venue.wire());
            auth.expect("tradovate's auth").hosts(env)
        };
        let name = |env| taji_trading::config::key_record(env, venue).unwrap();
        let mut handles = Vec::new();
        for (env, number) in [(Env::Paper, "D0000001"), (Env::Live, "L0000002")] {
            store_login_at(&vault, venue, env, &record).unwrap();
            taji_trading::accounts::admit_login_link(&egress, venue, env, &record.0, &hosts(env));
            let brokerage = taji_trading::Brokerage::of(venue);
            let live = env == Env::Live;
            let row = taji_trading::accounts::mint(
                dir.path(),
                Some(&vault),
                brokerage,
                live,
                number,
                "",
                name(env),
            );
            handles.push(row.expect("a row").id);
        }
        let route = |class, handle: &str| {
            let value = serde_json::json!(handle);
            super::super::prefer::write_at(dir.path(), "orders", Some(class), &value)
                .expect("route");
        };
        route(InstrumentClass::Equity, &handles[0]);
        route(InstrumentClass::Future, &handles[1]);
        let refuses_live = |id: &taji_secrets::ProviderId| {
            id.as_str() != name(Env::Live) && vault.delete(id).is_ok()
        };

        let outcome = disconnect_at(dir.path(), Some(refuses_live), &egress, venue, None);

        assert_eq!(outcome, DisconnectOutcome::Failed(vec![name(Env::Paper)]));
        let login = |env| egress.login(venue.wire(), name(env));
        assert!(
            login(Env::Paper).is_none(),
            "the deleted login is still in the table"
        );
        assert!(login(Env::Live).is_some(), "the kept login stays");
        let routed = |class: &str| super::super::prefer::read_at(dir.path()).orders[class].clone();
        assert_eq!(routed("equity"), taji_trading::route::INTELLIGENT);
        assert_eq!(routed("future"), handles[1]);
    }

    #[test]
    fn present_precheck_is_promptless_and_never_creates_a_vault() {
        // The pre-check that gates the delete in disconnect must answer
        // "absent" on an empty state dir WITHOUT minting a vault file
        // (unlock-on-absent would create one; `present()` must not).
        let dir = tempfile::tempdir().unwrap();
        let unlinked = disconnect_at(
            dir.path(),
            None::<fn(&taji_secrets::ProviderId) -> bool>,
            &Egress::new(),
            taji_alpaca::venue(),
            None,
        );
        assert_eq!(unlinked, DisconnectOutcome::Unlinked);
        assert!(
            !dir.path().join("secrets").join("vault.taji").exists(),
            "the presence pre-check must not create a vault"
        );
    }

    // ── Marker round-trip (tempdir — never the real state dir) ─────────

    #[test]
    fn marker_round_trips_tier_and_as_of() {
        let dir = tempfile::tempdir().unwrap();
        let path = marker_path_at(dir.path(), taji_alpaca::venue());
        write_marker_at(
            &path,
            Some(PlanTier::AlgoTraderPlus),
            Some("2026-07-13"),
            LinkMethod::Key,
            None,
        )
        .unwrap();
        let marker = marker_at(dir.path(), taji_alpaca::venue()).expect("marker reads back");
        assert_eq!(marker.tier, Some(PlanTier::AlgoTraderPlus));
        assert_eq!(marker.as_of.as_deref(), Some("2026-07-13"));
    }

    #[test]
    fn marker_undetected_tier_serializes_as_null_and_reads_back_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = marker_path_at(dir.path(), taji_alpaca::venue());
        write_marker_at(
            &path,
            Some(PlanTier::Undetected),
            Some("2026-07-13"),
            LinkMethod::Key,
            None,
        )
        .unwrap();
        let marker = marker_at(dir.path(), taji_alpaca::venue()).expect("marker reads back");
        assert_eq!(
            marker.tier, None,
            "Undetected never persists as a fake tier"
        );
    }

    #[test]
    fn marker_absent_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(marker_at(dir.path(), taji_alpaca::venue()).is_none());
    }

    #[test]
    fn marker_malformed_file_reads_as_none_never_panics() {
        let dir = tempfile::tempdir().unwrap();
        let path = marker_path_at(dir.path(), taji_alpaca::venue());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "not json").unwrap();
        assert!(marker_at(dir.path(), taji_alpaca::venue()).is_none());
    }

    #[test]
    fn marker_linked_false_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = marker_path_at(dir.path(), taji_alpaca::venue());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"linked":false,"tier":"atp","asOf":"2026-07-13"}"#,
        )
        .unwrap();
        assert!(marker_at(dir.path(), taji_alpaca::venue()).is_none());
    }

    /// The one slot lands only the token it holds: a result from an aborted
    /// ceremony, or from before the slot was taken again, drops.
    #[tokio::test]
    async fn one_slot_settles_its_own_token_only() {
        let runtime = tokio::runtime::Handle::current();
        let mut slots = LinkSlots::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sent = tx.clone();
        slots.spawn(&runtime, move |token| {
            let _ = sent.send(token);
            async {}
        });
        let first = rx.recv().await.expect("the first ran");
        assert!(slots.settle(first), "its own token lands");
        assert!(!slots.settle(first), "a settled slot is free");

        let sent = tx.clone();
        slots.spawn(&runtime, move |token| {
            let _ = sent.send(token);
            async {}
        });
        let second = rx.recv().await.expect("the second ran");
        assert!(!slots.settle(first), "an old token never lands");
        slots.abort();
        assert!(!slots.settle(second), "an aborted token drops");
    }
}
