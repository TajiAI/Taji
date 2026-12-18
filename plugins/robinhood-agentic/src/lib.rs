//! Robinhood on the Agentic credential, and its optional Legend [`window`]: the plugin's one source.
//!
//! [`mcp`] is the Agentic credential, the venue's OFFICIAL agent grant: the
//! hosted MCP session, the broker that places equity, option and crypto orders
//! ([`mcp::broker`]), the account and market reads [`source`]
//! serves (bars, quotes, the book, chains, fundamentals, earnings, screens), and
//! the OAuth grant that mints the credential ([`mcp::authorize`]). One funded
//! account, no margin; equity and crypto long only.
//!
//! Measured truth: `plugins/robinhood-agentic/README.md`.

#![forbid(unsafe_code)]

pub mod link;
pub mod mcp;
mod offer;
pub mod source;
pub mod venue;
mod window;

use std::sync::Arc;

use taji_plugin::vendor::brokerage::ProviderId;
use taji_plugin::vendor::types::Venue;

/// The id this plugin registers its source and venue under.
pub const ID: &str = "robinhood-agentic";

/// The provider [`ID`] names.
#[must_use]
pub fn provider() -> ProviderId {
    ProviderId::register(ID).expect("a provider id")
}

/// The venue [`ID`] names.
#[must_use]
pub fn venue() -> Venue {
    Venue::register(ID).expect("a venue id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_robinhood::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        let dir = taji_plugin::state_dir().join("robinhood-window");
        let window = Arc::new(window::Shared::new(b.sidecar("window"), dir));
        b.source(move || source::RobinhoodAgentic::with_window(window.clone()));
        b.venue(venue::Arm);
        b.auth(link::Auth::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}
