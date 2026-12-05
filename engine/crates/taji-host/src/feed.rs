//! A run's feeds: each `stream` ask, `{product, query}`, is a [`Stream`] the
//! kernel opens on its hub, answered `{feed: n}` (`n` the ask's number) and
//! then framed `{feed, seq, knowable_utc, knowable_ms, symbol?, rows, spot?,
//! scope?}`, `rows`, `spot` and `scope` decoded from Arrow as a `get` with
//! `rows: true` decodes its reply. The product's kind ([`crate::rows::stamp`])
//! sets the framing. The kernel paces a snapshot product's feed by its `every`
//! (absent, chains' 60 s and depth's every event) and the host frames each
//! item it is handed, `seq` counting frames. An events product's feed is
//! lossless: `seq` is the number of a frame's first row, from 1, and rows the
//! producer lost ([`Fed::Lost`]) take their numbers too, named by a `gap`
//! frame before the next rows. A
//! [`Fed::Shut`] is the frame `{feed, knowable_ms, knowable_utc, shut:
//! {symbol, reason}}`, no `seq`. Every frame awaits the feed's one place, held
//! until written to the process's stdin: the host drops none. The
//! subscription's end is the feed's `end` frame; an `unsubscribe`, or the
//! run's exit ([`Feeds::close`]), drops it unframed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::{MAX_LINE, Refusal};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::AbortHandle;

use crate::process::{Line, answered, lock};
use crate::rows::{self, Kind};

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
}

/// A producer's channel depth.
pub const FED_DEPTH: usize = 4;

/// The kernel's hub subscription for a process's `stream` of `(product,
/// query, every)`, `every` parsed out of `query` (`None`: every event): its
/// snapshots, then its end, on a channel of [`FED_DEPTH`]. Dropping the
/// receiver drops the subscription.
pub type Stream = Arc<
    dyn Fn(String, String, Option<Duration>) -> Result<mpsc::Receiver<Fed>, Refusal> + Send + Sync,
>;

/// A [`Stream`] with its process's grants checked first.
pub(crate) type Open =
    Arc<dyn Fn(&str, &str, Option<Duration>) -> Result<mpsc::Receiver<Fed>, Refusal> + Send + Sync>;

/// Feeds a run holds open at once.
const FEEDS: usize = 16;
/// A chains feed's `every` when its ask names none.
const EVERY_MS: u64 = 60_000;
const MAX_EVERY_MS: u64 = 3_600_000;
/// The least a depth `every` is: the only full-book source's period.
const MIN_DEPTH_EVERY_MS: u64 = 250;

/// How `product` streams; `None` where it does not.
#[must_use]
pub fn kind(product: &str) -> Option<Kind> {
    (rows::stamp(product).filter(|stamp| stamp.streams)).map(|stamp| stamp.kind)
}

/// A run's open feeds, each its task, by number.
#[derive(Default, Clone)]
pub(crate) struct Feeds(Arc<Mutex<HashMap<u64, AbortHandle>>>);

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
                feeds.insert(n, task.abort_handle());
            }
        }
    }

    /// Drops every feed: the run is over.
    pub(crate) fn close(&self) {
        for (_, task) in lock(&self.0).drain() {
            task.abort();
        }
    }

    fn open(
        &self,
        n: u64,
        body: &Value,
        open: Option<&Open>,
    ) -> Result<(Kind, mpsc::Receiver<Fed>), Refusal> {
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
        {
            let feeds = lock(&self.0);
            if feeds.contains_key(&n) {
                return Err(bad(format!("feed {n} is open: number each ask anew")));
            }
            if feeds.len() >= FEEDS {
                return Err(bad(format!(
                    "{FEEDS} feeds are open, the most a plugin holds: unsubscribe one first"
                )));
            }
        }
        Ok((kind, open(product, &query, every)?))
    }

    fn unsubscribe(&self, body: &Value) -> Result<(), Refusal> {
        let Some(n) = body["feed"].as_u64() else {
            return Err(Refusal::new(
                400,
                "bad_ask",
                "an unsubscribe is {feed}, an integer",
            ));
        };
        let task = lock(&self.0)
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
        kind: Kind,
        mut fed: mpsc::Receiver<Fed>,
        stdin: mpsc::UnboundedSender<Line>,
    ) {
        let place = Arc::new(Semaphore::new(1));
        let (mut seq, mut lost) = (1u64, 0u64);
        let end = loop {
            let (knowable_utc, knowable_ms, symbol, rows, spot, scope) = match fed.recv().await {
                Some(Fed::Arrow {
                    knowable_utc,
                    knowable_ms,
                    symbol,
                    arrow,
                }) => match rows::decode(&arrow) {
                    Ok(d) => (knowable_utc, knowable_ms, symbol, d.rows, d.spot, d.scope),
                    Err(why) => break Refusal::new(502, "bad_reply", why),
                },
                Some(Fed::Json {
                    knowable_utc,
                    knowable_ms,
                    symbol,
                    rows,
                    spot,
                    scope,
                }) => (knowable_utc, knowable_ms, symbol, rows, spot, scope),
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
                    if kind == Kind::Events {
                        lost += rows;
                    }
                    continue;
                }
                Some(Fed::End(r)) => break r,
                None => break Refusal::new(503, "lapsed", "the hub's subscription ended"),
            };
            let step = match kind {
                Kind::Snapshot => 1,
                Kind::Events if rows.is_empty() => continue,
                Kind::Events => {
                    if lost > 0 {
                        self.send(n, gap(n, seq, lost), &place, &stdin).await;
                        (seq, lost) = (seq + lost, 0);
                    }
                    rows.len() as u64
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
            match framed(head, rows, spot, scope) {
                Ok(line) => self.send(n, line, &place, &stdin).await,
                Err(r) => break r,
            }
        };
        if lost > 0 {
            self.send(n, gap(n, seq, lost), &place, &stdin).await;
        }
        let end = json!({ "feed": n, "end": { "status": end.status, "error": end.error, "reason": end.reason } });
        self.say(n, end.to_string(), None, &stdin);
        lock(&self.0).remove(&n);
    }
}

/// `query` less its `every`, and `every`: absent, chains' [`EVERY_MS`] and
/// depth's every event; an events product refuses one.
fn every(product: &str, kind: Kind, query: &str) -> Result<(String, Option<Duration>), Refusal> {
    let bad = |why: String| Refusal::new(400, "bad_ask", why);
    let depth = product == "depth";
    let mut every = (!depth && kind == Kind::Snapshot).then_some(EVERY_MS);
    let mut kept = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        match pair.split_once('=') {
            Some(("every", _)) if kind == Kind::Events => {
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
                                "every is seconds to the millisecond, 0.25 to 3600 on depth, 1 to 3600 on chains: not `{raw}`"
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

fn framed(
    head: Head,
    rows: Vec<Value>,
    spot: Option<String>,
    scope: Option<Value>,
) -> Result<String, Refusal> {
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
