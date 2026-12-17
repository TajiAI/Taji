//! Tradovate's link: the typed login signed in on `env`'s host and its
//! accounts listed, one row each. A login is a check that keeps what it
//! signs in, so its candidate is the kernel's, held until the seal.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::{Accepted, Candidate, Env, LinkRefusal, LinkVerdict};

use crate::TradovateError as E;
use crate::venue::base as env_base;

/// Why a Tradovate link listed no account.
#[derive(Debug)]
pub enum Refusal {
    /// The venue's own `errorText` on the login: wrong name, password or key.
    Denied(String),
    /// `captcha`, `penalized` (a ticket, a lockout still held, or the local
    /// failed-login budget spent), `record`, `unreachable` or `no_accounts`.
    Word(LinkRefusal),
}

/// Where the Tradovate login `name`'s 429 or captcha lockout on `base`
/// survives a restart, under the plugin's `home`; the name is hashed so no
/// filename carries it.
#[must_use]
pub fn hold(home: &Path, base: &str, name: &str) -> PathBuf {
    let key: String = Sha256::digest(format!("{base}\n{name}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    home.join(format!("hold-{key}.json"))
}

/// The accounts `login`, a typed login, lists on `base`, `(number,
/// lowercased accountType)`: the link's validation. Its hold file is keyed
/// off the login's revealed name under `home`, as the arm's is; a 429's
/// lockout there ends first.
///
/// # Errors
/// The refusal the link answers with.
pub async fn accounts(
    login: &Login,
    base: &str,
    home: &Path,
) -> Result<Vec<(String, String)>, Refusal> {
    let name = login
        .reveal(crate::NAME)
        .map_err(|_| Refusal::Word(LinkRefusal::Record))?;
    let session = crate::Session::shared(base, login.clone(), Some(hold(home, base, &name)));
    session.relink().await;
    let listed = crate::accounts(&session).await.map_err(|e| match e {
        E::Denied(text) => Refusal::Denied(text),
        E::Captcha => Refusal::Word(LinkRefusal::Captcha),
        E::Penalized(_) | E::Held { .. } | E::Budget(_) => Refusal::Word(LinkRefusal::Penalized),
        _ => Refusal::Word(LinkRefusal::Unreachable),
    })?;
    if listed.is_empty() {
        return Err(Refusal::Word(LinkRefusal::NoAccounts));
    }
    Ok(listed.into_iter().map(|a| (a.name, a.kind)).collect())
}

/// `url`'s host, `""` where it parses to none.
pub(crate) fn host(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

#[derive(Default)]
pub struct Auth {
    /// A test's fake vendor in place of either env's host.
    base: Option<String>,
}

impl Auth {
    /// The auth on `base`, a test's fake vendor, granted its host alone.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn at(base: &str) -> Self {
        Self {
            base: Some(base.to_owned()),
        }
    }

    fn base(&self, env: Env) -> &str {
        self.base.as_deref().unwrap_or(env_base(env))
    }
}

#[taji_plugin::async_trait]
impl taji_plugin::vendor::Auth for Auth {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn hosts(&self, env: Env) -> Vec<String> {
        vec![host(self.base(env))]
    }

    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
        let Some(login) = candidate.login else {
            return LinkVerdict::Refused(LinkRefusal::Key);
        };
        let env = candidate.env;
        match accounts(login, self.base(env), candidate.home).await {
            Ok(listed) => LinkVerdict::Accepted(Accepted {
                accounts: (listed.into_iter())
                    .map(|(number, kind)| (number, env == Env::Live, kind))
                    .collect(),
                ..Accepted::default()
            }),
            Err(Refusal::Denied(text)) => LinkVerdict::Denied(text),
            Err(Refusal::Word(word)) => LinkVerdict::Refused(word),
        }
    }
}
