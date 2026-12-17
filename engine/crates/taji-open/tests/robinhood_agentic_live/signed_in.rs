//! The Agentic session off the kernel's own sign-in, run once per test process
//! under `TAJI_LIVE_SIGNIN=1` with the person at the browser: a public client
//! registered for its loopback, the consent screen, the code exchanged. Its
//! client id and refresh token, rotations included, are held in memory alone
//! (`taji_live::env::Held`). Nothing read here is printed but the URL to open.

use std::sync::{Arc, OnceLock};

use taji::entitlements::oauth;
use taji_brokerage::egress::{Egress, Grant};
use taji_live::env::Held;
use taji_plugin::vendor::Auth as _;
use taji_robinhood::link::Auth;
use taji_robinhood::mcp::{CLIENT_ID, HOSTS, McpSession, REFRESH_TOKEN};
use zeroize::Zeroizing;

const PROVIDER: &str = "robinhood-agentic";

static HELD: OnceLock<Option<Arc<Held>>> = OnceLock::new();

/// `None`, nothing dialled, without `TAJI_LIVE_SIGNIN=1` or after a failed
/// sign-in.
pub fn session() -> Option<Arc<McpSession>> {
    let held = HELD
        .get_or_init(|| taji_live::env::signed_in(sign_in))
        .clone()?;
    let login = Egress::keeping(held.clone()).admit(Grant {
        plugin: PROVIDER,
        record: PROVIDER,
        identity: &[CLIENT_ID, REFRESH_TOKEN],
        fields: held.fields(),
        hosts: HOSTS,
        reveal: &[],
    });
    Some(McpSession::of(login))
}

/// The kernel's `link_start`, its account check left to the tests.
async fn sign_in() -> Result<Vec<(&'static str, Zeroizing<String>)>, String> {
    let auth = Auth::default();
    let decl = auth.sign_in().ok_or("method")?;
    let begun = oauth::begin_registered_at(&decl).map_err(|e| e.to_string())?;
    let client_id =
        (auth.client(begun.redirect_uri()).await.ok_or("method")?).map_err(|e| e.to_string())?;
    let declared = begun.registered(client_id);
    taji_live::note(&format!("sign in to Robinhood: open {}", declared.url()));
    let tokens = declared.tokens().await.map_err(|e| e.to_string())?;
    Ok(vec![
        (CLIENT_ID, Zeroizing::new(tokens.client_id)),
        (REFRESH_TOKEN, Zeroizing::new(tokens.refresh_token)),
    ])
}
