//! Taji's Rust plugin SDK: [`serve`] speaks `taji-plugin/1` (`docs/plugins/protocol.md`)
//! on stdio, JSON lines both ways, for the verbs, nodes, pulled nodes and products a
//! plugin registers on its [`Plugin`]. It checks them against `taji-plugin.toml` before
//! its hello, runs each call on its own std thread, reads the hub through [`Cx::get`]
//! and [`Cx::stream`], the store's history through [`Cx::scan`] and [`Cx::held`],
//! buys inside a verb call through [`Cx::buy`], and asks for a sandboxed child through
//! [`Cx::child`], whose end reaches [`Plugin::on_ended`]. It keeps the kernel's desk
//! list ([`Cx::desks`]) and whether it keeps their records ([`Cx::records`]), hands each
//! move to [`Plugin::on_desk`], and sends what a
//! plugin says unasked: [`Cx::changed`], [`Cx::field`], [`Cx::event`],
//! [`Cx::notice`], [`Cx::search`] and [`Cx::busy`]. A plugin declaring
//! `[orders]` proposes automations ([`Cx::propose`]) and trades its `process`
//! rows ([`Cx::automation`]); an armed child's program is
//! [`automation::Program`].
//! Stdout is the protocol, so on unix fd 1 is pointed at stderr, the plugin's log.

// Contract 3's module, under its pre-rename name until the child and process runners go.
pub mod automation;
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
pub use serve::{Cx, Feed, Plugin, Product, Scan, Sub, serve};

/// Includes the product row and word types [`build::products`] wrote to `$OUT_DIR/taji_products.rs`.
#[macro_export]
macro_rules! products {
    () => {
        include!(concat!(env!("OUT_DIR"), "/taji_products.rs"));
    };
}

/// A verb's call: its id, its arguments and the caller's bindings.
#[derive(Debug, Clone, Default)]
pub struct Call {
    /// The kernel's id of the call, which a [`Buy`] inside it names.
    pub id: u64,
    /// The verb's arguments, held to its `schema` by the kernel.
    pub args: Map<String, Value>,
    /// The caller's bindings (desk, symbol) where it has any.
    pub bindings: Map<String, Value>,
}

/// A read of a `[[kernel.nodes]]` path holding `{`, which [`Plugin::pull`] answers.
#[derive(Debug, Clone, Default)]
pub struct Pull {
    /// The declared path, `desk/{desk}/<claim>/levels`.
    pub path: String,
    /// Its `{name}` segments as read: `{"desk": "<desk id>"}`.
    pub bindings: Map<String, Value>,
    /// The read's query keys.
    pub query: Map<String, Value>,
}

/// A desk the kernel made, restored or deleted, as [`Plugin::on_desk`] is told it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeskMove {
    /// A desk made; one the plugin holds already is nothing new.
    Made(String),
    /// A desk restored.
    Restored(String),
    /// A desk deleted: its open calls are settled first.
    Deleted(String),
}

impl DeskMove {
    /// The desk's id.
    pub fn desk(&self) -> &str {
        match self {
            Self::Made(id) | Self::Restored(id) | Self::Deleted(id) => id,
        }
    }

    /// A `desk` call's body, `{made | restored | deleted: "<desk id>"}`.
    pub(crate) fn of(body: &Value) -> Option<Self> {
        let (word, id) = match body.as_object()?.iter().collect::<Vec<_>>()[..] {
            [(word, Value::String(id))] => (word.as_str(), id.clone()),
            _ => return None,
        };
        match word {
            "made" => Some(Self::Made(id)),
            "restored" => Some(Self::Restored(id)),
            "deleted" => Some(Self::Deleted(id)),
            _ => None,
        }
    }
}

/// A row in the events log under the plugin's id, sent by [`Cx::event`] or,
/// as a notice, [`Cx::notice`]: `title` at most 120 characters, `words` 1,000,
/// neither holding a control character, a new line among them, or a bidi
/// control, and `node` under the plugin's claims; a row breaking one is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    title: String,
    words: Option<String>,
    node: Option<String>,
}

impl Event {
    /// A row titled `title`.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            words: None,
            node: None,
        }
    }

    /// Its longer text.
    #[must_use]
    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.words = Some(words.into());
        self
    }

    /// The node it is about.
    #[must_use]
    pub fn node(mut self, node: impl Into<String>) -> Self {
        self.node = Some(node.into());
        self
    }

    pub(crate) fn body(&self, notice: bool) -> Value {
        serde_json::json!({
            "title": self.title,
            "words": self.words,
            "node": self.node,
            "notice": notice,
        })
    }
}

/// A purchase [`Cx::buy`] asks for, as `POST /fetch` buys `product`, inside
/// the verb call it names while that call is open and bound to a desk.
#[derive(Debug, Clone, PartialEq)]
pub struct Buy {
    call: u64,
    product: String,
    query: Map<String, Value>,
    dry_run: bool,
}

impl Buy {
    /// A buy of `product` inside `call`.
    pub fn of(call: &Call, product: impl Into<String>) -> Self {
        Self {
            call: call.id,
            product: product.into(),
            query: Map::new(),
            dry_run: false,
        }
    }

    /// One of `/fetch`'s other words (`symbols`; a bars buy's `timeframe`,
    /// `from`, `to`); never `desk_id`, `product` or `dry_run`, which the ask
    /// names. `/fetch` buys a chain as of now: it drops a chain's `from`, `to`
    /// and `at`.
    #[must_use]
    pub fn word(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.query.insert(name.into(), value.into());
        self
    }

    /// The quote alone, reserving nothing; it too runs only inside an open call.
    #[must_use]
    pub fn quote(mut self) -> Self {
        self.dry_run = true;
        self
    }

    pub(crate) fn body(&self) -> Value {
        serde_json::json!({
            "call": self.call,
            "product": self.product,
            "query": self.query,
            "dry_run": self.dry_run,
        })
    }
}

/// A [`Cx::scan`] of the store's history of `product` across symbols as of
/// an instant: every row read was knowable by `at`. It buys nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    asked: Map<String, Value>,
    words: Map<String, Value>,
    credit: u64,
}

/// The most frames a scan may have outstanding.
const CREDIT: u64 = 16;

impl History {
    /// `product` (`bars`, `chains`, `series`, `news`) of `symbols`
    /// (`equity:SPY`, `series:<name>`) as of `at`, UTC seconds.
    pub fn of(
        product: impl Into<String>,
        symbols: impl IntoIterator<Item = impl Into<String>>,
        at: i64,
    ) -> Self {
        let symbols: Vec<String> = symbols.into_iter().map(Into::into).collect();
        let mut asked = Map::new();
        asked.insert("product".into(), Value::String(product.into()));
        asked.insert("symbols".into(), symbols.into());
        asked.insert("at".into(), at.into());
        Self {
            asked,
            words: Map::new(),
            credit: CREDIT,
        }
    }

    fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.asked.insert(key.into(), value.into());
        self
    }

    /// Rows from `t`, UTC seconds, at most `at`.
    #[must_use]
    pub fn from(self, t: i64) -> Self {
        self.with("from", t)
    }

    /// Its `timeframe` (`1m`, `D`).
    #[must_use]
    pub fn timeframe(self, word: &str) -> Self {
        self.with("timeframe", word)
    }

    /// Its price basis (`raw`, `split`).
    #[must_use]
    pub fn adjustment(self, word: &str) -> Self {
        self.with("adjustment", word)
    }

    /// Its session (`regular`, `extended`).
    #[must_use]
    pub fn session(self, word: &str) -> Self {
        self.with("session", word)
    }

    /// The provider whose rows it reads; any one may be pinned.
    #[must_use]
    pub fn provider(self, word: &str) -> Self {
        self.with("provider", word)
    }

    /// At most `n` rows a page, a symbol.
    #[must_use]
    pub fn limit(self, n: u64) -> Self {
        self.with("limit", n)
    }

    /// Any other word of the product.
    #[must_use]
    pub fn word(mut self, name: &str, value: &str) -> Self {
        self.words.insert(name.into(), value.into());
        self
    }

    /// The frames Taji may send before this side takes them, 1 to 16; 16
    /// when unset. A scan holds at most this many frames of 512 KiB unread.
    #[must_use]
    pub fn credit(mut self, frames: u64) -> Self {
        self.credit = frames;
        self
    }

    pub(crate) fn credit_given(&self) -> Result<u64, Refusal> {
        if (1..=CREDIT).contains(&self.credit) {
            return Ok(self.credit);
        }
        Err(Refusal::new(
            400,
            "bad_ask",
            format!("a scan's credit is 1 to {CREDIT}, not {}", self.credit),
        ))
    }

    pub(crate) fn body(&self) -> Value {
        let mut body = self.asked.clone();
        if !self.words.is_empty() {
            body.insert("words".into(), Value::Object(self.words.clone()));
        }
        body.insert("credit".into(), self.credit.into());
        Value::Object(body)
    }
}

/// What a [`Scan`] yields: a frame of rows, then once at its end what the
/// store does not hold.
#[derive(Debug, Clone, PartialEq)]
pub enum Scanned {
    /// One frame of a part's rows.
    Rows(ScanFrame),
    /// The scan's last item: each symbol the store does not hold over the span.
    Missing(Vec<Missing>),
}

/// One frame of a scan, at most 512 KiB: a part's rows may span frames.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ScanFrame {
    /// The scan's frames counted from 1.
    pub seq: u64,
    /// The symbol its rows are of.
    pub symbol: Option<String>,
    /// The scan's `at`.
    pub knowable_utc: i64,
    /// Its rows, each keyed by column as a `get` answers them; a `series:`
    /// row's `t` and `knowable_utc` among its keys.
    pub rows: Vec<Map<String, Value>>,
}

/// A symbol the store does not hold over a scan's span, as the wire names it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Missing {
    /// Its product.
    pub product: String,
    /// The symbol.
    pub symbol: String,
    /// Its timeframe, where it has one.
    pub timeframe: Option<String>,
    /// The status a read of it is refused with.
    pub status: u16,
    /// The refusal's body: its `error`, `reason` and the error's own keys.
    pub error: Map<String, Value>,
}

/// A series the store holds, as [`Cx::held`] lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HeldSeries {
    /// The store's id of the series.
    pub dataset: String,
    /// `bars`, `chains` or `series`.
    pub product: String,
    /// The provider it is held from; `None` for a `series` registration.
    pub provider: Option<String>,
    /// The item (`equity:SPY`), or `series:<name>@<N>`.
    pub symbol: String,
    /// Its timeframe; `None` on a chain and a `series` registration.
    pub timeframe: Option<String>,
    /// Its price basis; `None` for a `series` registration.
    pub adjustment: Option<String>,
    /// What it holds: a chain's spans one a New York day.
    pub spans: Vec<HeldSpan>,
    /// Rows summed over the spans.
    pub rows: u64,
}

/// One held `[from, to)`, UTC seconds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HeldSpan {
    /// Inclusive.
    pub from: i64,
    /// Exclusive.
    pub to: i64,
    /// The session whose minutes it holds; `None` on a chain.
    pub session: Option<String>,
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

    /// Whether a read was refused because no source serves it (`404 not_listed`, `501 not_served`),
    /// not because one failed.
    #[must_use]
    pub fn is_unserved(&self) -> bool {
        matches!(
            (self.status, self.error.as_str()),
            (404, "not_listed") | (501, "not_served")
        )
    }
}

/// A sub the kernel no longer holds: stop pushing and return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended;

/// A program [`Cx::child`] asks the kernel to start in the sandbox, as the
/// manifest's `[process.children]` allows. Each path is `code/<path>` or
/// `data/<path>`, relative and inside; `write`'s are `data/<path>` alone.
/// One `data/` entry grants the whole of the plugin's `data`, never that path
/// alone: read-only through [`Self::read`] or `argv[0]`, read-write through
/// [`Self::write`]. A child given any `data/` entry in `write` can change or
/// remove every file its plugin keeps there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    argv: Vec<String>,
    read: Vec<String>,
    write: Vec<String>,
    env: Map<String, Value>,
    net: Net,
}

impl Child {
    /// `argv`, its program `argv[0]`, reaching no host and granted nothing more.
    pub fn new(argv: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            argv: argv.into_iter().map(Into::into).collect(),
            read: Vec::new(),
            write: Vec::new(),
            env: Map::new(),
            net: Net::None,
        }
    }

    /// Also reads `path`; a `data/<path>` reads the whole of the plugin's `data`.
    #[must_use]
    pub fn read(mut self, path: impl Into<String>) -> Self {
        self.read.push(path.into());
        self
    }

    /// Also writes `path`, a `data/<path>`, which writes the whole of the
    /// plugin's `data`, not that path alone.
    #[must_use]
    pub fn write(mut self, path: impl Into<String>) -> Self {
        self.write.push(path.into());
        self
    }

    /// Sets `name`, one `[process.children] env` declares, to `value`.
    #[must_use]
    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(name.into(), Value::String(value.into()));
        self
    }

    /// Reaches `net`.
    #[must_use]
    pub fn net(mut self, net: Net) -> Self {
        self.net = net;
        self
    }

    /// The `child` ask's body.
    pub(crate) fn body(&self) -> Value {
        serde_json::json!({
            "argv": self.argv,
            "read": self.read,
            "write": self.write,
            "env": self.env,
            "net": match self.net {
                Net::Parent => "parent",
                Net::None => "none",
            },
        })
    }
}

/// What a [`Child`] reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Net {
    /// Its plugin's hosts, through a proxy of its own.
    Parent,
    /// No host.
    None,
}

/// A child the kernel started: [`ChildEnded::child`] names it by [`Self::name`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChildId {
    child: String,
    dir: String,
    /// Absent from a kernel before it, which answered `dir` alone.
    #[serde(default)]
    sockets: Option<String>,
}

impl ChildId {
    /// Its `<k>`.
    pub fn name(&self) -> &str {
        &self.child
    }

    /// Its own directory, its working directory, relative to the plugin's `HOME`.
    pub fn dir(&self) -> &str {
        &self.dir
    }

    /// Where its sockets are reached, relative to the plugin's `HOME`: on
    /// macOS the kernel's mirror of them, elsewhere [`Self::dir`].
    pub fn sockets(&self) -> &str {
        self.sockets.as_deref().unwrap_or(&self.dir)
    }

    /// Connects to the socket the child bound as `socket` in its own directory,
    /// by its path under `HOME` in [`Self::sockets`]; refused until the child
    /// has bound it, and on macOS until the kernel has mirrored it.
    #[cfg(unix)]
    pub fn connect(&self, socket: &str) -> std::io::Result<std::os::unix::net::UnixStream> {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?;
        std::os::unix::net::UnixStream::connect(
            std::path::Path::new(&home)
                .join(self.sockets())
                .join(socket),
        )
    }
}

/// A child's end, as [`Plugin::on_ended`] is told it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChildEnded {
    /// Its [`ChildId::name`].
    pub child: String,
    /// Its exit code; `None` where a signal ended it.
    pub status: Option<i32>,
    /// A ceiling's sentence where one ended it.
    pub why: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_asked_without_net_reaches_no_host() {
        assert_eq!(
            Child::new(["code/bin/tool"]).body(),
            serde_json::json!({
                "argv": ["code/bin/tool"],
                "read": [],
                "write": [],
                "env": {},
                "net": "none",
            })
        );
    }
}
