//! Vault records, linked-ids files and refusal words shared by
//! [`super::channels`] and [`super::voice`].

use crate::wire::Code;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use taji_plugin::channel::Secret;
use taji_plugin::report::Failed;
use taji_secrets::{ProviderId, SecretBytes, UnlockedVault};

use super::{Reply, owner_only};

/// 400 `fields`: a key `name`'s form does not hold, beside those it does.
pub(super) fn takes_no(name: &str, stray: &str, fields: &[&str]) -> Reply {
    let mut words = format!("{name} takes no `{stray}`");
    if !fields.is_empty() {
        words.push_str(&format!("; it takes `{}`", fields.join("` and `")));
    }
    Reply::refusal(Code::Fields, words)
}

/// The session's open vault, `None` while it is locked.
pub type Vault = Arc<dyn Fn() -> Option<Arc<UnlockedVault>> + Send + Sync>;

pub(super) fn vault_locked() -> Reply {
    Reply::refusal(
        Code::VaultLocked,
        "the vault is locked: unlock it in Taji's window",
    )
}

/// What an arm's manifest form tells the kernel: its `refusals` (word to sentence), each field's `labels` (name to
/// caption) and the names of its `on` fields, typed beside the link, handed to `link`, never sealed.
#[derive(Clone, Default)]
pub struct FormWords {
    pub refusals: BTreeMap<String, String>,
    pub labels: BTreeMap<String, String>,
    pub asides: Vec<String>,
}

/// `label` inside a sentence, with its article: `Bot token` is `a bot token`, `URL` stays `a URL`.
fn an(label: &str) -> String {
    let word = label.split(' ').next().unwrap_or_default();
    let label = if word.chars().skip(1).any(char::is_uppercase) {
        label.to_string()
    } else {
        word.to_lowercase() + &label[word.len()..]
    };
    let vowel = label.starts_with(['a', 'e', 'i', 'o', 'A', 'E', 'I', 'O']);
    format!("{} {label}", if vowel { "an" } else { "a" })
}

/// Sealed-slot storage and manifest form words for one arm family.
pub(super) struct Sealed {
    prefix: &'static str,
    file: &'static str,
    state: PathBuf,
    forms: HashMap<String, FormWords>,
}

impl Sealed {
    pub(super) fn new(
        prefix: &'static str,
        file: &'static str,
        state: PathBuf,
        forms: HashMap<String, FormWords>,
    ) -> Self {
        Self {
            prefix,
            file,
            state,
            forms,
        }
    }

    pub(super) fn record(&self, id: &str) -> Option<ProviderId> {
        ProviderId::new(&format!("{}{id}", self.prefix)).ok()
    }

    /// Reads `<state>/<file>` at boot; `null` when absent or unreadable.
    pub(super) fn load(&self) -> Value {
        std::fs::read(self.state.join(self.file))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes `entries` to `<state>/<file>` owner-only.
    pub(super) fn save(&self, entries: Map<String, Value>) -> std::io::Result<()> {
        owner_only(
            &self.state.join(self.file),
            &Value::Object(entries).to_string(),
        )
    }

    /// Reads `id`'s sealed secret from `vault`; `Err(vault_locked())` on a
    /// vault error, `Ok(None)` when locked, absent or unreadable.
    pub(super) fn read(
        &self,
        vault: Option<&Arc<UnlockedVault>>,
        id: &str,
    ) -> Result<Option<Secret>, Reply> {
        match vault.zip(self.record(id)).map(|(v, r)| v.read(&r)) {
            Some(Ok(Some(bytes))) => Ok(serde_json::from_slice(bytes.expose()).ok()),
            Some(Err(_)) => Err(vault_locked()),
            _ => Ok(None),
        }
    }

    /// Seals `secret` under `id`'s vault record.
    pub(super) fn seal(
        &self,
        vault: &UnlockedVault,
        id: &str,
        secret: &Secret,
    ) -> Result<(), Reply> {
        let bytes = serde_json::to_vec(secret).expect("a map of strings prints");
        let sealed = self
            .record(id)
            .map(|r| vault.store(&r, &SecretBytes::from_slice(&bytes)));
        match sealed {
            Some(Ok(())) => Ok(()),
            _ => Err(vault_locked()),
        }
    }

    /// Forgets `id`'s vault record.
    pub(super) fn forget(&self, vault: &UnlockedVault, id: &str) -> Result<(), Reply> {
        if self.record(id).is_some_and(|r| vault.delete(&r).is_ok()) {
            Ok(())
        } else {
            Err(vault_locked())
        }
    }

    /// `id`'s `on` fields.
    pub(super) fn asides(&self, id: &str) -> &[String] {
        self.forms.get(id).map_or(&[], |form| &form.asides)
    }

    /// 400 `fields`: what `name`'s form still needs, each of `missing` by its label, `field` the first.
    pub(super) fn needs(&self, id: &str, name: &str, missing: &[&str]) -> Reply {
        let labels = self.forms.get(id).map(|form| &form.labels);
        let named: Vec<String> = (missing.iter())
            .map(|field| {
                an(labels
                    .and_then(|l| l.get(*field))
                    .map_or(field, String::as_str))
            })
            .collect();
        Reply::refusal_with(
            Code::Fields,
            format_args!("{name} needs {}", named.join(" and ")),
            json!({ "field": missing.first() }),
        )
    }

    pub(super) fn sentence(&self, id: &str, failed: Failed) -> String {
        match failed {
            Failed::Refused(why) | Failed::Unreached(why) => why,
            Failed::Word(word) => self.word_sentence(id, &word),
        }
    }

    pub(super) fn word_sentence(&self, id: &str, word: &str) -> String {
        (self.forms.get(id).and_then(|form| form.refusals.get(word)))
            .cloned()
            .unwrap_or_else(|| word.to_string())
    }
}
