//! Tradovate, a futures FCM, over its `/v1` REST and user-sync WebSocket:
//! the login, the account book, dated-future orders (single, bracket, OTO, OCO) and the socket
//! that wakes reconcile. Orders, and a reference-data source (`source`);
//! no market data: it needs a CME fee Taji does not buy. Vendor truth: `plugins/tradovate/README.md`.

#![forbid(unsafe_code)]

mod broker;
pub mod link;
mod offer;
mod session;
pub mod source;
pub mod symbol;
pub mod venue;
mod wake;

pub use broker::{TradovateBroker, TradovateReads, tradovate_capabilities, tradovate_protection};
pub use session::{
    ACCESS_TOKEN, Account, CID, DEVICE_ID, MD_ACCESS_TOKEN, NAME, PASSWORD, SEC, Session,
    WARM_EVERY, accounts, rate_limits,
};
pub use wake::wake;

/// The venue's id: the hub provider, the vault venue and the plugin.
pub const ID: &str = "tradovate";

/// The venue, by the id this plugin registers it under.
pub fn venue() -> taji_plugin::vendor::types::Venue {
    taji_plugin::vendor::types::Venue::register(ID).expect("a venue id")
}

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The plugin a binary composes: `taji::Kernel::new().add(taji_tradovate::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(|| source::Tradovate);
        b.venue(venue::Arm);
        b.auth(link::Auth::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The demo host: simulated fills on real market data.
pub const DEMO_URL: &str = "https://demo.tradovateapi.com/v1";
/// The funded host.
pub const LIVE_URL: &str = "https://live.tradovateapi.com/v1";

/// The broker-map key, the venue's `broker_id()`.
pub const BROKER_ID: &str = "tradovate";

/// The user-sync socket beside a REST base.
#[must_use]
pub fn ws_url(base: &str) -> String {
    format!(
        "{}/websocket",
        base.replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1)
    )
}

/// What a Tradovate call can end in. No variant carries a request body or a
/// token.
#[derive(Debug, thiserror::Error)]
pub enum TradovateError {
    /// The venue refused the login, in its own `errorText`.
    #[error("{0}")]
    Denied(String),
    /// `p-captcha: true`, or the 423 a retry without a solved captcha gets:
    /// a third-party app is locked out for an hour.
    #[error("tradovate asks for a captcha; the API is locked for an hour")]
    Captcha,
    /// A `p-ticket` answer: the request was not handled; `p-time` seconds.
    #[error("tradovate rate limit: penalised, retry after {0} s")]
    Penalized(u64),
    /// A lockout still running, from a 429 or (`captcha`) a captcha:
    /// nothing was sent.
    #[error("{}", held(*.until, *.captcha))]
    Held {
        until: jiff::Timestamp,
        captcha: bool,
    },
    /// A non-success status; `text` is the venue's `errorText` alone.
    #[error("tradovate {status}{}", text.as_deref().map(|t| format!(": {t}")).unwrap_or_default())]
    Http { status: u16, text: Option<String> },
    /// The request never left: no order can exist.
    #[error("not sent: {0}")]
    Connect(String),
    #[error("transport: {0}")]
    Transport(String),
    #[error("unexpected answer: {0}")]
    Shape(String),
    /// Refused on a local budget; never sent.
    #[error("not sent: {} budget, retry after {} ms", .0.budget, .0.retry_after_ms())]
    Budget(taji_plugin::vendor::brokerage::queue::Held),
}

impl TradovateError {
    /// Seconds until the venue takes this call again, for the errors that
    /// mean it was not handled.
    #[must_use]
    pub fn wait_secs(&self) -> Option<u64> {
        match self {
            Self::Penalized(s) => Some(*s),
            Self::Captcha => Some(3600),
            Self::Held { until, .. } => Some(
                u64::try_from(until.duration_since(taji_plugin::clock::now()).as_secs() + 1)
                    .unwrap_or(0),
            ),
            Self::Budget(held) => Some(held.retry_after_ms().div_ceil(1000)),
            _ => None,
        }
    }
}

/// A held call's words. A 429 cannot say which of its two causes it is, so
/// it names both and the way out of the one a wait does not need.
fn held(until: jiff::Timestamp, captcha: bool) -> String {
    if captcha {
        format!("tradovate asked for a captcha; locked out until {until}")
    } else {
        format!(
            "tradovate answered 429; locked out until {until}: this login passed Tradovate's \
             hourly request limit, or another Tradovate login closed this session. Relink to \
             sign in again now; if it was the limit, that restarts the hour"
        )
    }
}

impl From<TradovateError> for taji_plugin::vendor::brokerage::BrokerageError {
    fn from(e: TradovateError) -> Self {
        use taji_plugin::vendor::brokerage::BrokerageError as B;
        match e {
            TradovateError::Denied(text) => B::Auth(text),
            // Neither was handled: nothing is resent, the caller waits.
            TradovateError::Penalized(s) => B::RateLimited {
                retry_after_ms: s * 1000,
            },
            TradovateError::Captcha => B::RateLimited {
                retry_after_ms: 3_600_000,
            },
            TradovateError::Budget(held) => held.into(),
            TradovateError::Held { .. } => B::RateLimited {
                retry_after_ms: e.wait_secs().unwrap_or(0) * 1000,
            },
            // The hour restarts on every call within it.
            TradovateError::Http { status: 429, .. } => B::RateLimited {
                retry_after_ms: 3_600_000,
            },
            TradovateError::Http { status, .. } if status >= 500 => B::Network(e.to_string()),
            TradovateError::Http { .. } => B::Provider(e.to_string()),
            TradovateError::Connect(m) => B::NotSent(m),
            TradovateError::Transport(m) => B::Network(m),
            TradovateError::Shape(m) => B::Provider(m),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_env_names_its_one_host() {
        assert_eq!(DEMO_URL, "https://demo.tradovateapi.com/v1");
        assert_eq!(LIVE_URL, "https://live.tradovateapi.com/v1");
        assert_eq!(ws_url(DEMO_URL), "wss://demo.tradovateapi.com/v1/websocket");
        assert_eq!(
            ws_url("http://127.0.0.1:9/v1"),
            "ws://127.0.0.1:9/v1/websocket"
        );
    }
}
