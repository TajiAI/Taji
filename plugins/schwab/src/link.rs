//! Schwab's link: the candidate's token checked against `accountNumbers`, and
//! the OAuth sign-in it declares to the host.

use taji_plugin::vendor::{Accepted, Candidate, Env, LinkRefusal, LinkVerdict};
use taji_plugin::{ClientAuth, SignInDecl, SignInKind};

use crate::{SchwabClient, SchwabError, TokenStore};

/// Schwab's link: `accountNumbers` read on the candidate's token, a store of
/// its own seeded with its life so a link that fails here leaves the hub's
/// sign-in the one its relink and budgets name. Every account is a live row,
/// and the record names no account number: a row keeps its tail and hash
/// alone.
///
/// Refused `invalid_key` when the venue refused the token or listed nothing,
/// `exchange` when the read did not land.
#[derive(Default)]
pub struct Auth {
    /// A test's fake vendor in place of the venue's endpoint.
    base: Option<String>,
}

impl Auth {
    /// The auth on `base`, a test's fake vendor, granted its host alone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn at(base: &str) -> Self {
        Self {
            base: Some(base.to_owned()),
        }
    }

    fn base(&self) -> &str {
        self.base.as_deref().unwrap_or(crate::API_BASE)
    }
}

#[taji_plugin::async_trait]
impl taji_plugin::vendor::Auth for Auth {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn hosts(&self, _env: Env) -> Vec<String> {
        match &self.base {
            Some(base) => vec![
                base.split_once("://")
                    .map_or(base.as_str(), |(_, host)| host)
                    .to_owned(),
            ],
            None => (crate::HOSTS.iter()).map(|&host| host.to_owned()).collect(),
        }
    }

    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
        let Some(login) = candidate.login else {
            return LinkVerdict::Refused(LinkRefusal::Key);
        };
        let base = self.base();
        let tokens = TokenStore::unlisted(login.clone(), base).seeded(candidate.expires_at_unix);
        let listed = match crate::account_numbers(&SchwabClient::new(base, tokens)).await {
            Ok(listed) => listed,
            Err(e) => {
                return LinkVerdict::Refused(match e {
                    SchwabError::Status {
                        status: 401 | 403, ..
                    } => LinkRefusal::InvalidKey,
                    _ => LinkRefusal::Exchange,
                });
            }
        };
        if listed.is_empty() {
            return LinkVerdict::Refused(LinkRefusal::InvalidKey);
        }
        LinkVerdict::Accepted(Accepted {
            accounts: (listed.into_iter())
                .map(|(number, _)| (number, true, String::new()))
                .collect(),
            ..Accepted::default()
        })
    }

    /// Its base's authorize and token paths, the app's key and secret as
    /// Basic auth, no PKCE, on the callback the user registered with their app.
    fn sign_in(&self) -> Option<SignInDecl> {
        let base = self.base();
        Some(SignInDecl {
            kind: SignInKind::Oauth,
            hosts: Vec::new(),
            seal: Vec::new(),
            posts: Vec::new(),
            authorize: Some(format!("{base}{}", crate::auth::AUTHORIZE_PATH)),
            token: Some(format!("{base}{}", crate::auth::TOKEN_PATH)),
            scopes: None,
            audience: None,
            resource: None,
            callback: Some("https://127.0.0.1:8182".to_owned()),
            client_auth: Some(ClientAuth::Basic),
            pkce: false,
        })
    }
}
