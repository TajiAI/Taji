//! Tier 2: a plugin that is a process. A directory holding a
//! `taji-plugin.toml` with a `[process]` table ([`discover`]) becomes a
//! [`Hosted`], a `taji_plugin::Plugin` like any compiled-in one, so the
//! kernel's registry lists it, dispatches its verbs and derives its tools on
//! the one path: each verb is a call to its [`Process`] (`process`), an
//! `answers = "changes"` one open past its `call_timeout` ([`Process::call_open`]), each
//! node holding no `{` a read of what the process last `set`, each node
//! holding one a `node` call per read, its unasked `changed`, `field`,
//! `search`, `event`, `busy` and `record` lines frames as a compiled-in plugin emits
//! them (`heard`), its busy items after one per open call and all it pushed
//! cleared at each exit, each `[[kernel.indicators]]`
//! row's script read off its directory for the kernel to run ([`scripts`]),
//! each `skill` path's text read off it too ([`skills`]),
//! each `[[sources]]` row a hub source answered by `read` calls (`source`)
//! and streamed by one
//! `subscribe` set (`stream`), each `get` ask the kernel's [`Get`] and each
//! `stream` ask a feed on its [`Stream`] (`feed`), each `scan` ask the
//! kernel's [`Scan`], framed on its credit (`scan`), each `held` ask the
//! kernel's [`Held`], when its manifest reads the
//! product (`Manifest::reads`), each [`ORDER_ASKS`] ask the kernel's
//! [`Orders`] (a `feed` or `bars` its [`OrderFeeds`]) under its own id,
//! where it declares `[orders]`, and each `buy` ask the kernel's [`Buy`],
//! only inside one of its verb calls still open on a desk
//! ([`Process::open_desk`]), and its `enabled()` the
//! process's status. Each desk move is a `desk` call ([`Process::desk`]), and
//! each hello lists the kernel's desks ([`Asks::desks`]) and says whether it keeps their record folders ([`Asks::records`]). A `[process] start = "boot"` row's process is the
//! kernel's to start at its seat and keep restarting while seated
//! ([`Process::restart_while`]); any other starts at its first call. A `[sign_in]` row's process is greeted with its login's
//! markers and reaches its hosts through its relay (`relay`). A `[process] python` row's script runs on Taji's own
//! interpreter (`python`), its lock's environment laid by a confined package
//! tool behind its registry's proxy alone (`registry`); a `[process.bun]`
//! row's on Taji's own Bun through its `taji-process` program ([`Bun`]), a
//! written one's packages from its `bun.lock`'s environment, laid the same
//! way (`npm`). A written plugin's files are held to their language's checkers (`lint`),
//! its pane's sources transformed into modules by Taji's Bun (`pane`),
//! and its process tree to a ceiling on memory and CPU ([`Ceiling`]), as
//! every sidecar's and child's is to one on memory.
//! What happens to a process, its log and its products' rows is told to its
//! health ([`Process::on_health`]), and what happens to each of its sidecars
//! and children, as [`Told::Program`]; a compiled-in plugin's sidecars tell
//! theirs to [`sidecar::Sidecars::on_health`]. A plugin's own process is started,
//! logged and restarted through a slot of the supervisor core ([`supervise`]),
//! as is each `[[sidecars]]` row ([`sidecar`]): a compiled-in plugin's
//! unconfined, a process plugin's in its sandbox, started after its
//! process's hello and ended with it; and each child a `[process.children]`
//! row's process asks for ([`child`]), in its sandbox capped at its
//! plugin's grants, ended with the run that asked.
//! Confinement is `sandbox`'s; this crate names no other `taji` crate but the seam.
//! The kernel's own process is closed to the user's other programs by [`harden`].
//! Whether this system may arm a strategy by hand is [`lane::live`]'s answer: closed everywhere today.

mod ceiling;
pub mod child;
mod feed;
pub mod harden;
pub mod lane;
pub mod lint;
pub mod npm;
pub mod pane;
pub mod process;
pub mod proxy;
pub mod python;
pub mod registry;
pub mod relay;
mod rows;
pub mod sandbox;
mod scan;
pub mod sidecar;
mod source;
mod stream;
pub mod supervise;

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
pub use ceiling::{Ceiling, CpuWindow};
pub use feed::{FED_DEPTH, Fed, Stream, kind};
pub use process::{ARMED, Asked, Bun, Phase, Process, ReadAsk, Spec, Told};
use process::{Answer, Answering, Life};
pub use python::Runtime;
pub use rows::{Decoded, RowKind, decode, stamp};
pub use sandbox::{Backend, Gate, Policy};
pub use scan::{CREDIT, FRAME, Pages, SCANS, Scan, Scanned};
use serde_json::{Value, json};
pub use source::SERVED;
pub use supervise::reap;
use taji_plugin::vendor::brokerage::{DataProduct, ProviderId, Subject};
use taji_plugin::vendor::{Facts, Span};
use taji_plugin::{
    Answers, BoxFuture, Build, Call, Cx, DeskGrant, DeskMove, Emit, Manifest, NodeCtx, Plugin,
    Post, Puller, Refusal, Verb, async_trait,
};

/// A process plugin as the registry holds it: its manifest, its process and
/// the last value it `set` on each declared node holding no `{`.
pub struct Hosted {
    manifest: Manifest,
    process: Process,
    nodes: Arc<Mutex<Nodes>>,
    busy: Arc<Mutex<Busy>>,
    /// Each `[[sources]]` row's facts and provider, in manifest order.
    sources: Vec<(&'static Facts, ProviderId)>,
    /// Its live reads' subs, where any row reads `live`.
    streams: Option<Arc<stream::Streams>>,
    /// Its `[sign_in]` login.
    signed: Option<Arc<source::Signed>>,
    /// Its `[[products]]`, as the kernel stamps and records them.
    owns: Arc<source::Owns>,
    asks: Asks,
    /// Each script indicator's name and source ([`scripts`]).
    scripts: Vec<(String, String)>,
    /// Each `skill` path and its text ([`skills`]).
    skill: Vec<(String, String)>,
    /// The bytes of its `mark` file ([`mark`]).
    mark: Option<Vec<u8>>,
    /// Its `[[sidecars]]` rows, where it declares any ([`sidecar::sandboxed`]).
    sidecars: Option<Arc<sidecar::Sidecars>>,
}

/// The kernel's `GET /get/<product>?<query>` as a process may ask it: `(status, content_type, body)`.
pub type Get = Arc<
    dyn Fn(String, String) -> Pin<Box<dyn Future<Output = (u16, String, Vec<u8>)> + Send>>
        + Send
        + Sync,
>;

/// Last `set` value per declared node, and nodes with a [`Moved`] event
/// pending delivery to [`Plugin::on_event`].
#[derive(Default)]
struct Nodes {
    values: HashMap<String, Value>,
    pending: HashSet<String>,
}

/// The ids of the desks the kernel holds, read at each hello.
pub type Desks = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// The kernel's answer to a process's `held` ask, `{product, symbols?}`:
/// `{rows}`, what its store holds, or the ask's refusal.
pub type Held = Arc<dyn Fn(Value) -> BoxFuture<'static, Result<Value, Refusal>> + Send + Sync>;

/// A process's `buy` as the kernel runs it, once its call is found open on
/// a desk: `POST /fetch` of `product` with `query`'s words, on `desk`, held
/// to `plugin`'s budget and recorded with its name and that desk.
#[derive(Debug, Clone, PartialEq)]
pub struct BuyAsk {
    pub plugin: String,
    pub desk: String,
    pub product: String,
    /// `POST /fetch`'s words but `desk_id`, `product` and `dry_run`.
    pub query: serde_json::Map<String, Value>,
    pub dry_run: bool,
}

/// The kernel's `POST /fetch` for a [`BuyAsk`], answered once every store
/// write it made has landed: `(status, content_type, body)`.
pub type Buy = Arc<dyn Fn(BuyAsk) -> BoxFuture<'static, (u16, String, Vec<u8>)> + Send + Sync>;

/// The asks of a strategy's lane, each answered by the kernel's
/// [`Orders`] but `feed` and `bars`, opened by its [`OrderFeeds`].
pub const ORDER_ASKS: [&str; 13] = [
    "propose", "check", "hold", "release", "decide", "place", "cancel", "reprice", "policy",
    "feed", "facts", "sight", "bars",
];

/// An [`ORDER_ASKS`] ask but `feed` and `bars`, `(plugin, kind, body)`:
/// `plugin` the id of the lane it came on, never one its body names.
pub type Orders = Arc<dyn Fn(&str, &str, Value) -> Asked + Send + Sync>;

/// A `feed` or `bars` ask, `(plugin, kind, body)` as [`Orders`] takes it:
/// its lines, each [`Fed::Line`], then its end ([`Fed::End`]). Dropping the
/// receiver drops it.
pub type OrderFeeds = Arc<
    dyn Fn(&str, &str, Value) -> Result<tokio::sync::mpsc::Receiver<Fed>, Refusal> + Send + Sync,
>;

/// What a process's asks reach in the kernel: its reads, its
/// subscriptions, its history scans, what its store holds, its buys and its
/// order asks; and the desk list its hello carries.
#[derive(Clone)]
pub struct Asks {
    pub get: Get,
    pub stream: Stream,
    pub scan: Scan,
    pub held: Held,
    pub buy: Buy,
    /// A `document` ask, `(desk, name)`: 2xx `{name, sha256, bytes_b64}`.
    pub document: Get,
    pub desks: Desks,
    /// Whether the kernel keeps desk record folders on this boot: `false` on
    /// a snapshot or stateless one, where it makes and removes none.
    pub records: bool,
    pub orders: Orders,
    pub order_feeds: OrderFeeds,
}

/// A node the process set, or a bound one it said `changed`, framed
/// `changed <path>` from the kernel's thread.
struct Moved(String);

/// A `field`'s value at most, as JSON.
const FIELD_BYTES: usize = 4 << 10;
/// An `event`'s title at most.
const TITLE_CHARS: usize = 120;
/// An `event`'s words at most.
const WORDS_CHARS: usize = 1000;
/// A `search`'s texts and `found` together at most.
const SEARCH_BYTES: usize = 16 << 10;
/// A `busy`'s items at most.
const BUSY_ITEMS: usize = 8;
/// A `busy` item at most.
const BUSY_CHARS: usize = 80;
/// A `record`'s chains at most.
const RECORD_CHAINS: usize = 64;

/// What the process said that is framed as it said it.
#[derive(Clone)]
enum Said {
    Field {
        node: String,
        key: String,
        value: Value,
    },
    Search {
        desk: String,
        texts: Vec<String>,
        found: Option<String>,
    },
    /// A process's row names no account.
    Event {
        title: String,
        words: Option<String>,
        node: Option<String>,
        notice: bool,
    },
    Record(Vec<Subject>),
}

/// What Quit would stop of the process's: one route per open `answers =
/// "changes"` call, then the items it said last; and whether a [`BusyMoved`]
/// is pending delivery.
#[derive(Default)]
struct Busy {
    open: Vec<String>,
    items: Vec<String>,
    pending: bool,
}

impl Busy {
    /// `change` made, and a [`BusyMoved`] posted unless one is pending.
    fn moved(busy: &Mutex<Self>, post: &Post, change: impl FnOnce(&mut Self)) {
        let fresh = {
            let mut busy = process::lock(busy);
            change(&mut busy);
            !std::mem::replace(&mut busy.pending, true)
        };
        if fresh {
            post.post(BusyMoved);
        }
    }
}

/// [`Busy`] moved, framed whole from the kernel's thread.
struct BusyMoved;

/// The run ended: everything it pushed is cleared.
struct Exited;

/// The kernel answered a buy, which may have moved the plugin's spend.
struct Bought;

struct Forward {
    process: Process,
    route: String,
    /// `answers = "changes"`: answered 202 once sent, naming this node bound
    /// as the call is, and open until it settles ([`Process::call_open`]),
    /// in [`Busy`] meanwhile.
    changes: Option<String>,
    busy: Arc<Mutex<Busy>>,
    post: Post,
}

#[async_trait]
impl Verb for Forward {
    async fn call(&self, call: Call, _: &Cx) -> Result<Value, Refusal> {
        let node = (self.changes.as_deref()).map(|path| {
            (call.bindings.iter()).fold(path.to_string(), |path, (name, value)| {
                path.replace(&format!("{{{name}}}"), value)
            })
        });
        let body = json!({ "route": self.route, "bindings": call.bindings, "args": call.args, "by": call.by });
        let Some(node) = node else {
            return self.process.call("verb", body).await;
        };
        let answer = self.process.call_open("verb", body).await?;
        Busy::moved(&self.busy, &self.post, |b| b.open.push(self.route.clone()));
        let (route, busy, post) = (self.route.clone(), self.busy.clone(), self.post.clone());
        tokio::spawn(async move {
            if let Err(r) = answer.await {
                log::warn!("{route}: {} {}: {}", r.status, r.error, r.reason);
            }
            Busy::moved(&busy, &post, |b| {
                if let Some(at) = b.open.iter().position(|open| *open == route) {
                    b.open.remove(at);
                }
            });
        });
        Ok(json!({ "node": node }))
    }
}

impl Hosted {
    /// The process, for the kernel to stop at quit.
    #[must_use]
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// Its `[[sidecars]]` rows, each started after its process's hello and
    /// ended with it.
    #[must_use]
    pub fn sidecars(&self) -> Option<&Arc<sidecar::Sidecars>> {
        self.sidecars.as_ref()
    }

    /// `forget` forgets its `[sign_in]` login in the kernel's table once its
    /// token url refuses a refresh; set once, before its first seat.
    pub fn forget_with(&self, forget: impl Fn() + Send + Sync + 'static) {
        if let Some(signed) = &self.signed {
            let _ = signed.forget.set(Box::new(forget));
        }
    }
}

impl Plugin for Hosted {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }

    fn build(&self, b: &mut Build) {
        let first = self.manifest.nodes.first().map(|n| n.path.clone());
        for v in &self.manifest.verbs {
            let changes =
                (v.answers == Answers::Changes).then(|| first.clone().unwrap_or_default());
            b.verb(
                &v.route,
                Forward {
                    process: self.process.clone(),
                    route: v.route.clone(),
                    changes,
                    busy: self.busy.clone(),
                    post: b.post.clone(),
                },
            );
        }
        for n in &self.manifest.nodes {
            if n.path.contains('{') {
                b.pull(&n.path, puller(self.process.clone(), n.path.clone()));
                continue;
            }
            let (nodes, path) = (self.nodes.clone(), n.path.clone());
            b.node(&n.path, move |_| {
                let nodes = nodes.lock().unwrap_or_else(|e| e.into_inner());
                Some(Ok(nodes.values.get(&path).cloned().unwrap_or(Value::Null)))
            });
        }
        // Its keys are pushed (`field`): a read answers none of them.
        for f in &self.manifest.fields {
            b.field(&f.node, &f.key, |_| None);
        }
        for (name, source) in &self.scripts {
            b.script(name, source.clone());
        }
        for (path, text) in &self.skill {
            b.skill(path, text.clone());
        }
        if let Some(bytes) = &self.mark {
            b.mark(bytes.clone());
        }
        let (manifest, nodes, busy) =
            (self.manifest.clone(), self.nodes.clone(), self.busy.clone());
        let (post, log) = (b.post.clone(), self.process.log());
        let warned = Mutex::new(HashSet::new());
        self.process.on_message(move |kind, msg| {
            if stream::streamed(kind) {
                return None;
            }
            let moved = |path: String, value: Option<Value>| {
                let fresh = {
                    let mut nodes = process::lock(&nodes);
                    if let Some(value) = value {
                        nodes.values.insert(path.clone(), value);
                    }
                    nodes.pending.insert(path.clone())
                };
                if fresh {
                    post.post(Moved(path));
                }
            };
            match heard(&manifest, kind, msg) {
                Ok(Heard::Set(node, value)) => moved(node, Some(value)),
                Ok(Heard::Changed(path)) => moved(path, None),
                Ok(Heard::Said(said)) => post.post(said),
                Ok(Heard::Busy(items)) => Busy::moved(&busy, &post, |b| b.items = items),
                Err(dropped) => {
                    let said = format!("dropped `{}`: {dropped}", process::clip(kind));
                    if process::lock(&warned).insert(said.clone()) {
                        log.line(&said);
                    }
                }
            }
            None
        });
        let (busy, post) = (self.busy.clone(), b.post.clone());
        self.process.on_life(move |life| {
            if matches!(life, Life::Exited | Life::Off(_)) {
                process::lock(&busy).items.clear();
                post.post(Exited);
            }
        });
        let (manifest, asks, owns) = (self.manifest.clone(), self.asks.clone(), self.owns.clone());
        let (me, post) = (self.process.weak(), b.post.clone());
        // Whether the kernel is reading one of the plugin's figures: a
        // `node` or `read` call open, or a live sub held.
        let reading = {
            let (me, streams) = (self.process.weak(), self.streams.clone());
            Arc::new(move || {
                me.upgrade().is_some_and(|p| p.reading())
                    || streams.as_ref().is_some_and(|s| s.live())
            })
        };
        let read = reading.clone();
        self.process.on_answer(move |kind, body| {
            if kind != "buy" {
                return asked(&manifest, &asks, &owns, read(), &kind, &body);
            }
            let open = |call| me.upgrade().and_then(|p| p.open_call(call));
            valued(buy(&manifest, &asks.buy, open, &post, &body))
        });
        let (manifest, stream) = (self.manifest.clone(), self.asks.stream.clone());
        self.process.on_stream(move |product, query, every| {
            granted(&manifest, product, query)?;
            stream(product.into(), query.into(), every, reading())
        });
        let (manifest, order_feeds) = (self.manifest.clone(), self.asks.order_feeds.clone());
        self.process.on_order_feed(move |kind, body| {
            if manifest.orders.is_none() {
                return Err(unordered(&manifest.id));
            }
            order_feeds(&manifest.id, kind, body)
        });
        (self.process).on_scan(scan::granted(self.manifest.clone(), self.asks.scan.clone()));
        for (&(facts, provider), decl) in self.sources.iter().zip(&self.manifest.sources) {
            let (process, streams) = (self.process.clone(), self.streams.clone());
            let (signed, owns) = (self.signed.clone(), self.owns.clone());
            let live = (facts.reads.iter())
                .any(|&(_, product, span)| (product, span) == (DataProduct::Bars, Span::Live));
            let bars = (facts.reads.iter())
                .any(|&(_, product, _)| product == DataProduct::Bars)
                .then(|| {
                    let (intervals, adjustment) =
                        source::bars_table(&decl.id, decl).expect("facts() held the bars table");
                    Arc::new(source::Bars {
                        process: process.clone(),
                        provider,
                        intervals,
                        adjustment,
                        streams: streams.clone().filter(|_| live),
                    })
                });
            b.source(move || source::Remote {
                process: process.clone(),
                facts,
                provider,
                streams: streams.clone(),
                sign_in: signed.clone(),
                bars: bars.clone(),
                owns: owns.clone(),
            });
        }
    }

    fn enabled(&self) -> Result<(), String> {
        self.process.status()
    }

    fn on_desk(&self, desk: &DeskMove, _: &mut Emit) {
        self.process.desk(desk);
    }

    fn on_event(&self, event: &dyn Any, emit: &mut Emit) {
        if let Some(Moved(path)) = event.downcast_ref() {
            // Clear pending before emitting so a concurrent `set` posts a fresh `Moved`.
            process::lock(&self.nodes).pending.remove(path);
            emit.changed(path.clone());
        } else if let Some(said) = event.downcast_ref::<Said>() {
            match said.clone() {
                Said::Field { node, key, value } => emit.field(node, key, value),
                Said::Search { desk, texts, found } => emit.search(desk, texts, found),
                Said::Event {
                    title,
                    words,
                    node,
                    notice,
                } => emit.event(title, words, node, notice, None),
                Said::Record(chains) => emit.record(chains),
            }
        } else if event.is::<BusyMoved>() {
            let items = {
                let mut busy = process::lock(&self.busy);
                busy.pending = false;
                busy.open.iter().chain(&busy.items).cloned().collect()
            };
            emit.busy(items);
        } else if event.is::<Exited>() {
            emit.cleared();
        } else if event.is::<Bought>() {
            emit.changed("plugins");
        }
    }
}

/// An unasked line of the process's, as [`heard`] takes it.
enum Heard {
    /// A declared node holding no `{`, and its value.
    Set(String, Value),
    /// A path one of its declared nodes holding `{` binds.
    Changed(String),
    Said(Said),
    Busy(Vec<String>),
}

/// Why [`heard`] drops a line, and the node, path or key at fault where one is.
struct Dropped(&'static str, Option<String>);

impl From<&'static str> for Dropped {
    fn from(why: &'static str) -> Self {
        Self(why, None)
    }
}

impl std::fmt::Display for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.1 {
            // Escaped, so the plugin's text stays on this one line.
            Some(at) => write!(f, "{}, {}", self.0, process::clip(at).escape_debug()),
            None => f.write_str(self.0),
        }
    }
}

/// The unasked `{kind: msg}` within `manifest`'s declarations and the
/// protocol's limits, or why it is dropped.
fn heard(manifest: &Manifest, kind: &str, msg: &Value) -> Result<Heard, Dropped> {
    let text = |key: &str| msg[key].as_str().map(str::to_owned);
    // Absent or `null`; `Err` for any other type.
    let maybe = |key: &str| match &msg[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(()),
    };
    let texts = |list: &Value| -> Option<Vec<String>> {
        (list.as_array()?.iter())
            .map(|t| t.as_str().map(str::to_owned))
            .collect()
    };
    let nodes = || manifest.nodes.iter().map(|n| n.path.as_str());
    match kind {
        "set" => {
            let node = text("node").unwrap_or_default();
            if node.contains('{') || !nodes().any(|n| n == node) {
                let at = format!("`{node}`");
                return Err(Dropped("a node not declared, or one holding `{`", Some(at)));
            }
            Ok(Heard::Set(node, msg["value"].clone()))
        }
        "changed" => {
            let path = text("path").unwrap_or_default();
            if !nodes().any(|n| n.contains('{') && binds(n, &path)) {
                let at = format!("`{path}`");
                return Err(Dropped("a path off its nodes holding `{`", Some(at)));
            }
            Ok(Heard::Changed(path))
        }
        "field" => {
            let (Some(node), Some(key), Some(value)) =
                (text("node"), text("key"), msg.get("value"))
            else {
                return Err("not {node, key, value}".into());
            };
            if !(manifest.fields.iter()).any(|f| f.key == key && binds(&f.node, &node)) {
                let at = format!("`{key}` on `{node}`");
                return Err(Dropped("a key it does not declare on its node", Some(at)));
            }
            if value.to_string().len() > FIELD_BYTES {
                return Err("a value past 4 KiB".into());
            }
            let value = value.clone();
            Ok(Heard::Said(Said::Field { node, key, value }))
        }
        "event" => {
            let notice = match &msg["notice"] {
                Value::Null => Some(false),
                notice => notice.as_bool(),
            };
            let (Some(title), Ok(words), Ok(node), Some(notice)) =
                (text("title"), maybe("words"), maybe("node"), notice)
            else {
                return Err("not {title, words?, node?, notice?}".into());
            };
            if title.chars().count() > TITLE_CHARS {
                return Err("a title past 120 characters".into());
            }
            if words
                .as_ref()
                .is_some_and(|w| w.chars().count() > WORDS_CHARS)
            {
                return Err("words past 1000 characters".into());
            }
            if !shown(&title) || words.as_deref().is_some_and(|w| !shown(w)) {
                return Err("a title or words holding a control or bidi character".into());
            }
            if node.as_ref().is_some_and(|n| !claimed(&manifest.claims, n)) {
                let at = format!("`{}`", node.unwrap_or_default());
                return Err(Dropped("a node outside its claims", Some(at)));
            }
            Ok(Heard::Said(Said::Event {
                title,
                words,
                node,
                notice,
            }))
        }
        "search" => {
            let (Some(desk), Some(texts), Ok(found)) =
                (text("desk"), texts(&msg["texts"]), maybe("found"))
            else {
                return Err("not {desk, texts, found?}".into());
            };
            let bytes = texts.iter().chain(&found).map(String::len).sum::<usize>();
            if bytes > SEARCH_BYTES {
                return Err("texts past 16 KiB".into());
            }
            if found.as_deref().is_some_and(|f| !shown(f)) {
                return Err("found holding a control or bidi character".into());
            }
            Ok(Heard::Said(Said::Search { desk, texts, found }))
        }
        "busy" => {
            let Some(items) = texts(&msg["items"]) else {
                return Err("not {items}".into());
            };
            if items.len() > BUSY_ITEMS {
                return Err("past 8 items".into());
            }
            if items.iter().any(|item| item.chars().count() > BUSY_CHARS) {
                return Err("an item past 80 characters".into());
            }
            if !items.iter().all(|item| shown(item)) {
                return Err("an item holding a control or bidi character".into());
            }
            Ok(Heard::Busy(items))
        }
        "record" => {
            let Some(chains) = texts(&msg["chains"]) else {
                return Err("not {chains}".into());
            };
            if !manifest.reads("chains") {
                return Err("a manifest that does not read `chains`".into());
            }
            if chains.len() > RECORD_CHAINS {
                return Err("past 64 chains".into());
            }
            let chains = (chains.iter())
                .map(|c| {
                    c.parse::<Subject>()
                        .map_err(|_| Dropped("an item off its shape", Some(format!("`{c}`"))))
                })
                .collect::<Result<_, _>>()?;
            Ok(Heard::Said(Said::Record(chains)))
        }
        _ => Err("no message of that kind".into()),
    }
}

/// Whether `text`, shown under the plugin's id, holds no control character
/// (a new line among them), line or paragraph separator, or bidi control,
/// any of which lets its words read as Taji's own.
fn shown(text: &str) -> bool {
    !text.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{2028}' | '\u{2029}')
            || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

/// Whether `path` binds the declared `template` ([`taji_plugin::bind`]),
/// each segment it binds [`named`].
fn binds(template: &str, path: &str) -> bool {
    taji_plugin::bind(template, path).is_some_and(|b| b.values().all(|v| named(v)))
}

/// Whether `segment` names one node: not empty, `.` or `..`, which a URL
/// library resolves to another path, and holding no `%` or `\`, which one
/// decodes to a dot segment (`%2e%2e`) or reads as `/`.
fn named(segment: &str) -> bool {
    !matches!(segment, "" | "." | "..") && !segment.contains(['%', '\\'])
}

/// Whether the node at `path`, each segment [`named`], by its tail under
/// `desk/<id>/`, lies under one of `claims`.
fn claimed(claims: &[String], path: &str) -> bool {
    if !path.split('/').all(named) {
        return false;
    }
    let tail = match path.split_once('/') {
        Some(("desk", rest)) => rest.split_once('/').map_or(path, |(_, tail)| tail),
        _ => path,
    };
    (claims.iter()).any(|c| {
        tail == c
            || tail
                .strip_prefix(c.as_str())
                .is_some_and(|r| r.starts_with('/'))
    })
}

/// A `{node: {path, bindings, query}}` call per read of the bound node at `path`.
fn puller(process: Process, path: String) -> Puller {
    Arc::new(
        move |ctx: NodeCtx| -> BoxFuture<'static, Result<Value, Refusal>> {
            let (process, path) = (process.clone(), path.clone());
            Box::pin(async move {
                let body = json!({ "path": path, "bindings": ctx.bindings, "query": ctx.query });
                process.call("node", body).await
            })
        },
    )
}

const ARROW: &str = "application/vnd.apache.arrow.stream";

/// Whether a `get` ask's `body` asks its answer as `rows` (`rows: true`)
/// rather than the reply's body (absent or `false`).
///
/// # Errors
/// `400 bad_ask` for a `rows` that is not a boolean.
pub fn rows_asked(body: &Value) -> Result<bool, Refusal> {
    match body.get("rows") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(Refusal::new(
            400,
            "bad_ask",
            "get's `rows` must be a boolean",
        )),
    }
}

/// A `get` ask within `manifest`'s reads, pinning no other source and forcing
/// no vendor fetch (`refresh`, `wait`, `first`), a stored product's read off
/// the store alone ([`stored_only`]), answered with the kernel's reply:
/// 2xx `{status, content_type, body_b64}` (or `{rows, knowable_utc, spot?, scope?,
/// cursor?}` with `rows: true`), else the reply's own refusal. A 2xx is consumed by
/// the `read` calls open of the items it names ([`source::Owns::consumed`]).
/// A `held` ask is [`held`]'s, a `document` ask [`document`]'s, an
/// [`ORDER_ASKS`] one the kernel's [`Orders`] under the plugin's own id, or
/// `403 orders` where it declares no `[orders]`.
fn asked(
    manifest: &Manifest,
    asks: &Asks,
    owns: &Arc<source::Owns>,
    reading: bool,
    kind: &str,
    body: &Value,
) -> Answering {
    let refused = |r: Refusal| -> Answering { Box::pin(std::future::ready(Err(r))) };
    if kind == "held" {
        return valued(held(manifest, &asks.held, body));
    }
    if kind == "document" {
        return valued(document(manifest, &asks.document, body));
    }
    if ORDER_ASKS.contains(&kind) {
        if manifest.orders.is_none() {
            return refused(unordered(&manifest.id));
        }
        return valued((asks.orders)(&manifest.id, kind, body.clone()));
    }
    if kind != "get" {
        return refused(process::unknown_ask(kind));
    }
    let (Some(product), Some(query)) = (body["product"].as_str(), body["query"].as_str()) else {
        return refused(Refusal::new(
            400,
            "bad_ask",
            "a get is {product, query}, two strings",
        ));
    };
    let want_rows = match rows_asked(body) {
        Ok(rows) => rows,
        Err(r) => return refused(r),
    };
    if let Err(r) = granted(manifest, product, query) {
        return refused(r);
    }
    let query = match stored_only(manifest, product, query, reading) {
        Ok(query) => query,
        Err(r) => return refused(r),
    };
    let at = match rows::at(&query) {
        Ok(at) => at,
        Err(why) => return refused(Refusal::new(400, "bad_ask", why)),
    };
    let (product_name, owns, items) = (product.to_owned(), owns.clone(), rows::items(&query));
    let reply = (asks.get)(product.into(), query);
    Box::pin(async move {
        let (status, content_type, body) = reply.await;
        if (200..300).contains(&status) {
            let knowable_utc = rows::knowable(at, source::now_s());
            let inputs = rows::inputs(&product_name, &content_type, &body);
            if want_rows {
                let media = content_type.split(';').next().map_or("", str::trim);
                if media != ARROW {
                    return Err(Refusal::new(
                        400,
                        "bad_ask",
                        format!(
                            "`{product_name}` answers `{media}`, not Arrow: drop `rows` to read it"
                        ),
                    ));
                }
                let ok = rows_written(&body, knowable_utc)?;
                if !process::fits_written(ok.len()) {
                    return Err(process::too_large());
                }
                owns.consumed(&items, knowable_utc, inputs.as_deref());
                return Ok(Answer::Written(ok));
            }
            let mut ok = json!({ "status": status, "content_type": content_type, "body_b64": "" });
            // Its line's length is known before the body is encoded: 4 per 3 bytes, padded.
            if !process::fits(&ok, body.len().div_ceil(3) * 4) {
                return Err(process::too_large());
            }
            ok["body_b64"] = base64::engine::general_purpose::STANDARD
                .encode(body)
                .into();
            owns.consumed(&items, knowable_utc, inputs.as_deref());
            return Ok(Answer::Value(ok));
        }
        Err(refusal_of(status, &body))
    })
}

/// An [`Asked`] as an [`Answering`].
fn valued(asked: Asked) -> Answering {
    Box::pin(async move { asked.await.map(Answer::Value) })
}

/// `403 orders`: plugin `id` declares no `[orders]`.
fn unordered(id: &str) -> Refusal {
    Refusal::new(
        403,
        "orders",
        format!("{id} declares no [orders]: it may make no order ask"),
    )
}

/// An Arrow answer as a `get` with `rows: true` reads it: `{rows,
/// knowable_utc?, spot?, scope?, cursor?, provider?, sampled?, delay_s?}`; `502 bad_reply`
/// where it is no Arrow IPC.
fn rows_answer(body: &[u8], knowable_utc: Option<i64>) -> Result<Value, Refusal> {
    let decoded = rows::decode(body).map_err(|why| Refusal::new(502, "bad_reply", why))?;
    let mut ok = json!({ "rows": decoded.rows });
    if let Some(knowable_utc) = knowable_utc {
        ok["knowable_utc"] = knowable_utc.into();
    }
    if let Some(spot) = decoded.spot {
        ok["spot"] = Value::String(spot);
    }
    if let Some(scope) = decoded.scope {
        ok["scope"] = scope;
    }
    if let Some(cursor) = decoded.cursor {
        ok["cursor"] = Value::String(cursor);
    }
    decoded.tape.stamp(&mut ok);
    Ok(ok)
}

/// [`rows_answer`] with `knowable_utc`, written as `serde_json` writes it ([`rows::decode_written`]):
/// its rows never held as values.
fn rows_written(body: &[u8], knowable_utc: i64) -> Result<Vec<u8>, Refusal> {
    let (decoded, rows) =
        rows::decode_written(body).map_err(|why| Refusal::new(502, "bad_reply", why))?;
    let mut head = json!({ "knowable_utc": knowable_utc });
    if let Some(spot) = decoded.spot {
        head["spot"] = Value::String(spot);
    }
    if let Some(scope) = decoded.scope {
        head["scope"] = scope;
    }
    if let Some(cursor) = decoded.cursor {
        head["cursor"] = Value::String(cursor);
    }
    decoded.tape.stamp(&mut head);
    let Value::Object(head) = head else {
        unreachable!("an object");
    };
    // A map serializes in key order: `rows` goes in its place among the rest.
    let mut out = Vec::with_capacity(rows.len() + 256);
    out.push(b'{');
    let mut rows = Some(rows);
    let put_rows = |out: &mut Vec<u8>, rows: &mut Option<Vec<u8>>| {
        if let Some(rows) = rows.take() {
            if out.len() > 1 {
                out.push(b',');
            }
            out.extend_from_slice(br#""rows":"#);
            out.extend_from_slice(&rows);
        }
    };
    for (key, value) in &head {
        if key.as_str() > "rows" {
            put_rows(&mut out, &mut rows);
        }
        if out.len() > 1 {
            out.push(b',');
        }
        serde_json::to_writer(&mut out, key)
            .map_err(|e| Refusal::new(500, "bad_answer", e.to_string()))?;
        out.push(b':');
        serde_json::to_writer(&mut out, value)
            .map_err(|e| Refusal::new(500, "bad_answer", e.to_string()))?;
    }
    put_rows(&mut out, &mut rows);
    out.push(b'}');
    Ok(out)
}

/// A kernel reply that is no 2xx as its own refusal, or `502 bad_reply`
/// where its body names none.
fn refusal_of(status: u16, body: &[u8]) -> Refusal {
    let said = serde_json::from_slice::<Value>(body).unwrap_or_default();
    match (said["error"].as_str(), said["reason"].as_str()) {
        (Some(error), Some(reason)) if (400..600).contains(&status) => {
            Refusal::new(status, error, reason)
        }
        _ => Refusal::new(
            502,
            "bad_reply",
            format!("the read answered {status} with no refusal body"),
        ),
    }
}

/// A `buy` ask, `{call, product, query, dry_run?}`, `query` `POST /fetch`'s
/// other words: run by the kernel's [`Buy`] only while `call` is one of the
/// process's verb calls still open (`open`) and bound to a desk, which the
/// pull records, a quote (`dry_run`) included; answered `{fetched}`,
/// `/fetch`'s JSON, or an Arrow answer's rows as a `get` with `rows: true`
/// reads them. Each purchase the kernel answers, no quote, posts [`Bought`].
/// `400 bad_ask` off its shape
/// or for a `query` naming `desk_id`, `product` or `dry_run`; `403
/// not_granted` as a `get`'s; `409 call_settled` for a call not open; `403
/// page` for one the window's page made, a plugin's own pane among them;
/// `403 no_desk` for one bound to no desk.
fn buy(
    manifest: &Manifest,
    kernel: &Buy,
    open: impl Fn(u64) -> Option<(Option<String>, bool)>,
    post: &Post,
    body: &Value,
) -> Asked {
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Buying {
        call: u64,
        product: String,
        query: serde_json::Map<String, Value>,
        #[serde(default)]
        dry_run: bool,
    }
    let refuse = |r: Refusal| -> Asked { Box::pin(std::future::ready(Err(r))) };
    let bad = |why: String| refuse(Refusal::new(400, "bad_ask", why));
    let asked = match Buying::deserialize(body) {
        Ok(asked) => asked,
        Err(e) => return bad(format!("a buy is {{call, product, query, dry_run?}}: {e}")),
    };
    if let Some(word) = ["desk_id", "product", "dry_run"]
        .into_iter()
        .find(|word| asked.query.contains_key(*word))
    {
        return bad(format!("a buy's query names no {word}: the ask names it"));
    }
    // Keys as `granted` reads a query: each word as its text.
    let query: Vec<String> = (asked.query.iter())
        .map(|(key, value)| match value {
            Value::String(text) => format!("{key}={text}"),
            other => format!("{key}={other}"),
        })
        .collect();
    if let Err(r) = granted(manifest, &asked.product, &query.join("&")) {
        return refuse(r);
    }
    let id = &manifest.id;
    let desk = match open(asked.call) {
        None => {
            return refuse(Refusal::new(
                409,
                "call_settled",
                format!(
                    "{id}'s call {} is not open: a buy runs only inside one of its verb calls still open",
                    asked.call
                ),
            ));
        }
        Some((_, true)) => {
            return refuse(Refusal::new(
                403,
                "page",
                format!(
                    "{id}'s call {} came from Taji's page: a buy runs only inside a call you made by hand in a sheet, your agent made or the local token made",
                    asked.call
                ),
            ));
        }
        Some((None, false)) => {
            return refuse(Refusal::new(
                403,
                "no_desk",
                format!(
                    "{id}'s call {} is bound to no desk: a buy is recorded with its call's desk",
                    asked.call
                ),
            ));
        }
        Some((Some(desk), false)) => desk,
    };
    let dry_run = asked.dry_run;
    let reply = kernel(BuyAsk {
        plugin: id.clone(),
        desk,
        product: asked.product,
        query: asked.query,
        dry_run,
    });
    let post = post.clone();
    Box::pin(async move {
        let (status, content_type, body) = reply.await;
        if !dry_run {
            post.post(Bought);
        }
        if !(200..300).contains(&status) {
            return Err(refusal_of(status, &body));
        }
        let fetched = match content_type.split(';').next().map(str::trim) {
            Some(ARROW) => rows_answer(&body, None)?,
            _ => serde_json::from_slice(&body).map_err(|e| {
                Refusal::new(502, "bad_reply", format!("the buy answered no JSON: {e}"))
            })?,
        };
        let ok = json!({ "fetched": fetched });
        if !process::fits(&ok, 0) {
            return Err(process::too_large());
        }
        Ok(ok)
    })
}

/// A `held` ask, `{product, symbols?}`, of `bars`, `chains` or `series`
/// within `manifest`'s reads, answered by the kernel's [`Held`]: it reads the
/// store alone, so any provider's series are listed. `400 bad_ask` for
/// another product, `403 not_granted` for one not read, `413 too_large` for
/// an answer past a line.
fn held(manifest: &Manifest, held: &Held, body: &Value) -> Asked {
    let refused = |r: Refusal| -> Asked { Box::pin(std::future::ready(Err(r))) };
    let Some(product) = body["product"].as_str() else {
        return refused(Refusal::new(
            400,
            "bad_ask",
            "a held is {product, symbols?}, product a string",
        ));
    };
    if !matches!(product, "bars" | "chains" | "series") {
        return refused(Refusal::new(
            400,
            "bad_ask",
            format!("held reads bars, chains or series, not {product}"),
        ));
    }
    if let Err(r) = granted(manifest, product, "") {
        return refused(r);
    }
    let answer = held(body.clone());
    Box::pin(async move {
        let ok = answer.await?;
        if !process::fits(&ok, 0) {
            return Err(process::too_large());
        }
        Ok(ok)
    })
}

/// A `document` ask, `{desk, name}`, where `manifest`'s `[grants] desks`
/// names `documents`, answered by the kernel's read: `{name, sha256,
/// bytes_b64}`, or its refusal. `403 not_granted` without the grant, `400
/// bad_ask` off its shape.
fn document(manifest: &Manifest, kernel: &Get, body: &Value) -> Asked {
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reading {
        desk: String,
        name: String,
    }
    let refused = |r: Refusal| -> Asked { Box::pin(std::future::ready(Err(r))) };
    if !manifest.grants.desks.contains(&DeskGrant::Documents) {
        return refused(Refusal::new(
            403,
            "not_granted",
            format!(
                "{}'s manifest does not grant a desk's documents: add `desks = [\"documents\"]` to [grants]",
                manifest.id
            ),
        ));
    }
    let asked = match Reading::deserialize(body) {
        Ok(asked) => asked,
        Err(e) => {
            return refused(Refusal::new(
                400,
                "bad_ask",
                format!("a document is {{desk, name}}, two strings: {e}"),
            ));
        }
    };
    let reply = kernel(asked.desk, asked.name);
    Box::pin(async move {
        let (status, _, body) = reply.await;
        if !(200..300).contains(&status) {
            return Err(refusal_of(status, &body));
        }
        serde_json::from_slice(&body).map_err(|e| {
            Refusal::new(
                502,
                "bad_reply",
                format!("the document answered no JSON: {e}"),
            )
        })
    })
}

/// `query` of a stored product (`bars`, `chains`) as a read of the store
/// alone, `store_only=1` added where it names none, so a `get` the process
/// began on its own fills no gap: a fill is a `buy`. `403 not_granted` for any
/// other `store_only`. Another product's is `query`, and so is any `get`
/// while the kernel is `reading` one of the plugin's figures
/// ([`Process::reading`]): the hub then fills what a free source holds and
/// refuses a priced span `409 fetch_first`.
fn stored_only(
    manifest: &Manifest,
    product: &str,
    query: &str,
    reading: bool,
) -> Result<String, Refusal> {
    if reading || !matches!(product, "bars" | "chains") {
        return Ok(query.to_owned());
    }
    // Keys as the kernel's `Words` reads them: split at the first `=`, never unescaped.
    let named: Vec<&str> = (query.split('&').filter_map(|pair| pair.split_once('=')))
        .filter_map(|(key, value)| (key == "store_only").then_some(value))
        .collect();
    if named.iter().any(|value| *value != "1") {
        return Err(Refusal::new(
            403,
            "not_granted",
            format!(
                "{} reads stored data from the store alone (store_only=1): a fill is a buy, inside one of its verb calls",
                manifest.id
            ),
        ));
    }
    Ok(match (named.is_empty(), query.is_empty()) {
        (false, _) => query.to_owned(),
        (true, true) => "store_only=1".to_owned(),
        (true, false) => format!("{query}&store_only=1"),
    })
}

/// Refuses a process plugin a sum (`calc`), as a word or as `get/calc`: a read
/// under one could be of a product its manifest does not grant.
///
/// # Errors
/// `400 bad_ask`.
pub fn sums_nothing(product: &str, query: &str) -> Result<(), Refusal> {
    let mut keys = (query.split('&')).filter_map(|pair| Some(pair.split_once('=')?.0));
    if product == "calc" || keys.any(|key| key == "calc") {
        return Err(Refusal::new(400, "bad_ask", "calc is not a plugin's word"));
    }
    Ok(())
}

/// `403 not_granted` unless `manifest` reads `product` and `query` pins no
/// source but its own and forces no vendor fetch, and `query` asks no sum
/// ([`sums_nothing`]).
fn granted(manifest: &Manifest, product: &str, query: &str) -> Result<(), Refusal> {
    sums_nothing(product, query)?;
    if !manifest.reads(product) {
        return Err(Refusal::new(
            403,
            "not_granted",
            format!(
                "{}'s manifest does not grant reads of `{product}`: add it to [grants] reads",
                manifest.id
            ),
        ));
    }
    let own = |id: &str| manifest.sources.iter().any(|source| source.id == id);
    // Keys as the kernel's `Words` reads them: split at the first `=`, never unescaped.
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        let reason = match key {
            "provider" if !value.is_empty() && !own(value) => {
                format!("{} may pin only its own source", manifest.id)
            }
            "refresh" | "wait" | "first" => format!(
                "{} may not ask {key}: the kernel paces its vendors",
                manifest.id
            ),
            _ => continue,
        };
        return Err(Refusal::new(403, "not_granted", reason));
    }
    Ok(())
}

/// What [`discover`] found in one directory: a plugin to admit, or the
/// sentence its row is refused with, beside its manifest, else, where none
/// parsed, its directory's name.
pub type Found = Result<Hosted, (Result<Box<Manifest>, String>, String)>;

/// Every `<dir>/*/taji-plugin.toml`, by sorted path. `gate` runs once per
/// need ([`Spec::network`]), and only once a `[process]` manifest with that
/// need is found; its `Err` refuses each. A
/// `[process] python` row runs on `python`, whose `Err` refuses it. `asks`
/// answers each admitted process's asks.
pub fn discover(
    dir: &Path,
    state_dir: &Path,
    python: &Result<Runtime, String>,
    gate: impl Fn(bool) -> Gate + Send + Sync + 'static,
    asks: Asks,
) -> Vec<Found> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("taji-plugin.toml").is_file())
        .collect();
    dirs.sort();
    let ran: Arc<[OnceLock<Gate>; 2]> = Arc::default();
    let gate = Arc::new(gate);
    dirs.iter()
        .map(|code| {
            let (ran, gate) = (ran.clone(), gate.clone());
            let gated = move |network| {
                ran[usize::from(network)]
                    .get_or_init(|| gate(network))
                    .clone()
            };
            load(
                code,
                state_dir,
                python,
                &asks,
                Kind::Dev,
                proxy::system,
                gated,
            )
        })
        .collect()
}

/// Who wrote a process plugin's code, which sets the rules [`load`] holds it to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Under `TAJI_PLUGINS`: its hosts may be loopback or private literals.
    Dev,
    /// Installed from the registry: its hosts are held to [`proxy::Hosts::installed`].
    Installed,
    /// Shipped with this build: an installed one's rules.
    Bundled,
    /// Written on this machine, the kernel's version `version`: an installed
    /// one's rules, but its hosts name no address save, in a debug build, a
    /// loopback `ip:port` ([`addressless`]) and its relay opens no websocket
    /// holding a marker ([`relay::Relay::streams`]); `version` is its rows'
    /// `version`, a `[process.python]` row's packages run on the
    /// `requirements.lock` its write stored, a `[process.bun]` row's on its
    /// `bun.lock`, and its process runs under [`Ceiling::WRITTEN`].
    Written { version: u32 },
}

impl Kind {
    /// Whether its hosts are held to [`proxy::Hosts::installed`]: a written
    /// one's are not in a debug build, where [`addressless`] holds them.
    fn installed(self) -> bool {
        match self {
            Self::Dev => false,
            Self::Written { .. } => !cfg!(debug_assertions),
            Self::Installed | Self::Bundled => true,
        }
    }
}

/// A written plugin's hosts, each named by DNS but, in a debug build, a
/// loopback `ip:port`: the stand-in vendor a test reaches (decision 14).
/// Its write and its [`load`] each hold it.
///
/// # Errors
/// `<table> in taji-plugin.toml: "<entry>" is an address: ...`, for the first other `ip:port`.
pub fn addressless(m: &Manifest) -> Result<(), String> {
    let net = (m.grants.net.hosts.iter()).map(|d| ("net.hosts under [grants]", d));
    let signed =
        (m.sign_in.iter()).flat_map(|s| s.hosts.iter().map(|d| ("hosts under [sign_in]", d)));
    let admitted = |at: std::net::SocketAddr| cfg!(debug_assertions) && at.ip().is_loopback();
    match net.chain(signed).find(|(_, d)| {
        d.parse::<std::net::SocketAddr>()
            .is_ok_and(|at| !admitted(at))
    }) {
        Some((table, d)) => Err(format!(
            "{table} in taji-plugin.toml: \"{d}\" is an address: a plugin written on this machine names each host it reaches by its DNS name, as \"api.example.com\""
        )),
        None => Ok(()),
    }
}

/// The process plugin whose package is `code`, made as [`discover`] makes
/// each, idle, under `kind`'s rules: `gate` runs, for its [`Spec::network`],
/// once its manifest is a `[process]` one with nothing else refused, and
/// the process keeps it ([`Process::gated`]); a start's lay resolves names
/// by `resolve` ([`Spec::resolve`]).
pub fn load(
    code: &Path,
    state_dir: &Path,
    python: &Result<Runtime, String>,
    asks: &Asks,
    kind: Kind,
    resolve: proxy::Resolve,
    gate: impl Fn(bool) -> Gate + Send + Sync + 'static,
) -> Found {
    let installed = kind.installed();
    let path = code.join("taji-plugin.toml");
    let mut manifest = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| Manifest::try_parse(&text))
        .map_err(|e| {
            let dir = code.file_name().unwrap_or_default().to_string_lossy();
            (Err(dir.into_owned()), format!("{}: {e}", path.display()))
        })?;
    // The kernel numbers a written plugin's versions: its manifest's own is not read.
    if let Kind::Written { version } = kind {
        manifest.version = version.to_string();
    }
    let Some(decl) = manifest.process.clone() else {
        return Err((
            Ok(Box::new(manifest)),
            "its taji-plugin.toml has no [process] table: under TAJI_PLUGINS a plugin runs as a process".into(),
        ));
    };
    let version = (kind != Kind::Bundled).then_some(manifest.version.as_str());
    let sources: Vec<_> = match (manifest.sources.iter())
        .map(|decl| source::facts(&manifest, decl, version))
        .collect()
    {
        Ok(sources) => sources,
        Err(why) => return Err((Ok(Box::new(manifest)), why)),
    };
    let home = state_dir.join("plugins").join(&manifest.id);
    let built = program(code, &decl.run[0])
        .and_then(|program| spec(code, &program, &manifest, python, kind, state_dir, home));
    let mut spec = match built {
        Ok(spec) => Spec { resolve, ..spec },
        Err(why) => return Err((Ok(Box::new(manifest)), why)),
    };
    let hosts = &manifest.grants.net.hosts;
    let written = match kind {
        Kind::Written { .. } => addressless(&manifest),
        _ => Ok(()),
    };
    let parsed = written.and_then(|()| {
        if installed {
            proxy::Hosts::installed(hosts).map(drop)
        } else {
            proxy::Hosts::parse(hosts).map(drop)
        }
    });
    if let Err(why) = parsed {
        return Err((Ok(Box::new(manifest)), why));
    }
    let code = &spec.code;
    let (scripts, skill, mark) = match scripts(code, &manifest)
        .and_then(|s| Ok((s, skills(code, &manifest)?, mark(code, &manifest)?)))
    {
        Ok(read) => read,
        Err(why) => return Err((Ok(Box::new(manifest)), why)),
    };
    let signed = manifest
        .sign_in
        .as_ref()
        .map(|decl| Arc::new(source::Signed::new(decl)));
    let relay = match (&manifest.sign_in, &signed) {
        (Some(decl), Some(signed)) => match relay(decl, signed, kind) {
            Ok(relay) => Some(Arc::new(relay)),
            Err(why) => return Err((Ok(Box::new(manifest)), why)),
        },
        _ => None,
    };
    spec.relay = relay;
    let gate: Arc<dyn Fn(bool) -> Gate + Send + Sync> = Arc::new(gate);
    let sidecars = (!manifest.sidecars.is_empty())
        .then(|| sidecar::sandboxed(&manifest, &spec, gate.clone(), Ceiling::SIDECAR))
        .transpose();
    let sidecars = match sidecars {
        Ok(sidecars) => sidecars,
        Err(why) => return Err((Ok(Box::new(manifest)), why)),
    };
    if let Err(why) = gate(spec.network()) {
        return Err((Ok(Box::new(manifest)), why));
    }
    let children = child::Children::new(
        &manifest,
        &spec,
        gate.clone(),
        child::CHILD,
        child::CHILDREN,
    );
    if children.is_some() {
        match process::made(&spec.home.join(child::ROOM)) {
            Ok(room) => spec.read.push(room),
            Err(why) => return Err((Ok(Box::new(manifest)), why)),
        }
    }
    let process = Process::gated(spec, gate);
    if let Some(sidecars) = &sidecars {
        sidecars.follow(&process);
    }
    if let Some(children) = &children {
        children.follow(&process);
    }
    if let Some(signed) = &signed {
        let _ = signed.process.set(process.clone());
    }
    let (greets, desks, records) = (signed.clone(), asks.desks.clone(), asks.records);
    process.greet(move || {
        let mut hello = greets.as_ref().map(|s| s.hello()).unwrap_or_default();
        hello.insert("desks".into(), desks().into());
        hello.insert("records".into(), records.into());
        hello
    });
    let live = |(facts, _): &(&Facts, ProviderId)| {
        (facts.reads.iter()).any(|&(_, _, span)| span == Span::Live)
    };
    let owns = Arc::new(source::Owns::new(&manifest).told(&process.teller()));
    Ok(Hosted {
        streams: sources
            .iter()
            .any(live)
            .then(|| stream::Streams::new(process.clone(), &manifest.id, owns.clone())),
        process,
        manifest,
        nodes: Arc::default(),
        busy: Arc::default(),
        sources,
        signed,
        owns,
        asks: asks.clone(),
        scripts,
        skill,
        mark,
        sidecars,
    })
}

/// The [`Spec`] `manifest`'s `[process]` runs under from `code` by `kind`'s
/// rules, `program` its `run[0]` resolved, `state` the state dir its lock's
/// environment is under and `home` its home: its argv (a
/// `[process] python` row's on `python`, with its lock inside `code`; a
/// `[process.bun]` row's on Taji's Bun, [`Bun::taji`], with a written one's
/// `bun.lock` inside `code` when its write stored one), its
/// call timeout and hosts, a written plugin's [`Ceiling::WRITTEN`], and a
/// written source's `SSL_CERT_FILE`, the certifi bundle in its environment.
/// No relay: [`load`] adds a `[sign_in]` row's. Its lay resolves names by
/// [`proxy::system`]; [`load`] puts its caller's resolver in its place.
///
/// # Errors
/// No `[process]` table, `code` not resolved, its lock refused (`lock`),
/// `python`'s `Err` for a `[process] python` row, or no Bun for a `[process.bun]` row.
pub fn spec(
    code: &Path,
    program: &Path,
    manifest: &Manifest,
    python: &Result<Runtime, String>,
    kind: Kind,
    state: &Path,
    home: PathBuf,
) -> Result<Spec, String> {
    let decl = (manifest.process.as_ref())
        .ok_or_else(|| format!("{}'s taji-plugin.toml has no [process] table", manifest.id))?;
    let code = process::real(code).map_err(|e| format!("{}: {e}", code.display()))?;
    let (argv, python, bun) = match (&decl.python, &decl.bun) {
        (Some(declared), _) => {
            let lock = lock(&code, manifest, declared, kind)?;
            let rt = python.clone()?;
            (rt.argv(&program.to_string_lossy()), Some((rt, lock)), None)
        }
        (None, Some(_)) => {
            let mut bun = Bun::taji()?;
            if matches!(kind, Kind::Written { .. }) && code.join(WRITTEN_BUN_LOCK).is_file() {
                bun.lock = Some(inside(&code, WRITTEN_BUN_LOCK, "its lock")?);
            }
            (bun.argv(program), None, Some(bun))
        }
        (None, None) => (vec![program.to_string_lossy().into_owned()], None, None),
    };
    let mut spec = Spec {
        id: manifest.id.clone(),
        argv: argv
            .into_iter()
            .chain(decl.run[1..].iter().cloned())
            .collect(),
        code,
        home,
        state: state.to_path_buf(),
        call_timeout: Duration::from_secs(decl.call_timeout_s),
        hosts: manifest.grants.net.hosts.clone(),
        installed: kind.installed(),
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python,
        bun,
        ceiling: matches!(kind, Kind::Written { .. }).then_some(Ceiling::WRITTEN),
        resolve: proxy::system,
    };
    // P5: macOS's roots file lacks roots its trust store has; certifi's bundle holds them, on every OS.
    if let (Kind::Written { .. }, true, Some((rt, Some(lock)))) =
        (kind, manifest.reaches(), &spec.python)
    {
        let bytes = std::fs::read(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
        let state_dir = process::real(state).map_err(|e| format!("{}: {e}", state.display()))?;
        let bundle = python::site(rt, &bytes, &state_dir)
            .join("certifi")
            .join("cacert.pem");
        let bundle = bundle.to_string_lossy().into_owned();
        spec.env.push(("SSL_CERT_FILE".into(), bundle));
    }
    Ok(spec)
}

/// The lock a `[process.python]` row of `manifest` runs with, inside `code`: a
/// written plugin's `requirements.lock`, which its write resolved from its
/// [`python::packages`], none when those are none; any other's own `lock`.
///
/// # Errors
/// `packages` declared by a plugin not written here; a written one's lock
/// absent where it has packages; a lock outside `code`.
fn lock(
    code: &Path,
    manifest: &Manifest,
    declared: &taji_plugin::PythonDecl,
    kind: Kind,
) -> Result<Option<PathBuf>, String> {
    let Kind::Written { version } = kind else {
        if !declared.packages.is_empty() {
            return Err("[process.python] `packages` is resolved only by a write on this machine: name this plugin's hashed requirements file in `lock` instead".into());
        }
        return (declared.lock.as_deref())
            .map(|lock| inside(code, lock, "[process] `python.lock`"))
            .transpose();
    };
    let packages = python::packages(manifest);
    if packages.is_empty() {
        return Ok(None);
    }
    if !code.join(WRITTEN_LOCK).is_file() {
        return Err(format!(
            "{}@{version} holds no {WRITTEN_LOCK} for its packages ({}): the write that stores a version resolves it",
            manifest.id,
            packages.join(", ")
        ));
    }
    inside(code, WRITTEN_LOCK, "its lock").map(Some)
}

/// The lock a written Python plugin's write resolves and stores with its version.
const WRITTEN_LOCK: &str = "requirements.lock";

/// The lock a written TypeScript plugin's write resolves from its `package.json`'s dependencies and stores with its version.
const WRITTEN_BUN_LOCK: &str = "bun.lock";

/// The relay `decl` lets its process send through, on `signed`'s login, by
/// `kind`'s rules: a written plugin's opens no websocket holding a marker.
fn relay(
    decl: &taji_plugin::SignInDecl,
    signed: &Arc<source::Signed>,
    kind: Kind,
) -> Result<relay::Relay, String> {
    let (held, refused) = (signed.clone(), signed.clone());
    Ok(relay::Relay {
        login: Arc::new(move || held.login()),
        hosts: if kind.installed() {
            proxy::Hosts::installed_sign_in(&decl.hosts)?
        } else {
            proxy::Hosts::sign_in(&decl.hosts)?
        },
        seal: (decl.seal.iter())
            .map(|s| (s.url.clone(), s.fields.clone()))
            .collect(),
        posts: decl.posts.clone(),
        token: decl.token.clone(),
        refused: Arc::new(move |id, why| {
            log::warn!("plugin login {id}: {why}");
            refused.refused(id, &why);
        }),
        ping: relay::PING,
        streams: !matches!(kind, Kind::Written { .. }),
    })
}

/// `run[0]` inside `code`, resolved ([`inside`]). On Windows a `run[0]` not
/// ending `.exe` is `<run[0]>.exe` when that file is there, as
/// `CreateProcessW` finds it, so one manifest serves every OS.
///
/// # Errors
/// `run[0]` outside `code`, or no file there.
pub fn program(code: &Path, run0: &str) -> Result<PathBuf, String> {
    packaged(code, run0, "[process] `run[0]`")
}

/// [`program`] for the `run[0]` its manifest names `named`.
///
/// # Errors
/// [`program`]'s, naming `named`.
pub(crate) fn packaged(code: &Path, run0: &str, named: &str) -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let exe = format!("{run0}.exe");
        let real = process::real(code).map_err(|e| format!("{}: {e}", code.display()))?;
        // A `run[0]` that climbs or is absolute is refused as the manifest wrote it.
        if relative(run0).is_ok()
            && !run0.to_ascii_lowercase().ends_with(".exe")
            && real.join(&exe).is_file()
        {
            return inside(code, &exe, named);
        }
    }
    inside(code, run0, named)
}

/// `raw` as a relative path that never climbs: the rule for every file a
/// package names, and for every entry its artifact unpacks.
///
/// # Errors
/// `raw` absolute, holding `..`, or naming no file.
pub fn relative(raw: &str) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for c in Path::new(raw).components() {
        match c {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => return Err(format!("`{raw}` climbs out with `..`")),
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("`{raw}` is absolute"));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(format!("`{raw}` names no file"));
    }
    Ok(out)
}

/// `rel` inside `code`, resolved: [`relative`], and never a link out.
pub(crate) fn inside(code: &Path, rel: &str, named: &str) -> Result<PathBuf, String> {
    let outside = || format!("{named} `{rel}` is outside its directory");
    let path = relative(rel).map_err(|_| outside())?;
    let code = process::real(code).map_err(|e| format!("{}: {e}", code.display()))?;
    let real = process::real(&code.join(path)).map_err(|e| format!("{named} `{rel}`: {e}"))?;
    if real.starts_with(&code) {
        Ok(real)
    } else {
        Err(outside())
    }
}

/// `m`'s `[[products]]` registered, as seating its sources does.
///
/// # Errors
/// [`DataProduct::register`]'s.
pub fn register_products(m: &Manifest) -> Result<(), String> {
    (m.products.iter()).try_for_each(|decl| source::product(m, decl).map(drop))
}

/// Each `[[kernel.indicators]]` row with `source`: its name, and its
/// script's text, read inside `code`.
///
/// # Errors
/// A file outside `code` or not read.
pub fn scripts(code: &Path, m: &Manifest) -> Result<Vec<(String, String)>, String> {
    let rows = (m.indicators.iter()).filter_map(|i| Some((i, i.source.as_deref()?)));
    rows.map(|(i, source)| {
        let named = format!("[[kernel.indicators]] {} `source`", i.name);
        let path = inside(code, source, &named)?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{named} `{source}`: {e}"))?;
        Ok((i.name.clone(), text))
    })
    .collect()
}

/// The bytes of `m`'s `mark` file, read inside `code`.
///
/// # Errors
/// A file outside `code` or not read.
pub fn mark(code: &Path, m: &Manifest) -> Result<Option<Vec<u8>>, String> {
    (m.mark.as_ref())
        .map(|decl| {
            let path = inside(code, &decl.file, "`mark`")?;
            std::fs::read(path).map_err(|e| format!("`mark` `{}`: {e}", decl.file))
        })
        .transpose()
}

/// Each `skill` path of `m` and its text, read inside `code`.
///
/// # Errors
/// A file outside `code` or not read, or files past
/// [`taji_plugin::SKILL_BYTES`] together.
pub fn skills(code: &Path, m: &Manifest) -> Result<Vec<(String, String)>, String> {
    let read = (m.skill.iter())
        .map(|rel| {
            let path = inside(code, rel, "`skill`")?;
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("`skill` `{rel}`: {e}"))?;
            Ok((rel.clone(), text))
        })
        .collect::<Result<Vec<_>, String>>()?;
    taji_plugin::skill_bytes(&m.id, read.iter().map(|(_, text)| text.len()).sum())?;
    Ok(read)
}

#[cfg(test)]
mod tests {
    use taji_plugin::MAX_LINE;

    use super::*;

    /// [`super::asked`]'s answer as the plugin reads its line: a written `ok` parsed back.
    fn asked(
        manifest: &Manifest,
        asks: &Asks,
        owns: &Arc<source::Owns>,
        reading: bool,
        kind: &str,
        body: &Value,
    ) -> Asked {
        let answer = super::asked(manifest, asks, owns, reading, kind, body);
        Box::pin(async move {
            answer.await.map(|ok| match ok {
                Answer::Value(ok) => ok,
                Answer::Written(ok) => serde_json::from_slice(&ok).expect("written JSON"),
            })
        })
    }

    /// A `record` is heard from a manifest reading `chains` alone, each of its chains an item.
    #[test]
    fn a_record_is_heard_only_from_a_manifest_reading_chains() {
        let manifest = |grants: &str| {
            Manifest::parse(&format!(
                "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [{grants}]\n"
            ))
        };
        let (chains, bars) = (manifest("\"chains\""), manifest("\"bars\""));
        let said = json!({ "chains": ["equity:SPY", "index:$SPX"] });
        let want: Vec<Subject> = ["equity:SPY", "index:$SPX"]
            .iter()
            .map(|c| c.parse().expect("an item"))
            .collect();
        assert!(
            matches!(heard(&chains, "record", &said), Ok(Heard::Said(Said::Record(c))) if c == want)
        );
        let dropped = |m: &Manifest, msg: Value| heard(m, "record", &msg).err().map(|d| d.0);
        assert_eq!(
            dropped(&bars, said),
            Some("a manifest that does not read `chains`")
        );
        assert_eq!(
            dropped(&chains, json!({ "chains": ["equity:"] })),
            Some("an item off its shape")
        );
        assert_eq!(
            dropped(&chains, json!({ "chains": vec!["equity:SPY"; 65] })),
            Some("past 64 chains")
        );
    }

    /// [`Asks`] answering nothing.
    fn idle() -> Asks {
        Asks {
            get: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
            stream: Arc::new(|_, _, _, _| {
                Err(Refusal::new(503, "starting", "nothing streams here"))
            }),
            scan: Arc::new(|_| {
                Box::pin(async { Err(Refusal::new(503, "starting", "nothing scans here")) })
            }),
            held: Arc::new(|_| {
                Box::pin(async { Err(Refusal::new(503, "starting", "nothing is held here")) })
            }),
            buy: Arc::new(|_| Box::pin(async { (503, String::new(), Vec::new()) })),
            document: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
            desks: Arc::new(Vec::new),
            records: false,
            orders: Arc::new(|_, _, _| {
                Box::pin(async { Err(Refusal::new(503, "starting", "nothing places here")) })
            }),
            order_feeds: Arc::new(|_, _, _| {
                Err(Refusal::new(503, "starting", "nothing feeds here"))
            }),
        }
    }

    /// A granted `get` answered 200 with a body of `len` bytes.
    fn replied(len: usize) -> Result<Value, Refusal> {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"bars\"]\n",
        );
        let get: Get = Arc::new(move |_, _| {
            Box::pin(async move {
                (
                    200,
                    "application/vnd.apache.arrow.stream".into(),
                    vec![0; len],
                )
            })
        });
        let body = json!({ "product": "bars", "query": "" });
        let asks = Asks { get, ..idle() };
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(asked(
                &manifest,
                &asks,
                &Arc::default(),
                false,
                "get",
                &body,
            ))
    }

    /// `query` asked by plugin `p`, which serves the source `p` and grants `bars`
    /// (`sourceless`: no source), and whether the kernel's door was reached.
    fn pinned(query: &str, sourceless: bool) -> Result<(), String> {
        let source = "\n[process]\nrun = [\"p\"]\n\n[[sources]]\nid = \"p\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n";
        let manifest = Manifest::parse(&format!(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n{}\n[grants]\nreads = [\"bars\"]\n",
            if sourceless { "" } else { source }
        ));
        let reached = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = reached.clone();
        let get: Get = Arc::new(move |_, _| {
            seen.store(true, std::sync::atomic::Ordering::Relaxed);
            Box::pin(async { (200, "text/plain".into(), Vec::new()) })
        });
        let body = json!({ "product": "bars", "query": query });
        let asks = Asks { get, ..idle() };
        let answer = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(asked(
                &manifest,
                &asks,
                &Arc::default(),
                false,
                "get",
                &body,
            ));
        let reached = reached.load(std::sync::atomic::Ordering::Relaxed);
        match answer {
            Ok(_) => {
                assert!(reached, "{query}");
                Ok(())
            }
            Err(r) => {
                assert!(!reached, "{query}: the door is never called");
                assert_eq!((r.status, r.error.as_str()), (403, "not_granted"));
                Err(r.reason)
            }
        }
    }

    /// A `get` with `rows: true` of a clamped page says so: the page's
    /// `cursor`, else the plugin takes it for the whole span.
    #[test]
    fn a_clamped_pages_rows_keep_its_cursor() {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"trades\"]\n",
        );
        let answered = |metadata: &[(&str, &str)]| {
            let metadata = metadata
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()));
            let schema = arrow::datatypes::Schema::empty()
                .with_metadata(metadata.collect::<std::collections::HashMap<_, _>>());
            let mut page = Vec::new();
            arrow::ipc::writer::StreamWriter::try_new(&mut page, &schema)
                .and_then(|mut writer| writer.finish())
                .unwrap();
            let get: Get = Arc::new(move |_, _| {
                let page = page.clone();
                Box::pin(async { (200, ARROW.into(), page) })
            });
            let asks = Asks { get, ..idle() };
            let body =
                json!({ "product": "trades", "query": "symbols=crypto:BTC/USD", "rows": true });
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(asked(
                    &manifest,
                    &asks,
                    &Arc::default(),
                    false,
                    "get",
                    &body,
                ))
                .expect("granted")
        };
        assert_eq!(answered(&[("cursor", "c1")])["cursor"], "c1");
        assert_eq!(answered(&[]).get("cursor"), None);
    }

    /// A `get` with `rows: true` is written once from its Arrow: its line is the line its rows
    /// read as values make, byte for byte; and a written answer's size is measured as a value's.
    #[test]
    fn a_rows_get_is_written_as_its_values_line() {
        use arrow::array::{ArrayRef, Decimal128Array, Int64Array, StringArray};
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"depth\"]\n",
        );
        let price = Decimal128Array::from(vec![Some(10_001_234_500_000_000), None])
            .with_precision_and_scale(38, 10)
            .unwrap();
        let columns: Vec<(&str, ArrayRef)> = vec![
            (
                "ts_init",
                Arc::new(Int64Array::from(vec![Some(1), Some(2)])),
            ),
            (
                "side",
                Arc::new(StringArray::from(vec![Some("bid"), Some("a\"sk")])),
            ),
            ("price", Arc::new(price)),
        ];
        let schema = arrow::datatypes::Schema::new(
            (columns.iter())
                .map(|(name, a)| arrow::datatypes::Field::new(*name, a.data_type().clone(), true))
                .collect::<Vec<_>>(),
        )
        .with_metadata(
            [
                ("cursor", "c1"),
                ("provider", r#"{"crypto:BTC/USD":"coinbase"}"#),
                ("scope", r#"{"levels":null,"venues":null}"#),
                ("spot", r#"{"crypto:BTC/USD":"1000"}"#),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<HashMap<_, _>>(),
        );
        let schema = Arc::new(schema);
        let batch = arrow::record_batch::RecordBatch::try_new(
            schema.clone(),
            columns.into_iter().map(|(_, a)| a).collect(),
        )
        .unwrap();
        let mut page = Vec::new();
        let mut writer = arrow::ipc::writer::StreamWriter::try_new(&mut page, &schema).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
        let reply = page.clone();
        let get: Get = Arc::new(move |_, _| {
            let page = reply.clone();
            Box::pin(async { (200, ARROW.into(), page) })
        });
        let asks = Asks { get, ..idle() };
        let at = 1_700_000_000;
        let body = json!({ "product": "depth", "query": format!("symbols=crypto:BTC/USD&at={at}"), "rows": true });
        let answer = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(super::asked(
                &manifest,
                &asks,
                &Arc::default(),
                false,
                "get",
                &body,
            ));
        assert!(matches!(answer, Ok(Answer::Written(_))));
        assert_eq!(
            process::line(7, answer),
            process::answered(7, rows_answer(&page, Some(at)))
        );
        for len in [MAX_LINE - 40, MAX_LINE - 25, MAX_LINE - 24, MAX_LINE] {
            let ok = Value::String("x".repeat(len));
            assert_eq!(
                process::fits(&ok, 0),
                process::fits_written(ok.to_string().len()),
                "{len}"
            );
        }
    }

    /// A `document` ask from a plugin whose `[grants] desks` does not name
    /// `documents` is `403 not_granted`, and one off its shape `400 bad_ask`,
    /// neither reaching the kernel; a granted one is answered as the kernel
    /// answers it, its refusal included.
    #[test]
    fn a_document_read_without_the_grant_is_refused() {
        let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = reached.clone();
        let asks = Asks {
            document: Arc::new(move |desk, name| {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async move {
                    if name == "gone.md" {
                        let body = json!({ "error": "not_found", "reason": "no gone.md" });
                        return (
                            404,
                            "application/json".into(),
                            body.to_string().into_bytes(),
                        );
                    }
                    let body = json!({ "name": name, "sha256": desk, "bytes_b64": "QUJD" });
                    (
                        200,
                        "application/json".into(),
                        body.to_string().into_bytes(),
                    )
                })
            }),
            ..idle()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let read = |grants: &str, body: Value| {
            let manifest = Manifest::parse(&format!(
                "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\n{grants}\n"
            ));
            runtime.block_on(asked(
                &manifest,
                &asks,
                &Arc::default(),
                false,
                "document",
                &body,
            ))
        };
        let reached = || reached.load(std::sync::atomic::Ordering::SeqCst);
        let plan = json!({ "desk": "D1", "name": "plan.md" });
        let granted = "desks = [\"documents\"]";
        let refused = read("reads = [\"bars\"]", plan.clone()).expect_err("no grant");
        assert_eq!(
            (refused.status, refused.error.as_str()),
            (403, "not_granted")
        );
        for body in [
            json!({ "desk": "D1" }),
            json!({ "desk": "D1", "name": 7 }),
            json!({ "desk": "D1", "name": "plan.md", "path": "x" }),
        ] {
            let refused = read(granted, body.clone()).expect_err("off its shape");
            assert_eq!(
                (refused.status, refused.error.as_str()),
                (400, "bad_ask"),
                "{body}"
            );
        }
        assert_eq!(reached(), 0, "a refused document ask reached the kernel");
        assert_eq!(
            read(granted, plan).expect("granted"),
            json!({ "name": "plan.md", "sha256": "D1", "bytes_b64": "QUJD" })
        );
        let gone = read(granted, json!({ "desk": "D1", "name": "gone.md" })).expect_err("gone");
        assert_eq!((gone.status, gone.error.as_str()), (404, "not_found"));
        assert_eq!(reached(), 2);
    }

    /// A plugin granted `chains` alone: its `held` of `bars` or `series` is
    /// `403 not_granted` and of `quotes` `400 bad_ask`, neither reaching the
    /// kernel; its `held` of `chains` pinning nothing reaches it.
    #[test]
    fn held_of_an_ungranted_product_is_refused() {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"chains\"]\n",
        );
        let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = reached.clone();
        let asks = Asks {
            held: Arc::new(move |body| {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async move { Ok(json!({ "rows": [], "asked": body })) })
            }),
            ..idle()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let held = |body: Value| {
            let answer = asked(&manifest, &asks, &Arc::default(), false, "held", &body);
            runtime.block_on(answer)
        };
        let reached = || reached.load(std::sync::atomic::Ordering::SeqCst);
        for (product, refusal) in [
            ("bars", (403, "not_granted")),
            ("series", (403, "not_granted")),
            ("quotes", (400, "bad_ask")),
        ] {
            let refused = held(json!({ "product": product })).expect_err(product);
            assert_eq!((refused.status, refused.error.as_str()), refusal);
        }
        assert_eq!(reached(), 0, "an ungranted held reached the kernel");
        let chains = json!({ "product": "chains", "symbols": ["equity:SPY"] });
        assert_eq!(
            held(chains.clone()).expect("granted"),
            json!({ "rows": [], "asked": chains })
        );
        assert_eq!(reached(), 1);
    }

    /// P4: a sum reads what its text names, so a plugin's `get` of one is
    /// refused before the kernel's door, `calc` and the products it names
    /// granted or not.
    #[test]
    fn a_sum_is_no_process_plugins_word() {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"bars\", \"calc\"]\n",
        );
        let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = reached.clone();
        let get: Get = Arc::new(move |_, _| {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { (200, "text/plain".into(), Vec::new()) })
        });
        let asks = Asks { get, ..idle() };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let ask = |product: &str, query: &str| {
            let body = json!({ "product": product, "query": query });
            let answer = asked(&manifest, &asks, &Arc::default(), false, "get", &body);
            runtime.block_on(answer)
        };
        for (product, query) in [
            ("bars", "symbols=equity:SPY&calc=x%3Dquotes.last"),
            ("bars", "symbols=equity:SPY&calc=x%3Dclose*2"),
            ("calc", "calc=x%3Dpositions%5Ba%3Db%5D.qty"),
            ("calc", ""),
        ] {
            let refused = ask(product, query).expect_err(query);
            assert_eq!(
                (refused.status, &*refused.error, &*refused.reason),
                (400, "bad_ask", "calc is not a plugin's word"),
                "{product}?{query}"
            );
        }
        let reached = || reached.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(reached(), 0, "the door is never called");
        ask("bars", "symbols=equity:SPY").expect("granted");
        assert_eq!(reached(), 1);
    }

    /// Data5 at run time: a plugin whose every grant a need names (as the
    /// kernel admits it) asking `get` for a product outside its needs is
    /// refused 403 `not_granted`, the kernel's door never reached.
    #[test]
    fn a_read_outside_a_plugins_needs_is_refused() {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"p\"]\n\n[grants]\nreads = [\"bars\"]\n\n[[sources]]\nid = \"p\"\nreads = [{ class = \"equity\", product = \"p.levels\", span = \"history\" }]\n\n[[products]]\nname = \"levels\"\ndescription = \"Levels.\"\nshape = \"values\"\nneeds = [{ product = \"bars\", span = \"history\" }]\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }]\n",
        );
        let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = reached.clone();
        let get: Get = Arc::new(move |_, _| {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { (200, "text/plain".into(), Vec::new()) })
        });
        let asks = Asks { get, ..idle() };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let get = |product: &str| {
            let body = json!({ "product": product, "query": "symbols=equity:SPY" });
            runtime.block_on(asked(
                &manifest,
                &asks,
                &Arc::default(),
                false,
                "get",
                &body,
            ))
        };
        let reached = || reached.load(std::sync::atomic::Ordering::SeqCst);
        let refused = get("chains").expect_err("outside its needs");
        assert_eq!(
            (refused.status, refused.error.as_str()),
            (403, "not_granted")
        );
        assert_eq!(reached(), 0, "the door is never called");
        get("bars").expect("needed and granted");
        assert_eq!(reached(), 1);
    }

    /// The package `<code>/taji-plugin.toml`, version `2.1.0`, pushing its
    /// product `p` live, loaded as `kind`.
    fn loaded(code: &Path, state: &Path, kind: Kind) -> Hosted {
        let id = "host-written";
        std::fs::write(
            code.join("taji-plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"W\"\nversion = \"2.1.0\"\n\n[process]\nrun = [\"bin\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"values\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"v\", type = \"float\" }}]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"{id}.p\", span = \"live\", delay_s = 0 }}]\n"
            ),
        )
        .unwrap();
        std::fs::write(code.join("bin"), "").unwrap();
        let asks = idle();
        load(
            code,
            state,
            &Err(String::new()),
            &asks,
            kind,
            proxy::system,
            |_| Ok(Backend::Unsandboxed),
        )
        .map_err(|(_, why)| why)
        .expect("loaded")
    }

    /// A written plugin's pushed row carries the kernel's version, not its manifest's.
    #[test]
    fn a_written_plugins_pushed_row_reads_its_kernel_version() {
        use arrow::array::AsArray;
        use taji_plugin::vendor::TickEvent;
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let version = |kind| {
            let hosted = loaded(code.path(), state.path(), kind);
            let product = DataProduct::of_wire("host-written.p").unwrap();
            let pushed = source::Pushed::new(
                hosted.owns.of(product).unwrap(),
                "host-written",
                &Cx::new("host-written", taji_plugin::Post::new(|_| {})),
                hosted.sources[0].1,
                &source::tests::toy_ticks(product),
            );
            let events = pushed
                .events(&json!([{ "ts_utc": 60, "v": 1.0 }]), 0)
                .unwrap();
            let [TickEvent::Batch(batch)] = &events[..] else {
                panic!("one frame");
            };
            let column = batch.column_by_name("version").unwrap().as_string::<i32>();
            column.value(0).to_string()
        };
        assert_eq!(version(Kind::Written { version: 3 }), "3");
        assert_eq!(version(Kind::Installed), "2.1.0");
    }

    /// The version the hub rereads a source's rows at is its package's, a
    /// written one's the kernel's; one shipped with this build states none.
    #[test]
    fn a_sources_facts_state_its_plugins_version_unless_it_is_bundled() {
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (kind, version) in [
            (Kind::Dev, Some("2.1.0")),
            (Kind::Installed, Some("2.1.0")),
            (Kind::Written { version: 3 }, Some("3")),
            (Kind::Bundled, None),
        ] {
            let hosted = loaded(code.path(), state.path(), kind);
            assert_eq!(hosted.sources[0].0.version, version, "{kind:?}");
        }
    }

    /// A keyed source declaring `net` in `net.hosts` and `signed` in
    /// `[sign_in] hosts`, loaded as `kind`: its refusal, if any.
    fn reaching(kind: Kind, net: &str, signed: &str) -> Result<(), String> {
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(
            code.path().join("taji-plugin.toml"),
            format!(
                "id = \"host-reaching\"\nname = \"R\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"bin\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}]\n\n[[sources]]\nid = \"host-reaching\"\nreads = [{{ class = \"index\", product = \"host-reaching.p\", span = \"history\" }}]\n\n[grants.net]\nhosts = [\"{net}\"]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"{signed}\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(code.path().join("bin"), "").unwrap();
        let asks = idle();
        load(
            code.path(),
            state.path(),
            &Err(String::new()),
            &asks,
            kind,
            proxy::system,
            |_| Ok(Backend::Unsandboxed),
        )
        .map(drop)
        .map_err(|(_, why)| why)
    }

    /// Decision 14's refusal of `d`, an address in `table`.
    fn addressed(table: &str, d: &str) -> Result<(), String> {
        Err(format!(
            "{table} in taji-plugin.toml: \"{d}\" is an address: a plugin written on this machine names each host it reaches by its DNS name, as \"api.example.com\""
        ))
    }

    const NET: &str = "net.hosts under [grants]";

    /// Decision 14: the stand-in vendor a debug kernel's test reaches is a
    /// loopback `ip:port`; any other address stays refused (the manifest
    /// itself refuses one in `[sign_in] hosts`).
    #[cfg(debug_assertions)]
    #[test]
    fn a_debug_build_admits_a_loopback_literal_alone_in_written_hosts() {
        let written = Kind::Written { version: 1 };
        for (net, signed) in [
            ("127.0.0.1:9", "api.example.com"),
            ("[::1]:9", "api.example.com"),
            ("api.example.com", "127.0.0.1:9"),
        ] {
            assert_eq!(reaching(written, net, signed), Ok(()), "{net}, {signed}");
        }
        for (net, signed, table, d) in [
            ("10.0.0.7:80", "api.example.com", NET, "10.0.0.7:80"),
            ("8.8.8.8:443", "api.example.com", NET, "8.8.8.8:443"),
        ] {
            assert_eq!(reaching(written, net, signed), addressed(table, d));
        }
        assert!(
            reaching(Kind::Installed, "127.0.0.1:9", "api.example.com").is_err(),
            "an installed plugin's hosts keep its rules"
        );
    }

    /// Decision 14: a release kernel's written plugin names no address at all.
    #[cfg(not(debug_assertions))]
    #[test]
    fn a_release_build_refuses_every_literal_in_written_hosts() {
        let written = Kind::Written { version: 1 };
        for (net, signed, table, d) in [
            ("127.0.0.1:9", "api.example.com", NET, "127.0.0.1:9"),
            (
                "api.example.com",
                "127.0.0.1:9",
                "hosts under [sign_in]",
                "127.0.0.1:9",
            ),
            ("8.8.8.8:443", "api.example.com", NET, "8.8.8.8:443"),
        ] {
            assert_eq!(reaching(written, net, signed), addressed(table, d));
        }
        assert_eq!(
            reaching(written, "api.example.com", "auth.example.com"),
            Ok(())
        );
    }

    #[test]
    fn a_process_pins_only_its_own_source() {
        for query in [
            "symbols=equity:AAPL",
            "symbols=equity:AAPL&provider=p",
            "symbols=equity:AAPL&provider=",
            "provider",
        ] {
            assert_eq!(pinned(query, false), Ok(()), "{query}");
        }
        for query in [
            "symbols=equity:AAPL&provider=q",
            "provider=p-other",
            "provider=p&provider=q",
            "provider=q&symbols=equity:AAPL",
            "provider=p%2Dother",
        ] {
            assert_eq!(
                pinned(query, false),
                Err("p may pin only its own source".into()),
                "{query}"
            );
        }
        assert_eq!(
            pinned("provider=p", true),
            Err("p may pin only its own source".into()),
            "a plugin with no source has none to pin"
        );
        assert_eq!(pinned("symbols=equity:AAPL", true), Ok(()));
    }

    #[test]
    fn a_process_forces_no_vendor_fetch() {
        for key in ["refresh", "wait", "first"] {
            for query in [
                format!("symbols=equity:AAPL&{key}=1"),
                format!("{key}=true&provider=p"),
                format!("{key}=0"),
            ] {
                assert_eq!(
                    pinned(&query, false),
                    Err(format!("p may not ask {key}: the kernel paces its vendors")),
                    "{query}"
                );
            }
        }
        assert_eq!(pinned("symbols=equity:AAPL&refreshed=1", false), Ok(()));
    }

    /// Text shown under a plugin's id holds no line or paragraph separator,
    /// which breaks its line as a new line does, and no Arabic letter mark,
    /// the one bidi control past U+200E to U+2069: each is not shown.
    #[test]
    fn a_line_separator_paragraph_separator_or_alm_is_not_shown() {
        for text in [
            "a\u{2028}b",
            "a\u{2029}b",
            "a\u{061c}b",
            "a\nb",
            "a\u{202e}b",
        ] {
            assert!(!shown(text), "{text:?}");
        }
        assert!(shown("SPY flipped at 5 \u{00b7} \u{2212}0.4"));
    }

    /// A `get` of a stored product, `bars` or `chains`, reaches the kernel
    /// as a read of the store alone, `store_only=1`, so it fills no gap
    /// outside an open call (owner call 36); any other `store_only` is `403
    /// not_granted`, never reaching it. Another product's query is the
    /// plugin's own.
    #[test]
    fn a_process_get_of_a_stored_product_reads_the_store_alone() {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"bars\", \"chains\", \"quotes\"]\n",
        );
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = sent.clone();
        let get: Get = Arc::new(move |_, query| {
            seen.lock().unwrap().push(query);
            Box::pin(async { (200, "text/plain".into(), Vec::new()) })
        });
        let asks = Asks { get, ..idle() };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let ask = |product: &str, query: &str| {
            let body = json!({ "product": product, "query": query });
            sent.lock().unwrap().clear();
            let answer = runtime.block_on(asked(
                &manifest,
                &asks,
                &Arc::default(),
                false,
                "get",
                &body,
            ));
            (answer, sent.lock().unwrap().clone())
        };
        for product in ["bars", "chains"] {
            for (query, read) in [
                ("symbols=equity:SPY", "symbols=equity:SPY&store_only=1"),
                ("", "store_only=1"),
                (
                    "symbols=equity:SPY&store_only=1",
                    "symbols=equity:SPY&store_only=1",
                ),
            ] {
                let (answer, sent) = ask(product, query);
                assert!(answer.is_ok(), "{product}?{query}: {answer:?}");
                assert_eq!(sent, [read], "{product}?{query}");
            }
            for query in [
                "symbols=equity:SPY&store_only=0",
                "store_only=",
                "store_only=true",
                "store_only=1&store_only=0",
            ] {
                let (answer, sent) = ask(product, query);
                let refused = answer.expect_err(query);
                assert_eq!(
                    (
                        refused.status,
                        refused.error.as_str(),
                        refused.reason.as_str()
                    ),
                    (
                        403,
                        "not_granted",
                        "p reads stored data from the store alone (store_only=1): a fill is a buy, inside one of its verb calls"
                    ),
                    "{product}?{query}"
                );
                assert!(sent.is_empty(), "{product}?{query} reached the kernel");
            }
        }
        let (answer, sent) = ask("quotes", "symbols=equity:SPY");
        assert!(answer.is_ok(), "{answer:?}");
        assert_eq!(sent, ["symbols=equity:SPY"]);
    }

    /// While the kernel is reading one of the plugin's figures, its `get` of
    /// a stored product reaches the kernel as asked, so the hub fills what a
    /// free source holds (constraint P4).
    #[test]
    fn a_process_get_inside_a_read_of_its_figure_is_the_plugins_own() {
        let manifest = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n\n[grants]\nreads = [\"bars\", \"chains\"]\n",
        );
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = sent.clone();
        let get: Get = Arc::new(move |_, query| {
            seen.lock().unwrap().push(query);
            Box::pin(async { (200, "text/plain".into(), Vec::new()) })
        });
        let asks = Asks { get, ..idle() };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        for product in ["bars", "chains"] {
            let body = json!({ "product": product, "query": "symbols=equity:SPY" });
            let answer =
                runtime.block_on(asked(&manifest, &asks, &Arc::default(), true, "get", &body));
            assert!(answer.is_ok(), "{product}: {answer:?}");
        }
        assert_eq!(*sent.lock().unwrap(), ["symbols=equity:SPY"; 2]);
    }

    #[test]
    fn a_reply_over_the_line_is_refused_from_its_length() {
        let r = replied(MAX_LINE / 4 * 3).unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str()),
            (413, "too_large"),
            "{}",
            r.reason
        );
        let ok = replied(MAX_LINE / 4 * 3 - 300).unwrap();
        let line = json!({ "ask": u64::MAX, "ok": ok }).to_string();
        assert!(line.len() <= MAX_LINE, "{}", line.len());
    }

    #[test]
    fn skills_past_64_kib_are_refused_at_load() {
        let code = tempfile::tempdir().unwrap();
        std::fs::create_dir(code.path().join("refs")).unwrap();
        let half = "Levels are strikes.\n".repeat(1700);
        assert!(half.len() <= taji_plugin::SKILL_BYTES);
        std::fs::write(code.path().join("SKILL.md"), &half).unwrap();
        std::fs::write(code.path().join("refs/levels.md"), &half).unwrap();
        let m = Manifest::parse(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\nskill = [\"SKILL.md\", \"refs/levels.md\"]\n",
        );
        assert_eq!(
            skills(code.path(), &m),
            Err(format!(
                "p's skill files hold {} bytes; at most 65536 (64 KiB)",
                half.len() * 2
            ))
        );
        std::fs::write(code.path().join("refs/levels.md"), "Levels.\n").unwrap();
        assert_eq!(skills(code.path(), &m).map(|s| s.len()), Ok(2));
    }
}
