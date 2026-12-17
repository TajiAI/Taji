//! The Agentic grant's RFC 7591 Dynamic Client Registration, and the consent
//! screen and scope its PKCE sign-in declares; the kernel's sign-in engine runs
//! the authorize trip and the exchange.
//!
//! **Nothing here is configurable.** The registration URL is `const` with no
//! environment, argument or registry override, so a printed URL or a mis-set
//! variable cannot move an order-capable credential somewhere else. The scope
//! is the only one the server issues.
//!
//! **It prints and returns no secret.** [`register`] answers a client id, which
//! is a public identifier by construction. Every failure is a sentence with a
//! STATUS LINE in it and never a response body.

use serde_json::{Value, json};

/// RFC 7591 dynamic client registration.
const REGISTRATION_URL: &str = "https://agent.robinhood.com/oauth/trading/register";

/// The consent screen. Robinhood's own host, not the MCP host's.
pub const AUTHORIZE_URL: &str = "https://robinhood.com/oauth";

/// The only scope Robinhood issues. Order-capable; there is nothing narrower to
/// ask for, which is why the containment lives in `mcp`'s types rather than here.
pub const SCOPE: &str = "internal";

/// The DCR `client_name`. Names the CONSUMER, so a credential minted here is
/// attributable to this crate.
const CLIENT_NAME: &str = "taji-robinhood";

const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(HTTP_TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|e| format!("the HTTP client would not build: {e}"))
}

/// Register a PUBLIC client (`token_endpoint_auth_method: "none"`, no secret
/// issued) for `redirect_uri`, and answer its client id.
///
/// DCR is additive: a new registration issues a new client id and does not
/// invalidate one already outstanding, so the user's own agent platform keeps its
/// grant when Taji takes one.
///
/// # Errors
///
/// A sentence for the user. Status lines only, never a response body.
pub async fn register(redirect_uri: &str) -> Result<String, String> {
    register_at(REGISTRATION_URL, redirect_uri).await
}

pub(super) async fn register_at(url: &str, redirect_uri: &str) -> Result<String, String> {
    let body = json!({
        "client_name": CLIENT_NAME,
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native",
        "scope": SCOPE,
    });
    let answer = http()?
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Robinhood could not be reached to register a client: {e}"))?;
    let status = answer.status();
    let text = answer
        .text()
        .await
        .map_err(|e| format!("the registration answer could not be read: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "Robinhood refused the client registration: {status}"
        ));
    }
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("client_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .ok_or_else(|| "the registration answer carried no client_id".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Retargeting this client takes an edit and a rebuild: no environment
    /// variable, argument or registry entry can move where an order-capable
    /// credential is minted.
    #[test]
    fn the_endpoints_are_constants_on_the_vendors_own_hosts() {
        for url in [REGISTRATION_URL, AUTHORIZE_URL, crate::mcp::TOKEN_URL] {
            assert!(url.starts_with("https://"), "{url}");
            assert!(
                url.ends_with("robinhood.com")
                    || url.contains("robinhood.com/")
                    || url.contains("agent.robinhood.com"),
                "{url}"
            );
        }
        assert_eq!(SCOPE, "internal", "the only scope the server issues");
    }
}
