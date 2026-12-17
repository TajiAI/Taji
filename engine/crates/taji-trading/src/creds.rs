//! The credential seam over the device-local vault.
//!
//! Resolved at arm construction ONLY. Nothing above the root can name
//! [`KeyPair`] — this seam is `pub(crate)`, the type's fields are
//! private, its `Debug` is redacted, and `tests/dependency_audit.rs` pins that
//! the public surface exposes no credential type.
//!
//! The read itself lives in `taji_secrets::pair`: `taji` reads the same pair
//! for its chart pipeline, and `taji-secrets` is the only crate both depend on.
//!
//! A data key ([`admit_key`]), a venue's pair ([`admit_pair`]), its OAuth
//! sign-in ([`admit_oauth`]), its typed login ([`admit_login`]) or a
//! sign-in captured from the user's browser ([`admit_captured`]) is
//! admitted into the hub's one egress table,
//! where its source and its arm find it as a login and send it only as
//! markers.

use std::path::Path;
use std::sync::Arc;

use taji_brokerage::egress::{Egress, Grant, Login};
use taji_plugin::vendor::oauth::{ACCESS_TOKEN, CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
use taji_secrets::UnlockedVault;
use taji_secrets::oauth::OAuthRecord;
use taji_secrets::pair::KeyPair;
use taji_types::Venue;
use zeroize::Zeroizing;

use crate::config::Env;
use crate::error::TradingError;

/// The record is [`crate::config::key_record`]'s; `.env` serves it under
/// [`crate::config::env_pair`]'s names alone.
pub(crate) fn venue_keys(
    venue: Venue,
    env: Env,
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
) -> Result<KeyPair, TradingError> {
    let record = crate::config::key_record(env, venue).ok_or(TradingError::NoStoredCredentials)?;
    let env_pair = crate::config::env_pair(env, venue);
    taji_secrets::pair::read(state_dir, record, env_pair, vault.map(Arc::as_ref))
        .ok_or(TradingError::NoStoredCredentials)
}

/// A typed login's record word, the link kind's.
const LOGIN_METHOD: &str = "login";

/// The field a login record keeps its device id in.
const DEVICE_ID: &str = "device_id";

/// The record a typed login is sealed as: `{method: "login", <typed>,
/// device_id}`, the device id kept from `previous` (a login record already
/// sealed) where it holds one, else minted: live 401s on `placeOrder` are
/// mostly a device id that moved (V:Access).
#[must_use]
pub fn login_record(typed: &[(&str, &str)], previous: Option<&str>) -> String {
    let device_id = previous
        .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
        .filter(|p| p["method"] == LOGIN_METHOD)
        .and_then(|p| p[DEVICE_ID].as_str().map(str::to_owned))
        .unwrap_or_else(|| {
            // a vendor-facing identity that must differ per install, pinned clock or not
            #[allow(clippy::disallowed_methods)]
            uuid::Uuid::new_v4().to_string()
        });
    let mut record = serde_json::Map::new();
    record.insert("method".into(), LOGIN_METHOD.into());
    for &(name, value) in typed {
        record.insert(name.into(), value.into());
    }
    record.insert(DEVICE_ID.into(), device_id.into());
    serde_json::Value::Object(record).to_string()
}

/// A login record's fields as a login of `env` is admitted with: the words
/// `venue` declares typed, the device id and the env, in that order, all of
/// them its identity. `None` for a record that is not a whole login of
/// `venue`'s.
#[must_use]
pub fn login_fields(venue: Venue, env: Env, record: &str) -> Option<Vec<(&'static str, String)>> {
    let value: serde_json::Value = serde_json::from_str(record).ok()?;
    if value["method"] != LOGIN_METHOD {
        return None;
    }
    let word = |name: &'static str| Some((name, value[name].as_str()?.to_owned()));
    let mut fields = (crate::venues::facts(venue).link?.typed.iter())
        .map(|&name| word(name))
        .collect::<Option<Vec<_>>>()?;
    fields.push(word(DEVICE_ID)?);
    fields.push(("env", env.wire().to_owned()));
    Some(fields)
}

/// `record`, the login a link just sealed under `env`'s record, admitted
/// there toward `hosts`: the bind the link boots finds the token its check
/// signed in, however late it runs.
pub fn admit_login_link(egress: &Egress, venue: Venue, env: Env, record: &str, hosts: &[String]) {
    let (Some(fields), Some(name)) = (
        login_fields(venue, env, record),
        crate::config::key_record(env, venue),
    ) else {
        return;
    };
    admit_login_fields(egress, venue, name, &fields, hosts);
}

/// `fields`, a login of `venue`'s, admitted under `record` toward `hosts`,
/// every field its identity and `venue`'s declared reveal readable.
fn admit_login_fields(
    egress: &Egress,
    venue: Venue,
    record: &str,
    fields: &[(&'static str, String)],
    hosts: &[String],
) -> Login {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let identity: Vec<&str> = fields.iter().map(|&(name, _)| name).collect();
    egress.admit(Grant {
        plugin: venue.wire(),
        record,
        identity: &identity,
        fields: (fields.iter())
            .map(|(name, value)| (*name, Zeroizing::new(value.clone())))
            .collect(),
        hosts: &hosts,
        reveal: crate::venues::reveal(venue),
    })
}

/// `url`'s host, `""` where it parses to none.
#[cfg(test)]
pub(crate) fn url_host(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

/// `venue`'s login sealed under `env`'s record, as its fields
/// ([`login_fields`]).
///
/// # Errors
/// `NoStoredCredentials` when it does not read as a whole login.
pub(crate) fn stored_login(
    venue: Venue,
    env: Env,
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
) -> Result<Vec<(&'static str, String)>, TradingError> {
    let record = crate::config::key_record(env, venue)
        .and_then(|record| taji_secrets::ProviderId::new(record).ok())
        .ok_or(TradingError::NoStoredCredentials)?;
    let handle = taji_secrets::VaultHandle::open(state_dir)
        .map_err(|_| TradingError::NoStoredCredentials)?;
    if !handle.present(&record) {
        return Err(TradingError::NoStoredCredentials);
    }
    let sealed = vault
        .and_then(|vault| vault.read(&record).ok().flatten())
        .ok_or(TradingError::NoStoredCredentials)?;
    std::str::from_utf8(sealed.expose())
        .ok()
        .and_then(|sealed| login_fields(venue, env, sealed))
        .ok_or(TradingError::NoStoredCredentials)
}

/// `env`'s sealed login of `venue` admitted under that env's record toward
/// `hosts`, else the record forgotten: two rows on one login share it, and
/// so its session and its write slot. The table is flushed first, as
/// [`admit_pair`]'s callers do.
///
/// # Errors
/// `NoStoredCredentials` when the login does not read.
pub(crate) fn admit_login(
    egress: &Egress,
    venue: Venue,
    env: Env,
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    hosts: &[String],
) -> Result<Login, TradingError> {
    let record = crate::config::key_record(env, venue).ok_or(TradingError::NoStoredCredentials)?;
    egress.flush();
    match stored_login(venue, env, state_dir, vault) {
        Ok(fields) => Ok(admit_login_fields(egress, venue, record, &fields, hosts)),
        Err(why) => {
            egress.forget(venue.wire(), record);
            Err(why)
        }
    }
}

/// `venue`'s stored OAuth sign-in. One with no client id or refresh token
/// cannot refresh a token, nor a confidential client's with no secret
/// ([`public_client`]), so it reads as none.
pub(crate) fn oauth_record(
    venue: Venue,
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
) -> Result<OAuthRecord, TradingError> {
    stored_oauth(venue.wire(), public_client(venue), state_dir, vault)
}

/// The OAuth sign-in stored under `record`, read as [`oauth_record`] reads
/// one: a `public` client's needs no secret.
pub(crate) fn stored_oauth(
    record: &str,
    public: bool,
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
) -> Result<OAuthRecord, TradingError> {
    let Ok(id) = taji_secrets::ProviderId::new(record) else {
        return Err(TradingError::NoStoredCredentials);
    };
    taji_secrets::oauth::read(state_dir, &id, vault.map(Arc::as_ref))
        .filter(|sign_in| {
            !sign_in.client_id.is_empty()
                && !sign_in.refresh_token.is_empty()
                && (public || !sign_in.client_secret.is_empty())
        })
        .ok_or(TradingError::NoStoredCredentials)
}

/// The record a key a link checks before it is sealed is admitted under,
/// beside the data-key record, so a refused key never touches the seated one.
pub(crate) const CHECKING: &str = "check";

/// `key`, a data key, admitted under `plugin`'s `record`, reaching `hosts`
/// alone, its `reveal` fields readable as values by its plugin; an equal key
/// is the same login.
pub(crate) fn admit_key(
    egress: &Egress,
    plugin: &str,
    record: &str,
    key: Zeroizing<String>,
    hosts: &[String],
    reveal: &[&str],
) -> Login {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    egress.admit(Grant {
        plugin,
        record,
        identity: &["key"],
        fields: vec![("key", key)],
        hosts: &hosts,
        reveal,
    })
}

/// `key` and `secret`, a venue's pair of `env`, admitted under `plugin`'s
/// `record`, reaching `hosts` alone, its `reveal` fields readable as values.
/// The env is part of the identity, so one key sealed under both envs is two
/// logins and a paper one never reaches a live host.
#[allow(clippy::too_many_arguments)]
pub(crate) fn admit_pair(
    egress: &Egress,
    plugin: &str,
    record: &str,
    env: Env,
    key: &str,
    secret: &str,
    hosts: &[String],
    reveal: &'static [&'static str],
) -> Login {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    egress.admit(Grant {
        plugin,
        record,
        identity: &["key", "env"],
        fields: vec![
            ("key", Zeroizing::new(key.to_owned())),
            ("secret", Zeroizing::new(secret.to_owned())),
            ("env", Zeroizing::new(env.wire().to_owned())),
        ],
        hosts: &hosts,
        reveal,
    })
}

/// A pair a link checks before it is sealed, admitted under [`CHECKING`] into
/// a table of its own toward `hosts`. The table drops with the login.
#[must_use]
pub fn pair_check(venue: Venue, env: Env, key: &str, secret: &str, hosts: &[String]) -> Login {
    admit_pair(
        &Egress::new(),
        venue.wire(),
        CHECKING,
        env,
        key,
        secret,
        hosts,
        crate::venues::reveal(venue),
    )
}

/// A candidate whose check may mint or rotate what the bind needs, admitted
/// under [`CHECKING`] into `egress`, the kernel's table, toward `hosts`, every
/// field its identity and its `reveal` fields readable by the check. It is held
/// until the [`Checked`] drops, so the seal that admits the same identity
/// reseats on this login and keeps what the check rotated.
///
/// [`Checked`]: crate::hub::Checked
pub fn kept_check(
    egress: &Egress,
    venue: Venue,
    fields: &[(&str, &str)],
    hosts: &[String],
    reveal: &[&str],
) -> (Login, crate::hub::Checked) {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let identity: Vec<&str> = fields.iter().map(|&(name, _)| name).collect();
    let login = egress.admit(Grant {
        plugin: venue.wire(),
        record: CHECKING,
        identity: &identity,
        fields: (fields.iter())
            .map(|&(name, value)| (name, Zeroizing::new(value.to_owned())))
            .collect(),
        hosts: &hosts,
        reveal,
    });
    (
        login,
        crate::hub::Checked::new(egress.clone(), venue.wire()),
    )
}

/// What a sign-in's login is known by, at the seat and at its check alike.
/// The secret is in it, so a relink that re-pastes the seated refresh token
/// with another secret is another login, never a rewrite of the seated one.
const OAUTH_IDENTITY: &[&str] = &[CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN];

/// `sign_in`, an OAuth sign-in, admitted under `plugin`'s `record`, reaching
/// `hosts` alone. One sign-in serves both envs, so the env is no part of the
/// identity: its arms and the hub's clients are one login.
pub(crate) fn admit_oauth(
    egress: &Egress,
    plugin: &str,
    record: &str,
    sign_in: &OAuthRecord,
    hosts: &[String],
) -> Login {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    egress.admit(Grant {
        plugin,
        record,
        identity: OAUTH_IDENTITY,
        fields: vec![
            (CLIENT_ID, Zeroizing::new(sign_in.client_id.clone())),
            (CLIENT_SECRET, Zeroizing::new(sign_in.client_secret.clone())),
            (REFRESH_TOKEN, Zeroizing::new(sign_in.refresh_token.clone())),
        ],
        hosts: &hosts,
        reveal: &[],
    })
}

/// `record`, the sign-in a link just stored, admitted under `venue`'s own
/// record toward its hosts: a login the link's check holds is this one, so
/// what its grants sealed is kept in the record now.
pub fn admit_oauth_link(egress: &Egress, venue: Venue, record: &OAuthRecord) {
    let hosts: Vec<String> = oauth_hosts(venue).iter().map(|&h| h.to_owned()).collect();
    admit_oauth(egress, venue.wire(), venue.wire(), record, &hosts);
}

/// `plugin`'s captured sign-in stored under `record` admitted toward
/// `hosts`, the table flushed first, else the record forgotten.
///
/// # Errors
/// `NoStoredCredentials` when the pair does not read.
pub fn admit_captured(
    egress: &Egress,
    plugin: &str,
    record: &str,
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    hosts: &[String],
) -> Result<Login, TradingError> {
    egress.flush();
    match taji_secrets::pair::read(state_dir, record, None, vault.map(Arc::as_ref)) {
        Some(pair) => Ok(admit_captured_pair(
            egress,
            plugin,
            record,
            pair.key(),
            pair.secret(),
            hosts,
        )),
        None => {
            egress.forget(plugin, record);
            Err(TradingError::NoStoredCredentials)
        }
    }
}

/// A captured sign-in, `refresh` and the `device` it was issued to, admitted
/// under `plugin`'s `record` toward `hosts`; the device token is its label.
pub(crate) fn admit_captured_pair(
    egress: &Egress,
    plugin: &str,
    record: &str,
    refresh: &str,
    device: &str,
    hosts: &[String],
) -> Login {
    use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    egress.admit(Grant {
        plugin,
        record,
        identity: &[DEVICE_TOKEN, REFRESH_TOKEN],
        fields: vec![
            (DEVICE_TOKEN, Zeroizing::new(device.to_owned())),
            (REFRESH_TOKEN, Zeroizing::new(refresh.to_owned())),
        ],
        hosts: &hosts,
        reveal: &[],
    })
}

/// A captured sign-in's rotation written into `record`, its pair: `None` for
/// fields that are not a captured sign-in's. A record the vault does not hold
/// is nothing to keep, nor one holding another device's pair; `false` while
/// the vault is locked.
pub fn keep_captured(
    state_dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    record: &str,
    fields: &[(String, Zeroizing<String>)],
) -> Option<bool> {
    use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
    let field = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
    let (device, refresh) = (field(DEVICE_TOKEN)?, field(REFRESH_TOKEN)?);
    let Some(vault) = vault.map(Arc::as_ref) else {
        return Some(false);
    };
    if taji_secrets::pair::source(state_dir, record, None).is_none() {
        return Some(true);
    }
    let Some(pair) = taji_secrets::pair::read(state_dir, record, None, Some(vault)) else {
        return Some(false);
    };
    if pair.secret() != device.as_str() {
        return Some(true);
    }
    Some(taji_secrets::pair::store(
        Some(vault),
        record,
        refresh,
        device,
    ))
}

/// Whether `venue`'s OAuth client is public, holding no secret.
pub(crate) fn public_client(venue: Venue) -> bool {
    crate::venues::facts(venue).public_client
}

/// The hosts `venue`'s OAuth sign-in reaches.
pub(crate) fn oauth_hosts(venue: Venue) -> &'static [&'static str] {
    crate::venues::facts(venue).sign_in_hosts
}

/// A sign-in a link or re-detect checks, admitted under [`CHECKING`] into
/// `egress` with the seat's identity, its access token if it holds one, toward
/// `hosts`, held until the [`Checked`] drops: a check of the seated sign-in is
/// the seated login, and the seal that admits the checked one reseats on it,
/// so what the check rotated is kept.
///
/// [`Checked`]: crate::hub::Checked
pub fn oauth_check(
    egress: &Egress,
    venue: Venue,
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
    access_token: Option<&str>,
    hosts: &[String],
) -> (Login, crate::hub::Checked) {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let value = |v: &str| Zeroizing::new(v.to_owned());
    let mut fields = vec![
        (CLIENT_ID, value(client_id)),
        (CLIENT_SECRET, value(client_secret)),
        (REFRESH_TOKEN, value(refresh_token)),
    ];
    fields.extend(access_token.map(|access| (ACCESS_TOKEN, value(access))));
    let login = egress.admit(Grant {
        plugin: venue.wire(),
        record: CHECKING,
        identity: OAUTH_IDENTITY,
        fields,
        hosts: &hosts,
        reveal: &[],
    });
    (
        login,
        crate::hub::Checked::new(egress.clone(), venue.wire()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in reads only with a client id and a refresh token, and a
    /// client secret unless the venue's client is public.
    #[test]
    fn a_sign_in_reads_only_whole_for_its_kind_of_client() {
        let dir = tempfile::tempdir().expect("a state dir");
        let vault = Arc::new(
            taji_secrets::VaultHandle::open(dir.path())
                .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"a vault password")))
                .expect("the vault opens"),
        );
        let whole = OAuthRecord {
            env: "live".to_string(),
            client_id: "client-1".to_string(),
            client_secret: "secret-1".to_string(),
            refresh_token: "refresh-1".to_string(),
            access_token: String::new(),
            expires_at_unix: 0,
            account: String::new(),
            redirect_uri: String::new(),
            issued_at_unix: 0,
        };
        let reads = |venue: Venue, record: &OAuthRecord| {
            let id = taji_secrets::ProviderId::new(venue.wire()).expect("an id");
            assert!(taji_secrets::oauth::store(Some(&vault), &id, record));
            oauth_record(venue, dir.path(), Some(&vault)).is_ok()
        };
        let no_id = OAuthRecord {
            client_id: String::new(),
            ..whole.clone()
        };
        let no_refresh = OAuthRecord {
            refresh_token: String::new(),
            ..whole.clone()
        };
        let no_secret = OAuthRecord {
            client_secret: String::new(),
            ..whole.clone()
        };
        for venue in [
            taji_tradestation::venue(),
            taji_schwab::venue(),
            taji_robinhood::venue(),
        ] {
            assert!(reads(venue, &whole), "{venue:?} whole");
            assert!(!reads(venue, &no_id), "{venue:?} with no client id");
            assert!(
                !reads(venue, &no_refresh),
                "{venue:?} with no refresh token"
            );
            assert_eq!(
                reads(venue, &no_secret),
                venue == taji_robinhood::venue(),
                "{venue:?} with no secret"
            );
        }
    }

    #[test]
    fn a_login_round_trips_and_a_relink_keeps_its_device_id() {
        let new = |password: &str, sec: &str, previous: Option<&str>| {
            let typed = [
                ("name", "u"),
                ("password", password),
                ("cid", "7"),
                ("sec", sec),
            ];
            let sealed = login_record(&typed, previous);
            let rested: serde_json::Value = serde_json::from_str(&sealed).unwrap();
            (rested, sealed)
        };
        let device = |rested: &serde_json::Value| rested[DEVICE_ID].as_str().unwrap().to_owned();
        let (first, sealed) = new("p", "s", None);
        assert_eq!(
            uuid::Uuid::parse_str(&device(&first))
                .unwrap()
                .get_version_num(),
            4
        );
        assert!(login_fields(taji_tradovate::venue(), Env::Paper, &sealed).is_some());
        assert_eq!(first["cid"], serde_json::json!("7"));
        assert_eq!(first["method"], "login");

        let (relinked, _) = new("p2", "s2", Some(&sealed));
        assert_eq!(device(&relinked), device(&first));
        assert_eq!(relinked["password"], "p2");

        assert_ne!(device(&new("p", "s", None).0), device(&first));
        let (garbled, _) = new("p", "s", Some(r#"{"key":"k","secret":"s"}"#));
        assert_ne!(device(&garbled), device(&first));
    }

    /// A typed login seals as the bytes its record has always held: the four
    /// words and the previous record's device id.
    #[test]
    fn a_typed_login_seals_as_the_record_it_was() {
        let previous = r#"{"method":"login","name":"u","password":"p0","cid":"7","sec":"s","device_id":"device-test"}"#;
        assert_eq!(
            login_record(
                &[("name", "u"), ("password", "p"), ("cid", "7"), ("sec", "s")],
                Some(previous)
            ),
            r#"{"cid":"7","device_id":"device-test","method":"login","name":"u","password":"p","sec":"s"}"#
        );
    }

    #[test]
    fn a_key_pair_is_not_a_login() {
        let fields = |record: &str| login_fields(taji_tradovate::venue(), Env::Paper, record);
        assert!(fields(r#"{"key":"k","secret":"s"}"#).is_none());
        assert!(fields("not json").is_none());
        let typed = [("name", "u"), ("password", "p"), ("cid", "7"), ("sec", "s")];
        assert!(fields(&login_record(&typed, None)).is_some());
    }

    /// One login sealed under both envs is two logins: the demo one is
    /// refused at the live host before any byte leaves, though that host
    /// answers here on the loopback.
    #[tokio::test]
    async fn a_demo_login_never_reaches_the_live_host() {
        use taji_brokerage::egress::SendError;
        use taji_brokerage::egress::harness::Upstream;
        let up = Upstream::start().await;
        up.answer(200, "{}").await;
        let egress = Egress::new();
        let typed = [
            ("name", "name-test"),
            ("password", "pw-test"),
            ("cid", "cid-test"),
            ("sec", "sec-test"),
        ];
        let sealed = login_record(&typed, None);
        let admit = |env: Env, base: &str| {
            let fields = login_fields(taji_tradovate::venue(), env, &sealed).expect("a login");
            admit_login_fields(
                &egress,
                taji_tradovate::venue(),
                env.wire(),
                &fields,
                &[url_host(base)],
            )
        };
        let demo = admit(Env::Paper, taji_tradovate::DEMO_URL);
        let live = admit(Env::Live, taji_tradovate::LIVE_URL);
        assert_ne!(demo.id(), live.id());
        let port = reqwest::Url::parse(&up.http())
            .expect("a url")
            .port()
            .expect("a port");
        let host = "live.tradovateapi.com";
        let loopback = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let client = reqwest::Client::builder()
            .resolve(host, loopback)
            .build()
            .expect("a client");
        let request = client
            .get(format!("http://{host}:{port}/v1/auth/me"))
            .bearer_auth(demo.secret(taji_tradovate::NAME));
        let sent = demo.send(request).await;
        assert!(matches!(sent, Err(SendError::Refused(_))), "{sent:?}");
        assert!(
            up.sent().await.is_empty(),
            "the live host heard the demo login"
        );
    }
}
