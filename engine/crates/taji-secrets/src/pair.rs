//! The venue credential read, shared by every crate that needs the pair.
//!
//! This is the ONE place the on-disk fact is spelled. It lives here rather than
//! in a consumer because two crates read it — `taji-trading`'s paper arm and
//! `taji`'s chart pipeline — and `taji-secrets` is the only crate both depend
//! on. `taji-trading` cannot expose a reader (any credential type on a `pub`
//! item fails its `tests/dependency_audit.rs`), and `taji` cannot be depended
//! on by `taji-trading`.
//!
//! The record shape is the one taji's connect ceremony writes
//! (`taji/src/entitlements/ceremony.rs`): a JSON object carrying `key` and
//! `secret`, under the record word the venue declares for each env.
//!
//! `<state_dir>/.env` is a
//! sanctioned second spelling of a venue's PAPER record only, under the two
//! variable names the venue declares, consulted ONLY when the record is absent
//! from the vault — a present record always wins, and a present-but-unreadable
//! record refuses rather than falling through. It exists
//! so a machine where the connect ceremony has not run can still boot; the
//! operator bridges it by symlinking their `.env` into the state dir.

use std::path::Path;

use crate::{ProviderId, SecretBytes, UnlockedVault, VaultHandle};

/// The record-absent fallback file, resolved under the same `state_dir` root the
/// vault does — never an absolute path and never the ambient process
/// environment, either of which would leak real credentials into tempdir tests.
const ENV_FILE: &str = ".env";

/// Which of the two spellings holds the credential. Asked without opening
/// anything, so a caller that only wants to say where the key came from never
/// unlocks a vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Vault,
    Env,
}

impl Source {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Vault => "vault",
            Self::Env => "env",
        }
    }
}

pub struct KeyPair {
    key: String,
    secret: String,
}

impl KeyPair {
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }
}

/// Hand-written: a derived `Debug` would print both fields verbatim, and this
/// value is constructed on a path whose errors are formatted.
impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyPair(<redacted>)")
    }
}

/// Read the key pair sealed under `record` out of the vault under `state_dir`.
/// Given `env_pair`, the names a venue declares for its paper record, fall back
/// to `<state_dir>/.env` when the vault holds no record; `None` has no fallback.
///
/// `vault` is the app session's unlocked vault. Without it there is nothing to
/// read a sealed record with, so the answer is the `.env` fallback or nothing.
///
/// Gated on `present()` first — a promptless header read — so an absent record
/// refuses instead of `unlock` minting a fresh vault as a side effect of looking
/// for nothing. Absence is the ONLY door to the fallback: a vault that is
/// present but fails to unlock, read, or parse refuses, so the fallback can
/// never mask a corrupt or sealed canonical store.
pub fn read(
    state_dir: &Path,
    record: &str,
    env_pair: Option<(&str, &str)>,
    vault: Option<&UnlockedVault>,
) -> Option<KeyPair> {
    let provider = ProviderId::new(record).ok()?;
    let fallback = || env_fallback(state_dir, record, env_pair?);
    let handle = VaultHandle::open(state_dir).ok()?;
    if !handle.present(&provider) {
        return fallback();
    }
    // No vault open this run, no read: there is no second way in, and the
    // `.env` fallback is for an ABSENT record, never a sealed one.
    let secret = vault?.read(&provider).ok()??;
    let payload = std::str::from_utf8(secret.expose()).ok()?;
    parse(payload)
}

/// Seal a `{key, secret}` pair under `record`, replacing whatever was there.
///
/// The write-back door for a credential the VENUE rotates: a single-use refresh
/// token is dead once an arm spends it, so the one the venue handed back has to
/// reach the record before the process exits. A first link and a rotation are
/// the same act, as they are in [`crate::oauth::store`].
///
/// `false` is a refusal with nothing written — no vault open this run, or it
/// locked. There is no `.env` spelling for a write.
#[must_use]
pub fn store(vault: Option<&UnlockedVault>, record: &str, key: &str, secret: &str) -> bool {
    let (Some(vault), Ok(provider)) = (vault, ProviderId::new(record)) else {
        return false;
    };
    let payload = serde_json::json!({ "key": key, "secret": secret }).to_string();
    vault
        .store(&provider, &SecretBytes::new(payload.into_bytes()))
        .is_ok()
}

/// Which spelling [`read`] would take, promptless: the vault's record index
/// first, then the fallback file, which is `read`'s own precedence — the pair
/// below asserts the two answer together. `None` is nothing linked.
#[must_use]
pub fn source(state_dir: &Path, record: &str, env_pair: Option<(&str, &str)>) -> Option<Source> {
    let provider = ProviderId::new(record).ok()?;
    let handle = VaultHandle::open(state_dir).ok()?;
    if handle.present(&provider) {
        return Some(Source::Vault);
    }
    let names = env_pair?;
    // The whole predicate, not the file's existence: a `.env` carrying another
    // service's secrets and neither of ours supplies no credential.
    let contents = std::fs::read_to_string(state_dir.join(ENV_FILE)).ok()?;
    parse_env(&contents, names).map(|_| Source::Env)
}

fn parse(payload: &str) -> Option<KeyPair> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    Some(KeyPair {
        key: value.get("key")?.as_str()?.to_string(),
        secret: value.get("secret")?.as_str()?.to_string(),
    })
}

/// `<state_dir>/.env`, consulted only from the record-absent branch above. Reads
/// no ambient environment and writes nothing, anywhere.
fn env_fallback(state_dir: &Path, record: &str, names: (&str, &str)) -> Option<KeyPair> {
    let path = state_dir.join(ENV_FILE);
    let contents = std::fs::read_to_string(&path).ok()?;
    let creds = parse_env(&contents, names)?;
    log::warn!(
        "{record} credential: absent from vault; read from {}",
        path.display()
    );
    Some(creds)
}

/// A strict subset of dotenv syntax — no escapes, no interpolation, no
/// continuations. Anything unrecognized on a line naming a required key refuses
/// the WHOLE file; lines naming any other key are skipped without their values
/// ever being examined (an operator `.env` carries other services' secrets).
fn parse_env(contents: &str, (key_name, secret_name): (&str, &str)) -> Option<KeyPair> {
    // An unparseable line only refuses the file if it names a required key;
    // otherwise it is another service's business.
    let names_required_key = |line: &str| line.contains(key_name) || line.contains(secret_name);
    let mut key: Option<String> = None;
    let mut secret: Option<String> = None;
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let assignment = match line.strip_prefix("export ") {
            Some(rest) => rest.trim_start(),
            None => line,
        };
        let Some((name, value)) = assignment.split_once('=') else {
            if names_required_key(line) {
                return None;
            }
            continue;
        };
        let name = name.trim();
        if !is_env_identifier(name) {
            if names_required_key(line) {
                return None;
            }
            continue;
        }
        let slot = if name == key_name {
            &mut key
        } else if name == secret_name {
            &mut secret
        } else {
            continue;
        };
        // Ambiguity is refusal, not last-wins.
        if slot.is_some() {
            return None;
        }
        *slot = Some(parse_env_value(value.trim())?);
    }
    Some(KeyPair {
        key: key?,
        secret: secret?,
    })
}

fn is_env_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Either a matched-quote literal with no escapes, or a bare token. Everything
/// else — empty, unclosed, whitespace, an inline `#` — is `None`.
fn parse_env_value(raw: &str) -> Option<String> {
    if let Some(quote) = raw.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let inner = raw.strip_prefix(quote)?.strip_suffix(quote)?;
        if inner.is_empty() || inner.contains(quote) || inner.contains('\\') {
            return None;
        }
        return Some(inner.to_string());
    }
    if raw.is_empty() || raw.contains(char::is_whitespace) || raw.contains(['#', '"', '\'']) {
        return None;
    }
    Some(raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: &str = "first";
    const LIVE: &str = "first-live";
    const PAIR: (&str, &str) = ("FIRST_API_KEY", "FIRST_API_SECRET");

    #[test]
    fn a_malformed_record_is_refused_rather_than_half_read() {
        assert!(parse("not json").is_none());
        assert!(parse(r#"{"key":"only-key"}"#).is_none());
        assert!(parse("{}").is_none());
        assert!(parse(r#"{"key":"k","secret":"s"}"#).is_some());
    }

    #[test]
    fn debug_never_renders_the_material() {
        let creds = parse(r#"{"key":"AKIA_VISIBLE","secret":"super-secret"}"#).unwrap();
        let rendered = format!("{creds:?}");
        assert!(!rendered.contains("AKIA_VISIBLE"));
        assert!(!rendered.contains("super-secret"));
    }

    /// The rotation loop: what [`store`] seals, [`read`] reads back, and a
    /// second store replaces rather than duplicates.
    #[test]
    fn a_stored_pair_reads_back_and_a_rotation_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&SecretBytes::new(b"a-test-passphrase".to_vec()))
            .unwrap();
        assert!(store(Some(&vault), "second", "refresh-1", "device-1"));
        let held = read(dir.path(), "second", None, Some(&vault)).expect("the record reads back");
        assert_eq!(held.key(), "refresh-1");
        assert_eq!(held.secret(), "device-1");

        assert!(store(Some(&vault), "second", "refresh-2", "device-1"));
        let rotated =
            read(dir.path(), "second", None, Some(&vault)).expect("the record reads back");
        assert_eq!(rotated.key(), "refresh-2", "the spent token is gone");
    }

    /// A vault that locked writes nothing.
    #[test]
    fn a_store_on_a_locked_vault_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&SecretBytes::new(b"a-test-passphrase".to_vec()))
            .unwrap();
        vault.lock();
        assert!(!store(Some(&vault), "second", "refresh-1", "device-1"));
        assert!(!store(None, "second", "refresh-1", "device-1"));
        assert!(
            !VaultHandle::open(dir.path())
                .unwrap()
                .present(&ProviderId::new("second").unwrap())
        );
    }

    #[test]
    fn an_absent_record_refuses_without_creating_a_vault() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());
        assert!(
            !dir.path().join("secrets").join("vault.taji").exists(),
            "the promptless presence gate must not mint a vault"
        );
    }

    #[test]
    fn a_state_dir_env_file_supplies_the_credential() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(ENV_FILE),
            "FIRST_API_KEY=test-key\nFIRST_API_SECRET=test-secret\n",
        )
        .unwrap();
        let creds = read(dir.path(), PAPER, Some(PAIR), None)
            .expect("the vault-absent fallback supplies the pair");
        assert_eq!(creds.key(), "test-key");
        assert_eq!(creds.secret(), "test-secret");
        assert!(
            !dir.path().join("secrets").join("vault.taji").exists(),
            "the fallback must never write a vault"
        );
    }

    /// The precedence is spelled twice — once as the read, once as the
    /// question — so it is pinned that they answer together.
    #[test]
    fn source_names_where_read_found_it() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(source(dir.path(), PAPER, Some(PAIR)), None);
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());

        std::fs::write(
            dir.path().join(ENV_FILE),
            "FIRST_API_KEY=test-key\nFIRST_API_SECRET=test-secret\n",
        )
        .unwrap();
        assert_eq!(source(dir.path(), PAPER, Some(PAIR)), Some(Source::Env));
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_some());

        // A file with neither of our keys in it is not a credential.
        std::fs::write(dir.path().join(ENV_FILE), "OTHER_SERVICE_KEY=not-ours\n").unwrap();
        assert_eq!(source(dir.path(), PAPER, Some(PAIR)), None);
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());
    }

    /// The precedence pin. A sealed vault holds the record, so a run without
    /// the password refuses rather than falling through, even with a perfectly
    /// good `.env` beside it.
    #[test]
    fn env_fallback_only_when_vault_absent() {
        let dir = tempfile::tempdir().unwrap();
        let provider = ProviderId::new(PAPER).unwrap();
        {
            let handle = VaultHandle::open(dir.path()).unwrap();
            let vault = handle
                .unlock(&SecretBytes::from_slice(b"creds-vault-test-pass"))
                .expect("an absent vault unlocks into a fresh sealed vault");
            vault
                .store(
                    &provider,
                    &SecretBytes::from_slice(br#"{"key":"vault-key","secret":"vault-secret"}"#),
                )
                .unwrap();
        }
        assert!(
            VaultHandle::open(dir.path()).unwrap().present(&provider),
            "the bootstrap must leave the record present"
        );
        std::fs::write(
            dir.path().join(ENV_FILE),
            "FIRST_API_KEY=env-key\nFIRST_API_SECRET=env-secret\n",
        )
        .unwrap();

        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());
        // The record is where the credential is, readable this run or not.
        assert_eq!(source(dir.path(), PAPER, Some(PAIR)), Some(Source::Vault));
    }

    /// A vault file that does not parse is a present-but-unreadable vault: both
    /// questions refuse rather than fall through to the `.env` beside it.
    #[test]
    fn a_corrupt_vault_never_falls_back_to_env() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("secrets")).unwrap();
        std::fs::write(
            dir.path().join("secrets").join("vault.taji"),
            b"not a vault",
        )
        .unwrap();
        std::fs::write(
            dir.path().join(ENV_FILE),
            "FIRST_API_KEY=env-key\nFIRST_API_SECRET=env-secret\n",
        )
        .unwrap();
        assert!(VaultHandle::open(dir.path()).is_err());
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());
        assert_eq!(source(dir.path(), PAPER, Some(PAIR)), None);
    }

    /// The sealed-vault path: with the session's vault the record reads; the
    /// same vault without one refuses (and never falls through to `.env`).
    #[test]
    fn credential_reads_a_passphrase_sealed_vault() {
        let dir = tempfile::tempdir().unwrap();
        let provider = ProviderId::new(PAPER).unwrap();
        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&SecretBytes::from_slice(b"minted-vault-password"))
            .unwrap();
        vault
            .store(
                &provider,
                &SecretBytes::from_slice(br#"{"key":"vault-key","secret":"vault-secret"}"#),
            )
            .unwrap();

        let creds =
            read(dir.path(), PAPER, Some(PAIR), Some(&vault)).expect("the sealed vault opens");
        assert_eq!(creds.key(), "vault-key");
        assert_eq!(creds.secret(), "vault-secret");

        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());
    }

    /// The live record reads out of a sealed vault under its own id, beside
    /// the paper one, and a `.env` never stands in for it.
    #[test]
    fn the_live_record_is_its_own_and_env_never_serves_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(ENV_FILE),
            "FIRST_API_KEY=env-key\nFIRST_API_SECRET=env-secret\n",
        )
        .unwrap();
        assert!(read(dir.path(), LIVE, None, None).is_none());
        assert_eq!(source(dir.path(), LIVE, None), None);
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_some());

        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&SecretBytes::from_slice(b"minted-vault-password"))
            .unwrap();
        vault
            .store(
                &ProviderId::new(LIVE).unwrap(),
                &SecretBytes::from_slice(br#"{"key":"live-key","secret":"live-secret"}"#),
            )
            .unwrap();
        let live = read(dir.path(), LIVE, None, Some(&vault)).expect("the live record");
        assert_eq!(live.key(), "live-key");
        assert_eq!(source(dir.path(), LIVE, None), Some(Source::Vault));
        // The paper record still reads its own `.env`, never the live key.
        let paper = read(dir.path(), PAPER, Some(PAIR), Some(&vault)).expect("the paper fallback");
        assert_eq!(paper.key(), "env-key");
    }

    /// A record whose venue declares no `.env` names never reads the file,
    /// even one holding the names another declares.
    #[test]
    fn a_record_declaring_no_env_pair_never_reads_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(ENV_FILE),
            "FIRST_API_KEY=test-key\nFIRST_API_SECRET=test-secret\n",
        )
        .unwrap();
        assert!(read(dir.path(), PAPER, None, None).is_none());
        assert_eq!(source(dir.path(), PAPER, None), None);
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_some());
    }

    #[test]
    fn a_half_present_env_file_refuses_rather_than_half_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(ENV_FILE), "FIRST_API_KEY=test-key\n").unwrap();
        assert!(read(dir.path(), PAPER, Some(PAIR), None).is_none());
    }

    #[test]
    fn a_malformed_env_value_on_a_required_key_refuses() {
        let unclosed = "FIRST_API_KEY=\"test-key\nFIRST_API_SECRET=test-secret\n";
        assert!(parse_env(unclosed, PAIR).is_none());

        let empty = "FIRST_API_KEY=\nFIRST_API_SECRET=test-secret\n";
        assert!(parse_env(empty, PAIR).is_none());

        let duplicate = "FIRST_API_KEY=one\nFIRST_API_KEY=two\nFIRST_API_SECRET=test-secret\n";
        assert!(parse_env(duplicate, PAIR).is_none());

        let inline_comment = "FIRST_API_KEY=test-key # live\nFIRST_API_SECRET=test-secret\n";
        assert!(parse_env(inline_comment, PAIR).is_none());

        let no_assignment = "FIRST_API_KEY\nFIRST_API_SECRET=test-secret\n";
        assert!(parse_env(no_assignment, PAIR).is_none());

        let escaped = "FIRST_API_KEY=\"test\\\\key\"\nFIRST_API_SECRET=test-secret\n";
        assert!(parse_env(escaped, PAIR).is_none());
    }

    #[test]
    fn env_parse_tolerates_the_operator_file_shape() {
        let contents = concat!(
            "# first paper\n",
            "\n",
            "export FIRST_API_KEY=\"test-key\"\n",
            "OTHER_KEY=whatever value # another service\n",
            "  FIRST_API_SECRET = 'test-secret'  \n",
        );
        let creds = parse_env(contents, PAIR).expect("the operator file shape parses");
        assert_eq!(creds.key(), "test-key");
        assert_eq!(creds.secret(), "test-secret");
    }
}
