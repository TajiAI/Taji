//! The `taji-plugin/1` loop: the main thread reads the kernel's lines, one
//! thread writes the plugin's whole, and each verb, read and live sub runs on
//! its own thread.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::hub::{Batch, Gap, Platform, Query, Streamable};
use crate::manifest::{Manifest, Registered};
use crate::{Ask, Call, Ended, Item, Refusal, Row, Words};

const PROTOCOL: &str = "taji-plugin/1";
/// The longest line either side may send.
const MAX_LINE: usize = 16 << 20;
/// The asks that may wait on the kernel at once.
const MAX_ASKS: usize = 8;

type VerbFn = dyn Fn(&Cx, Call) -> Result<Value, Refusal> + Send + Sync;
type NodeFn = dyn Fn() -> Option<Value> + Send + Sync;
type HistoryFn<R> = dyn Fn(&Cx, &Ask<R>) -> Result<Vec<R>, Refusal> + Send + Sync;
type LiveFn<R> = dyn Fn(&Cx, &Sub<R>) -> Result<(), Refusal> + Send + Sync;

/// What a plugin serves: its verbs, nodes and products, registered in `serve`'s `build`.
pub struct Plugin {
    verbs: HashMap<String, Arc<VerbFn>>,
    nodes: Vec<(String, Box<NodeFn>)>,
    products: Vec<Box<dyn Served>>,
}

impl Plugin {
    /// Answers the `[[kernel.verbs]]` row `route` with `f`.
    pub fn verb(
        &mut self,
        route: &str,
        f: impl Fn(&Cx, Call) -> Result<Value, Refusal> + Send + Sync + 'static,
    ) -> &mut Self {
        self.verbs.insert(route.into(), Arc::new(f));
        self
    }

    /// Reads the `[[kernel.nodes]]` row `path` with `f`, sent as a `set` whenever it moves.
    pub fn node(
        &mut self,
        path: &str,
        f: impl Fn() -> Option<Value> + Send + Sync + 'static,
    ) -> &mut Self {
        self.nodes.retain(|(p, _)| p != path);
        self.nodes.push((path.into(), Box::new(f)));
        self
    }

    /// The product `R` names, to serve its `history` and `live`.
    pub fn product<R: Row>(&mut self) -> &mut Product<R> {
        let i = match self.products.iter().position(|p| p.name() == R::NAME) {
            Some(i) => i,
            None => {
                self.products.push(Box::new(Product::<R> {
                    history: None,
                    live: None,
                }));
                self.products.len() - 1
            }
        };
        self.products[i]
            .as_any()
            .downcast_mut()
            .unwrap_or_else(|| panic!("two Row types name the product `{}`", R::NAME))
    }
}

/// One `[[products]]` row's handlers.
pub struct Product<R: Row> {
    history: Option<Arc<HistoryFn<R>>>,
    live: Option<Arc<LiveFn<R>>>,
}

impl<R: Row> Product<R> {
    /// Answers a `read`: rows in `[ask.from, ask.to)`, ascending.
    pub fn history(
        &mut self,
        f: impl Fn(&Cx, &Ask<R>) -> Result<Vec<R>, Refusal> + Send + Sync + 'static,
    ) -> &mut Self {
        self.history = Some(Arc::new(f));
        self
    }

    /// Runs on its own thread while the kernel holds the sub; returning ends it.
    pub fn live(
        &mut self,
        f: impl Fn(&Cx, &Sub<R>) -> Result<(), Refusal> + Send + Sync + 'static,
    ) -> &mut Self {
        self.live = Some(Arc::new(f));
        self
    }
}

/// A product with its row type erased.
trait Served: Send + Sync {
    fn name(&self) -> &'static str;
    fn spans(&self) -> (bool, bool);
    fn as_any(&mut self) -> &mut dyn Any;
    fn read(&self, cx: &Cx, body: &Value) -> Result<Value, Refusal>;
    fn live(&self, cx: &Cx, sub: Held, words: &Map<String, Value>) -> Result<(), Refusal>;
}

/// Shared state of one live sub: its held flag, the feeds opened inside it, and the
/// refusal the kernel last ended one with.
struct SubState {
    held: AtomicBool,
    feeds: Mutex<Vec<u64>>,
    feed_end: Mutex<Option<Refusal>>,
}

impl SubState {
    fn new() -> Self {
        Self {
            held: AtomicBool::new(true),
            feeds: Mutex::default(),
            feed_end: Mutex::default(),
        }
    }

    fn end(&self, hub: &Hub) {
        let ids = {
            let mut feeds = lock(&self.feeds);
            self.held.store(false, Ordering::SeqCst);
            std::mem::take(&mut *feeds)
        };
        for id in ids {
            hub.unsubscribe(id);
        }
    }
}

/// A sub before its words are parsed.
struct Held {
    id: u64,
    item: Item,
    state: Arc<SubState>,
    out: Sender<String>,
}

impl<R: Row> Served for Product<R> {
    fn name(&self) -> &'static str {
        R::NAME
    }

    fn spans(&self) -> (bool, bool) {
        (self.history.is_some(), self.live.is_some())
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }

    fn read(&self, cx: &Cx, body: &Value) -> Result<Value, Refusal> {
        let Some(history) = &self.history else {
            return Err(no_span(R::NAME, "history"));
        };
        let end = |field: &str| {
            body[field].as_i64().ok_or_else(|| {
                Refusal::new(
                    400,
                    "bad_ask",
                    format!("`{field}` is required, UTC seconds"),
                )
            })
        };
        let (from, to) = (end("from")?, end("to")?);
        if from >= to {
            return Err(Refusal::new(
                400,
                "bad_ask",
                format!("`from` {from} is not before `to` {to}"),
            ));
        }
        let ask = Ask::<R> {
            item: Item {
                class: text(&body["class"]),
                asked: text(&body["asked"]),
            },
            from,
            to,
            limit: body["limit"].as_u64(),
            words: R::Words::parse(&words_of(body, "words"))?,
        };
        Ok(json!({ "rows": history(cx, &ask)? }))
    }

    fn live(&self, cx: &Cx, sub: Held, words: &Map<String, Value>) -> Result<(), Refusal> {
        let Some(live) = &self.live else {
            return Err(no_span(R::NAME, "live"));
        };
        let sub = Sub::<R> {
            id: sub.id,
            item: sub.item,
            words: R::Words::parse(words)?,
            state: sub.state,
            out: sub.out,
        };
        live(cx, &sub)
    }
}

fn no_span(name: &str, span: &str) -> Refusal {
    Refusal::new(400, "bad_ask", format!("`{name}` registers no `{span}`"))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// A live sub of one item of a product, held while the kernel's set names it.
pub struct Sub<R: Row> {
    id: u64,
    item: Item,
    words: R::Words,
    state: Arc<SubState>,
    out: Sender<String>,
}

impl<R: Row> Sub<R> {
    /// The item streamed.
    pub fn item(&self) -> &Item {
        &self.item
    }

    /// The sub's words, parsed.
    pub fn words(&self) -> &R::Words {
        &self.words
    }

    /// Sends `row` to the kernel; `Err(Ended)` once the sub left the set.
    pub fn push(&self, row: R) -> Result<(), Ended> {
        if !self.state.held.load(Ordering::SeqCst) {
            return Err(Ended);
        }
        send(
            &self.out,
            &json!({ "push": { "sub": self.id, "rows": [row] } }),
        );
        Ok(())
    }

    /// Tells the kernel nothing publishes now for `reason`; the next push resumes.
    /// `Err(Ended)` once the sub left the set.
    pub fn shut(&self, reason: &str) -> Result<(), Ended> {
        if !self.state.held.load(Ordering::SeqCst) {
            return Err(Ended);
        }
        send(
            &self.out,
            &json!({ "shut": { "sub": self.id, "reason": reason } }),
        );
        Ok(())
    }
}

/// Shared ask/feed state between the reader thread and every call's [`Cx`].
struct Hub {
    out: Sender<String>,
    asks: Mutex<Asks>,
    freed: Condvar,
    feeds: Mutex<HashMap<u64, Sender<Value>>>,
}

#[derive(Default)]
struct Asks {
    next: u64,
    waiting: HashMap<u64, AskSlot>,
}

enum AskSlot {
    One(Sender<Value>),
    Stream {
        reply: Sender<Value>,
        feed_tx: Sender<Value>,
    },
}

#[derive(Deserialize)]
struct Rows<T> {
    rows: Vec<T>,
    knowable_utc: i64,
    knowable_ms: Option<i64>,
    symbol: Option<String>,
    spot: Option<rust_decimal::Decimal>,
    scope: Option<crate::hub::Scope>,
}

impl<T> Rows<T> {
    fn batch<P: Platform<Row = T>>(self, gap: Option<Gap>) -> Batch<P> {
        Batch {
            rows: self.rows,
            knowable_utc: self.knowable_utc,
            knowable_ms: self.knowable_ms.unwrap_or(self.knowable_utc * 1000),
            symbol: self.symbol,
            shut: None,
            gap,
            spot: self.spot,
            scope: self.scope,
        }
    }
}

/// A `depth` frame's `shut`: `symbol`'s book is gone for `reason`.
#[derive(Deserialize)]
struct Shut {
    knowable_utc: i64,
    knowable_ms: i64,
    shut: ShutBy,
}

#[derive(Deserialize)]
struct ShutBy {
    symbol: String,
    reason: String,
}

impl Hub {
    fn reserve(&self, slot: AskSlot) -> u64 {
        let mut asks = lock(&self.asks);
        while asks.waiting.len() >= MAX_ASKS {
            asks = self
                .freed
                .wait(asks)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let n = asks.next;
        asks.next += 1;
        asks.waiting.insert(n, slot);
        n
    }

    /// Hands the kernel's answer to ask `n` to its caller, freeing its place.
    fn answered(&self, n: u64, answer: Value) {
        let Some(slot) = lock(&self.asks).waiting.remove(&n) else {
            return;
        };
        self.freed.notify_one();
        match slot {
            AskSlot::One(tx) => {
                let _ = tx.send(answer);
            }
            AskSlot::Stream { reply, feed_tx } => {
                // Register before reading the next line so an immediate feed frame is not dropped.
                if let Some(feed) = answer.get("ok").and_then(|ok| ok["feed"].as_u64()) {
                    lock(&self.feeds).insert(feed, feed_tx);
                }
                let _ = reply.send(answer);
            }
        }
    }

    /// Routes one feed frame to its [`Feed`]; ignores unknown feeds.
    fn feed(&self, id: u64, msg: Value) {
        let is_end = msg.get("end").is_some();
        let tx = {
            let mut feeds = lock(&self.feeds);
            if is_end {
                feeds.remove(&id)
            } else {
                feeds.get(&id).cloned()
            }
        };
        if let Some(tx) = tx {
            let _ = tx.send(msg);
        }
    }

    /// Ends feed `id` locally and sends `unsubscribe` if it was still active.
    fn unsubscribe(&self, id: u64) {
        if lock(&self.feeds).remove(&id).is_some() {
            let n = {
                let mut asks = lock(&self.asks);
                let n = asks.next;
                asks.next += 1;
                n
            };
            send(
                &self.out,
                &json!({ "ask": n, "unsubscribe": { "feed": id } }),
            );
        }
    }
}

fn parse_refusal(v: &Value) -> Refusal {
    Refusal::deserialize(v).unwrap_or_else(|e| {
        Refusal::new(
            502,
            "bad_answer",
            format!("the kernel's refusal is off its shape: {e}"),
        )
    })
}

/// A call's view of the kernel: reads and streams of the hub.
pub struct Cx {
    hub: Arc<Hub>,
    sub: Option<Arc<SubState>>,
}

impl Cx {
    /// One read of the hub as JSON rows, blocking until the kernel answers.
    pub fn get<P: Platform>(&self, q: &Query<P>) -> Result<Batch<P>, Refusal> {
        q.check()?;
        let (tx, rx) = channel();
        let n = self.hub.reserve(AskSlot::One(tx));
        send(
            &self.hub.out,
            &json!({ "ask": n, "get": { "product": P::PRODUCT, "query": q.encoded(), "rows": true } }),
        );
        let answer = rx.recv().expect("the reader answers every ask it takes");
        if let Some(refusal) = answer.get("refusal") {
            return Err(parse_refusal(refusal));
        }
        let rows = Rows::<P::Row>::deserialize(&answer["ok"]).map_err(|e| {
            Refusal::new(
                502,
                "bad_answer",
                format!(
                    "the kernel's `{}` rows are off their shape: {e}",
                    P::PRODUCT
                ),
            )
        })?;
        Ok(rows.batch(None))
    }

    /// Opens a live stream of `P`, blocking until the kernel accepts or refuses.
    ///
    /// Only [`Streamable`] platforms compile (`bars` and `quotes` do not):
    /// ```compile_fail
    /// use taji_sdk::hub::Bars;
    /// use taji_sdk::{Cx, Query};
    /// fn nope(cx: &Cx) {
    ///     let _ = cx.stream(Query::<Bars>::of("index:$SPX"));
    /// }
    /// ```
    /// ```compile_fail
    /// use taji_sdk::hub::Quotes;
    /// use taji_sdk::Cx;
    /// fn nope(cx: &Cx) {
    ///     let _ = cx.stream(Quotes::of("equity:AAPL"));
    /// }
    /// ```
    ///
    /// and only [`Sampled`](crate::Sampled) ones take `every`; `trades` sends every row:
    /// ```compile_fail
    /// use taji_sdk::hub::Trades;
    /// let _ = Trades::of("equity:AAPL").every(std::time::Duration::from_secs(60));
    /// ```
    pub fn stream<P: Streamable>(&self, q: Query<P>) -> Result<Feed<P>, Refusal> {
        q.check()?;
        if self
            .sub
            .as_ref()
            .is_some_and(|s| !s.held.load(Ordering::SeqCst))
        {
            return Ok(Feed::closed(self.hub.clone()));
        }
        let (reply, reply_rx) = channel();
        let (feed_tx, feed_rx) = channel();
        let n = self.hub.reserve(AskSlot::Stream { reply, feed_tx });
        send(
            &self.hub.out,
            &json!({ "ask": n, "stream": { "product": P::PRODUCT, "query": q.encoded() } }),
        );
        let answer = reply_rx
            .recv()
            .expect("the reader answers every ask it takes");
        if let Some(refusal) = answer.get("refusal") {
            return Err(parse_refusal(refusal));
        }
        let feed = answer["ok"]["feed"].as_u64().ok_or_else(|| {
            Refusal::new(
                502,
                "bad_answer",
                "the kernel's stream answer has no `feed`",
            )
        })?;
        if let Some(sub) = &self.sub {
            let mut feeds = lock(&sub.feeds);
            if !sub.held.load(Ordering::SeqCst) {
                drop(feeds);
                self.hub.unsubscribe(feed);
                return Ok(Feed::closed(self.hub.clone()));
            }
            feeds.push(feed);
        }
        Ok(Feed {
            id: Some(feed),
            rx: feed_rx,
            gap: None,
            ended: None,
            done: false,
            sub: self.sub.clone(),
            hub: self.hub.clone(),
            product: PhantomData,
        })
    }
}

/// A live stream of `P` opened by [`Cx::stream`], yielding [`Batch`]es until the
/// kernel ends it, the enclosing `live` sub ends, or the feed is dropped.
pub struct Feed<P: Platform> {
    id: Option<u64>,
    rx: Receiver<Value>,
    gap: Option<Gap>,
    ended: Option<Refusal>,
    done: bool,
    sub: Option<Arc<SubState>>,
    hub: Arc<Hub>,
    product: PhantomData<fn() -> P>,
}

impl<P: Platform> Feed<P> {
    fn closed(hub: Arc<Hub>) -> Self {
        let (_, rx) = channel();
        Self {
            id: None,
            rx,
            gap: None,
            ended: None,
            done: true,
            sub: None,
            hub,
            product: PhantomData,
        }
    }

    /// The kernel's `end` refusal once the feed stops; `None` while open or when
    /// the plugin or its sub ended it.
    pub fn ended(&self) -> Option<&Refusal> {
        self.ended.as_ref()
    }
}

impl<P: Platform> Iterator for Feed<P> {
    type Item = Batch<P>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        loop {
            if self
                .sub
                .as_ref()
                .is_some_and(|s| !s.held.load(Ordering::SeqCst))
            {
                self.done = true;
                return None;
            }
            let Ok(msg) = self.rx.recv() else {
                self.done = true;
                return None;
            };
            if self
                .sub
                .as_ref()
                .is_some_and(|s| !s.held.load(Ordering::SeqCst))
            {
                self.done = true;
                return None;
            }
            if let Some(end) = msg.get("end") {
                let end = parse_refusal(end);
                if let Some(sub) = &self.sub {
                    *lock(&sub.feed_end) = Some(end.clone());
                }
                self.ended = Some(end);
                self.done = true;
                return None;
            }
            if let Some(gap) = msg.get("gap") {
                if let Ok(g) = Gap::deserialize(gap) {
                    match &mut self.gap {
                        Some(existing) => existing.to_seq = g.to_seq,
                        None => self.gap = Some(g),
                    }
                }
                continue;
            }
            if msg.get("shut").is_some()
                && let Ok(s) = Shut::deserialize(&msg)
            {
                return Some(Batch {
                    rows: Vec::new(),
                    knowable_utc: s.knowable_utc,
                    knowable_ms: s.knowable_ms,
                    symbol: Some(s.shut.symbol),
                    shut: Some(s.shut.reason),
                    gap: self.gap.take(),
                    spot: None,
                    scope: None,
                });
            }
            match Rows::<P::Row>::deserialize(&msg) {
                Ok(rows) => return Some(rows.batch(self.gap.take())),
                Err(e) => {
                    self.ended = Some(Refusal::new(
                        502,
                        "bad_answer",
                        format!(
                            "the kernel's `{}` feed frame is off its shape: {e}",
                            P::PRODUCT
                        ),
                    ));
                    self.done = true;
                    if let Some(id) = self.id {
                        self.hub.unsubscribe(id);
                    }
                    return None;
                }
            }
        }
    }
}

impl<P: Platform> Drop for Feed<P> {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.hub.unsubscribe(id);
            if let Some(sub) = &self.sub {
                lock(&sub.feeds).retain(|&f| f != id);
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(out: &Sender<String>, msg: &Value) {
    let _ = out.send(format!("{msg}\n"));
}

/// Speaks `taji-plugin/1` on stdio until the kernel closes stdin, then exits 0; exits 1,
/// saying why on stderr, when what `build` registers disagrees with `manifest`.
pub fn serve(manifest: &str, build: impl FnOnce(&mut Plugin)) -> ! {
    let protocol = protocol_out();
    let manifest = Manifest::parse(manifest).unwrap_or_else(|why| quit(&why));
    let mut plugin = Plugin {
        verbs: HashMap::new(),
        nodes: Vec::new(),
        products: Vec::new(),
    };
    build(&mut plugin);
    let registered = Registered {
        verbs: plugin.verbs.keys().map(String::as_str).collect(),
        nodes: plugin.nodes.iter().map(|(p, _)| p.as_str()).collect(),
        products: plugin
            .products
            .iter()
            .map(|p| {
                let (history, live) = p.spans();
                (p.name(), history, live)
            })
            .collect(),
    };
    if let Err(why) = manifest.agrees(&registered) {
        quit(&why);
    }
    let out = writer(protocol);
    let hub = Arc::new(Hub {
        out: out.clone(),
        asks: Mutex::default(),
        freed: Condvar::new(),
        feeds: Mutex::default(),
    });
    let rt = Arc::new(Runtime {
        products: plugin
            .products
            .into_iter()
            .map(|p| (format!("{}.{}", manifest.id, p.name()), p))
            .collect(),
        verbs: plugin.verbs,
        nodes: plugin.nodes,
        sent: Mutex::default(),
        subs: Mutex::default(),
        cx: Cx {
            hub: hub.clone(),
            sub: None,
        },
        hub,
        out,
    });
    rt.send(&json!({ "hello": PROTOCOL, "id": manifest.id, "version": manifest.version }));
    run(&rt);
    std::process::exit(0)
}

fn quit(why: &str) -> ! {
    eprintln!("taji-sdk: {why}");
    std::process::exit(1)
}

/// The stream the protocol is written to: the process's stdout, with fd 1
/// (unix) or the standard output handle (Windows) then pointed at stderr.
#[cfg(unix)]
fn protocol_out() -> std::fs::File {
    use std::os::fd::FromRawFd;
    // SAFETY: dup(2) and dup2(2) on the process's own standard fds, before
    // `serve` starts a thread; the duplicate is owned by the returned File alone.
    unsafe {
        let fd = libc::dup(1);
        assert!(fd >= 0, "dup stdout: {}", std::io::Error::last_os_error());
        assert!(
            libc::dup2(2, 1) >= 0,
            "point stdout at stderr: {}",
            std::io::Error::last_os_error()
        );
        std::fs::File::from_raw_fd(fd)
    }
}

#[cfg(windows)]
fn protocol_out() -> std::fs::File {
    use std::ffi::c_void;
    use std::os::windows::io::FromRawHandle;

    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetStdHandle(which: u32, to: *mut c_void) -> i32;
    }
    // SAFETY: the process's own standard handles, before `serve` starts a
    // thread; the stdout handle is owned by the returned File alone once
    // `SetStdHandle` has pointed the process's stdout elsewhere, where Rust's
    // `println!` reads it afresh on every write.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        assert!(
            !out.is_null() && out != std::ptr::without_provenance_mut(usize::MAX),
            "no stdout to speak the protocol on"
        );
        assert!(
            SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE)) != 0,
            "point stdout at stderr: {}",
            std::io::Error::last_os_error()
        );
        std::fs::File::from_raw_handle(out)
    }
}

/// A thread writing each line whole: concurrent answers never interleave.
fn writer(mut to: impl Write + Send + 'static) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        for line in rx {
            if to
                .write_all(line.as_bytes())
                .and_then(|()| to.flush())
                .is_err()
            {
                return;
            }
        }
    });
    tx
}

struct Runtime {
    verbs: HashMap<String, Arc<VerbFn>>,
    nodes: Vec<(String, Box<NodeFn>)>,
    /// Keyed by `<plugin id>.<name>`, as a read or a sub names it.
    products: HashMap<String, Box<dyn Served>>,
    /// What each node was last sent as; absent, never sent.
    sent: Mutex<HashMap<String, Value>>,
    /// Each sub held, and the state its `Sub` and feeds share.
    subs: Mutex<HashMap<u64, Arc<SubState>>>,
    cx: Cx,
    hub: Arc<Hub>,
    out: Sender<String>,
}

impl Runtime {
    fn send(&self, msg: &Value) {
        send(&self.out, msg);
    }

    fn answer(&self, id: u64, answer: Result<Value, Refusal>) {
        self.send(&match answer {
            Ok(ok) => json!({ "id": id, "ok": ok }),
            Err(r) => json!({ "id": id, "refusal": r }),
        });
    }

    /// `{set}` for each node whose value moved since it was last sent.
    fn moved(&self) {
        let mut sent = lock(&self.sent);
        for (path, read) in &self.nodes {
            let Some(value) = read() else { continue };
            if sent.get(path) != Some(&value) {
                self.send(&json!({ "set": { "node": path, "value": value } }));
                sent.insert(path.clone(), value);
            }
        }
    }

    fn verb(&self, id: u64, verb: &Value) {
        let route = verb["route"].as_str().unwrap_or_default();
        let answer = match self.verbs.get(route) {
            None => Err(Refusal::new(
                404,
                "no_verb",
                format!("no [[kernel.verbs]] declares `{route}`"),
            )),
            Some(f) => f(
                &self.cx,
                Call {
                    args: words_of(verb, "args"),
                    bindings: words_of(verb, "bindings"),
                },
            ),
        };
        self.answer(id, answer);
        self.moved();
    }

    fn read(&self, id: u64, body: &Value) {
        let product = body["product"].as_str().unwrap_or_default();
        let answer = match self.products.get(product) {
            None => Err(Refusal::new(
                400,
                "bad_ask",
                format!("this plugin serves no product `{product}`"),
            )),
            Some(p) => p.read(&self.cx, body),
        };
        self.answer(id, answer);
    }

    /// Holds exactly the subs of `body`: ends those it no longer names, starts the new.
    fn subscribe(self: &Arc<Self>, id: u64, body: &Value) {
        let set = body["subs"].as_array().cloned().unwrap_or_default();
        let named: HashSet<u64> = set.iter().filter_map(|s| s["sub"].as_u64()).collect();
        let mut held = lock(&self.subs);
        held.retain(|sub, state| {
            let keep = named.contains(sub);
            if !keep {
                state.end(&self.hub);
            }
            keep
        });
        self.answer(id, Ok(json!({})));
        for s in set {
            let Some(sub) = s["sub"].as_u64() else {
                continue;
            };
            if held.contains_key(&sub) {
                continue;
            }
            let state = Arc::new(SubState::new());
            held.insert(sub, state.clone());
            let rt = self.clone();
            std::thread::spawn(move || rt.live(sub, &s, state));
        }
    }

    fn live(&self, sub: u64, s: &Value, state: Arc<SubState>) {
        let product = s["product"].as_str().unwrap_or_default();
        let cx = Cx {
            hub: self.hub.clone(),
            sub: Some(state.clone()),
        };
        let ended = match self.products.get(product) {
            None => Err(Refusal::new(
                404,
                "not_listed",
                format!("this plugin streams no product `{product}`"),
            )),
            Some(p) => p.live(
                &cx,
                Held {
                    id: sub,
                    item: Item {
                        class: text(&s["class"]),
                        asked: text(&s["asked"]),
                    },
                    state: state.clone(),
                    out: self.out.clone(),
                },
                &words_of(s, "words"),
            ),
        };
        let still_held = {
            let mut subs = lock(&self.subs);
            let ours = subs.get(&sub).is_some_and(|s| Arc::ptr_eq(s, &state));
            if ours {
                subs.remove(&sub);
            }
            ours
        };
        state.end(&self.hub);
        if !still_held {
            return;
        }
        self.send(&match ended {
            Err(r) => json!({ "end": { "sub": sub, "status": r.status, "reason": r.reason } }),
            Ok(()) => {
                let r = lock(&state.feed_end).take().unwrap_or_else(|| {
                    Refusal::new(503, "lapsed", format!("{product}'s live returned"))
                });
                json!({ "end": { "sub": sub, "status": r.status, "error": r.error, "reason": r.reason } })
            }
        });
    }
}

fn words_of(body: &Value, key: &str) -> Map<String, Value> {
    body.get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The next line of `from`, its newline gone; `Ok(None)` at the end of input.
fn next_line(from: &mut impl BufRead, buf: &mut Vec<u8>) -> Result<Option<String>, String> {
    buf.clear();
    from.by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', buf)
        .map_err(|e| e.to_string())?;
    if buf.last() == Some(&b'\n') {
        buf.pop();
    } else if buf.len() > MAX_LINE {
        return Err(format!(
            "the kernel sent a line over {} MiB",
            MAX_LINE >> 20
        ));
    } else if buf.is_empty() {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(buf).into_owned()))
}

/// What a call of a kind this SDK does not serve is answered.
fn unknown_kind(id: u64, msg: &Value) -> Value {
    let kind = msg
        .as_object()
        .and_then(|m| m.keys().find(|k| *k != "id").cloned())
        .unwrap_or_default();
    json!({
        "id": id,
        "refusal": {
            "status": 400,
            "error": "unknown_kind",
            "reason": format!("{PROTOCOL} has no `{kind}` call here"),
        },
    })
}

fn run(rt: &Arc<Runtime>) {
    let mut stdin = std::io::stdin().lock();
    let mut buf = Vec::new();
    let first = next_line(&mut stdin, &mut buf)
        .ok()
        .flatten()
        .unwrap_or_default();
    if serde_json::from_str::<Value>(&first)
        .ok()
        .is_none_or(|h| h["hello"] != PROTOCOL)
    {
        quit(&format!(
            "the kernel's first line is not its hello: {first}"
        ));
    }
    rt.moved();
    loop {
        let line = match next_line(&mut stdin, &mut buf) {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(why) => quit(&why),
        };
        let msg = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => msg,
            Err(e) => {
                eprintln!("taji-sdk: the kernel sent a line that is not JSON ({e}): {line}");
                continue;
            }
        };
        if msg.get("id").is_none()
            && let Some(n) = msg["ask"].as_u64()
        {
            rt.hub.answered(n, msg);
            continue;
        }
        if msg.get("id").is_none()
            && let Some(feed) = msg["feed"].as_u64()
        {
            rt.hub.feed(feed, msg);
            continue;
        }
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        if let Some(verb) = msg.get("verb") {
            let (rt, verb) = (rt.clone(), verb.clone());
            std::thread::spawn(move || rt.verb(id, &verb));
        } else if let Some(read) = msg.get("read") {
            let (rt, read) = (rt.clone(), read.clone());
            std::thread::spawn(move || rt.read(id, &read));
        } else if let Some(subscribe) = msg.get("subscribe") {
            rt.subscribe(id, subscribe);
        } else {
            rt.send(&unknown_kind(id, &msg));
        }
    }
}
