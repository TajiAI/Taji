//! TradeStation's link: a refresh, then both hosts' account listings, and the
//! OAuth sign-in it declares to the host.

use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::{Accepted, Candidate, Env, LinkRefusal, LinkVerdict, Listed};
use taji_plugin::{ClientAuth, SignInDecl, SignInKind};

use crate::TsError;
use crate::venue::tradestation_link_listing;

/// TradeStation's link: a refresh where the candidate holds no live access
/// token, then both hosts' listings, the practice host's rows paper and the
/// funded host's live. The first paper account is the one the record names,
/// else the first listed.
///
/// Denied in the token endpoint's own words when the refresh was refused,
/// Refused `exchange` when it did not land (`invalid_key` on a re-detect),
/// the listing's word when the practice host would not list, `invalid_key`
/// when no account is listed. A funded host that lists none is no failed
/// sign-in: a user with no funded account is refused by it alone.
pub struct Auth;

#[taji_plugin::async_trait]
impl taji_plugin::vendor::Auth for Auth {
    fn id(&self) -> &'static str {
        crate::ID
    }

    fn hosts(&self, _env: Env) -> Vec<String> {
        crate::HOSTS.iter().map(|&host| host.to_owned()).collect()
    }

    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
        let Some(login) = candidate.login else {
            return LinkVerdict::Refused(LinkRefusal::Key);
        };
        if candidate.expires_at_unix == 0 {
            match ts_refreshed(login).await {
                Ok(()) => {}
                Err(TsError::Auth(words) | TsError::SignIn(words)) => {
                    return LinkVerdict::Denied(words);
                }
                Err(_) => return LinkVerdict::Refused(LinkRefusal::Exchange),
            }
        }
        let paper = match tradestation_link_listing(Env::Paper, login).await {
            Ok(listed) => listed,
            Err(word) => return LinkVerdict::Refused(word),
        };
        let rows = tradestation_rows(paper, tradestation_link_listing(Env::Live, login).await);
        let named = (rows.iter().find(|(_, live, _)| !live))
            .or_else(|| rows.first())
            .map(|(id, ..)| id.clone());
        if named.is_none() {
            return LinkVerdict::Refused(LinkRefusal::InvalidKey);
        }
        LinkVerdict::Accepted(Accepted {
            accounts: rows,
            named,
            ..Accepted::default()
        })
    }

    /// A refresh off the sealed record, then the practice host's listing.
    async fn again(&self, candidate: Candidate<'_>) -> Option<LinkVerdict> {
        let Some(login) = candidate.login else {
            return Some(LinkVerdict::Refused(LinkRefusal::Key));
        };
        if ts_refreshed(login).await.is_err() {
            return Some(LinkVerdict::Refused(LinkRefusal::InvalidKey));
        }
        let rows: Vec<_> = match tradestation_link_listing(Env::Paper, login).await {
            Ok(listed) => (listed.into_iter())
                .map(|(id, kind, _)| (id, false, kind))
                .collect(),
            Err(word) => return Some(LinkVerdict::Refused(word)),
        };
        let Some(named) = rows.first().map(|(id, ..)| id.clone()) else {
            return Some(LinkVerdict::Refused(LinkRefusal::InvalidKey));
        };
        Some(LinkVerdict::Accepted(Accepted {
            accounts: rows,
            named: Some(named),
            ..Accepted::default()
        }))
    }

    /// The venue's `/oauth/revoke`, which ends every refresh token of the API key.
    async fn revoke(&self, candidate: Candidate<'_>) {
        let Some(login) = candidate.login else {
            return;
        };
        let Ok(http) = reqwest::Client::builder()
            .timeout(TS_LINK_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
        else {
            return;
        };
        crate::auth::TokenStore::new(login.clone(), http)
            .revoke()
            .await;
    }

    /// Authorization code and PKCE on the fixed callback the venue's default
    /// allow-list carries, the user's client in the form. The bare origin:
    /// `http://localhost:31022/callback` answers `unauthorized_client`
    /// (`plugins/tradestation/README.md`, measured 2026-09-13).
    fn sign_in(&self) -> Option<SignInDecl> {
        Some(SignInDecl {
            kind: SignInKind::Oauth,
            hosts: Vec::new(),
            seal: Vec::new(),
            posts: Vec::new(),
            authorize: Some("https://signin.tradestation.com/authorize".to_owned()),
            token: Some("https://signin.tradestation.com/oauth/token".to_owned()),
            // The venue's own scope list (api.tradestation.com/docs/fundamentals/
            // authentication/scopes): `OptionSpreads` for the options endpoints,
            // `Matrix` for market depth. Asked for at the sign-in, because a
            // scope not granted then takes another browser trip to add.
            scopes: Some(
                "openid offline_access profile MarketData ReadAccount Trade OptionSpreads Matrix"
                    .to_owned(),
            ),
            // Without it the venue issues an opaque token its own API will not take.
            audience: Some("https://api.tradestation.com".to_owned()),
            resource: None,
            callback: Some("http://localhost:31022".to_owned()),
            client_auth: Some(ClientAuth::Form),
            pkce: true,
        })
    }
}

/// One row per account of both hosts: the practice host's are paper, the
/// funded host's live. A user with no funded account is refused by the live
/// host alone, and that is not a failed sign-in.
fn tradestation_rows(
    paper: Listed,
    live: Result<Listed, LinkRefusal>,
) -> Vec<(String, bool, String)> {
    let live = live.unwrap_or_else(|word| {
        log::info!("tradestation listed no funded account ({word})");
        Vec::new()
    });
    let rows = |listed: Listed, funded| {
        listed
            .into_iter()
            .map(move |(id, kind, _)| (id, funded, kind))
    };
    rows(paper, false).chain(rows(live, true)).collect()
}

/// Mint a token off `login`'s refresh token by the adapter's own refresh, the
/// one the data plane uses; else its error, an [`TsError::Auth`] carrying the
/// token endpoint's OAuth error.
async fn ts_refreshed(login: &Login) -> Result<(), TsError> {
    let Ok(http) = reqwest::Client::builder()
        .timeout(TS_LINK_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return Err(TsError::Lost("no http client".into()));
    };
    crate::auth::TokenStore::new(login.clone(), http)
        .token()
        .await
        .map(|_| ())
}

/// How long a link's account listing waits: the sign-in ceremony's request
/// budget (`entitlements/oauth.rs` `HTTP_TIMEOUT`), kept when the listing
/// moved onto the arm. No order waits on it.
pub const TS_LINK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in's accounts are its hosts' listings: the practice host's are
    /// paper, and a funded host that lists none is no failed sign-in.
    #[test]
    fn a_sign_ins_accounts_are_its_arms_listing() {
        let paper = || vec![("SIM1".to_string(), "margin".to_string(), None)];
        assert_eq!(
            tradestation_rows(paper(), Err(LinkRefusal::InvalidKey)),
            [("SIM1".to_string(), false, "margin".to_string())]
        );
        let funded = vec![("LIVE1".to_string(), "futures".to_string(), None)];
        assert_eq!(
            tradestation_rows(paper(), Ok(funded)),
            [
                ("SIM1".to_string(), false, "margin".to_string()),
                ("LIVE1".to_string(), true, "futures".to_string()),
            ]
        );
    }
}
