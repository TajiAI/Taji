//! A remote-access arm ([`Remote`]): the kernel joins its network through it and has it serve the kernel's second
//! listener to the internet. Registered by [`crate::Build::remote`].

use std::net::SocketAddr;

use crate::async_trait;
use crate::report::{Failed, Report};

/// A way to reach the kernel from the internet.
#[async_trait]
pub trait Remote: Send + Sync + 'static {
    /// The wire word, "tailscale"; `name` is "Tailscale".
    fn id(&self) -> &'static str;
    /// The network's display name, "Tailscale".
    fn name(&self) -> &'static str;
    /// Joins its network and serves `to` (the kernel's second listener) until `host` answers from the internet; each
    /// wait and URL goes to `report`, newest last. What it started keeps serving for `run`.
    async fn link(&self, to: SocketAddr, report: &Report) -> Result<Reached, Failed>;
    /// Keeps serving `to` at `Reached.host`, what `link` started or else anew (a relaunch), until it breaks or its
    /// future is dropped.
    async fn run(&self, to: SocketAddr, report: &Report) -> Failed;
    /// Ends what `link` or `run` left running and returns once it has, so the next `link` starts on nothing; called
    /// once their futures are dropped. A child process is asked to close, and killed only past a bounded grace. The
    /// default does nothing, for an arm whose dropped futures end all they started.
    async fn stop(&self) {}
    /// Signs its machine out and deletes its state; called with nothing of `link`'s or `run`'s running.
    async fn unlink(&self) -> Result<(), Failed>;
}

/// Where the kernel is reached from the internet.
#[derive(Debug, Clone)]
pub struct Reached {
    /// The address it is reached at.
    pub host: String,
    /// The account the machine joined as.
    pub owner: String,
    /// When the arm's access ends, in Unix seconds; none where it does not expire.
    pub expires_utc: Option<i64>,
}
