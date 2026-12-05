//! The sign-in: the OAuth grant that mints the credential, and the one account it may trade.

use taji_plugin::vendor::{Accepted, Candidate, Env, LinkRefusal, LinkVerdict};
use taji_plugin::{SignInDecl, SignInKind};

/// The link: the ONE account a grant may trade, `(number, true, "")` — the row
/// carries no kind word, because the credential reaches exactly one account and
/// the venue's own `margin`/`cash` word says nothing a second row could differ
/// on. The listing IS the validation; the account it names is the record's.
///
/// Refused `invalid_key` when the grant was refused, `exchange` when the read
/// did not land, `no_agentic` when the login holds no Agentic account,
/// `many_agentic` when it listed more than one.
#[derive(Default)]
pub struct Auth {
    /// A test's fake vendor in place of the venue's endpoint.
    base: Option<String>,
}

impl Auth {
    /// The auth on `base`, a test's fake vendor, granted its host alone.
    #[cfg(any(test, feature = "test-endpoint"))]
    #[must_use]
    pub fn at(base: &str) -> Self {
        Self {
            base: Some(base.to_owned()),
        }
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
                    .map_or(&base[..], |(_, h)| h)
                    .to_owned(),
            ],
            None => (crate::mcp::HOSTS.iter())
                .map(|&host| host.to_owned())
                .collect(),
        }
    }

    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
        use crate::mcp::McpSession;
        let Some(login) = candidate.login else {
            return LinkVerdict::Refused(LinkRefusal::Key);
        };
        let session = match &self.base {
            #[cfg(any(test, feature = "test-endpoint"))]
            Some(base) => std::sync::Arc::new(McpSession::new(login.clone()).at_endpoint(base)),
            _ => McpSession::of(login.clone()),
        };
        // `McpError`'s text is status lines and vendor messages, never a token
        // or code; the word the user sees is all the verdict carries, so the
        // cause is logged here.
        let listed = match session.accounts().await {
            Ok(listed) => listed,
            Err(e) => {
                log::warn!("robinhood-agentic: the account listing failed: {e}");
                return LinkVerdict::Refused(match e {
                    crate::mcp::McpError::Auth(_) => LinkRefusal::InvalidKey,
                    _ => LinkRefusal::Exchange,
                });
            }
        };
        match rows(listed) {
            Ok(rows) => LinkVerdict::Accepted(Accepted {
                named: rows.first().map(|(number, _)| number.clone()),
                accounts: (rows.into_iter())
                    .map(|(number, kind)| (number, true, kind))
                    .collect(),
                ..Accepted::default()
            }),
            Err(word) => LinkVerdict::Refused(word),
        }
    }

    /// The vendor's own authorize and token endpoints and its one scope, PKCE,
    /// no callback and no client secret: the kernel registers a public client
    /// for its own loopback redirect (`client`).
    fn sign_in(&self) -> Option<SignInDecl> {
        Some(SignInDecl {
            kind: SignInKind::Oauth,
            hosts: Vec::new(),
            seal: Vec::new(),
            posts: Vec::new(),
            authorize: Some(crate::mcp::authorize::AUTHORIZE_URL.to_owned()),
            token: Some(crate::mcp::TOKEN_URL.to_owned()),
            scopes: Some(crate::mcp::authorize::SCOPE.to_owned()),
            audience: None,
            resource: Some(crate::mcp::MCP_URL.to_owned()),
            callback: None,
            client_auth: None,
            pkce: true,
        })
    }

    /// A registration is additive: it issues a new client and leaves the
    /// user's own agent platform's grant standing.
    async fn client(&self, redirect_uri: &str) -> Option<Result<String, LinkRefusal>> {
        Some(
            crate::mcp::authorize::register(redirect_uri)
                .await
                .map_err(|_| LinkRefusal::RegisterRefused),
        )
    }
}

/// The rows a listing mints: exactly one, the account the grant may TRADE. The
/// listing carries every account the login holds, and binding a read-only one
/// would mint a row no order can leave through.
fn rows(listed: Vec<crate::mcp::AgenticAccount>) -> Result<Vec<(String, String)>, LinkRefusal> {
    let tradable = listed
        .into_iter()
        .filter(|account| account.agentic_allowed)
        .map(|account| (account.number, String::new()))
        .collect::<Vec<_>>();
    match tradable.len() {
        0 => Err(LinkRefusal::NoAgentic),
        1 => Ok(tradable),
        _ => Err(LinkRefusal::ManyAgentic),
    }
}

#[cfg(test)]
mod tests {
    use taji_plugin::vendor::Auth as _;

    use super::*;

    /// The sign-in is a public client's: no callback to bind and no secret to
    /// present, PKCE on, the vendor's own endpoints.
    #[test]
    fn the_agentic_sign_in_declares_a_public_client() {
        let decl = Auth::default().sign_in().expect("a sign-in");
        assert_eq!(
            decl.authorize.as_deref(),
            Some(crate::mcp::authorize::AUTHORIZE_URL)
        );
        assert_eq!(decl.token.as_deref(), Some(crate::mcp::TOKEN_URL));
        assert_eq!(decl.scopes.as_deref(), Some("internal"));
        assert_eq!(decl.resource.as_deref(), Some(crate::mcp::MCP_URL));
        assert!(decl.pkce);
        assert_eq!((decl.callback, decl.client_auth), (None, None));
    }

    #[test]
    fn an_agentic_listing_with_no_tradable_account_mints_nothing() {
        let account = |number: &str, allowed| crate::mcp::AgenticAccount {
            number: number.to_string(),
            agentic_allowed: allowed,
            kind: "margin".to_string(),
            rhs_number: None,
            option_level: None,
        };
        assert_eq!(rows(vec![]), Err(LinkRefusal::NoAgentic));
        assert_eq!(
            rows(vec![account("RH1EXAMPLE02", false)]),
            Err(LinkRefusal::NoAgentic)
        );
        assert_eq!(
            rows(vec![
                account("RH1EXAMPLE01", true),
                account("RH1EXAMPLE03", true),
            ]),
            Err(LinkRefusal::ManyAgentic)
        );
    }
}
