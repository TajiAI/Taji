//! Bitstamp's public market data (`plugins/bitstamp/README.md`), no key:
//! [`source::Bitstamp`] streams a pair's `live_orders` as order events, the
//! kernel's book, and its `live_trades` as `trades`, one socket per stream
//! ([`stream`]), decoded by [`decode`].

#![forbid(unsafe_code)]

pub mod decode;
pub mod offer;
pub mod source;
pub mod stream;

use taji_plugin::{Build, Manifest};

/// The plugin a binary composes: `taji::Kernel::new().add(taji_bitstamp::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(source::Bitstamp::new);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "bitstamp";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const HOST: &str = "ws.bitstamp.net";

pub const URL: &str = "wss://ws.bitstamp.net";

/// The REST host the order book is read from.
pub const REST: &str = "https://www.bitstamp.net";

/// The order book of `market` at `rest`, every order with its id.
#[must_use]
pub fn order_book_url(rest: &str, market: &str) -> String {
    format!("{rest}/api/v2/order_book/{market}/?group=2")
}

/// A Taji pair (`BTC/USD`) as Bitstamp's market (`btcusd`).
#[must_use]
pub fn market(symbol: &str) -> String {
    symbol.replace('/', "").to_lowercase()
}
