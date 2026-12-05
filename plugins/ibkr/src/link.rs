//! IBKR's link: a Gateway reached at the typed address or found on this
//! machine, and the accounts its login lists.

use taji_plugin::vendor::{Accepted, Candidate, Env, LinkVerdict};

/// IBKR's link: the Gateway at the typed address, or found on this machine,
/// and the accounts its login lists. What it found is sealed, so boot binds
/// that Gateway.
pub struct Auth;

#[taji_plugin::async_trait]
impl taji_plugin::vendor::Auth for Auth {
    fn id(&self) -> &'static str {
        crate::ID
    }

    /// None: the Gateway is on this machine, outside the egress table.
    fn hosts(&self, _env: Env) -> Vec<String> {
        Vec::new()
    }

    fn endpoints(&self, env: Env) -> Vec<std::net::SocketAddr> {
        crate::endpoints(env == Env::Paper)
    }

    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
        let env = candidate.env;
        match crate::venue::accounts(candidate.gateway, env).await {
            Ok((gateway, listed)) => LinkVerdict::Accepted(Accepted {
                accounts: (listed.into_iter())
                    .map(|(number, kind)| (number, env == Env::Live, kind))
                    .collect(),
                found: Some((
                    format!("{}:{}", gateway.host, gateway.port),
                    gateway.client_id.to_string(),
                )),
                ..Accepted::default()
            }),
            Err(word) => LinkVerdict::Refused(word),
        }
    }
}
