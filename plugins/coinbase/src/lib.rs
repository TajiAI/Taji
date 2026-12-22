//! Coinbase's public Advanced Trade socket and Exchange REST prints
//! (`plugins/coinbase/README.md`), no key: [`source::Coinbase`] streams a pair's
//! `level2` book, its best [`LEVELS`] a side, as `depth` and its `market_trades` as `trades`, one socket per stream
//! ([`stream`]), decoded by [`feed::Feed`], and reads its `trades` history off [`rest`].

#![forbid(unsafe_code)]

pub mod feed;
pub mod offer;
pub mod rest;
pub mod source;
pub mod stream;

use taji_plugin::{Build, Manifest};

/// The plugin a binary composes: `taji::Kernel::new().add(taji_coinbase::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(source::Coinbase::new);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "coinbase";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// The levels a side of the book sent, the best ones: as deep as Kraken's book.
pub const LEVELS: usize = 1000;

pub const HOST: &str = "advanced-trade-ws.coinbase.com";

/// A Taji pair (`BTC/USD`) as Coinbase's product id (`BTC-USD`).
#[must_use]
pub fn product_id(symbol: &str) -> String {
    symbol.replace('/', "-")
}
