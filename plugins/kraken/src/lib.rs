//! Kraken's public WebSocket v2 and REST (`plugins/kraken/README.md`): no key.
//! [`source::Kraken`], the source this plugin registers, serves crypto `depth`
//! (the `book` channel at 1,000 levels, each update's CRC32 checked, folded
//! into a [`taji_plugin::vendor::book::PriceBook`] and emitted whole) and
//! `trades` (the `trade` channel, `side` the taker's), and a span of past
//! `trades` off the REST ([`rest`]).

#![forbid(unsafe_code)]

mod decode;
mod offer;
pub mod rest;
pub mod source;
pub mod stream;

use taji_plugin::{Build, Manifest};

/// The plugin a binary composes: `taji::Kernel::new().add(taji_kraken::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(source::Kraken::default);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "kraken";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const HOST: &str = "ws.kraken.com";
/// The socket every channel rides.
pub const URL: &str = "wss://ws.kraken.com/v2";
/// The book's subscribed depth, the most the vendor offers.
pub const LEVELS: usize = 1000;
