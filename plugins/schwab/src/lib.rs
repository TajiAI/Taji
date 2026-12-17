//! Charles Schwab's Trader API through the user's own Individual app
//! (vendor truth `plugins/schwab/README.md`):
//! the OAuth token store, the account reads by hash, and `pricehistory` bars.
//! Every client takes a base URL, so a test serves it from wiremock and no
//! test dials Schwab. Schwab has no paper: an order is live (`orders`).

#![forbid(unsafe_code)]

pub mod accounts;
pub mod auth;
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
pub mod history;
pub mod http;
pub mod link;
pub mod market;
mod offer;
pub mod orders;
pub mod ratelimit;
pub mod source;
pub mod stream;
pub mod symbol;
pub mod venue;

pub use accounts::{
    SchwabAccount, SchwabBroker, SchwabReads, account_numbers, schwab_capabilities,
};
pub use auth::TokenStore;
pub use history::{BARS_FORMAT, Frequency, SchwabBars, parse_bars};
pub use http::SchwabClient;
pub use ratelimit::RateLimits;

use taji_plugin::vendor::brokerage::BrokerageError;

/// Every REST path and the token endpoint hang off this host.
pub const API_BASE: &str = "https://api.schwabapi.com";

/// The hosts a sign-in's login reaches: the API's, and the streamer's that
/// `userPreference` names.
pub const HOSTS: &[&str] = &["api.schwabapi.com", "streamer-api.schwab.com"];

/// The venue's id: the hub provider, the vault venue and the plugin.
pub const ID: &str = "schwab";

/// The venue, by the id this plugin registers it under.
pub fn venue() -> taji_plugin::vendor::types::Venue {
    taji_plugin::vendor::types::Venue::register(ID).expect("a venue id")
}

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_schwab::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Schwab::default);
        b.venue(venue::Arm);
        b.auth(link::Auth::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// What a Schwab call can answer besides its value. No variant carries a
/// token, a secret, a code or a token endpoint's body.
#[derive(Debug, thiserror::Error)]
pub enum SchwabError {
    /// The refresh token is dead (`invalid_grant`, `invalid_client`, or
    /// superseded by a newer sign-in): only the browser consent again revives it.
    #[error("token refresh failed: relink schwab (taji-link schwab)")]
    Relink,
    #[error("auth: {0}")]
    Auth(String),
    #[error("schwab answered {status}: {detail}")]
    Status { status: u16, detail: String },
    /// Refused unsent by a budget, or a 429 that held it.
    #[error("schwab rate limited: {0}")]
    RateLimited(taji_plugin::vendor::brokerage::queue::Held),
    /// The request never left: its connection failed before it was written,
    /// or the token it needed could not be had.
    #[error("not sent: {0}")]
    NotSent(String),
    #[error("transport: {0}")]
    Transport(String),
    #[error("unread: {0}")]
    Decode(String),
    #[error("{0}")]
    Unsupported(String),
}

impl From<SchwabError> for BrokerageError {
    fn from(e: SchwabError) -> Self {
        match e {
            SchwabError::Relink | SchwabError::Auth(_) => BrokerageError::Auth(e.to_string()),
            SchwabError::Status { status: 404, .. } => BrokerageError::NotFound(e.to_string()),
            SchwabError::Status {
                status: 401 | 403, ..
            } => BrokerageError::Auth(e.to_string()),
            // A 4xx is Schwab saying no: the order was not taken. A 429 only
            // an order POST brings here, and it does not say that.
            SchwabError::Status { status, detail }
                if (400..500).contains(&status) && status != 429 =>
            {
                BrokerageError::Refused {
                    status,
                    body: detail,
                }
            }
            SchwabError::RateLimited(held) => held.into(),
            SchwabError::NotSent(why) => BrokerageError::NotSent(why),
            SchwabError::Transport(why) => BrokerageError::Network(why),
            SchwabError::Unsupported(why) => BrokerageError::Unsupported(why),
            SchwabError::Status { .. } | SchwabError::Decode(_) => {
                BrokerageError::Provider(e.to_string())
            }
        }
    }
}

/// The current wall clock, Unix seconds.
pub(crate) fn now_unix() -> i64 {
    taji_plugin::clock::now().as_second()
}
