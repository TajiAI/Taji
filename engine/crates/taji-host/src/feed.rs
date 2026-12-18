//! A run's feeds: each `stream` ask, `{product, query}`, is a [`Stream`] the
//! kernel opens on its hub, answered `{feed: n}` (`n` the ask's number) and
//! then framed `{feed, seq, knowable_utc, knowable_ms, symbol?, rows, spot?,
//! scope?, provider?, sampled?, delay_s?}`, `rows` and those after it decoded from
//! Arrow as a `get` with `rows: true` decodes its reply. The product's kind
//! ([`crate::rows::stamp`]) sets the framing. The kernel paces a snapshot
//! product's feed by its `every` (absent, chains' 60 s and depth's every
//! event) and the host frames each
//! item it is handed, `seq` counting frames. An events product's feed is
//! lossless: `seq` is the number of a frame's first row, from 1, and rows the
//! producer lost ([`Fed::Lost`]) take their numbers too, named by a `gap`
//! frame before the next rows. A
//! [`Fed::Shut`] is the frame `{feed, knowable_ms, knowable_utc, shut:
//! {symbol, reason}}`, no `seq`. Every frame awaits the feed's one place, held
//! until written to the process's stdin: the host drops none. The
//! subscription's end is the feed's `end` frame; an `unsubscribe`, or the
//! run's exit ([`Feeds::close`]), drops it unframed. A `feed` or `bars` ask is
//! an order feed ([`crate::OrderFeeds`]), answered `{<kind>: n}`, each
//! [`Fed::Line`] it is handed framed as that object with `<kind>: n`, and its
//! end `{<kind>: n, end}`. A run holds one of each kind per row (a plugin
//! lane's body names it as `automation`; an armed child's lane is one row):
//! a row's second of a kind ends its first `409 replaced`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::{MAX_LINE, Refusal};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::AbortHandle;

use crate::process::{Line, answered, lock};
use crate::rows::{self, RowKind};

/// What a producer hands a feed, in order.
pub enum Fed {
    /// An Arrow IPC stream of the product's rows, as the kernel had them at
    /// `knowable_ms` (epoch ms; `knowable_utc` its seconds), of one `symbol`
    /// where the product frames one book each.
    Arrow {
        knowable_utc: i64,
        knowable_ms: i64,
        symbol: Option<String>,
        arrow: Vec<u8>,
    },
    /// Rows as a `get` with `rows: true` answers them: `taji plugin check`
    /// plays its fixtures exactly.
    Json {
        knowable_utc: i64,
        knowable_ms: i64,
        symbol: Option<String>,
        rows: Vec<Value>,
        spot: Option<String>,
        scope: Option<Value>,
    },
    /// `symbol`'s book is gone at `knowable_ms` for `reason`, the feed open:
    /// the next frame of it resumes.
    Shut {
        knowable_ms: i64,
        symbol: String,
        reason: String,
    },
    /// `n` rows of a lossless product dropped before the next rows.
    Lost(u64),
    /// The subscription is over, for this refusal.
    End(Refusal),
    /// One line of an order feed ([`crate::OrderFeeds`]), a JSON object.
    Line(Value),
}

/// A producer's channel depth.
pub const FED_DEPTH: usize = 4;

/// The kernel's hub subscription for a process's `stream` of `(product,
/// query, every)`, `every` parsed out of `query` (`None`: every event): its
/// snapshots, then its end, on a channel of [`FED_DEPTH`]. Dropping the
/// receiver drops the subscription. The last word is whether it began while
/// the kernel read one of the plugin's figures: a polled `chains` stream then
/// reads the chain now, else the store alone.
pub type Stream = Arc<
    dyn Fn(String, String, Option<Duration>, bool) -> Result<mpsc::Receiver<Fed>, Refusal>
        + Send
        + Sync,
>;

/// A [`Stream`] with its process's grants checked first.
pub(crate) type Open =
    Arc<dyn Fn(&str, &str, Option<Duration>) -> Result<mpsc::Receiver<Fed>, Refusal> + Send + Sync>;

/// Feeds a run holds open at once.
const FEEDS: usize = 32;
/// A chains feed's `every` when its ask names none.
const EVERY_MS: u64 = 60_000;
const MAX_EVERY_MS: u64 = 3_600_000;
/// The least a depth `every` is: a heatmap column's finest width.
const MIN_DEPTH_EVERY_MS: u64 = 100;

/// How `product` streams; `None` where it does not.
#[must_use]
pub fn kind(product: &str) -> Option<RowKind> {
    (rows::stamp(product).filter(|stamp| stamp.streams)).map(|stamp| stamp.kind)
}

/// An order feed's opener, `(kind, body)`, its plugin's id bound ([`crate::OrderFeeds`]).
pub(crate) type OrderOpen =
    Arc<dyn Fn(&str, Value) -> Result<mpsc::Receiver<Fed>, Refusal> + Send + Sync>;

/// An order feed's kind and the row it is of: a plugin lane's `automation`,
/// `None` on an armed child's lane.
pub(crate) type Slot = (String, Option<String>);

/// An open feed's task and, for an order feed, its slot.
type Running = (AbortHandle, Option<Slot>);

/// A run's open feeds, by number.
#[derive(Default, Clone)]
pub(crate) struct Feeds(Arc<Mutex<HashMap<u64, Running>>>);

impl Feeds {
    /// Answers ask `n`, a `stream` or an `unsubscribe`, in `place`, and starts
    /// a stream's feed once its answer is queued.
    pub(crate) fn ask(
        &self,
        n: u64,
        kind: &str,
        body: &Value,
        open: Option<&Open>,
        stdin: &mpsc::UnboundedSender<Line>,
        place: OwnedSemaphorePermit,
    ) {
        if kind == "unsubscribe" {
            let answer = self.unsubscribe(body).map(|()| json!({}));
            let _ = stdin.send(Line::Line(answered(n, answer), Some(place)));
            return;
        }
        match self.open(n, body, open) {
            Err(r) => {
                let _ = stdin.send(Line::Line(answered(n, Err(r)), Some(place)));
            }
            Ok((kind, fed)) => {
                let _ = stdin.send(Line::Line(
                    answered(n, Ok(json!({ "feed": n }))),
                    Some(place),
                ));
                // Held while it spawns: a feed that ends at once removes itself after.
                let mut feeds = lock(&self.0);
                let task = tokio::spawn(self.clone().serve(n, kind, fed, stdin.clone()));
                feeds.insert(n, (task.abort_handle(), None));
            }
        }
    }

    /// Answers ask `n`, a `feed` or `bars` of a row ([`Slot`]), in `place`
    /// with `{<kind>: n}`, ending that row's open feed of that kind, and
    /// frames each line `open` hands it as that line with `<kind>: n`.
    pub(crate) fn order(
        &self,
        n: u64,
        slot: Slot,
        body: Value,
        open: &OrderOpen,
        stdin: &mpsc::UnboundedSender<Line>,
        place: OwnedSemaphorePermit,
    ) {
        let kind = slot.0.as_str();
        let fed = self.admit(n).and_then(|()| open(kind, body));
        let fed = match fed {
            Ok(fed) => fed,
            Err(r) => {
                let _ = stdin.send(Line::Line(answered(n, Err(r)), Some(place)));
                return;
            }
        };
        let mut feeds = lock(&self.0);
        let replaced: Vec<u64> = (feeds.iter())
            .filter(|(_, (_, open))| open.as_ref() == Some(&slot))
            .map(|(m, _)| *m)
            .collect();
        for m in replaced {
            if let Some((task, _)) = feeds.remove(&m) {
                task.abort();
                let why = format!("this row's `{kind}` {n} replaces it");
                let end = ended(m, kind, &Refusal::new(409, "replaced", why));
                let _ = stdin.send(Line::Line(end, None));
            }
        }
        let _ = stdin.send(Line::Line(answered(n, Ok(json!({ kind: n }))), Some(place)));
        let task = tokio::spawn(self.clone().lines(n, kind.to_owned(), fed, stdin.clone()));
        feeds.insert(n, (task.abort_handle(), Some(slot)));
    }

    /// Drops every feed: the run is over.
    pub(crate) fn close(&self) {
        for (_, (task, _)) in lock(&self.0).drain() {
            task.abort();
        }
    }

    fn open(
        &self,
        n: u64,
        body: &Value,
        open: Option<&Open>,
    ) -> Result<(RowKind, mpsc::Receiver<Fed>), Refusal> {
        let bad = |why: String| Refusal::new(400, "bad_ask", why);
        let (Some(product), Some(query)) = (body["product"].as_str(), body["query"].as_str())
        else {
            return Err(bad("a stream is {product, query}, two strings".into()));
        };
        let Some(kind) = kind(product) else {
            return Err(bad(format!(
                "`{product}` does not stream; streamed: {}",
                rows::streamed().collect::<Vec<_>>().join(", ")
            )));
        };
        let Some(open) = open else {
            return Err(crate::process::unknown_ask("stream"));
        };
        let (query, every) = every(product, kind, query)?;
        self.admit(n)?;
        Ok((kind, open(product, &query, every)?))
    }

    /// Whether feed `n` may open: its number new, and fewer than [`FEEDS`] open.
    fn admit(&self, n: u64) -> Result<(), Refusal> {
        let bad = |why: String| Refusal::new(400, "bad_ask", why);
        let feeds = lock(&self.0);
        if feeds.contains_key(&n) {
            return Err(bad(format!("feed {n} is open: number each ask anew")));
        }
        if feeds.len() >= FEEDS {
            return Err(bad(format!(
                "{FEEDS} feeds are open, the most a plugin holds: unsubscribe one first"
            )));
        }
        Ok(())
    }

    fn unsubscribe(&self, body: &Value) -> Result<(), Refusal> {
        let Some(n) = body["feed"].as_u64() else {
            return Err(Refusal::new(
                400,
                "bad_ask",
                "an unsubscribe is {feed}, an integer",
            ));
        };
        let (task, _) = lock(&self.0)
            .remove(&n)
            .ok_or_else(|| Refusal::new(404, "not_listed", format!("feed {n} is not open")))?;
        task.abort();
        Ok(())
    }

    /// Queues `line` while feed `n` is open: an `unsubscribe` answered before
    /// it leaves nothing of the feed after its answer.
    fn say(
        &self,
        n: u64,
        line: String,
        place: Option<OwnedSemaphorePermit>,
        stdin: &mpsc::UnboundedSender<Line>,
    ) {
        let feeds = lock(&self.0);
        if feeds.contains_key(&n) {
            let _ = stdin.send(Line::Line(line, place));
        }
    }

    /// Queues `line` once the feed's one `place` is free.
    async fn send(
        &self,
        n: u64,
        line: String,
        place: &Arc<Semaphore>,
        stdin: &mpsc::UnboundedSender<Line>,
    ) {
        if let Ok(held) = place.clone().acquire_owned().await {
            self.say(n, line, Some(held), stdin);
        }
    }

    async fn serve(
        self,
        n: u64,
        kind: RowKind,
        mut fed: mpsc::Receiver<Fed>,
        stdin: mpsc::UnboundedSender<Line>,
    ) {
        let place = Arc::new(Semaphore::new(1));
        let (mut seq, mut lost) = (1u64, 0u64);
        let end = loop {
            let (knowable_utc, knowable_ms, symbol, decoded) = match fed.recv().await {
                Some(Fed::Arrow {
                    knowable_utc,
                    knowable_ms,
                    symbol,
                    arrow,
                }) => match rows::decode(&arrow) {
                    Ok(decoded) => (knowable_utc, knowable_ms, symbol, decoded),
                    Err(why) => break Refusal::new(502, "bad_reply", why),
                },
                Some(Fed::Json {
                    knowable_utc,
                    knowable_ms,
                    symbol,
                    rows,
                    spot,
                    scope,
                }) => {
                    let decoded = rows::Decoded {
                        rows,
                        spot,
                        scope,
                        cursor: None,
                        tape: rows::Tape::default(),
                    };
                    (knowable_utc, knowable_ms, symbol, decoded)
                }
                Some(Fed::Shut {
                    knowable_ms,
                    symbol,
                    reason,
                }) => {
                    self.send(n, shut(n, knowable_ms, &symbol, &reason), &place, &stdin)
                        .await;
                    continue;
                }
                Some(Fed::Lost(rows)) => {
                    if kind == RowKind::Events {
                        lost += rows;
                    }
                    continue;
                }
                Some(Fed::End(r)) => break r,
                Some(Fed::Line(_)) => break off_its_kind("a product's feed", "a line"),
                None => break Refusal::new(503, "lapsed", "the hub's subscription ended"),
            };
            let step = match kind {
                RowKind::Snapshot => 1,
                RowKind::Events if decoded.rows.is_empty() => continue,
                RowKind::Events => {
                    if lost > 0 {
                        self.send(n, gap(n, seq, lost), &place, &stdin).await;
                        (seq, lost) = (seq + lost, 0);
                    }
                    decoded.rows.len() as u64
                }
            };
            let first = seq;
            seq += step;
            let head = Head {
                n,
                seq: first,
                knowable_utc,
                knowable_ms,
                symbol,
            };
            match framed(head, decoded) {
                Ok(line) => self.send(n, line, &place, &stdin).await,
                Err(r) => break r,
            }
        };
        if lost > 0 {
            self.send(n, gap(n, seq, lost), &place, &stdin).await;
        }
        self.end(n, "feed", &end, &stdin);
    }

    /// Order feed `n` of `kind`: each [`Fed::Line`] framed with `<kind>: n`,
    /// then its end.
    async fn lines(
        self,
        n: u64,
        kind: String,
        mut fed: mpsc::Receiver<Fed>,
        stdin: mpsc::UnboundedSender<Line>,
    ) {
        let place = Arc::new(Semaphore::new(1));
        let end = loop {
            let line = match fed.recv().await {
                Some(Fed::Line(Value::Object(mut line))) => {
                    line.insert(kind.clone(), n.into());
                    Value::Object(line).to_string()
                }
                Some(Fed::Line(_)) => {
                    break off_its_kind("an order feed", "a line that is no object");
                }
                Some(Fed::End(r)) => break r,
                Some(_) => break off_its_kind("an order feed", "a product's rows"),
                None => break Refusal::new(503, "lapsed", "the kernel's order feed ended"),
            };
            if line.len() > MAX_LINE {
                break Refusal::new(
                    413,
                    "too_large",
                    format!("a line is over {} MiB", MAX_LINE >> 20),
                );
            }
            self.send(n, line, &place, &stdin).await;
        };
        self.end(n, &kind, &end, &stdin);
    }

    /// Feed `n`'s `end` frame, keyed `key`, while it is open; then it is closed.
    fn end(&self, n: u64, key: &str, end: &Refusal, stdin: &mpsc::UnboundedSender<Line>) {
        if lock(&self.0).remove(&n).is_some() {
            let _ = stdin.send(Line::Line(ended(n, key, end), None));
        }
    }
}

/// Feed `n`'s `end` frame, keyed `key`.
fn ended(n: u64, key: &str, end: &Refusal) -> String {
    json!({ key: n, "end": { "status": end.status, "error": end.error, "reason": end.reason } })
        .to_string()
}

/// `502 bad_reply`: `feed` was handed `what`, which it does not frame.
fn off_its_kind(feed: &str, what: &str) -> Refusal {
    Refusal::new(502, "bad_reply", format!("{feed} was handed {what}"))
}

/// `query` less its `every`, and `every`: absent, chains' [`EVERY_MS`] and
/// depth's every event; an events product refuses one.
fn every(product: &str, kind: RowKind, query: &str) -> Result<(String, Option<Duration>), Refusal> {
    let bad = |why: String| Refusal::new(400, "bad_ask", why);
    let depth = product == "depth";
    let mut every = (!depth && kind == RowKind::Snapshot).then_some(EVERY_MS);
    let mut kept = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        match pair.split_once('=') {
            Some(("every", _)) if kind == RowKind::Events => {
                return Err(bad(format!(
                    "`{product}` is lossless: every row is sent; `every` does not apply"
                )));
            }
            Some(("every", raw)) => {
                let least = if depth { MIN_DEPTH_EVERY_MS } else { 1000 };
                every = Some(
                    millis(raw)
                        .filter(|ms| (least..=MAX_EVERY_MS).contains(ms))
                        .ok_or_else(|| {
                            bad(format!(
                                "every is seconds to the millisecond, 0.1 to 3600 on depth, 1 to 3600 on chains: not `{raw}`"
                            ))
                        })?,
                );
            }
            _ => kept.push(pair),
        }
    }
    Ok((kept.join("&"), every.map(Duration::from_millis)))
}

/// `raw` seconds, digits with up to three after the point, as milliseconds.
fn millis(raw: &str) -> Option<u64> {
    let (whole, part) = raw.split_once('.').unwrap_or((raw, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(part) || part.len() > 3 {
        return None;
    }
    let part = format!("{part:0<3}");
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(part.parse().ok()?)
}

/// Feed `n`'s `gap` frame naming `lost` rows from `from_seq`.
fn gap(n: u64, from_seq: u64, lost: u64) -> String {
    let to_seq = from_seq + lost - 1;
    json!({ "feed": n, "gap": { "from_seq": from_seq, "to_seq": to_seq } }).to_string()
}

/// A frame's keys before its rows.
struct Head {
    n: u64,
    seq: u64,
    knowable_utc: i64,
    knowable_ms: i64,
    symbol: Option<String>,
}

/// Feed `n`'s `shut` frame: `symbol`'s book is gone.
fn shut(n: u64, knowable_ms: i64, symbol: &str, reason: &str) -> String {
    json!({
        "feed": n,
        "knowable_ms": knowable_ms,
        "knowable_utc": knowable_ms.div_euclid(1000),
        "shut": { "symbol": symbol, "reason": reason },
    })
    .to_string()
}

fn framed(head: Head, decoded: rows::Decoded) -> Result<String, Refusal> {
    let rows::Decoded {
        rows,
        spot,
        scope,
        tape,
        ..
    } = decoded;
    let mut frame = json!({
        "feed": head.n,
        "seq": head.seq,
        "knowable_utc": head.knowable_utc,
        "knowable_ms": head.knowable_ms,
        "rows": rows,
    });
    if let Some(symbol) = head.symbol {
        frame["symbol"] = Value::String(symbol);
    }
    if let Some(spot) = spot {
        frame["spot"] = Value::String(spot);
    }
    if let Some(scope) = scope {
        frame["scope"] = scope;
    }
    tape.stamp(&mut frame);
    let line = frame.to_string();
    if line.len() > MAX_LINE {
        return Err(Refusal::new(
            413,
            "too_large",
            format!(
                "a snapshot is over {} MiB as one line: narrow the stream's query",
                MAX_LINE >> 20
            ),
        ));
    }
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trades frame names its rows' provider, and `sampled` where the kernel says so.
    #[test]
    fn a_frame_names_its_tape() {
        let head = |seq| Head {
            n: 4,
            seq,
            knowable_utc: 1,
            knowable_ms: 1000,
            symbol: None,
        };
        let tape = |provider: &str, sampled| rows::Decoded {
            rows: Vec::new(),
            spot: None,
            scope: None,
            cursor: None,
            tape: rows::Tape {
                provider: Some(provider.into()),
                sampled,
                delay_s: None,
            },
        };
        let frame = |line: String| serde_json::from_str::<Value>(&line).unwrap();
        let whole = frame(framed(head(1), tape("coinbase", false)).unwrap());
        assert_eq!(whole["provider"], "coinbase");
        assert!(whole.get("sampled").is_none(), "absent, not false");
        let part = framed(head(2), tape("robinhood-agentic", true)).unwrap();
        let part = frame(part);
        assert_eq!(
            (&part["provider"], &part["sampled"]),
            (&json!("robinhood-agentic"), &json!(true))
        );
    }

    #[test]
    fn a_depth_every_is_taken_from_a_tenth_of_a_second() {
        let asked = |query| every("depth", RowKind::Snapshot, query);
        assert_eq!(
            asked("symbols=equity:SPY&every=0.1").unwrap(),
            (
                "symbols=equity:SPY".into(),
                Some(Duration::from_millis(100))
            )
        );
        let refused = asked("symbols=equity:SPY&every=0.099").unwrap_err();
        assert_eq!(
            refused.reason,
            "every is seconds to the millisecond, 0.1 to 3600 on depth, 1 to 3600 on chains: not `0.099`"
        );
    }
}
