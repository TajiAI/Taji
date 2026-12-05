//! Taji's Rust plugin SDK: [`serve`] speaks `taji-plugin/1` (`docs/plugins/protocol.md`)
//! on stdio, JSON lines both ways, for the verbs, nodes and products a plugin
//! registers on its [`Plugin`]. It checks them against `taji-plugin.toml` before its
//! hello, runs each call on its own std thread, and reads the hub through [`Cx::get`]
//! and [`Cx::stream`].
//! Stdout is the protocol, so on unix fd 1 is pointed at stderr, the plugin's log.

pub mod build;
pub mod hub;
mod manifest;
mod serve;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[doc(hidden)]
pub use serde as __serde;

pub use rust_decimal::Decimal;
pub use serde_json::{Map, Value};

pub use hub::{Batch, Gap, Platform, Query, Sampled, Scope, Streamable};
pub use serve::{Cx, Feed, Plugin, Product, Sub, serve};

/// Includes the product row and word types [`build::products`] wrote to `$OUT_DIR/taji_products.rs`.
#[macro_export]
macro_rules! products {
    () => {
        include!(concat!(env!("OUT_DIR"), "/taji_products.rs"));
    };
}

/// A verb's call: its arguments and the caller's bindings.
#[derive(Debug, Clone, Default)]
pub struct Call {
    /// The verb's arguments, held to its `schema` by the kernel.
    pub args: Map<String, Value>,
    /// The caller's bindings (desk, symbol) where it has any.
    pub bindings: Map<String, Value>,
}

/// The item a read or a sub asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its instrument class (`index`, `equity`).
    pub class: String,
    /// Its canonical uppercase key (`$SPX`, `SPY`); empty where the read names no item.
    pub asked: String,
}

impl From<&Item> for String {
    fn from(item: &Item) -> Self {
        if item.class.is_empty() {
            item.asked.clone()
        } else {
            format!("{}:{}", item.class, item.asked)
        }
    }
}

impl From<Item> for String {
    fn from(item: Item) -> Self {
        Self::from(&item)
    }
}

/// One `history` read of a product: rows of `item` in `[from, to)`, UTC seconds.
pub struct Ask<R: Row> {
    /// The item asked.
    pub item: Item,
    /// UTC seconds, inclusive; the kernel always sends both ends.
    pub from: i64,
    /// UTC seconds, exclusive.
    pub to: i64,
    /// The most rows asked; `None` is no limit.
    pub limit: Option<u64>,
    /// The product's words, parsed and range-checked.
    pub words: R::Words,
}

/// One row of a plugin's own `[[products]]` row, `NAME` its `name`.
pub trait Row: Serialize + DeserializeOwned + Send + 'static {
    /// The `[[products]]` row's `name`, the product `<plugin id>.<NAME>`.
    const NAME: &'static str;
    /// The product's words, typed.
    type Words: Words;
}

/// A product's words, parsed from a read's or a sub's `words`.
pub trait Words: Sized + Send + Sync + 'static {
    /// The words typed and range-checked, or `400 bad_ask` naming the word and its range.
    fn parse(words: &Map<String, Value>) -> Result<Self, Refusal>;
}

/// A refusal: `status` 400-599, `error` `^[a-z_]+$`, `reason` a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The HTTP status the caller is refused with.
    pub status: u16,
    /// Its word.
    pub error: String,
    /// One sentence naming the fix.
    pub reason: String,
}

impl Refusal {
    /// A refusal of `status`, `error` and `reason`.
    pub fn new(status: u16, error: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            status,
            error: error.into(),
            reason: reason.into(),
        }
    }
}

/// A sub the kernel no longer holds: stop pushing and return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended;
