//! A bars provider's API key in the device vault — the record `link/data/link`
//! seals, and `taji_trading::hub` reads when it builds that provider's client.
//! The call that CHECKS a key before it is sealed is the hub's too
//! (`hub::check`): no vendor client is built here.
//!
//! Beside the venue's record, not inside it: a data key reaches no venue and
//! boots no arm, so it writes no `sources/` marker and presence is the record
//! itself. This module LINKS the key; the hub reads it. The record is `taji_secrets::ProviderId::new(provider.wire())` and its bytes are
//! the key verbatim. Each op reads through the session's open vault, as
//! `ceremony.rs`'s credential ops do.

use crate::wire::Code;
use std::path::Path;

use taji_brokerage::ProviderId;
use taji_plugin::vendor::Seat;
use taji_secrets::{SecretBytes, UnlockedVault, VaultHandle};
use taji_trading::hub::KeyVerdict;

use super::CredentialStorageError;
use super::ceremony::state_dir;
use crate::wire::Reply;

/// Seal `key` under `provider` only if `check` says the vendor accepted it.
/// A `Seat::Key` source is keyed here; a `Seat::Captured` source's pair is
/// proved and sealed by the hub (`hub::captured_link`), and only read for
/// presence and deleted here.
///
/// A run that holds no open vault stores nothing, and it refuses
/// before the check runs: no call is made for a key that could not be sealed.
pub fn link(
    provider: ProviderId,
    key: &str,
    check: impl FnOnce(&str) -> KeyVerdict,
) -> Result<KeyVerdict, CredentialStorageError> {
    let vault = super::vault::session().ok_or(CredentialStorageError)?;
    link_at(&vault, provider, key, check)
}

/// A plugin's sign-in sealed under its id, replacing the one before it.
pub fn store_sign_in(
    provider: ProviderId,
    record: &taji_secrets::oauth::OAuthRecord,
) -> Result<(), CredentialStorageError> {
    let vault = super::vault::session().ok_or(CredentialStorageError)?;
    if !taji_secrets::oauth::store(Some(&vault), &id(provider)?, record) {
        return Err(CredentialStorageError);
    }
    Ok(())
}

pub fn delete(provider: ProviderId) -> Result<(), CredentialStorageError> {
    let vault = super::vault::session().ok_or(CredentialStorageError)?;
    delete_at(&state_dir(), provider, &vault)
}

/// Promptless: the vault header alone, no unlock.
#[must_use]
pub fn present(provider: ProviderId) -> bool {
    present_at(&state_dir(), provider)
}

/// The record a data key is sealed under: a first-party provider's own, or
/// a plugin's that signs in, under its id (its key, or its sign-in).
fn id(provider: ProviderId) -> Result<taji_secrets::ProviderId, CredentialStorageError> {
    if crate::plugin::signs_in(provider).is_none()
        && !taji_trading::hub::seat(provider).is_some_and(Seat::record)
    {
        return Err(CredentialStorageError);
    }
    taji_secrets::ProviderId::new(provider.wire()).map_err(|_| CredentialStorageError)
}

pub(crate) fn link_at(
    vault: &UnlockedVault,
    provider: ProviderId,
    key: &str,
    check: impl FnOnce(&str) -> KeyVerdict,
) -> Result<KeyVerdict, CredentialStorageError> {
    id(provider)?;
    let verdict = check(key);
    if verdict == KeyVerdict::Accepted {
        store_at(vault, provider, key)?;
    }
    Ok(verdict)
}

/// A key the vendor did not accept, as the `failed link` word and the wire's
/// answer: 409 `rejected` with the vendor's words as `reason`, 502
/// `unreachable`. `None` for an accepted key.
#[must_use]
pub fn refusal(verdict: &KeyVerdict) -> Option<(&'static str, Reply)> {
    match verdict {
        KeyVerdict::Accepted => None,
        KeyVerdict::Refused(words) => Some(("rejected", Reply::refusal(Code::Rejected, words))),
        KeyVerdict::Unreachable => Some((
            "unreachable",
            Reply::refusal(Code::Unreachable, "the vendor did not answer"),
        )),
    }
}

fn store_at(
    vault: &UnlockedVault,
    provider: ProviderId,
    key: &str,
) -> Result<(), CredentialStorageError> {
    let id = id(provider)?;
    vault
        .store(&id, &SecretBytes::from_slice(key.as_bytes()))
        .map_err(|_| CredentialStorageError)
}

/// The sealed key back out. TEST-only: a fetch reads its own key through the
/// hub (`taji_trading::hub`), which is the one place a bar is fetched over a
/// credential; what this proves is that [`store`] sealed bytes that read back.
#[cfg(test)]
fn read_at(vault: &UnlockedVault, provider: ProviderId) -> Option<String> {
    let secret = vault.read(&id(provider).ok()?).ok()??;
    String::from_utf8(secret.expose().to_vec()).ok()
}

/// Forgets `id`'s link: deletes its vault record if present (refusing when
/// sealed with no open vault), then drops `id` from `link.prefer` and the
/// process's egress login table. Absent records need no vault.
pub(crate) fn forget_at(
    state_dir: &Path,
    vault: Option<&UnlockedVault>,
    id: &str,
) -> Result<(), CredentialStorageError> {
    if let Ok(record) = taji_secrets::ProviderId::new(id)
        && VaultHandle::open(state_dir)
            .map_err(|_| CredentialStorageError)?
            .present(&record)
    {
        vault
            .ok_or(CredentialStorageError)?
            .delete(&record)
            .map_err(|_| CredentialStorageError)?;
    }
    super::prefer::forget_at(state_dir, id);
    super::vault::egress().forget(id, id);
    Ok(())
}

/// The key goes, and the provider's word from every `link.prefer` value with it.
/// `provider`'s record deleted, then its login forgotten in the process's
/// table, so nothing it seals after lands in a deleted or relinked record.
fn delete_at(
    state_dir: &Path,
    provider: ProviderId,
    vault: &UnlockedVault,
) -> Result<(), CredentialStorageError> {
    id(provider)?;
    forget_at(state_dir, Some(vault), provider.wire())
}

pub(in crate::entitlements) fn present_at(state_dir: &Path, provider: ProviderId) -> bool {
    match (VaultHandle::open(state_dir), id(provider)) {
        (Ok(handle), Ok(id)) => handle.present(&id),
        _ => false,
    }
}

/// Deletes each record sealed under the id of a source in `seats` that is seated on no credential and
/// signs in nowhere: a sign-in the source no longer reads. A refused delete is logged and retried at the
/// next unlock. Returns the sources whose record went.
pub(crate) fn remove_unseated(
    state_dir: &Path,
    vault: &UnlockedVault,
    seats: &[(ProviderId, Seat)],
) -> Vec<ProviderId> {
    remove_unseated_over(state_dir, vault, seats, |p| {
        crate::plugin::signs_in(p).is_some()
    })
}

/// Provider ids no longer in the hub whose sealed sign-in is deleted at unlock.
const RETIRED: &[&str] = &["robinhood-web"];

fn remove_unseated_over(
    state_dir: &Path,
    vault: &UnlockedVault,
    seats: &[(ProviderId, Seat)],
    signs_in: impl Fn(ProviderId) -> bool,
) -> Vec<ProviderId> {
    let Ok(handle) = VaultHandle::open(state_dir) else {
        return Vec::new();
    };
    for id in RETIRED {
        let Ok(record) = taji_secrets::ProviderId::new(id) else {
            continue;
        };
        if !handle.present(&record) {
            continue;
        }
        match vault.delete(&record) {
            Ok(()) => log::info!(
                "link: removed {id}'s stored sign-in; Robinhood now reads through its MCP"
            ),
            Err(err) => log::warn!("link: {id}'s stored sign-in not removed: {err}"),
        }
    }
    let mut removed = Vec::new();
    for &(p, seat) in seats {
        if !seat.keyless() || signs_in(p) {
            continue;
        }
        let Ok(record) = taji_secrets::ProviderId::new(p.wire()) else {
            continue;
        };
        if !handle.present(&record) {
            continue;
        }
        match vault.delete(&record) {
            Ok(()) => {
                log::info!(
                    "link: removed {}'s stored sign-in; it now reads through its own window",
                    p.wire()
                );
                removed.push(p);
            }
            Err(err) => log::warn!("link: {}'s stored sign-in not removed: {err}", p.wire()),
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use serde_json::json;
    use taji_brokerage::InstrumentClass;

    use super::*;
    use crate::entitlements::vault;

    const KEY: &str = "db-FAKE-0000";

    fn open(dir: &Path) -> UnlockedVault {
        let _vendors = crate::wire::fixture::composed();
        VaultHandle::open(dir)
            .and_then(|h| h.unlock(&SecretBytes::from_slice(b"data-key-test-pass")))
            .expect("the test vault opens")
    }

    #[test]
    fn a_data_key_round_trips_through_the_vault() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let databento = taji_databento::provider();
        assert!(!present_at(dir.path(), databento));

        store_at(&open(dir.path()), databento, KEY).expect("store");
        assert!(present_at(dir.path(), databento));
        assert_eq!(read_at(&open(dir.path()), databento).as_deref(), Some(KEY));
        // No marker: the record is the presence.
        assert!(!dir.path().join("sources").exists());

        let prefer = super::super::prefer::write_at;
        let future = serde_json::json!(["massive"]);
        let equity = serde_json::json!(["databento", future[0]]);
        prefer(dir.path(), "data", Some(InstrumentClass::Equity), &equity).expect("pin");
        prefer(dir.path(), "data", Some(InstrumentClass::Future), &future).expect("pin");
        delete_at(dir.path(), databento, &open(dir.path())).expect("delete");
        assert!(!present_at(dir.path(), databento));
        assert_eq!(read_at(&open(dir.path()), databento), None);
        let data = super::super::prefer::read_at(dir.path()).data;
        assert_eq!(data["equity"], ["massive"], "the unlink drops its word");
        assert_eq!(data["future"], ["massive"], "another provider's list stays");
    }

    /// A deleted key's login leaves the process's table at the delete, with
    /// no hub to reseat.
    #[test]
    fn an_unlinked_data_key_is_forgotten_at_the_delete() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let provider = taji_fred::provider();
        store_at(&open(dir.path()), provider, KEY).expect("store");
        let egress = vault::egress();
        let admitted = egress.admit(taji_brokerage::egress::Grant {
            plugin: provider.wire(),
            record: provider.wire(),
            identity: &["key"],
            fields: vec![("key", zeroize::Zeroizing::new(KEY.to_string()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        drop(admitted);
        assert!(egress.login(provider.wire(), provider.wire()).is_some());
        delete_at(dir.path(), provider, &open(dir.path())).expect("delete");
        assert!(egress.login(provider.wire(), provider.wire()).is_none());
    }

    #[test]
    fn a_stored_sign_in_no_source_seats_on_is_removed_once() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let (keyless, keyed) = (taji_yahoo::provider(), taji_fred::provider());
        let vault = open(dir.path());
        let record = |p: ProviderId| taji_secrets::ProviderId::new(p.wire()).unwrap();
        for p in [keyless, keyed] {
            vault
                .store(&record(p), &SecretBytes::from_slice(KEY.as_bytes()))
                .expect("seal");
        }
        let seats = [(keyless, Seat::Keyless), (keyed, Seat::Key { anew: false })];
        let present = |p: ProviderId| VaultHandle::open(dir.path()).unwrap().present(&record(p));

        assert_eq!(remove_unseated(dir.path(), &vault, &seats), vec![keyless]);
        assert!(!present(keyless), "the keyless source's record went");
        assert!(present(keyed), "a keyed source's key stays");
        assert!(remove_unseated(dir.path(), &vault, &seats).is_empty());
    }

    #[test]
    fn a_retired_robinhood_web_sign_in_is_deleted_at_unlock() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let vault = open(dir.path());
        let record = taji_secrets::ProviderId::new("robinhood-web").unwrap();
        vault
            .store(&record, &SecretBytes::from_slice(KEY.as_bytes()))
            .expect("seal");
        let present = || VaultHandle::open(dir.path()).unwrap().present(&record);
        assert!(present());

        remove_unseated(dir.path(), &vault, &[]);
        assert!(!present(), "the retired provider's record went");
    }

    #[test]
    fn a_signing_in_plugins_record_stays() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let signer = cboe_daily::provider();
        let vault = open(dir.path());
        let record = taji_secrets::ProviderId::new(signer.wire()).unwrap();
        vault
            .store(&record, &SecretBytes::from_slice(KEY.as_bytes()))
            .expect("seal");
        let removed = remove_unseated_over(dir.path(), &vault, &[(signer, Seat::Asked)], |_| true);
        assert!(removed.is_empty());
        assert!(VaultHandle::open(dir.path()).unwrap().present(&record));
    }

    #[test]
    fn a_refused_key_is_never_sealed() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let databento = taji_databento::provider();

        for unsealed in [
            KeyVerdict::Refused("Authentication failed.".into()),
            KeyVerdict::Unreachable,
        ] {
            assert_eq!(
                link_at(&open(dir.path()), databento, KEY, |_| unsealed.clone()),
                Ok(unsealed)
            );
            assert!(!present_at(dir.path(), databento));
        }

        assert_eq!(
            link_at(&open(dir.path()), databento, KEY, |_| {
                KeyVerdict::Accepted
            }),
            Ok(KeyVerdict::Accepted)
        );
        assert_eq!(read_at(&open(dir.path()), databento).as_deref(), Some(KEY));
    }

    #[test]
    fn fred_is_sealed_only_on_accepted() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let fred = taji_fred::provider();
        let key = "0123456789abcdef0123456789abcdef";

        let refused = KeyVerdict::Refused("not registered".into());
        assert_eq!(
            link_at(&open(dir.path()), fred, key, |_| refused.clone()),
            Ok(refused)
        );
        assert_eq!(
            link_at(&open(dir.path()), fred, key, |_| KeyVerdict::Unreachable),
            Ok(KeyVerdict::Unreachable)
        );
        assert!(!present_at(dir.path(), fred));

        assert_eq!(
            link_at(&open(dir.path()), fred, key, |_| KeyVerdict::Accepted),
            Ok(KeyVerdict::Accepted)
        );
        assert_eq!(read_at(&open(dir.path()), fred).as_deref(), Some(key));
    }

    #[test]
    fn a_key_not_accepted_answers_the_vendors_words_or_unreachable() {
        assert!(refusal(&KeyVerdict::Accepted).is_none());

        let (word, reply) =
            refusal(&KeyVerdict::Refused("Authentication failed.".into())).expect("refused");
        assert_eq!((word, reply.status), ("rejected", 409));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&reply.body).unwrap(),
            json!({ "error": "rejected", "reason": "Authentication failed." })
        );

        let (word, reply) = refusal(&KeyVerdict::Unreachable).expect("unreachable");
        assert_eq!((word, reply.status), ("unreachable", 502));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&reply.body).unwrap(),
            json!({ "error": "unreachable", "reason": "the vendor did not answer" })
        );
    }

    #[test]
    fn only_the_data_providers_are_keyed_here() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            store_at(&open(dir.path()), taji_alpaca::provider(), KEY),
            Err(CredentialStorageError)
        );
        assert!(!present_at(dir.path(), taji_alpaca::provider()));
        store_at(&open(dir.path()), taji_massive::provider(), KEY).expect("massive");
        assert_eq!(
            read_at(&open(dir.path()), taji_massive::provider()).as_deref(),
            Some(KEY)
        );
    }

    #[test]
    fn a_locked_vault_reads_nothing() {
        let _vendors = crate::wire::fixture::composed();
        let _guard = vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        store_at(&open(dir.path()), taji_databento::provider(), KEY).expect("store");

        let locked = open(dir.path());
        locked.lock();
        assert_eq!(read_at(&locked, taji_databento::provider()), None);

        // No session: the op never runs, and nothing is asked of the
        // vendor for a key that could not be sealed.
        vault::lock_session();
        assert_eq!(
            link(taji_databento::provider(), KEY, |_| unreachable!(
                "the vault refuses before the vendor is asked"
            )),
            Err(CredentialStorageError)
        );
        assert_eq!(
            delete(taji_databento::provider()),
            Err(CredentialStorageError)
        );
    }

    #[test]
    fn forget_at_requires_vault_only_when_a_record_is_present() {
        let dir = tempfile::tempdir().unwrap();
        let id = "toy-l13-29";
        let record = taji_secrets::ProviderId::new(id).unwrap();
        assert_eq!(forget_at(dir.path(), None, id), Ok(()));

        let vault = open(dir.path());
        vault
            .store(&record, &SecretBytes::from_slice(KEY.as_bytes()))
            .expect("store");
        let kept = json!(["other"]);
        super::super::prefer::write_at(
            dir.path(),
            "data",
            Some(InstrumentClass::Equity),
            &json!([id, kept[0]]),
        )
        .expect("pin");
        let egress = vault::egress();
        let admitted = egress.admit(taji_brokerage::egress::Grant {
            plugin: id,
            record: id,
            identity: &["key"],
            fields: vec![("key", zeroize::Zeroizing::new(KEY.to_string()))],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        drop(admitted);

        assert_eq!(forget_at(dir.path(), None, id), Err(CredentialStorageError));
        assert!(
            VaultHandle::open(dir.path()).unwrap().present(&record),
            "a refused forget leaves the record sealed"
        );
        assert_eq!(
            super::super::prefer::read_at(dir.path()).data["equity"],
            [id, kept[0].as_str().unwrap()]
        );
        assert!(egress.login(id, id).is_some());

        assert_eq!(forget_at(dir.path(), Some(&vault), id), Ok(()));
        assert!(!VaultHandle::open(dir.path()).unwrap().present(&record));
        assert_eq!(vault.read(&record).unwrap(), None);
        assert_eq!(
            super::super::prefer::read_at(dir.path()).data["equity"],
            ["other"]
        );
        assert!(egress.login(id, id).is_none());
        assert_eq!(forget_at(dir.path(), None, id), Ok(()));
    }
}
