//! The `taji-plugin/1` loop: the main thread reads the kernel's lines, one
//! thread writes the plugin's whole, one hands desk moves on in order, one
//! an automation's `park` and `seated` calls ([`crate::automation`]), and
//! each verb, read, pull and live sub runs on its own thread.

use std::any::Any;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};

use crate::automation::{self, Hooks, Lane, ParkFn, SeatedFn};
use crate::hub::{Batch, Gap, Platform, Query, Streamable};
use crate::manifest::{Manifest, Registered};
use crate::{
    Ask, Buy, Call, Child, ChildEnded, ChildId, DeskMove, Ended, Event, HeldSeries, History, Item,
    Missing, Pull, Refusal, Row, ScanFrame, Scanned, Words,
};

const PROTOCOL: &str = "taji-plugin/1";
/// The longest line either side may send.
pub(crate) const MAX_LINE: usize = 16 << 20;
/// How an answer over [`MAX_LINE`] is narrowed, where its product names no way of its own.
const NARROW: &str = "narrow the ask or page it with `limit`";
/// The asks that may wait on the kernel at once.
const MAX_ASKS: usize = 8;

type VerbFn = dyn Fn(&Cx, Call) -> Result<Value, Refusal> + Send + Sync;
type NodeFn = dyn Fn() -> Option<Value> + Send + Sync;
type PullFn = dyn Fn(&Cx, Pull) -> Result<Value, Refusal> + Send + Sync;
type DeskFn = dyn Fn(&Cx, DeskMove) + Send + Sync;
type EndedFn = dyn Fn(&Cx, ChildEnded) + Send + Sync;
type HistoryFn<R> = dyn Fn(&Cx, &Ask<R>) -> Result<Vec<R>, Refusal> + Send + Sync;
type LiveFn<R> = dyn Fn(&Cx, &Sub<R>) -> Result<(), Refusal> + Send + Sync;

/// What a plugin serves: its verbs, nodes, pulled nodes and products, registered in `serve`'s `build`.
pub struct Plugin {
    verbs: HashMap<String, Arc<VerbFn>>,
    nodes: Vec<(String, Box<NodeFn>)>,
    pulls: HashMap<String, Arc<PullFn>>,
    products: Vec<Box<dyn Served>>,
    ended: Option<Box<EndedFn>>,
    desk: Option<Box<DeskFn>>,
    hooks: Hooks,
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

    /// Answers each read of the `[[kernel.nodes]]` row `path`, one holding `{`
    /// (`desk/{desk}/<claim>/levels`), with `f`, on its own thread. Taji keeps
    /// the answers until [`Cx::changed`] names the path read, or the process exits.
    pub fn pull(
        &mut self,
        path: &str,
        f: impl Fn(&Cx, Pull) -> Result<Value, Refusal> + Send + Sync + 'static,
    ) -> &mut Self {
        self.pulls.insert(path.into(), Arc::new(f));
        self
    }

    /// Told each desk the kernel makes, restores or deletes while the process
    /// runs, in order, on a thread of their own; [`Cx::desks`] already holds the move.
    /// A panic in `f` is logged on stderr, and the next move is still told.
    pub fn on_desk(&mut self, f: impl Fn(&Cx, DeskMove) + Send + Sync + 'static) -> &mut Self {
        self.desk = Some(Box::new(f));
        self
    }

    /// Told each end of a child [`Cx::child`] started, on its own thread; it may
    /// run before that `child` has returned. Unset, an end is answered and dropped.
    pub fn on_ended(&mut self, f: impl Fn(&Cx, ChildEnded) + Send + Sync + 'static) -> &mut Self {
        self.ended = Some(Box::new(f));
        self
    }

    /// Told each `park` of one of its `process` automations ([`Park::automation`](automation::Park::automation)
    /// names it) once that automation's turn in progress ends; the call is
    /// answered when `f` returns. Unset, a park is answered at the turn's end.
    pub fn on_park(&mut self, f: impl Fn(&automation::Park) + Send + Sync + 'static) -> &mut Self {
        self.hooks.park = Some(Box::new(f) as Box<ParkFn>);
        self
    }

    /// Told each `seated` of one of its `process` automations, in a turn of
    /// that automation, answered when `f` returns: its `open` decisions are
    /// told again until one is answered.
    pub fn on_seated(
        &mut self,
        f: impl Fn(&automation::Turn, &automation::Seated) + Send + Sync + 'static,
    ) -> &mut Self {
        self.hooks.seated = Some(Box::new(f) as Box<SeatedFn>);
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
                    narrow: NARROW,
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
    narrow: &'static str,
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

    /// How to narrow a read whose rows are over 16 MiB as one line, said in its `413 too_large`;
    /// by default "narrow the ask or page it with `limit`".
    pub fn narrow(&mut self, how: &'static str) -> &mut Self {
        self.narrow = how;
        self
    }
}

/// A product with its row type erased.
trait Served: Send + Sync {
    fn name(&self) -> &'static str;
    fn spans(&self) -> (bool, bool);
    fn as_any(&mut self) -> &mut dyn Any;
    fn narrow(&self) -> &'static str;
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

    fn narrow(&self) -> &'static str {
        self.narrow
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

/// Shared ask/feed/scan state between the reader thread and every call's [`Cx`].
pub(crate) struct Hub {
    pub(crate) out: Sender<String>,
    asks: Mutex<Asks>,
    freed: Condvar,
    feeds: Mutex<HashMap<u64, Sender<Value>>>,
    scans: Mutex<HashMap<u64, Sender<Value>>>,
    /// The kernel's desks: its hello's, moved by each `desk` call.
    desks: Mutex<BTreeSet<String>>,
    /// Its hello's `records`.
    records: AtomicBool,
    /// Its hello's `replay`.
    replay: AtomicBool,
    /// Each automation's turns, decisions and feed cursor, by `<desk>/<name>`;
    /// an armed child's one row by `""`.
    pub(crate) rows: Mutex<HashMap<String, Arc<automation::Row>>>,
}

#[derive(Default)]
struct Asks {
    next: u64,
    waiting: HashMap<u64, AskSlot>,
}

enum AskSlot {
    One(Sender<Value>),
    /// An ask whose `ok` its caller reads typed off the line ([`Hub::ask_written`]).
    Written(Sender<Written>),
    Stream {
        reply: Sender<Value>,
        feed_tx: Sender<Value>,
    },
    Scan {
        reply: Sender<Value>,
        frames: Sender<Value>,
    },
    /// An order feed, `feed` or `bars`, answered `{<kind>: n}`.
    Order {
        kind: &'static str,
        reply: Sender<Value>,
        lines: Sender<Value>,
    },
}

/// An ask's answer as the kernel wrote it: its `ok`, or its refusal.
type Written = Result<Box<RawValue>, Value>;

/// A kernel line answering an ask, `{"ask":n,"ok":…}` or `{"ask":n,"refusal":…}` and no other key,
/// its `ok` left as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AskLine {
    ask: u64,
    ok: Option<Box<RawValue>>,
    refusal: Option<Value>,
}

impl AskLine {
    /// `line` where it is one, read with no `Value` of its `ok`; `None` for any other line.
    pub(crate) fn of(line: &str) -> Option<Self> {
        // The kernel writes an answer's keys in order, `ask` first; any other is read as a value.
        line.starts_with(r#"{"ask":"#)
            .then(|| serde_json::from_str(line).ok())
            .flatten()
    }

    fn written(self) -> Written {
        match self.refusal {
            Some(refusal) => Err(refusal),
            None => Ok(self.ok.unwrap_or_else(null)),
        }
    }
}

fn null() -> Box<RawValue> {
    RawValue::from_string("null".into()).expect("null is JSON")
}

#[derive(Deserialize)]
struct Rows<T> {
    rows: Vec<T>,
    knowable_utc: i64,
    knowable_ms: Option<i64>,
    symbol: Option<String>,
    spot: Option<rust_decimal::Decimal>,
    scope: Option<crate::hub::Scope>,
    cursor: Option<String>,
    provider: Option<String>,
    #[serde(default)]
    sampled: bool,
    delay_s: Option<i64>,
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
            cursor: self.cursor,
            provider: self.provider,
            sampled: self.sampled,
            delay_s: self.delay_s,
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
    pub(crate) fn new(out: Sender<String>) -> Self {
        Self {
            out,
            asks: Mutex::default(),
            freed: Condvar::new(),
            feeds: Mutex::default(),
            scans: Mutex::default(),
            desks: Mutex::default(),
            records: AtomicBool::new(false),
            replay: AtomicBool::new(false),
            rows: Mutex::default(),
        }
    }

    /// Sends the ask `{ask: n, <kind>: body}` and blocks for its answer: its
    /// `ok`, or its refusal.
    pub(crate) fn ask(&self, kind: &str, body: Value) -> Result<Value, Refusal> {
        let (tx, rx) = channel();
        let n = self.reserve(AskSlot::One(tx));
        send(&self.out, &json!({ "ask": n, kind: body }));
        let mut answer = rx.recv().expect("the reader answers every ask it takes");
        if let Some(refusal) = answer.get("refusal") {
            return Err(parse_refusal(refusal));
        }
        Ok(answer.get_mut("ok").map_or(Value::Null, Value::take))
    }

    /// [`Self::ask`], its `ok` as the kernel wrote it.
    pub(crate) fn ask_written(&self, kind: &str, body: Value) -> Result<Box<RawValue>, Refusal> {
        let (tx, rx) = channel();
        let n = self.reserve(AskSlot::Written(tx));
        send(&self.out, &json!({ "ask": n, kind: body }));
        rx.recv()
            .expect("the reader answers every ask it takes")
            .map_err(|refusal| parse_refusal(&refusal))
    }

    /// Opens the order feed `kind` (`feed` or `bars`), blocking until the
    /// kernel answers: its number and its lines, its `end` the last. The
    /// kernel ends a row's open feed of `kind` `409 replaced` as it opens
    /// that row's next.
    pub(crate) fn order(
        &self,
        kind: &'static str,
        body: Value,
    ) -> Result<(u64, Receiver<Value>), Refusal> {
        let (reply, reply_rx) = channel();
        let (lines, rx) = channel();
        let n = self.reserve(AskSlot::Order { kind, reply, lines });
        send(&self.out, &json!({ "ask": n, kind: body }));
        let answer = reply_rx
            .recv()
            .expect("the reader answers every ask it takes");
        if let Some(refusal) = answer.get("refusal") {
            return Err(parse_refusal(refusal));
        }
        let n = answer["ok"][kind].as_u64().ok_or_else(|| {
            Refusal::new(
                502,
                "bad_answer",
                format!("the kernel's `{kind}` answer has no `{kind}`"),
            )
        })?;
        Ok((n, rx))
    }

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

    /// [`Self::answered`] of an [`AskLine`]: a [`AskSlot::Written`] takes its `ok` as written.
    pub(crate) fn answered_line(&self, line: AskLine) {
        let n = line.ask;
        let mut asks = lock(&self.asks);
        if !matches!(asks.waiting.get(&n), Some(AskSlot::Written(_))) {
            drop(asks);
            let answer = match line.written() {
                Ok(ok) => {
                    json!({ "ok": serde_json::from_str::<Value>(ok.get()).unwrap_or(Value::Null) })
                }
                Err(refusal) => json!({ "refusal": refusal }),
            };
            return self.answered(n, answer);
        }
        let Some(AskSlot::Written(tx)) = asks.waiting.remove(&n) else {
            return;
        };
        drop(asks);
        self.freed.notify_one();
        let _ = tx.send(line.written());
    }

    /// Hands the kernel's answer to ask `n` to its caller, freeing its place.
    pub(crate) fn answered(&self, n: u64, answer: Value) {
        let Some(slot) = lock(&self.asks).waiting.remove(&n) else {
            return;
        };
        self.freed.notify_one();
        match slot {
            AskSlot::One(tx) => {
                let _ = tx.send(answer);
            }
            AskSlot::Written(tx) => {
                let written = match answer.get("refusal") {
                    Some(refusal) => Err(refusal.clone()),
                    None => serde_json::value::to_raw_value(&answer["ok"]).map_err(|e| {
                        json!({ "status": 502, "error": "bad_answer", "reason": e.to_string() })
                    }),
                };
                let _ = tx.send(written);
            }
            AskSlot::Stream { reply, feed_tx } => {
                // Register before reading the next line so an immediate feed frame is not dropped.
                if let Some(feed) = answer.get("ok").and_then(|ok| ok["feed"].as_u64()) {
                    lock(&self.feeds).insert(feed, feed_tx);
                }
                let _ = reply.send(answer);
            }
            AskSlot::Scan { reply, frames } => {
                if let Some(scan) = answer.get("ok").and_then(|ok| ok["scan"].as_u64()) {
                    lock(&self.scans).insert(scan, frames);
                }
                let _ = reply.send(answer);
            }
            AskSlot::Order { kind, reply, lines } => {
                if let Some(n) = answer.get("ok").and_then(|ok| ok[kind].as_u64()) {
                    lock(&self.feeds).insert(n, lines);
                }
                let _ = reply.send(answer);
            }
        }
    }

    /// Routes one scan line to its [`Scan`]; ignores a scan stopped or unknown.
    fn scanned(&self, n: u64, msg: Value) {
        let tx = {
            let mut scans = lock(&self.scans);
            if msg.get("end").is_some() {
                scans.remove(&n)
            } else {
                scans.get(&n).cloned()
            }
        };
        if let Some(tx) = tx {
            let _ = tx.send(msg);
        }
    }

    /// Routes one feed frame to its [`Feed`], or an order feed's line to
    /// its iterator; ignores unknown feeds.
    pub(crate) fn feed(&self, id: u64, msg: Value) {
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
    pub(crate) fn unsubscribe(&self, id: u64) {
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

pub(crate) fn parse_refusal(v: &Value) -> Refusal {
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
        let ok = self.hub.ask_written(
            "get",
            json!({ "product": P::PRODUCT, "query": q.encoded(), "rows": true }),
        )?;
        let rows = serde_json::from_str::<Rows<P::Row>>(ok.get()).map_err(|e| {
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

    /// Asks the kernel to start `child`, blocking until it runs or is refused;
    /// its end reaches [`Plugin::on_ended`].
    pub fn child(&self, child: Child) -> Result<ChildId, Refusal> {
        let ok = self.ask("child", child.body())?;
        ChildId::deserialize(&ok).map_err(|e| {
            Refusal::new(
                502,
                "bad_answer",
                format!("the kernel's `child` answer is off its shape: {e}"),
            )
        })
    }

    /// Reads the store's history `ask` names, blocking until the kernel opens
    /// the scan or refuses it; its frames follow through the [`Scan`].
    pub fn scan(&self, ask: &History) -> Result<Scan, Refusal> {
        let credit = ask.credit_given()?;
        let (reply, reply_rx) = channel();
        let (frames, rx) = channel();
        let n = self.hub.reserve(AskSlot::Scan { reply, frames });
        send(&self.hub.out, &json!({ "ask": n, "scan": ask.body() }));
        let answer = reply_rx
            .recv()
            .expect("the reader answers every ask it takes");
        if let Some(refusal) = answer.get("refusal") {
            return Err(parse_refusal(refusal));
        }
        let n = answer["ok"]["scan"].as_u64().ok_or_else(|| {
            Refusal::new(502, "bad_answer", "the kernel's scan answer has no `scan`")
        })?;
        Ok(Scan {
            n,
            rx,
            credit,
            taken: 0,
            ended: None,
            done: false,
            hub: self.hub.clone(),
        })
    }

    /// What the store holds of `product` (`bars`, `chains` or `series`) over
    /// `symbols`, every series held where none are named. Nothing is fetched.
    pub fn held(
        &self,
        product: &str,
        symbols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Vec<HeldSeries>, Refusal> {
        #[derive(Deserialize)]
        struct Held {
            rows: Vec<HeldSeries>,
        }
        let symbols: Vec<String> = symbols.into_iter().map(Into::into).collect();
        let ok = self.ask("held", json!({ "product": product, "symbols": symbols }))?;
        let held = Held::deserialize(&ok).map_err(|e| {
            Refusal::new(
                502,
                "bad_answer",
                format!("the kernel's `held` rows are off their shape: {e}"),
            )
        })?;
        Ok(held.rows)
    }

    /// Buys, or with [`Buy::quote`] prices, what `buy` names, inside its verb
    /// call while that call is open, under the plugin's budget; blocks until
    /// the store has landed what it bought. Answers `fetched`: `/fetch`'s JSON,
    /// or, where it answers Arrow, `{rows, spot?, scope?}` as a `get` decodes them.
    pub fn buy(&self, buy: &Buy) -> Result<Value, Refusal> {
        let mut ok = self.ask("buy", buy.body())?;
        match ok.get_mut("fetched") {
            Some(fetched) => Ok(fetched.take()),
            None => Err(Refusal::new(
                502,
                "bad_answer",
                "the kernel's buy answer has no `fetched`",
            )),
        }
    }

    /// The desks the kernel holds: its hello's, moved by each `desk` call since.
    pub fn desks(&self) -> Vec<String> {
        lock(&self.hub.desks).iter().cloned().collect()
    }

    /// Whether the kernel keeps desk record folders on this boot (`desk_records`):
    /// `false` on a snapshot or stateless boot, where a desk's folder an earlier
    /// boot made is not its records, so a plugin keeps none.
    pub fn records(&self) -> bool {
        self.hub.records.load(Ordering::Relaxed)
    }

    /// Whether this run plays its feeds from fixtures, as fast as they are read
    /// (`taji plugin check`): no time passes between two batches, so wait for a
    /// feed's next batch or its end, never for a clock.
    pub fn replay(&self) -> bool {
        self.hub.replay.load(Ordering::Relaxed)
    }

    /// Tells the kernel the value at `path`, which binds one of the plugin's
    /// pulled nodes (`desk/<id>/<claim>/levels`), moved: its kept reads go.
    pub fn changed(&self, path: &str) {
        send(&self.hub.out, &json!({ "changed": { "path": path } }));
    }

    /// Sets the declared `[[kernel.fields]]` `key` on `node` (`""` the root,
    /// `desk/<id>` a desk's summary) until the process exits; `Value::Null`
    /// removes it. At most 4 KiB as JSON; a core key wins.
    pub fn field(&self, node: &str, key: &str, value: Value) {
        send(
            &self.hub.out,
            &json!({ "field": { "node": node, "key": key, "value": value } }),
        );
    }

    /// Adds `event` to the events log under the plugin's id.
    pub fn event(&self, event: &Event) {
        send(&self.hub.out, &json!({ "event": event.body(false) }));
    }

    /// Adds `event` to the events log; where the manifest declares
    /// `notices = true`, Taji also toasts it in its window, at most once
    /// every 30 s.
    pub fn notice(&self, event: &Event) {
        send(&self.hub.out, &json!({ "event": event.body(true) }));
    }

    /// Replaces the plugin's search texts for `desk`, and `found`, shown on
    /// the desk's row under its id, holding no control character, a new line
    /// among them, and no bidi control; at most 16 KiB together. A search
    /// breaking one is dropped.
    pub fn search(
        &self,
        desk: &str,
        texts: impl IntoIterator<Item = impl Into<String>>,
        found: Option<&str>,
    ) {
        let texts: Vec<String> = texts.into_iter().map(Into::into).collect();
        send(
            &self.hub.out,
            &json!({ "search": { "desk": desk, "texts": texts, "found": found } }),
        );
    }

    /// Replaces the plugin's items in the root's `busy`, which Quit names: at
    /// most 8 of 80 characters, each holding no control character, a new line
    /// among them, and no bidi control. A list breaking one is dropped.
    pub fn busy(&self, items: impl IntoIterator<Item = impl Into<String>>) {
        let items: Vec<String> = items.into_iter().map(Into::into).collect();
        send(&self.hub.out, &json!({ "busy": { "items": items } }));
    }

    /// Replaces the items (`equity:SPY`, at most 64) whose whole option chain
    /// the recorder holds at each US equities session close, as it holds a
    /// watchlist's, kept across restarts until the next `record` or the plugin's
    /// removal; the manifest reads `chains`. A list breaking one is dropped.
    pub fn record(&self, chains: impl IntoIterator<Item = impl Into<String>>) {
        let chains: Vec<String> = chains.into_iter().map(Into::into).collect();
        send(&self.hub.out, &json!({ "record": { "chains": chains } }));
    }

    /// Sends the ask `{ask: n, <kind>: body}` and blocks for its answer: its
    /// `ok`, or its refusal.
    fn ask(&self, kind: &str, body: Value) -> Result<Value, Refusal> {
        self.hub.ask(kind, body)
    }

    /// The plugin's `process` automation `automation`, `<desk>/<name>`: its
    /// turns, feeds and decisions, each ask naming it.
    pub fn automation(&self, automation: &str) -> Lane {
        Lane::of(&self.hub, Some(automation))
    }

    /// Proposes `proposal` for you to arm in Taji's window: the kernel copies
    /// its program and parameters and measures its arm form from that copy.
    ///
    /// # Errors
    /// `400 bad_ask` for a name or desk off its shape, `403 orders` with no
    /// `[orders]`, `404 desk`, `409 proposal` naming what an arm would meet.
    pub fn propose(
        &self,
        proposal: &automation::Proposal,
    ) -> Result<automation::Proposed, automation::Error> {
        automation::asked(&self.hub, "propose", automation::body(proposal))
    }

    /// What an arm of `proposal` would meet now, as `(error, reason)`; empty
    /// when it is armable. Nothing is made.
    ///
    /// # Errors
    /// As [`Self::propose`], but `409 proposal`.
    pub fn check(
        &self,
        proposal: &automation::Proposal,
    ) -> Result<Vec<automation::Unarmable>, automation::Error> {
        #[derive(Deserialize)]
        struct Checked {
            refusals: Vec<automation::Unarmable>,
        }
        let checked: Checked = automation::asked(&self.hub, "check", automation::body(proposal))?;
        Ok(checked.refusals)
    }

    /// Holds the plugin's own `automation`, `<desk>/<name>`, as its source:
    /// its new orders refused and its unfilled entries cancelled; answers
    /// what the hold did (its positions, working orders, cancels).
    ///
    /// # Errors
    /// `403 lane` for no such row of this plugin's in force, `409 parked`.
    pub fn hold(&self, automation: &str, reason: &str) -> Result<Value, automation::Error> {
        automation::asked(
            &self.hub,
            "hold",
            json!({ "automation": automation, "reason": reason }),
        )
    }

    /// Lifts the plugin's own hold of `automation`, never another holder's:
    /// `false` where it held none.
    ///
    /// # Errors
    /// As [`Self::hold`].
    pub fn release(&self, automation: &str) -> Result<bool, automation::Error> {
        #[derive(Deserialize)]
        struct Released {
            released: bool,
        }
        let released: Released =
            automation::asked(&self.hub, "release", json!({ "automation": automation }))?;
        Ok(released.released)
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
                    cursor: None,
                    provider: None,
                    sampled: false,
                    delay_s: None,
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

/// A scan [`Cx::scan`] opened, yielding each frame, then once [`Scanned::Missing`]
/// at its end. Each frame taken frees a place for the next: once half its credit is
/// taken it sends `more` before it waits, never while a line is already queued, so a
/// scan whose end has come sends none. Dropped before its end, it sends `stop`.
pub struct Scan {
    n: u64,
    rx: Receiver<Value>,
    credit: u64,
    /// Frames handed out since the last `more`.
    taken: u64,
    ended: Option<Refusal>,
    done: bool,
    hub: Arc<Hub>,
}

impl Scan {
    /// The refusal that ended the scan; `None` while open or once every symbol was read.
    pub fn ended(&self) -> Option<&Refusal> {
        self.ended.as_ref()
    }

    /// Sends `stop` where the scan is still open; its end, which follows, is dropped.
    fn stop(&self) {
        if lock(&self.hub.scans).remove(&self.n).is_some() {
            send(&self.hub.out, &json!({ "stop": { "scan": self.n } }));
        }
    }

    fn off_shape(&mut self, what: &str, e: &serde_json::Error) {
        self.ended = Some(Refusal::new(
            502,
            "bad_answer",
            format!("the kernel's scan {what} is off its shape: {e}"),
        ));
        self.done = true;
    }
}

impl Iterator for Scan {
    type Item = Scanned;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let msg = match self.rx.try_recv() {
            Ok(msg) => Ok(msg),
            Err(TryRecvError::Empty) => {
                if self.taken >= (self.credit / 2).max(1) {
                    send(
                        &self.hub.out,
                        &json!({ "more": { "scan": self.n, "credit": self.taken } }),
                    );
                    self.taken = 0;
                }
                self.rx.recv().map_err(|_| ())
            }
            Err(TryRecvError::Disconnected) => Err(()),
        };
        let Ok(msg) = msg else {
            self.done = true;
            return None;
        };
        if let Some(end) = msg.get("end") {
            self.done = true;
            if !end.is_null() {
                self.ended = Some(parse_refusal(end));
            }
            return match Vec::<Missing>::deserialize(&msg["missing"]) {
                Ok(missing) => Some(Scanned::Missing(missing)),
                Err(e) => {
                    self.off_shape("end", &e);
                    None
                }
            };
        }
        match ScanFrame::deserialize(&msg) {
            Ok(frame) => {
                self.taken += 1;
                Some(Scanned::Rows(frame))
            }
            Err(e) => {
                self.off_shape("frame", &e);
                self.stop();
                None
            }
        }
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn send(out: &Sender<String>, msg: &Value) {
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
        pulls: HashMap::new(),
        products: Vec::new(),
        ended: None,
        desk: None,
        hooks: Hooks::default(),
    };
    build(&mut plugin);
    let registered = Registered {
        verbs: plugin.verbs.keys().map(String::as_str).collect(),
        nodes: plugin.nodes.iter().map(|(p, _)| p.as_str()).collect(),
        pulls: plugin.pulls.keys().map(String::as_str).collect(),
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
    let hub = Arc::new(Hub::new(out.clone()));
    let rt = Arc::new(Runtime {
        products: plugin
            .products
            .into_iter()
            .map(|p| (format!("{}.{}", manifest.id, p.name()), p))
            .collect(),
        verbs: plugin.verbs,
        nodes: plugin.nodes,
        pulls: plugin.pulls,
        ended: plugin.ended,
        desk: plugin.desk,
        hooks: Mutex::new(Some(plugin.hooks)),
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

pub(crate) fn quit(why: &str) -> ! {
    eprintln!("taji-sdk: {why}");
    std::process::exit(1)
}

/// The stream the protocol is written to: the process's stdout, with fd 1
/// (unix) or the standard output handle (Windows) then pointed at stderr.
#[cfg(unix)]
pub(crate) fn protocol_out() -> std::fs::File {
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
pub(crate) fn protocol_out() -> std::fs::File {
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
pub(crate) fn writer(mut to: impl Write + Send + 'static) -> Sender<String> {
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
    pulls: HashMap<String, Arc<PullFn>>,
    ended: Option<Box<EndedFn>>,
    desk: Option<Box<DeskFn>>,
    /// Its automations' hooks, taken by the thread that runs them.
    hooks: Mutex<Option<Hooks>>,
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
        self.answer_or(id, answer, NARROW);
    }

    /// The answer, or `413 too_large` saying `narrow` where its line is over [`MAX_LINE`]: the kernel ends a process that sends one.
    fn answer_or(&self, id: u64, answer: Result<Value, Refusal>, narrow: &str) {
        let line = match answer {
            Ok(ok) => json!({ "id": id, "ok": ok }),
            Err(r) => json!({ "id": id, "refusal": r }),
        }
        .to_string();
        if line.len() <= MAX_LINE {
            let _ = self.out.send(line + "\n");
            return;
        }
        let why = format!(
            "the answer is over {} MiB as one line: {narrow}",
            MAX_LINE >> 20
        );
        self.send(&json!({ "id": id, "refusal": Refusal::new(413, "too_large", why) }));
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
                    id,
                    args: words_of(verb, "args"),
                    bindings: words_of(verb, "bindings"),
                },
            ),
        };
        self.answer(id, answer);
        self.moved();
    }

    /// A child's end handed to `on_ended`, then answered `null`.
    fn ended(&self, id: u64, body: &Value) {
        let answer = ChildEnded::deserialize(body)
            .map(|ended| {
                if let Some(f) = &self.ended {
                    f(&self.cx, ended);
                }
                Value::Null
            })
            .map_err(|e| {
                Refusal::new(
                    400,
                    "bad_ask",
                    format!("an `ended` call is {{child, status, why}}: {e}"),
                )
            });
        self.answer(id, answer);
        self.moved();
    }

    /// A `node` call answered by the pull its path names.
    fn pull(&self, id: u64, body: &Value) {
        let path = text(&body["path"]);
        let answer = match self.pulls.get(&path) {
            None => Err(Refusal::new(
                404,
                "no_node",
                format!("no pull answers the [[kernel.nodes]] path `{path}`"),
            )),
            Some(f) => f(
                &self.cx,
                Pull {
                    bindings: words_of(body, "bindings"),
                    query: words_of(body, "query"),
                    path,
                },
            ),
        };
        self.answer(id, answer);
    }

    /// A `desk` call: the desk list moved, then `on_desk` told, then answered
    /// `null`; a panic in `on_desk` is logged, and the move stands.
    fn desk(&self, id: u64, body: &Value) {
        let Some(mv) = DeskMove::of(body) else {
            let why = "a `desk` call is {made | restored | deleted: <desk id>}";
            return self.answer(id, Err(Refusal::new(400, "bad_ask", why)));
        };
        {
            let mut desks = lock(&self.hub.desks);
            match &mv {
                DeskMove::Made(desk) | DeskMove::Restored(desk) => desks.insert(desk.clone()),
                DeskMove::Deleted(desk) => desks.remove(desk),
            };
        }
        // Every move runs on one thread: a hook's panic must not end it.
        if let Some(f) = &self.desk
            && catch_unwind(AssertUnwindSafe(|| f(&self.cx, mv.clone()))).is_err()
        {
            eprintln!("taji-sdk: on_desk panicked on the desk move {mv:?}");
        }
        self.answer(id, Ok(Value::Null));
        self.moved();
    }

    fn read(&self, id: u64, body: &Value) {
        let product = body["product"].as_str().unwrap_or_default();
        let Some(p) = self.products.get(product) else {
            let why = format!("this plugin serves no product `{product}`");
            return self.answer(id, Err(Refusal::new(400, "bad_ask", why)));
        };
        self.answer_or(id, p.read(&self.cx, body), p.narrow());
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
pub(crate) fn next_line(
    from: &mut impl BufRead,
    buf: &mut Vec<u8>,
) -> Result<Option<String>, String> {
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
    Ok(Some(match String::from_utf8(std::mem::take(buf)) {
        Ok(line) => line,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }))
}

/// What a call of a kind this SDK does not serve is answered, in `protocol`.
pub(crate) fn unknown_kind(protocol: &str, id: u64, msg: &Value) -> Value {
    let kind = msg
        .as_object()
        .and_then(|m| m.keys().find(|k| *k != "id").cloned())
        .unwrap_or_default();
    json!({
        "id": id,
        "refusal": {
            "status": 400,
            "error": "unknown_kind",
            "reason": format!("{protocol} has no `{kind}` call here"),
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
    let hello = serde_json::from_str::<Value>(&first)
        .ok()
        .filter(|h| h["hello"] == PROTOCOL)
        .unwrap_or_else(|| {
            quit(&format!(
                "the kernel's first line is not its hello: {first}"
            ))
        });
    lock(&rt.hub.desks).extend(
        (hello["desks"].as_array().into_iter().flatten())
            .filter_map(|d| d.as_str().map(str::to_owned)),
    );
    (rt.hub.records).store(hello["records"] == true, Ordering::Relaxed);
    (rt.hub.replay).store(hello["replay"] == true, Ordering::Relaxed);
    let desks = {
        let (tx, rx) = channel::<(u64, Value)>();
        let rt = rt.clone();
        std::thread::spawn(move || {
            for (id, body) in rx {
                rt.desk(id, &body);
            }
        });
        tx
    };
    let hooks = lock(&rt.hooks).take().unwrap_or_default();
    let calls = automation::calls(rt.hub.clone(), hooks);
    rt.moved();
    loop {
        let line = match next_line(&mut stdin, &mut buf) {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(why) => quit(&why),
        };
        if let Some(answer) = AskLine::of(&line) {
            rt.hub.answered_line(answer);
            continue;
        }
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
        if msg.get("id").is_none()
            && let Some(bars) = msg["bars"].as_u64()
        {
            rt.hub.feed(bars, msg);
            continue;
        }
        if msg.get("id").is_none()
            && let Some(scan) = msg["scan"].as_u64()
        {
            rt.hub.scanned(scan, msg);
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
        } else if let Some(node) = msg.get("node") {
            let (rt, node) = (rt.clone(), node.clone());
            std::thread::spawn(move || rt.pull(id, &node));
        } else if let Some(desk) = msg.get("desk") {
            let _ = desks.send((id, desk.clone()));
        } else if let Some(ended) = msg.get("ended") {
            let (rt, ended) = (rt.clone(), ended.clone());
            std::thread::spawn(move || rt.ended(id, &ended));
        } else if let Some(subscribe) = msg.get("subscribe") {
            rt.subscribe(id, subscribe);
        } else if let Some(called) = automation::Called::of(id, &msg) {
            let _ = calls.send(called);
        } else {
            rt.send(&unknown_kind(PROTOCOL, id, &msg));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_carries_its_cursor_provider_and_sample_mark() {
        let batch = |ok: Value| {
            let rows = Rows::<crate::hub::Trade>::deserialize(&ok).unwrap();
            rows.batch::<crate::hub::Trades>(None)
        };
        let b = batch(json!({ "rows": [], "knowable_utc": 1, "cursor": "c1" }));
        assert_eq!(b.cursor.as_deref(), Some("c1"));
        let b = batch(
            json!({ "rows": [], "knowable_utc": 1, "provider": "robinhood-agentic", "sampled": true }),
        );
        assert_eq!(
            (b.provider.as_deref(), b.sampled),
            (Some("robinhood-agentic"), true)
        );
        let b = batch(json!({ "rows": [], "knowable_utc": 1 }));
        assert_eq!((b.cursor, b.provider, b.sampled), (None, None, false));
    }

    /// A chains batch off a delayed feed says how late it runs; one off a live feed says nothing.
    #[test]
    fn a_batch_carries_its_delay() {
        let batch = |ok: Value| {
            let rows = Rows::<crate::hub::Chain>::deserialize(&ok).unwrap();
            rows.batch::<crate::hub::Chains>(None)
        };
        let b = batch(json!({ "rows": [], "knowable_utc": 1, "spot": "6000", "delay_s": 900 }));
        assert_eq!(b.delay_s, Some(900));
        assert_eq!(
            batch(json!({ "rows": [], "knowable_utc": 1 })).delay_s,
            None
        );
    }

    /// A kernel line answering an ask is read with its `ok` as written: a `get`'s rows read typed
    /// off it are the rows read off its value. Any other line is left to be read as a value.
    #[test]
    fn an_ask_answer_line_keeps_its_ok_as_written() {
        let ok = r#"{"knowable_utc":7,"rows":[{"symbol":"BTC/USD","ts_event":1,"ts_init":2,"price":"100.5","size":"0.25","exchange":null,"conditions":["x"],"delayed":false,"aggressor":null,"side":-1,"side_by":"tick","off_exchange":null}],"cursor":"c\"1"}"#;
        let line = format!(r#"{{"ask":3,"ok":{ok}}}"#);
        let answer = AskLine::of(&line).expect("an answer");
        assert_eq!(answer.ask, 3);
        let written = answer.written().expect("an ok");
        assert_eq!(written.get(), ok);
        let typed = serde_json::from_str::<Rows<crate::hub::Trade>>(written.get()).unwrap();
        let valued =
            Rows::<crate::hub::Trade>::deserialize(&serde_json::from_str::<Value>(ok).unwrap())
                .unwrap();
        assert_eq!(typed.rows, valued.rows);
        assert_eq!((typed.knowable_utc, typed.cursor), (7, Some("c\"1".into())));
        let refused =
            AskLine::of(r#"{"ask":4,"refusal":{"status":413,"error":"too_large","reason":"r"}}"#)
                .expect("an answer");
        assert_eq!(parse_refusal(&refused.written().unwrap_err()).status, 413);
        assert_eq!(
            AskLine::of(r#"{"ask":5,"ok":null}"#)
                .unwrap()
                .written()
                .unwrap()
                .get(),
            "null"
        );
        for other in [
            r#"{"id":1,"call":{}}"#,
            r#"{"ok":{},"ask":1}"#,
            r#"{"ask":1,"ok":{},"id":2}"#,
            r#"{"feed":1,"rows":[]}"#,
            r#"{"ask":"1","ok":{}}"#,
        ] {
            assert!(AskLine::of(other).is_none(), "{other}");
        }
    }

    /// A line is its UTF-8 as sent, a byte off UTF-8 replaced, the next read off a cleared buffer.
    #[test]
    fn a_line_is_its_text_and_bad_bytes_are_replaced() {
        let mut from: &[u8] = b"{\"a\":\"\xff\"}\n{}\n";
        let mut buf = Vec::new();
        assert_eq!(
            next_line(&mut from, &mut buf).unwrap().as_deref(),
            Some("{\"a\":\"\u{fffd}\"}")
        );
        assert_eq!(
            next_line(&mut from, &mut buf).unwrap().as_deref(),
            Some("{}")
        );
        assert_eq!(next_line(&mut from, &mut buf).unwrap(), None);
    }

    #[test]
    fn a_query_reads_the_next_page_by_cursor() {
        let q = crate::hub::Query::<crate::hub::Trades>::of("crypto:BTC/USD").cursor("c1");
        assert_eq!(
            q.encoded(),
            "cursor=c1",
            "the kernel refuses a cursor with any other word"
        );
    }
}
