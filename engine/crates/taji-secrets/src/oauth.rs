//! The OAuth record — what a completed sign-in leaves in the vault, whether the
//! user signed in to a venue or to an AI subscription.
//!
//! A sibling of [`crate::pair`]'s key pair, under the SAME provider id (the
//! venue's or the AI provider's own wire word): a provider is linked by a key
//! or by a sign-in, never by both, so the two records cannot coexist and
//! `method` discriminates them. It lives here rather than in `taji` because the
//! arm that refreshes on it is `taji-trading`'s and the ceremony that writes it
//! is `taji`'s — the same reason `pair.rs` is here.
//!
//! The client id and secret are the user's own API key pair, sealed with the
//! tokens because every refresh presents them.

use std::path::Path;

use crate::{ProviderId, SecretBytes, UnlockedVault, VaultHandle};

/// The word that tells an OAuth record from a key pair under the same id.
const METHOD: &str = "oauth";

/// One sign-in, as it rests. Never `Serialize`d anywhere but [`store`],
/// and its `Debug` is redacted: the tokens and the client secret are secrets.
#[derive(Clone)]
pub struct OAuthRecord {
    /// The venue environment the tokens reach — `paper` today, the only one a
    /// venue's arm has. Empty on an AI sign-in, which has no arm.
    pub env: String,
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub access_token: String,
    /// Unix seconds the access token dies at. A venue whose refresh token
    /// rotates on refresh has the answer's replace the stored one; at one that
    /// does not, the stored one stands.
    pub expires_at_unix: i64,
    /// The account the tokens see, as the ceremony read it: the venue's first
    /// account.
    pub account: String,
    /// The callback the code was exchanged against, presented again on every
    /// exchange; empty where the venue fixes it.
    pub redirect_uri: String,
    /// Unix seconds of the code exchange, which a refresh token's life runs
    /// from where the venue bounds it (seven days at some venues); 0 where
    /// unrecorded.
    pub issued_at_unix: i64,
}

impl std::fmt::Debug for OAuthRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OAuthRecord(<redacted>)")
    }
}

/// The record as it rests.
#[must_use]
pub fn to_json(record: &OAuthRecord) -> String {
    serde_json::json!({
        "method": METHOD,
        "env": record.env,
        "client_id": record.client_id,
        "client_secret": record.client_secret,
        "refresh_token": record.refresh_token,
        "access_token": record.access_token,
        "expires_at_unix": record.expires_at_unix,
        "account": record.account,
        "redirect_uri": record.redirect_uri,
        "issued_at_unix": record.issued_at_unix,
    })
    .to_string()
}

/// A sealed record, or `None` for a key pair — the discriminator both halves
/// read a record's shape with.
#[must_use]
pub fn parse(payload: &str) -> Option<OAuthRecord> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    // A key pair parses as nothing here, so a caller asking for a sign-in never
    // reads half of one.
    if value.get("method")?.as_str()? != METHOD {
        return None;
    }
    Some(OAuthRecord {
        env: value.get("env")?.as_str()?.to_string(),
        client_id: value.get("client_id")?.as_str()?.to_string(),
        client_secret: value.get("client_secret")?.as_str()?.to_string(),
        refresh_token: value.get("refresh_token")?.as_str()?.to_string(),
        access_token: value
            .get("access_token")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        expires_at_unix: value
            .get("expires_at_unix")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or_default(),
        account: value.get("account")?.as_str()?.to_string(),
        // Absent on a record sealed before these existed, which parses unchanged.
        redirect_uri: value
            .get("redirect_uri")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        issued_at_unix: value
            .get("issued_at_unix")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or_default(),
    })
}

/// The provider's sign-in, or `None` when the vault holds none, holds a key pair
/// instead, or will not open. Gated on `present()` first, so looking for a
/// record that is not there never mints a vault as a side effect.
#[must_use]
pub fn read(
    state_dir: &Path,
    provider: &ProviderId,
    vault: Option<&UnlockedVault>,
) -> Option<OAuthRecord> {
    let handle = VaultHandle::open(state_dir).ok()?;
    if !handle.present(provider) {
        return None;
    }
    // No vault open this run, no read: there is no second way in.
    let secret = vault?.read(provider).ok()??;
    parse(std::str::from_utf8(secret.expose()).ok()?)
}

/// Seal the sign-in under the provider's own id, replacing whatever was there —
/// the rotation and the first link are the same act. `false` is a refusal with
/// nothing written: no vault open this run, or it locked.
#[must_use]
pub fn store(vault: Option<&UnlockedVault>, provider: &ProviderId, record: &OAuthRecord) -> bool {
    let Some(vault) = vault else {
        return false;
    };
    vault
        .store(provider, &SecretBytes::new(to_json(record).into_bytes()))
        .is_ok()
}

/// `refresh`, a refresh token the vendor rotated, written into `id`'s sign-in
/// while that sign-in still holds one of `replaced`, the refresh tokens the
/// rotating login replaced, in one turn of the vault's write locks, so a relink
/// or an unlink lands wholly before or after it and is never written over.
/// `true` when nothing is owed: written, no record (unlinked since), or a
/// relink's; `false` when it was owed and not written (the vault locked under
/// this write).
#[must_use]
pub fn keep_refresh(
    vault: &UnlockedVault,
    id: &ProviderId,
    refresh: &str,
    replaced: &[&str],
) -> bool {
    vault
        .update(id, |held| rotated(held, refresh, replaced))
        .is_ok()
}

/// `held`, a stored sign-in, with `refresh` in place of its refresh token
/// while that token is one of `replaced` and not `refresh` already.
fn rotated(held: &SecretBytes, refresh: &str, replaced: &[&str]) -> Option<SecretBytes> {
    let mut sign_in = parse(std::str::from_utf8(held.expose()).ok()?)?;
    if sign_in.refresh_token == refresh || !replaced.contains(&sign_in.refresh_token.as_str()) {
        return None;
    }
    sign_in.refresh_token = refresh.to_string();
    Some(SecretBytes::new(to_json(&sign_in).into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> OAuthRecord {
        OAuthRecord {
            env: "paper".to_string(),
            client_id: "client-9f3a".to_string(),
            client_secret: "secret-9f3a".to_string(),
            refresh_token: "refresh-9f3a".to_string(),
            access_token: "access-9f3a".to_string(),
            expires_at_unix: 1_757_000_000,
            account: "SIM1234567M".to_string(),
            redirect_uri: "https://127.0.0.1:8182".to_string(),
            issued_at_unix: 1_756_998_200,
        }
    }

    fn id(word: &str) -> ProviderId {
        ProviderId::new(word).expect("a wire word is a provider id")
    }

    #[test]
    fn a_sign_in_round_trips_through_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&SecretBytes::new(b"a-test-passphrase".to_vec()))
            .unwrap();
        assert!(read(dir.path(), &id("first"), Some(&vault)).is_none());

        assert!(store(Some(&vault), &id("first"), &record()));
        let back = read(dir.path(), &id("first"), Some(&vault)).expect("the record reads back");
        assert_eq!(back.client_id, "client-9f3a");
        assert_eq!(back.client_secret, "secret-9f3a");
        assert_eq!(back.refresh_token, "refresh-9f3a");
        assert_eq!(back.access_token, "access-9f3a");
        assert_eq!(back.expires_at_unix, 1_757_000_000);
        assert_eq!(back.account, "SIM1234567M");
        assert_eq!(back.env, "paper");
        assert_eq!(back.redirect_uri, "https://127.0.0.1:8182");
        assert_eq!(back.issued_at_unix, 1_756_998_200);

        // Another provider's record is not this one's.
        assert!(read(dir.path(), &id("second"), Some(&vault)).is_none());
    }

    /// A record sealed before `redirect_uri` and `issued_at_unix` existed
    /// parses unchanged; a key pair under the same id is no sign-in.
    #[test]
    fn an_older_sign_in_parses_and_a_key_pair_does_not() {
        let back = parse(
            r#"{"method":"oauth","env":"paper","client_id":"c","client_secret":"s",
                "refresh_token":"r","access_token":"a","expires_at_unix":5,"account":"A1"}"#,
        )
        .expect("an older record");
        assert_eq!(back.account, "A1");
        assert_eq!(back.redirect_uri, "");
        assert_eq!(back.issued_at_unix, 0);

        for payload in [
            r#"{"key":"k","secret":"s"}"#,
            r#"{"method":"key","account":"a"}"#,
            "not json",
        ] {
            assert!(parse(payload).is_none(), "{payload}");
        }
    }

    #[test]
    fn no_secret_reaches_a_formatted_record() {
        let formatted = format!("{:?}", record());
        assert!(!formatted.contains("refresh-9f3a"), "{formatted}");
        assert!(!formatted.contains("access-9f3a"), "{formatted}");
        assert!(!formatted.contains("secret-9f3a"), "{formatted}");
    }
}
