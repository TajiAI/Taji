//! A process plugin's `stream` ask in the kernel ([`taji_host::Stream`]) for a
//! streamed product ([`taji_host::kind`]): it tries the hub's live
//! subscription first, the one a `get/<product>?hold=` read attaches to, its
//! query read as that read's ([`super::data::live_ask`]), and pumps it into the
//! feed until the feed's receiver drops, which drops the subscription. An
//! equity's `trades` or `depth` ask naming no `session` reads `24h`, the whole
//! tape, because a plugin product is one series whatever session its
//! subscribers chart.
//!
//! An events product (`trades`) is lossless: each print's rows wait in arrival
//! order, at most [`HELD`] of them, and go out [`FRAME`] at most a frame,
//! stamped when sent. A row arriving past [`HELD`], and each print the hub's
//! own lag dropped, is counted into a [`Fed::Lost`] in its place in that order.
//! A frame holds one provider's prints, its metadata naming it (`provider`)
//! and saying `sampled` (`"true"`) where that provider's tape of the item's
//! class is a conflated sample ([`taji_trading::hub::sampled`]); a process's
//! `get` of `trades` says so too ([`sampled_get`]).
//!
//! A chain folds by each row's `contract`, and says each underlying's
//! `delay_s` where its newest batch's feed is delayed, as a `get/chains` page
//! does ([`chain_late`]). Its folded state goes out, stamped
//! now, on an update in a later `every` cell of UTC ms than the last one sent;
//! an update in the same cell, or one the full channel turned away, waits for
//! the next. A chain carries each underlying's spot, from the quote hold a
//! watch on it shares ([`crate::watches::latest_spot`]): its cell's frame
//! waits for every underlying's until the cell closes, then goes out stamped
//! at its last update with `null` for each spot still missing.
//!
//! A depth frame is one symbol's book, named in `symbol`, folded by `ticks`
//! and `levels` as `GET /get/depth` reads them, with its own provider's book
//! scope (`scope`) where one is stated. With `every`, each symbol's books fold
//! into a [`Slice`] closing on the UTC grid of `every`: at each close every
//! known symbol (a book seen since open or its last `shut`) frames, unchanged
//! ones included, its rows' `ts_init` and its `knowable_ms` the close. A book
//! on another grid closes its symbol's slice at once, stamped at its receipt.
//! One closed slice waits at a time: a newer close replaces it while none of
//! its frames has gone out, so a slow consumer loses whole slices, never one
//! symbol's. Without `every`, each book frames as the fold gives it (`peak`
//! null), stamped at its receipt, and replaces its symbol's unsent frame. A
//! symbol's `Shut` frames its open
//! slice, then [`Fed::Shut`], and drops its book until the next; a `Lapsed`
//! does the same and reopens that symbol alone after 1 s, doubling to 60 s
//! until a book comes. Every end follows a frame of each open slice.
//! `extended=1` (with `every` and `ticks`) caps each slice at its provider's
//! book scope `levels` ([`Slice::capped`]): a level that left a full side's
//! window frames on at its last size and `confirmed` until restated,
//! crossed, `KEPT_NS` old, its book lost or its symbol `shut`.
//!
//! Where no source streams a snapshot product (`ReadError::NotServed`; a
//! `by_order` ask is refused instead, a polled read cannot carry the word), the
//! feed polls `GET /get/<product>?<query>` (`Scope::Local`,
//! [`super::ws::get_reply`]), a chain's with `store_only=1` since a plugin
//! reads a stored product from the store alone, once at open and then on
//! each multiple of `every` ([`POLLED`] where a depth ask names none, and
//! under 1 s refused: a venue is not polled faster) of UTC. A chain the
//! store does not hold is `409 fetch_first`, which ends the feed. It hands on an Arrow answer, a depth one as a
//! frame a symbol, stamped at its newest knowable ms ([`taji_host::stamp`])
//! and only where that is in a later cell than the last handed on of it. A
//! transient refusal (408, 429, a 5xx but 501) skips its cell, the
//! [`TRANSIENT_CELLS`]th in a row ending the feed; any other reply ends it. An
//! events product no source streams is refused: a sample of prints is not
//! lossless.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use arrow::array::AsArray;
use arrow::datatypes::{DataType, Int64Type, TimeUnit, TimestampMicrosecondType};
use arrow::record_batch::RecordBatch;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::read::{self, meta as read_meta};
use taji_brokerage::{
    DataProduct, EquitySession, Policy, ProviderId, ReadError, StreamAsk, Subject, Update,
};
use taji_host::{FED_DEPTH, Fed, RowKind};
use taji_plugin::{Refusal, Scope};
use taji_trading::depth::Slice;
use taji_trading::hub::{Feed, HistoryPlane};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::data::{
    ARROW, DELAY_S, DepthFold, Words, asked_product, bad_ask, chain_late, live_ask, live_shape,
    live_words, read_refusal,
};
use super::ws::{Wired, get_reply};
use super::{Reply, Request};

/// Rows of an events product a feed holds unsent.
const HELD: usize = 65_536;
/// Rows of an events product a frame carries.
const FRAME: usize = 4_096;
/// Polled cells in a row answered transiently that end a feed: a fault that
/// never clears (a plugin's malformed answer, a panicking handler) still ends.
const TRANSIENT_CELLS: u32 = 3;
/// A feed's `every` where its ask names none: a polled depth's, a poll having
/// no events to frame each of (chains always name one, the host's default;
/// trades have no cells).
const POLLED: Duration = Duration::from_secs(60);
/// A lapsed depth symbol's first wait before it reopens, doubling to [`REOPEN_MAX`].
const REOPEN: Duration = Duration::from_secs(1);
const REOPEN_MAX: Duration = Duration::from_secs(60);

/// A frame's metadata key naming its rows' provider.
const PROVIDER: &str = "provider";
/// A frame's metadata key, `"true"` where its rows are a sampled tape.
const SAMPLED: &str = "sampled";

/// A process's `get` of `product` answered `reply`, stating [`SAMPLED`] where
/// it is `trades` whose one item's provider samples that item's class's tape.
pub(crate) fn sampled_get(product: &str, reply: Reply) -> Reply {
    if product != DataProduct::Trades.wire() || reply.status != 200 || reply.content_type != ARROW {
        return reply;
    }
    let Ok(answer) = arrow::ipc::reader::StreamReader::try_new(reply.body.as_slice(), None) else {
        return reply;
    };
    let metadata = answer.schema().metadata().clone();
    let one = |key: &str| -> Option<(String, Value)> {
        let Ok(Value::Object(by)) = serde_json::from_str(metadata.get(key)?) else {
            return None;
        };
        (by.len() == 1).then(|| by.into_iter().next()).flatten()
    };
    let class = one("source").and_then(|(item, _)| item.parse::<Subject>().ok()?.class());
    let provider = (metadata.get(PROVIDER))
        .and_then(|word| match one(PROVIDER) {
            Some((_, Value::String(word))) => Some(word),
            Some(_) => None,
            None => Some(word.clone()),
        })
        .and_then(|word| ProviderId::from_wire(&word));
    let (Some(class), Some(provider)) = (class, provider) else {
        return reply;
    };
    if !taji_trading::hub::sampled(provider, class, DataProduct::Trades) {
        return reply;
    }
    let Ok(rows) = read::decode_ipc(&reply.body) else {
        return reply;
    };
    let mut metadata = rows.schema().metadata().clone();
    metadata.insert(SAMPLED.to_string(), "true".to_string());
    let schema = rows.schema().as_ref().clone().with_metadata(metadata);
    Reply {
        body: read::encode_ipc(
            &rows
                .with_schema(Arc::new(schema))
                .expect("the same columns"),
        ),
        ..reply
    }
}

/// A process's `stream` asks, opened on the hub `wire` holds once served;
/// before then, `503 starting`.
pub(crate) fn stream(wire: Wired) -> taji_host::Stream {
    stream_on(wire, Arc::new(utc_ns))
}

/// UTC ns since the epoch, read at each use; tests replace it to move it.
type Now = Arc<dyn Fn() -> u128 + Send + Sync>;

fn utc_ns() -> u128 {
    (taji_types::clock::system_now().duration_since(UNIX_EPOCH))
        .unwrap_or_default()
        .as_nanos()
}

/// What the kernel answers a plugin's input `stream` before any hub, `None`
/// where it opens: `taji plugin check` replays each ask through it.
pub(crate) fn refusal(product: &str, query: &str, every: Option<Duration>) -> Option<Refusal> {
    input(product, query, every).err()
}

/// What the hub refuses a plugin's `get` for its words, `None` where it reads
/// it: `taji plugin check` asks it of each. A stored product's is read off the
/// store alone, as [`taji_host`] asks it. Its `provider` is not judged, the
/// plugin's own source, which a check does not seat. The clock is `newest`, the
/// fixture's last batch, or today's for an ask naming a later instant; a span
/// ending before its `from`, where a walk back over fixtures ends, is judged as
/// a second's.
pub(crate) fn get_refusal(product: &str, query: &str, newest: i64) -> Option<Refusal> {
    if let Err(refused) = taji_host::sums_nothing(product, query) {
        return Some(refused);
    }
    let asked = asked_product(product)?;
    let words = Words::new(query);
    let [from, to, at] = ["from", "to", "at"].map(|key| words.seconds(key).ok().flatten());
    let ended = from.filter(|from| to.into_iter().chain(at).any(|end| end <= *from));
    let now = match ended {
        Some(from) => from + 1,
        None if [from, to, at].into_iter().flatten().any(|t| t >= newest) => {
            newest.max(taji_types::clock::now().as_second())
        }
        None => newest,
    };
    let mut judged: Vec<&str> = (query.split('&'))
        .filter(|pair| match pair.split_once('=').map(|(key, _)| key) {
            Some("provider") => false,
            Some("to" | "at") => ended.is_none(),
            _ => true,
        })
        .collect();
    if matches!(asked, DataProduct::Bars | DataProduct::Chains)
        && words.field("store_only").is_none()
    {
        judged.push("store_only=1");
    }
    super::data::refusal(asked, &judged.join("&"), now).map(|reply| refused(&reply))
}

/// A plugin's input ask read as the kernel reads it before any hub: its kind,
/// its words and shape (an unnamed equity session is `24h`), its depth folds.
fn input(
    product: &str,
    query: &str,
    every: Option<Duration>,
) -> Result<(RowKind, DataProduct, Option<Books>), Refusal> {
    let (Some(kind), Some(data)) = (taji_host::kind(product), DataProduct::of_wire(product)) else {
        return Err(Refusal::new(
            400,
            "bad_ask",
            format!("`{product}` does not stream"),
        ));
    };
    live_words(data, query).map_err(|r| refused(&r))?;
    let words = Words::new(query);
    live_shape(data, &words, Some(EquitySession::H24)).map_err(|r| refused(&r))?;
    let books = (data == DataProduct::Depth)
        .then(|| Books::new(&words, every))
        .transpose()?;
    Ok((kind, data, books))
}

/// [`stream`] stamping by `now`.
fn stream_on(wire: Wired, now: Now) -> taji_host::Stream {
    Arc::new(move |product, query, every, fills| {
        let Some((token, answer, plane)) = wire.get() else {
            return Err(Refusal::new(
                503,
                "starting",
                "Taji's wire is not answering reads yet",
            ));
        };
        let (kind, data, books) = input(&product, &query, every)?;
        let words = Words::new(&query);
        let (ask, policy, _) = live_ask(plane.as_ref(), data, &words, Some(EquitySession::H24))
            .map_err(|r| refused(&r))?;
        let feed = match plane.stream(&ask, &policy) {
            Ok(feed) => feed,
            Err(ReadError::NotServed { .. }) if kind == RowKind::Snapshot && !policy.by_order => {
                if books.as_ref().is_some_and(|books| books.extended) {
                    return Err(Refusal::new(
                        400,
                        "bad_ask",
                        "extended needs a streamed depth source; this one is polled",
                    ));
                }
                if books.is_some() && every.is_some_and(|every| every < Duration::from_secs(1)) {
                    return Err(Refusal::new(
                        400,
                        "bad_ask",
                        "every under 1 s needs a streamed depth source; this one is polled",
                    ));
                }
                let (fed, snapshots) = mpsc::channel(FED_DEPTH);
                let ask = Polled {
                    // A depth answer frames a symbol apart.
                    items: if books.is_some() {
                        ask.symbols
                    } else {
                        Vec::new()
                    },
                    product,
                    // A chain is a stored product: a cell reads the store
                    // alone, as the plugin's `get` of it does, unless the
                    // stream began while the kernel read one of its figures.
                    query: if data == DataProduct::Chains && !fills {
                        format!("{query}&store_only=1")
                    } else {
                        query
                    },
                    token: token.clone(),
                    answer: answer.clone(),
                };
                tokio::spawn(poll(ask, every.unwrap_or(POLLED), fed, now.clone()));
                return Ok(snapshots);
            }
            Err(e) => return Err(refused(&read_refusal(e))),
        };
        let (fed, snapshots) = mpsc::channel(FED_DEPTH);
        if let Some(books) = books {
            let reopen = Reopen {
                plane: plane.clone(),
                ask,
                policy,
            };
            tokio::spawn(depth(feed, books, reopen, fed, now.clone()));
            return Ok(snapshots);
        }
        let source = match data {
            DataProduct::Trades => Source::Trades(Tape::default()),
            _ => Source::Chains {
                chain: BTreeMap::new(),
                grants: plane.grants(),
                late: BTreeMap::new(),
                spots: (ask.symbols.iter())
                    .map(|symbol| {
                        let quotes = plane
                            .stream(&crate::watches::ask(symbol, EquitySession::H24), &policy)
                            .map_err(|e| refused(&read_refusal(e)))?;
                        Ok(Spot {
                            underlying: symbol.to_string(),
                            quotes,
                            newest: i64::MIN,
                            at: None,
                        })
                    })
                    .collect::<Result<_, Refusal>>()?,
            },
        };
        let every = every.unwrap_or(POLLED);
        tokio::spawn(pump(feed, source, every, fed, now.clone()));
        Ok(snapshots)
    })
}

/// A read refusal's status, `error` and `reason`.
pub(super) fn refused(reply: &Reply) -> Refusal {
    let said: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    Refusal::new(
        reply.status,
        said["error"].as_str().unwrap_or_default(),
        said["reason"].as_str().unwrap_or_default(),
    )
}

/// One underlying's quote hold and the spot it last gave.
struct Spot {
    underlying: String,
    quotes: Feed,
    /// The newest trade time `at` took ([`crate::watches::latest_spot`]).
    newest: i64,
    at: Option<Decimal>,
}

impl Spot {
    /// Takes in what the quote hold has since the last take.
    fn refresh(&mut self) -> Result<(), String> {
        if let Some(at) = crate::watches::latest_spot(&mut self.quotes, &mut self.newest)? {
            self.at = Some(at);
        }
        Ok(())
    }

    /// Takes `update`, which `recv` took off the quote hold, by
    /// [`crate::watches::take_spot`], then the rest the hold has.
    fn took(&mut self, update: &Update) -> Result<(), String> {
        let (mut last, mut mid) = (None, None);
        if let Some(at) = crate::watches::take_spot(update, &mut self.newest, &mut last, &mut mid)?
        {
            self.at = Some(at);
        }
        self.refresh()
    }
}

/// A snapshot cell whose frame has not gone out.
struct Due {
    cell: i64,
    /// The UTC ms its state last moved.
    at: i64,
    /// When the cell closes, on tokio's clock.
    close: tokio::time::Instant,
}

/// An events feed's unsent rows and losses, in arrival order.
#[derive(Default)]
struct Tape {
    queue: VecDeque<Taped>,
    /// Rows in `queue`.
    held: usize,
}

enum Taped {
    Rows(RecordBatch, Teller),
    Lost(u64),
}

/// Whose prints rows are, and whether that tape is a sample.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Teller {
    provider: ProviderId,
    sampled: bool,
}

impl Teller {
    fn of(tick: &taji_brokerage::TradeTick) -> Self {
        let sampled = taji_trading::hub::sampled(tick.provider, tick.class, DataProduct::Trades);
        Self {
            provider: tick.provider,
            sampled,
        }
    }

    /// `rows` with its metadata naming it.
    fn told(self, rows: RecordBatch) -> RecordBatch {
        let mut metadata = rows.schema().metadata().clone();
        metadata.insert(PROVIDER.to_string(), self.provider.wire().to_string());
        if self.sampled {
            metadata.insert(SAMPLED.to_string(), "true".to_string());
        }
        let schema = rows.schema().as_ref().clone().with_metadata(metadata);
        rows.with_schema(Arc::new(schema))
            .expect("the same columns")
    }
}

impl Tape {
    /// Holds `batch`'s rows, `teller`'s, up to [`HELD`], counting the rest lost.
    fn rows(&mut self, batch: &RecordBatch, teller: Teller) {
        let kept = batch.num_rows().min(HELD - self.held);
        if kept > 0 {
            self.held += kept;
            self.queue
                .push_back(Taped::Rows(batch.slice(0, kept), teller));
        }
        self.lost((batch.num_rows() - kept) as u64);
    }

    fn lost(&mut self, n: u64) {
        match self.queue.back_mut() {
            _ if n == 0 => {}
            Some(Taped::Lost(was)) => *was += n,
            _ => self.queue.push_back(Taped::Lost(n)),
        }
    }

    /// The oldest loss, else up to [`FRAME`] rows of one teller as one Arrow frame.
    fn next(&mut self, knowable_ms: i64) -> Option<Fed> {
        let teller = match self.queue.front()? {
            Taped::Lost(n) => {
                let n = *n;
                self.queue.pop_front();
                return Some(Fed::Lost(n));
            }
            Taped::Rows(_, teller) => *teller,
        };
        let mut batches = Vec::new();
        let mut taken = 0;
        while taken < FRAME
            && let Some(Taped::Rows(batch, by)) = self.queue.front_mut()
            && *by == teller
        {
            let take = batch.num_rows().min(FRAME - taken);
            batches.push(batch.slice(0, take));
            if take == batch.num_rows() {
                self.queue.pop_front();
            } else {
                *batch = batch.slice(take, batch.num_rows() - take);
            }
            taken += take;
        }
        let first = batches.first()?;
        self.held -= taken;
        let rows = arrow::compute::concat_batches(&first.schema(), &batches)
            .expect("one product's rows share its schema");
        let rows = teller.told(rows);
        Some(Fed::Arrow {
            knowable_utc: knowable_ms.div_euclid(1000),
            knowable_ms,
            symbol: None,
            arrow: read::encode_ipc(&rows),
        })
    }
}

/// A feed's per-product state.
enum Source {
    Trades(Tape),
    Chains {
        /// The newest row a contract.
        chain: BTreeMap<String, RecordBatch>,
        /// What a batch's delay is judged by ([`chain_late`]).
        grants: taji_trading::hub::grants::Grants,
        /// Each underlying's seconds late, off its newest batch; absent live.
        late: BTreeMap<String, i64>,
        spots: Vec<Spot>,
    },
}

impl Source {
    /// Takes `update` in; whether a snapshot's state moved.
    fn take(&mut self, update: Update) -> bool {
        match (self, update) {
            (Self::Trades(tape), Update::Trade(tick)) => {
                tape.rows(
                    &read::trades_batch(std::slice::from_ref(&tick)),
                    Teller::of(&tick),
                );
            }
            (Self::Trades(tape), Update::Lost { n, .. }) => tape.lost(n),
            (
                Self::Chains {
                    chain,
                    grants,
                    late,
                    ..
                },
                Update::Batch {
                    batch,
                    symbol,
                    provider,
                    ..
                },
            ) => {
                match chain_late(&batch, provider, symbol.class(), grants) {
                    Some(delay_s) => late.insert(symbol.to_string(), delay_s),
                    None => late.remove(&symbol.to_string()),
                };
                let contracts =
                    (batch.column_by_name("contract")).and_then(|c| c.as_string_opt::<i32>());
                for (at, contract) in contracts.into_iter().flatten().enumerate() {
                    chain.insert(contract.unwrap_or_default().to_string(), batch.slice(at, 1));
                }
                return true;
            }
            _ => {}
        }
        false
    }

    fn pending(&self) -> bool {
        matches!(self, Self::Trades(tape) if !tape.queue.is_empty())
    }

    /// Waits for a price on an underlying still without a spot; never, for
    /// trades or a chain holding every spot.
    async fn quoted(&mut self) -> Result<(), String> {
        let Self::Chains { spots, .. } = self else {
            return std::future::pending().await;
        };
        let waiting: Vec<_> = (spots.iter_mut())
            .filter(|spot| spot.at.is_none())
            .map(|spot| {
                Box::pin(async move {
                    match spot.quotes.recv().await {
                        Some(update) => (update, spot),
                        None => std::future::pending().await,
                    }
                })
            })
            .collect();
        if waiting.is_empty() {
            return std::future::pending().await;
        }
        let ((update, spot), ..) = futures_util::future::select_all(waiting).await;
        spot.took(&update)
    }

    /// A chain's folded state; `None` before its first rows, or, `whole`,
    /// before every spot.
    fn snapshot(&mut self, whole: bool) -> Result<Option<RecordBatch>, Refusal> {
        let Self::Chains {
            chain, spots, late, ..
        } = self
        else {
            return Ok(None);
        };
        for spot in spots.iter_mut() {
            spot.refresh()
                .map_err(|reason| Refusal::new(503, "lapsed", reason))?;
        }
        if whole && spots.iter().any(|spot| spot.at.is_none()) {
            return Ok(None);
        }
        let by: serde_json::Map<String, Value> = (spots.iter())
            .map(|spot| {
                let at = spot.at.map(|at| at.to_string());
                (spot.underlying.clone(), json!(at))
            })
            .collect();
        let Some(first) = chain.values().next() else {
            return Ok(None);
        };
        let mut metadata = first.schema().metadata().clone();
        metadata.insert(read_meta::SPOT.to_string(), Value::Object(by).to_string());
        if !late.is_empty() {
            metadata.insert(DELAY_S.to_string(), json!(late).to_string());
        }
        let schema = first.schema().as_ref().clone().with_metadata(metadata);
        arrow::compute::concat_batches(&Arc::new(schema), chain.values())
            .map(Some)
            .map_err(|why| Refusal::new(502, "bad_reply", why.to_string()))
    }
}

fn ms(ns: u128) -> i64 {
    i64::try_from(ns / 1_000_000).unwrap_or(i64::MAX)
}

/// `every` in ms, at least 1.
fn every_ms(every: Duration) -> i64 {
    i64::try_from(every.as_millis()).unwrap_or(i64::MAX).max(1)
}

/// `feed` into `fed` as `source` frames it, then its end. Returns, dropping
/// `feed`, once `fed`'s receiver drops.
async fn pump(
    mut feed: Feed,
    mut source: Source,
    every: Duration,
    fed: mpsc::Sender<Fed>,
    now: Now,
) {
    let every_ms = every_ms(every);
    let mut sent: Option<i64> = None;
    let mut due: Option<Due> = None;
    let end = loop {
        let close = (due.as_ref()).map_or_else(tokio::time::Instant::now, |due| due.close);
        let (mut got, mut fired) = (None, false);
        tokio::select! {
            () = fed.closed() => return,
            update = feed.recv() => match update {
                Some(Update::Refused(missing)) => break refused(&read_refusal(missing.error)),
                Some(Update::Lapsed { reason, .. }) => break Refusal::new(503, "lapsed", reason),
                None => break Refusal::new(503, "lapsed", "the hub's subscription ended"),
                Some(update) => got = Some(update),
            },
            priced = source.quoted(), if due.is_some() => {
                if let Err(reason) = priced {
                    break Refusal::new(503, "lapsed", reason);
                }
            }
            () = tokio::time::sleep_until(close), if due.is_some() => fired = true,
            place = fed.reserve(), if source.pending() => {
                let Ok(place) = place else { return };
                if let Source::Trades(tape) = &mut source
                    && let Some(next) = tape.next(ms(now()))
                {
                    place.send(next);
                }
            }
        }
        let at_ms = ms(now());
        let cell = at_ms.div_euclid(every_ms);
        // A closed cell frames before an update of the next joins its state.
        if fired || due.as_ref().is_some_and(|due| cell > due.cell) {
            match settle(&mut source, &mut due, &mut sent, true, at_ms, &fed) {
                Ok(()) => {}
                Err(None) => return,
                Err(Some(end)) => break end,
            }
        }
        if let Some(update) = got
            && source.take(update)
            && sent.is_none_or(|last| cell > last)
        {
            due.get_or_insert_with(|| Due {
                cell,
                at: at_ms,
                close: tokio::time::Instant::now() + next_grid(now(), every),
            })
            .at = at_ms;
        }
        match settle(&mut source, &mut due, &mut sent, false, at_ms, &fed) {
            Ok(()) => {}
            Err(None) => return,
            Err(Some(end)) => break end,
        }
    };
    // Rows that arrived before the end still go out.
    while let Source::Trades(tape) = &mut source
        && let Some(next) = tape.next(ms(now()))
    {
        if fed.send(next).await.is_err() {
            return;
        }
    }
    let _ = fed.send(Fed::End(end)).await;
}

/// Frames `due`'s cell into `fed` once every spot is held or, `closed`, with
/// `null` for each still missing, stamped at its last update; `Err(None)`
/// once `fed`'s receiver dropped.
fn settle(
    source: &mut Source,
    due: &mut Option<Due>,
    sent: &mut Option<i64>,
    closed: bool,
    now_ms: i64,
    fed: &mpsc::Sender<Fed>,
) -> Result<(), Option<Refusal>> {
    let Some(was) = due else { return Ok(()) };
    let Some(rows) = source.snapshot(!closed).map_err(Some)? else {
        return Ok(());
    };
    let knowable_ms = if closed { was.at } else { now_ms };
    let arrow = read::encode_ipc(&rows);
    match fed.try_send(Fed::Arrow {
        knowable_utc: knowable_ms.div_euclid(1000),
        knowable_ms,
        symbol: None,
        arrow,
    }) {
        Ok(()) => *sent = Some(was.cell),
        // The full channel turned it away: the next update frames.
        Err(mpsc::error::TrySendError::Full(_)) => {}
        Err(mpsc::error::TrySendError::Closed(_)) => return Err(None),
    }
    *due = None;
    Ok(())
}

/// A known depth symbol's open slice and its book scope, as the JSON its frames state.
struct Known {
    slice: Slice,
    scope: Option<String>,
}

/// A depth feed's books and its frames not yet sent.
struct Books {
    /// The slices' grid; `None`, a frame a book.
    every: Option<Duration>,
    ticks: Option<u16>,
    levels: Option<u16>,
    /// `extended=1`: each slice capped at its provider's levels a side.
    extended: bool,
    /// With `every`, each symbol with a book since open or its last `shut`.
    known: BTreeMap<String, Known>,
    /// Frames going out in order: a slice partly sent, a book, a flush, a shut.
    sending: VecDeque<Fed>,
    /// The newest closed slice, none of it sent.
    closed: Vec<Fed>,
}

impl Books {
    /// `words`' `ticks` and `levels`, read as `GET /get/depth` reads them, and `extended`,
    /// which only a slice (`every` and `ticks`) has the memory for.
    fn new(words: &Words, every: Option<Duration>) -> Result<Self, Refusal> {
        let (ticks, levels) = (words.field("ticks"), words.field("levels"));
        DepthFold::of(ticks, levels).map_err(|why| refused(&bad_ask(why)))?;
        let extended = words.field("extended") == Some("1");
        if extended && (every.is_none() || ticks.is_none()) {
            return Err(Refusal::new(
                400,
                "bad_ask",
                "extended keeps the levels a slice saw: it needs every and ticks",
            ));
        }
        let count = |raw: Option<&str>| raw.map(|raw| raw.parse().expect("DepthFold took it"));
        Ok(Self {
            every,
            ticks: count(ticks),
            levels: count(levels),
            extended,
            known: BTreeMap::new(),
            sending: VecDeque::new(),
            closed: Vec::new(),
        })
    }

    /// Takes `symbol`'s `book` from `provider` in, received at `now`.
    fn book(&mut self, symbol: Subject, provider: ProviderId, book: &RecordBatch, now: u128) {
        let key = symbol.to_string();
        // A batch's own scope, as the plugin states it, else its provider's.
        let scope = book
            .schema()
            .metadata()
            .get(read_meta::SCOPE)
            .cloned()
            .or_else(|| {
                let class = symbol.class()?;
                Some(json!(taji_trading::hub::book_scope(provider, class)?).to_string())
            });
        let (ticks, levels) = (self.ticks, self.levels);
        if self.every.is_none() {
            let rows = match ticks {
                Some(ticks) => taji_trading::depth::fold(&symbol, book, ticks, levels),
                // As sent, its first `levels` rows a side.
                None => {
                    let mut one = Slice::new(symbol, None, levels);
                    one.take(book);
                    one.close(nanos(now))
                }
            };
            self.sending
                .retain(|fed| !matches!(fed, Fed::Arrow { symbol: Some(s), .. } if *s == key));
            self.sending
                .push_back(framed(&key, &rows, scope.as_deref(), ms(now)));
            return;
        }
        let known = self.known.entry(key.clone()).or_insert_with(|| Known {
            slice: Slice::new(symbol, ticks, levels),
            scope: scope.clone(),
        });
        (known.slice).capped(
            scope
                .as_deref()
                .filter(|_| self.extended)
                .and_then(|scope| serde_json::from_str::<serde_json::Value>(scope).ok())
                .and_then(|scope| scope["levels"].as_u64())
                .and_then(|levels| u16::try_from(levels).ok()),
        );
        let early = (known.slice.take(book))
            .map(|rows| framed(&key, &rows, known.scope.as_deref(), ms(now)));
        known.scope = scope;
        if let Some(early) = early {
            self.commit();
            self.sending.push_back(early);
        }
    }

    /// Closes every known slice at `close`, replacing the last closed slice.
    fn close(&mut self, close: u128) {
        self.closed = (self.known.iter_mut())
            .map(|(key, known)| {
                let rows = known.slice.close(nanos(close));
                framed(key, &rows, known.scope.as_deref(), ms(close))
            })
            .collect();
    }

    /// `symbol`'s book is gone at `now` for `reason`: its open slice frames,
    /// then its `shut`.
    fn shut(&mut self, symbol: &Subject, reason: String, now: u128) {
        let key = symbol.to_string();
        self.commit();
        if let Some(known) = self.known.remove(&key) {
            self.flush(&key, known, now);
        }
        self.sending.push_back(Fed::Shut {
            knowable_ms: ms(now),
            symbol: key,
            reason,
        });
    }

    /// Every open slice framed at `now`, before an end.
    fn end(&mut self, now: u128) {
        self.commit();
        for (key, known) in std::mem::take(&mut self.known) {
            self.flush(&key, known, now);
        }
    }

    /// `known`'s open slice framed at `now`.
    fn flush(&mut self, key: &str, mut known: Known, now: u128) {
        let rows = known.slice.close(nanos(now));
        (self.sending).push_back(framed(key, &rows, known.scope.as_deref(), ms(now)));
    }

    /// The closed slice joins the frames going out: it can no longer be replaced.
    fn commit(&mut self) {
        self.sending.extend(self.closed.drain(..));
    }

    fn waiting(&self) -> bool {
        !self.sending.is_empty() || !self.closed.is_empty()
    }

    fn next(&mut self) -> Option<Fed> {
        if self.sending.is_empty() {
            self.commit();
        }
        self.sending.pop_front()
    }
}

fn nanos(ns: u128) -> i64 {
    i64::try_from(ns).unwrap_or(i64::MAX)
}

/// `symbol`'s depth frame of `rows`, stating `scope`, knowable at `knowable_ms`.
fn framed(symbol: &str, rows: &RecordBatch, scope: Option<&str>, knowable_ms: i64) -> Fed {
    let mut rows = rows.clone();
    if let Some(scope) = scope {
        let mut metadata = rows.schema().metadata().clone();
        metadata.insert(read_meta::SCOPE.to_string(), scope.to_string());
        let schema = rows.schema().as_ref().clone().with_metadata(metadata);
        rows = RecordBatch::try_new(Arc::new(schema), rows.columns().to_vec())
            .expect("the same fields");
    }
    Fed::Arrow {
        knowable_utc: knowable_ms.div_euclid(1000),
        knowable_ms,
        symbol: Some(symbol.to_string()),
        arrow: read::encode_ipc(&rows),
    }
}

/// What reopens a lapsed depth symbol: the stream's plane, ask and policy.
struct Reopen {
    plane: Arc<dyn HistoryPlane>,
    ask: StreamAsk,
    policy: Policy,
}

/// The close after UTC `at` ns on the grid of `every`: on tokio's clock, and
/// as UTC ns.
fn next_close(at: u128, every: Duration) -> (Instant, u128) {
    let wait = next_grid(at, every);
    (Instant::now() + wait, at + wait.as_nanos())
}

/// Closes `books`' slices at the last close on the grid of `every` at or
/// before UTC `at` ns; the next close.
fn close_slices(books: &mut Books, every: Option<Duration>, at: u128) -> Option<(Instant, u128)> {
    let every = every?;
    books.close(at - at % every.as_nanos());
    Some(next_close(at, every))
}

/// The next update of any of `feeds`, and which one gave it.
async fn recv_any(feeds: &mut [(Option<String>, Feed)]) -> (Option<Update>, usize) {
    let all = (feeds.iter_mut().enumerate())
        .map(|(at, (_, feed))| Box::pin(async move { (feed.recv().await, at) }));
    futures_util::future::select_all(all).await.0
}

/// A depth `feed` into `fed` as `books` frames it, reopening a lapsed symbol
/// alone, then its end. Returns, dropping every feed, once `fed`'s receiver
/// drops.
async fn depth(feed: Feed, mut books: Books, reopen: Reopen, fed: mpsc::Sender<Fed>, now: Now) {
    // The stream's feed, then each reopened symbol's.
    let mut feeds = vec![(None, feed)];
    // Each lapsed symbol's reopen, and each symbol's wait after its next lapse.
    let mut lapsed = BTreeMap::<String, (Subject, Instant)>::new();
    let mut backoff = BTreeMap::<String, Duration>::new();
    let every = books.every;
    let mut close = every.map(|every| next_close(now(), every));
    let end = loop {
        let due = (lapsed.iter())
            .min_by_key(|(_, (_, at))| *at)
            .map(|(key, (_, at))| (key.clone(), *at));
        tokio::select! {
            () = fed.closed() => return,
            (update, at) = recv_any(&mut feeds), if !feeds.is_empty() => match update {
                Some(Update::Batch { symbol, provider, batch, .. }) => {
                    let at = now();
                    // Past a close whose timer has not fired: that slice closes first.
                    if let Some((_, due)) = close
                        && at >= due
                    {
                        close = close_slices(&mut books, every, at);
                    }
                    backoff.remove(&symbol.to_string());
                    books.book(symbol, provider, &batch, at);
                }
                Some(Update::Shut { symbol, reason, .. }) => books.shut(&symbol, reason, now()),
                Some(Update::Lapsed { symbol, reason, .. }) => {
                    books.shut(&symbol, reason, now());
                    let key = symbol.to_string();
                    feeds.retain(|(of, _)| of.as_ref() != Some(&key));
                    let wait = backoff.get(&key).copied().unwrap_or(REOPEN);
                    backoff.insert(key.clone(), (wait * 2).min(REOPEN_MAX));
                    lapsed.insert(key, (symbol, Instant::now() + wait));
                }
                Some(Update::Refused(missing)) => break refused(&read_refusal(missing.error)),
                Some(_) => {}
                None => {
                    feeds.remove(at);
                    if feeds.is_empty() && lapsed.is_empty() {
                        break Refusal::new(503, "lapsed", "the hub's subscription ended");
                    }
                }
            },
            () = tokio::time::sleep_until(close.map_or_else(Instant::now, |close| close.0)),
                if close.is_some() =>
            {
                // A wall clock behind tokio's still closes the slice due.
                let due = close.map_or(0, |close| close.1);
                close = close_slices(&mut books, every, now().max(due));
            }
            () = tokio::time::sleep_until(due.as_ref().map_or_else(Instant::now, |due| due.1)),
                if due.is_some() =>
            {
                if let Some((symbol, _)) = due.and_then(|(key, _)| lapsed.remove(&key)) {
                    let mut one = reopen.ask.clone();
                    one.symbols = vec![symbol.clone()];
                    match reopen.plane.stream(&one, &reopen.policy) {
                        Ok(feed) => feeds.push((Some(symbol.to_string()), feed)),
                        Err(e) => break refused(&read_refusal(e)),
                    }
                }
            }
            place = fed.reserve(), if books.waiting() => {
                let Ok(place) = place else { return };
                if let Some(next) = books.next() {
                    place.send(next);
                }
            }
        }
    };
    books.end(now());
    while let Some(next) = books.next() {
        if fed.send(next).await.is_err() {
            return;
        }
    }
    let _ = fed.send(Fed::End(end)).await;
}

/// What a poll asks: `GET /get/<product>?<query>` with `token` through
/// `answer`; `items`, a depth ask's, each framed apart.
struct Polled {
    product: String,
    query: String,
    items: Vec<Subject>,
    token: String,
    answer: Arc<dyn Fn(Request) -> Reply + Send + Sync>,
}

/// Polls `ask` at open and on each multiple of `every` of UTC, sending its
/// answer, a frame a symbol of a depth one, where its newest knowable ms is in
/// a later cell than its last sent, skipping a cell on a [`transient`]
/// refusal (ending on the [`TRANSIENT_CELLS`]th in a row) and ending on any
/// other or a non-Arrow reply.
async fn poll(ask: Polled, every: Duration, fed: mpsc::Sender<Fed>, now: Now) {
    let Polled {
        product,
        query,
        items,
        token,
        answer,
    } = ask;
    let every_ms = every_ms(every);
    // Each frame's last sent knowable ms, by its symbol.
    let mut sent = BTreeMap::<Option<String>, i64>::new();
    let mut transients = 0;
    loop {
        let reply = tokio::select! {
            () = fed.closed() => return,
            reply = get_reply(&product, &query, (&token, Scope::Local), &answer) => reply,
        };
        if reply.status == 200 {
            transients = 0;
        }
        let framed = if transient(reply.status) {
            transients += 1;
            if transients == TRANSIENT_CELLS {
                Err(refused(&reply))
            } else {
                Ok(Vec::new())
            }
        } else if reply.status != 200 {
            Err(refused(&reply))
        } else if reply.content_type != ARROW {
            Err(Refusal::new(
                502,
                "bad_reply",
                format!("{product} read answered {}, not Arrow", reply.content_type),
            ))
        } else {
            (read::decode_ipc(&reply.body).map_err(|why| Refusal::new(502, "bad_reply", why)))
                .and_then(|batch| polled(&batch, &product, &items, every_ms, &mut sent))
        };
        match framed {
            Ok(frames) => {
                for frame in frames {
                    if fed.send(frame).await.is_err() {
                        return;
                    }
                }
            }
            Err(end) => {
                let _ = fed.send(Fed::End(end)).await;
                return;
            }
        }
        let wait = next_grid(now(), every);
        tokio::select! {
            () = fed.closed() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}

/// A polled answer's frames: one a symbol of `items` (one in all where none),
/// each stamped at its newest knowable ms and only where that is in a later
/// cell of `every_ms` than the last `sent` of it.
fn polled(
    batch: &RecordBatch,
    product: &str,
    items: &[Subject],
    every_ms: i64,
    sent: &mut BTreeMap<Option<String>, i64>,
) -> Result<Vec<Fed>, Refusal> {
    let parts = if items.is_empty() {
        vec![(None, batch.clone())]
    } else {
        by_item(batch, items)?
    };
    let cell = |ms: i64| ms.div_euclid(every_ms);
    let mut frames = Vec::new();
    for (item, rows) in parts {
        let Some(at) = stamp_ms(&rows, product)? else {
            continue;
        };
        if sent.get(&item).is_some_and(|&last| cell(at) <= cell(last)) {
            continue;
        }
        frames.push(match &item {
            Some(item) => framed(item, &rows, None, at),
            None => Fed::Arrow {
                knowable_utc: at.div_euclid(1000),
                knowable_ms: at,
                symbol: None,
                arrow: read::encode_ipc(&rows),
            },
        });
        sent.insert(item, at);
    }
    Ok(frames)
}

/// `batch`'s rows by the item of `items` each names (its `symbol` the item's
/// key), in order of first appearance; a row naming none is a 502.
fn by_item(
    batch: &RecordBatch,
    items: &[Subject],
) -> Result<Vec<(Option<String>, RecordBatch)>, Refusal> {
    let bad = |why: String| Refusal::new(502, "bad_reply", why);
    let symbols = (batch.column_by_name("symbol"))
        .and_then(|c| c.as_string_opt::<i32>())
        .ok_or_else(|| bad("a depth answer has no symbol column".into()))?;
    let mut order: Vec<(&Subject, Vec<u32>)> = Vec::new();
    for (i, symbol) in symbols.iter().enumerate() {
        let symbol = symbol.unwrap_or_default();
        let item = (items.iter())
            .find(|item| item.key() == symbol)
            .ok_or_else(|| bad(format!("a depth row of {symbol} names no asked item")))?;
        let at = u32::try_from(i).expect("an answer under 2^32 rows");
        match order.iter_mut().find(|(held, _)| *held == item) {
            Some((_, rows)) => rows.push(at),
            None => order.push((item, vec![at])),
        }
    }
    (order.into_iter())
        .map(|(item, rows)| {
            let indices = arrow::array::UInt32Array::from(rows);
            let rows = arrow::compute::take_record_batch(batch, &indices)
                .map_err(|why| bad(why.to_string()))?;
            Ok((Some(item.to_string()), rows))
        })
        .collect()
}

/// A status the next cell's ask may not meet: a timeout, a rate limit or a
/// server fault, but `501` (the read is not implemented).
fn transient(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502..=599)
}

/// Newest knowable instant in `batch` as UTC ms, or `None` for no rows: a
/// `Timestamp(Microsecond)` column, or a hub `Int64` one of ns.
fn stamp_ms(batch: &RecordBatch, product: &str) -> Result<Option<i64>, Refusal> {
    if batch.num_rows() == 0 {
        return Ok(None);
    }
    let column = taji_host::stamp(product).map_or("", |stamp| stamp.knowable);
    let newest = match batch.column_by_name(column) {
        Some(col)
            if matches!(
                col.data_type(),
                DataType::Timestamp(TimeUnit::Microsecond, _)
            ) =>
        {
            (col.as_primitive::<TimestampMicrosecondType>()
                .iter()
                .flatten()
                .max())
            .map(|us| us.div_euclid(1000))
        }
        Some(col) if col.data_type() == &DataType::Int64 => {
            (col.as_primitive::<Int64Type>().iter().flatten().max())
                .map(|ns| ns.div_euclid(1_000_000))
        }
        _ => {
            return Err(Refusal::new(
                502,
                "bad_reply",
                format!("{product} reply has no Timestamp(Microsecond) or Int64 {column} column"),
            ));
        }
    };
    Ok(newest)
}

/// Duration from `now_ns` (UTC ns since epoch) to the next strict multiple of
/// `every`.
fn next_grid(now_ns: u128, every: Duration) -> Duration {
    let period = every.as_nanos().max(1);
    let wait = period - (now_ns % period);
    Duration::from_nanos(u64::try_from(wait).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use arrow::array::{Array, Int64Array, StringArray, TimestampMicrosecondArray};
    use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
    use taji_brokerage::{Policy, StreamAsk};
    use taji_trading::hub::{HistoryPlane, TickEvent, TickTx};

    use super::*;
    use crate::wire::Code;

    /// A chain feed and its underlying's quote feed, each handed out once.
    struct Fed1(Mutex<Option<Feed>>, Mutex<Option<Feed>>);

    #[async_trait::async_trait]
    impl HistoryPlane for Fed1 {
        fn stream(&self, ask: &StreamAsk, _: &Policy) -> Result<Feed, ReadError> {
            let held = match ask.product {
                DataProduct::Chains => &self.0,
                _ => &self.1,
            };
            Ok(held.lock().unwrap().take().expect("one stream each"))
        }
    }

    /// A plane whose `stream` always refuses `NotServed`.
    struct NoChains;

    #[async_trait::async_trait]
    impl HistoryPlane for NoChains {
        fn stream(&self, ask: &StreamAsk, _: &Policy) -> Result<Feed, ReadError> {
            Err(ReadError::NotServed {
                tried: Vec::new(),
                product: ask.product,
                class: None,
                skipped: Vec::new(),
                reason: "no live chain source".into(),
            })
        }
    }

    /// A plane noting each ask's session, refusing every stream `NotServed`.
    struct Sessions(Arc<Mutex<Vec<Option<EquitySession>>>>);

    #[async_trait::async_trait]
    impl HistoryPlane for Sessions {
        fn stream(&self, ask: &StreamAsk, _: &Policy) -> Result<Feed, ReadError> {
            self.0.lock().unwrap().push(ask.session);
            Err(ReadError::NotServed {
                tried: Vec::new(),
                product: ask.product,
                class: None,
                skipped: Vec::new(),
                reason: "noted".into(),
            })
        }
    }

    /// The tape and the book of an equity read `24h` where a plugin names no
    /// session, and the session it names where it does.
    #[tokio::test]
    async fn a_plugins_equity_input_naming_no_session_reads_the_whole_tape() {
        let asked = Arc::default();
        let stream = answered(Sessions(Arc::clone(&asked)));
        for product in ["trades", "depth"] {
            let _ = stream(product.into(), "symbols=equity:SPY".into(), None, false);
        }
        let _ = stream(
            "trades".into(),
            "symbols=equity:SPY&session=regular".into(),
            None,
            false,
        );
        assert_eq!(
            *asked.lock().unwrap(),
            [
                Some(EquitySession::H24),
                Some(EquitySession::H24),
                Some(EquitySession::Regular)
            ]
        );
    }

    /// `check`'s replay refuses what the stream would, in the kernel's words.
    #[test]
    fn an_input_ask_is_refused_as_the_stream_refuses_it() {
        assert!(refusal("trades", "symbols=equity:SPY", None).is_none());
        let lunch = refusal("trades", "symbols=equity:SPY&session=lunch", None).unwrap();
        assert_eq!((lunch.status, lunch.error.as_str()), (400, "bad_ask"));
        assert!(lunch.reason.contains("session lunch: one of"));
    }

    fn chains_reply(snapshot_dt_us: &[i64]) -> Reply {
        let schema = Arc::new(Schema::new(vec![Field::new(
            "snapshot_dt",
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
            false,
        )]));
        let col =
            Arc::new(TimestampMicrosecondArray::from(snapshot_dt_us.to_vec()).with_timezone("UTC"));
        let batch = RecordBatch::try_new(schema, vec![col]).unwrap();
        Reply {
            status: 200,
            content_type: ARROW,
            body: taji_brokerage::read::encode_ipc(&batch),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        }
    }

    fn quote(bid: i64, ask: i64) -> TickEvent {
        TickEvent::Quote(quote_tick(bid, ask))
    }

    fn quote_tick(bid: i64, ask: i64) -> taji_brokerage::QuoteTick {
        taji_brokerage::QuoteTick {
            volume: None,
            day: None,
            symbol: "$SPX".into(),
            class: taji_brokerage::InstrumentClass::Index,
            provider: taji_alpaca::provider(),
            bid_price: Some(bid.into()),
            ask_price: Some(ask.into()),
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init: 0,
            delayed: Some(false),
            halted: None,
            session: None,
        }
    }

    fn trade_tick(price: i64) -> taji_brokerage::TradeTick {
        taji_brokerage::TradeTick {
            symbol: "$SPX".into(),
            class: taji_brokerage::InstrumentClass::Index,
            provider: taji_alpaca::provider(),
            price: price.into(),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: None,
            ts_init: 0,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }
    }

    fn frame(contract: &str, bid: i64) -> TickEvent {
        let schema = Arc::new(Schema::new(vec![
            Field::new("contract", DataType::Utf8, false),
            Field::new("bid", DataType::Int64, false),
        ]));
        let columns: Vec<arrow::array::ArrayRef> = vec![
            Arc::new(StringArray::from(vec![contract])),
            Arc::new(Int64Array::from(vec![bid])),
        ];
        TickEvent::Batch(RecordBatch::try_new(schema, columns).unwrap())
    }

    fn answered(plane: impl HistoryPlane + 'static) -> taji_host::Stream {
        answered_at(plane, paused())
    }

    fn answered_at(plane: impl HistoryPlane + 'static, now: Now) -> taji_host::Stream {
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(|_| Reply::json(200, &serde_json::json!({})));
        let wired = Wired::default();
        wired
            .set((String::new(), answer, Arc::new(plane)))
            .ok()
            .unwrap();
        stream_on(wired, now)
    }

    /// UTC moved by tokio's clock: paused time moves it.
    fn paused() -> Now {
        from(utc_ns())
    }

    fn print(n: i64) -> taji_brokerage::TradeTick {
        taji_brokerage::TradeTick {
            symbol: "SPY".into(),
            class: taji_brokerage::InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            price: n.into(),
            size: Some(Decimal::ONE),
            exchange: None,
            conditions: Vec::new(),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
            ts_event: Some(n * 1_000_000_000),
            ts_init: n * 1_000_000_000,
            delayed: Some(false),
        }
    }

    fn book(symbol: &str, price: i64) -> TickEvent {
        let row = taji_brokerage::reference::depth::Row {
            symbol: symbol.into(),
            ts_event: 1,
            ts_init: 1,
            level: 0,
            price: Some(price.into()),
            ..Default::default()
        };
        TickEvent::Batch(taji_brokerage::reference::depth::to_batch(&[row]).unwrap())
    }

    /// Arrow frames off `fed` until they hold `n` rows, as one batch, its metadata dropped.
    async fn rows_of(fed: &mut mpsc::Receiver<Fed>, n: usize) -> RecordBatch {
        let mut batches = Vec::new();
        while batches.iter().map(RecordBatch::num_rows).sum::<usize>() < n {
            batches.push(frame_of(fed).await);
        }
        let schema = Arc::new(
            batches[0]
                .schema()
                .as_ref()
                .clone()
                .with_metadata(std::collections::HashMap::new()),
        );
        arrow::compute::concat_batches(&schema, &batches).unwrap()
    }

    /// The next Arrow frame off `fed`.
    async fn frame_of(fed: &mut mpsc::Receiver<Fed>) -> RecordBatch {
        let Some(Fed::Arrow { arrow, .. }) = fed.recv().await else {
            panic!("rows");
        };
        taji_brokerage::read::decode_ipc(&arrow).unwrap()
    }

    /// A source whose equity tape is a conflated sample ([`taji_plugin::vendor::Facts::sampled`]).
    struct SampledTape;

    static SAMPLED_TAPE: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "feed-sampled-tape",
        reads: &[(
            taji_brokerage::InstrumentClass::Equity,
            DataProduct::Trades,
            taji_plugin::vendor::Span::Live,
        )],
        sampled: &[(taji_brokerage::InstrumentClass::Equity, DataProduct::Trades)],
        ..taji_plugin::vendor::Facts::NONE
    };

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for SampledTape {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &SAMPLED_TAPE
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource("sampled".into()))
        }
    }

    /// [`SampledTape`]'s provider, its facts admitted.
    fn sampled_tape() -> ProviderId {
        let made: taji_plugin::vendor::Make = Arc::new(|| Arc::new(SampledTape));
        // A second test's add of the same facts is refused: they are held already.
        let _ = taji_trading::hub::Vendors::default().add(vec![made], Vec::new(), Vec::new());
        ProviderId::register(SAMPLED_TAPE.id).expect("an id")
    }

    /// A trades frame names its prints' provider, `sampled` where that
    /// provider samples the item's tape, and a new frame starts where the
    /// provider changes.
    #[tokio::test]
    async fn a_trades_frame_names_its_provider_and_whether_it_is_sampled() {
        let sampled = sampled_tape();
        let symbol = "equity:SPY".parse().unwrap();
        let (tx, feed) = Feed::fed(DataProduct::Trades, &symbol, EquitySession::H24, sampled);
        let stream = answered(Fed1(Mutex::new(None), Mutex::new(Some(feed))));
        let mut fed = stream(
            "trades".into(),
            "symbols=equity:SPY&session=24h".into(),
            None,
            false,
        )
        .unwrap();
        let by = |provider, n| taji_brokerage::TradeTick {
            provider,
            ..print(n)
        };
        for tick in [
            by(taji_alpaca::provider(), 1),
            by(taji_alpaca::provider(), 2),
            by(sampled, 3),
        ] {
            tx.send(TickEvent::Trade(tick)).unwrap();
        }
        // Each frame's tape, a row of it a print, until all three are framed.
        let mut told = Vec::new();
        while told.len() < 3 {
            let rows = frame_of(&mut fed).await;
            let meta = rows.schema().metadata().clone();
            let tape = (meta.get("provider").cloned(), meta.get("sampled").cloned());
            told.extend(std::iter::repeat_n(tape, rows.num_rows()));
        }
        let whole = (Some("alpaca".to_string()), None);
        let sample = (Some(SAMPLED_TAPE.id.to_string()), Some("true".to_string()));
        assert_eq!(told, [whole.clone(), whole, sample]);
    }

    /// A process's `get` of trades states `sampled` where its one item's
    /// provider samples that item's tape, and is untouched where it does not.
    #[test]
    fn a_trades_get_off_a_sampled_provider_states_it() {
        let sampled = sampled_tape();
        let answer = |provider: &str| {
            let rows = taji_brokerage::read::trades_batch(&[print(1)]);
            let mut metadata = std::collections::HashMap::new();
            metadata.insert(
                "provider".to_string(),
                json!({ "equity:SPY": provider }).to_string(),
            );
            metadata.insert(
                "source".to_string(),
                json!({ "equity:SPY": "vendor" }).to_string(),
            );
            let schema = rows.schema().as_ref().clone().with_metadata(metadata);
            Reply {
                status: 200,
                content_type: ARROW,
                body: read::encode_ipc(&rows.with_schema(Arc::new(schema)).unwrap()),
                ..Reply::json(200, &json!({}))
            }
        };
        let said = |reply: Reply| {
            let rows = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
            rows.schema().metadata().get("sampled").cloned()
        };
        assert_eq!(
            said(sampled_get("trades", answer(sampled.wire()))),
            Some("true".into())
        );
        assert_eq!(said(sampled_get("trades", answer("alpaca"))), None);
        let whole = answer("alpaca");
        let body = whole.body.clone();
        assert_eq!(
            sampled_get("trades", whole).body,
            body,
            "re-encoded only where sampled"
        );
    }

    /// A trades stream sends every print the hub gave, sided, as `trades_batch` rows.
    #[tokio::test]
    async fn a_trades_stream_sends_every_print_as_trades_rows() {
        let symbol = "equity:SPY".parse().unwrap();
        let (tx, feed) = Feed::fed(
            DataProduct::Trades,
            &symbol,
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let stream = answered(Fed1(Mutex::new(None), Mutex::new(Some(feed))));
        let every = Duration::from_secs(60);
        let mut fed = stream(
            "trades".into(),
            "symbols=equity:SPY&session=24h".into(),
            Some(every),
            false,
        )
        .unwrap();
        let ticks: Vec<_> = (1..=3).map(print).collect();
        for tick in &ticks {
            tx.send(TickEvent::Trade(tick.clone())).unwrap();
        }
        let mut sided = ticks.clone();
        taji_brokerage::side::class_span(&mut sided, &[]);
        assert_eq!(
            rows_of(&mut fed, 3).await,
            taji_brokerage::read::trades_batch(&sided)
        );
    }

    /// The hub's lag reaches the feed as `Lost(n)` before the rows after it.
    #[tokio::test]
    async fn a_hub_lag_is_lost_before_the_next_rows() {
        let symbol = "equity:SPY".parse().unwrap();
        let (tx, feed) = Feed::fed(
            DataProduct::Trades,
            &symbol,
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let stream = answered(Fed1(Mutex::new(None), Mutex::new(Some(feed))));
        let every = Duration::from_secs(60);
        let mut fed = stream(
            "trades".into(),
            "symbols=equity:SPY&session=24h".into(),
            Some(every),
            false,
        )
        .unwrap();
        // The hub holds 128 ticks a reader: the first two are overwritten.
        let ticks: Vec<_> = (1..=130).map(print).collect();
        for tick in &ticks {
            tx.send(TickEvent::Trade(tick.clone())).unwrap();
        }
        let Some(Fed::Lost(n)) = fed.recv().await else {
            panic!("the lag first");
        };
        assert_eq!(n, 2);
        // The tape starts anew after the lag.
        let mut sided = ticks[2..].to_vec();
        taji_brokerage::side::class_span(&mut sided, &[]);
        assert_eq!(
            rows_of(&mut fed, 128).await,
            taji_brokerage::read::trades_batch(&sided)
        );
    }

    /// Dropping the receiver drops the hub subscription.
    #[tokio::test]
    async fn dropping_the_receiver_drops_the_hub_subscription() {
        let symbol = "equity:SPY".parse().unwrap();
        let (tx, feed) = Feed::fed(
            DataProduct::Trades,
            &symbol,
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let stream = answered(Fed1(Mutex::new(None), Mutex::new(Some(feed))));
        let every = Duration::from_secs(60);
        let fed = stream(
            "trades".into(),
            "symbols=equity:SPY&session=24h".into(),
            Some(every),
            false,
        )
        .unwrap();
        assert_eq!(tx.receiver_count(), 1);
        drop(fed);
        for _ in 0..100 {
            if tx.receiver_count() == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(tx.receiver_count(), 0);
    }

    /// Two books in one slice send one frame.
    #[tokio::test(start_paused = true)]
    async fn two_snapshot_updates_in_one_cell_send_one_frame() {
        let symbol = "equity:SPY".parse().unwrap();
        let (tx, feed) = Feed::fed(
            DataProduct::Depth,
            &symbol,
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let stream = answered(Fed1(Mutex::new(None), Mutex::new(Some(feed))));
        let every = Duration::from_secs(60);
        let mut fed = stream(
            "depth".into(),
            "symbols=equity:SPY&session=24h".into(),
            Some(every),
            false,
        )
        .unwrap();
        tx.send(book("SPY", 1)).unwrap();
        tx.send(book("SPY", 2)).unwrap();
        tx.send(TickEvent::Refused {
            status: 400,
            why: "narrow it".into(),
        })
        .unwrap();
        assert!(matches!(fed.recv().await, Some(Fed::Arrow { .. })));
        assert!(matches!(fed.recv().await, Some(Fed::End(_))), "one frame");
    }

    /// A trades stream no source streams is refused in the hub's words.
    #[tokio::test]
    async fn a_not_served_trades_stream_is_refused() {
        let every = Duration::from_secs(60);
        let refusal = answered(NoChains)(
            "trades".into(),
            "symbols=equity:SPY&session=24h".into(),
            Some(every),
            false,
        )
        .unwrap_err();
        let said = refused(&read_refusal(ReadError::NotServed {
            tried: Vec::new(),
            product: DataProduct::Trades,
            class: None,
            skipped: Vec::new(),
            reason: "no live chain source".into(),
        }));
        assert_eq!(
            (refusal.status, refusal.error, refusal.reason),
            (said.status, said.error, said.reason)
        );
    }

    /// A `by_order` depth stream no source serves is refused in the hub's words, not polled: a polled read cannot carry the word.
    #[tokio::test]
    async fn a_not_served_by_order_depth_stream_is_refused_not_polled() {
        let refusal = answered(NoChains)(
            "depth".into(),
            "symbols=future:ESZ26&by_order=1".into(),
            Some(Duration::from_secs(1)),
            false,
        )
        .unwrap_err();
        let said = refused(&read_refusal(ReadError::NotServed {
            tried: Vec::new(),
            product: DataProduct::Depth,
            class: None,
            skipped: Vec::new(),
            reason: "no live chain source".into(),
        }));
        assert_eq!(
            (refusal.status, refusal.error, refusal.reason),
            (said.status, said.error, said.reason)
        );
    }

    /// A polled depth stream on `query` at `every`, its answers `replies` and
    /// then 429s.
    fn polled_depth(
        query: &'static str,
        replies: Vec<Reply>,
        every: Duration,
    ) -> Result<mpsc::Receiver<Fed>, Refusal> {
        let replies = Mutex::new(VecDeque::from(replies));
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(move |req| {
                assert_eq!(req.path, format!("/get/depth?{query}"));
                (replies.lock().unwrap().pop_front())
                    .unwrap_or_else(|| Reply::refusal(Code::RateLimited, "slow down"))
            });
        let wired = Wired::default();
        wired
            .set(("tok".into(), answer, Arc::new(NoChains)))
            .ok()
            .unwrap();
        stream_on(wired, paused())("depth".into(), query.into(), Some(every), false)
    }

    /// A depth answer of `(symbol, ts_init)` rows.
    fn depth_reply(rows: &[(&str, i64)]) -> Reply {
        let rows: Vec<_> = (rows.iter())
            .map(|(symbol, ts_init)| taji_brokerage::reference::depth::Row {
                symbol: (*symbol).into(),
                ts_event: *ts_init,
                ts_init: *ts_init,
                ..Default::default()
            })
            .collect();
        let batch = taji_brokerage::reference::depth::to_batch(&rows).unwrap();
        Reply {
            status: 200,
            content_type: ARROW,
            body: taji_brokerage::read::encode_ipc(&batch),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        }
    }

    /// A depth stream no source streams polls `GET /get/depth`: a frame a
    /// symbol, stamped at its rows' newest `ts_init` ms, each only in a later
    /// cell than its last.
    #[tokio::test(start_paused = true)]
    async fn a_not_served_depth_stream_polls_a_frame_a_symbol_stamped_in_ms() {
        let replies = vec![
            depth_reply(&[
                ("SPY", 1_700_000_005_500_000_000),
                ("QQQ", 1_700_000_005_200_000_000),
            ]),
            depth_reply(&[
                ("SPY", 1_700_000_006_400_000_000),
                ("QQQ", 1_700_000_005_200_000_000),
            ]),
        ];
        let query = "symbols=equity:SPY,equity:QQQ&session=24h";
        let mut fed = polled_depth(query, replies, Duration::from_secs(1)).unwrap();
        for (item, at) in [
            ("equity:SPY", 1_700_000_005_500),
            ("equity:QQQ", 1_700_000_005_200),
            ("equity:SPY", 1_700_000_006_400),
        ] {
            let (symbol, knowable_ms, rows) = depth_frame(&mut fed).await;
            assert_eq!(
                (symbol.as_str(), knowable_ms, rows.num_rows()),
                (item, at, 1)
            );
        }
        assert!(
            matches!(fed.recv().await, Some(Fed::End(_))),
            "QQQ unchanged, then the third 429"
        );
    }

    /// A polled depth refuses `every` under a second: a venue is not polled
    /// four times a second.
    #[tokio::test(start_paused = true)]
    async fn a_polled_depth_refuses_every_under_a_second() {
        let query = "symbols=equity:SPY&session=24h";
        let refusal = polled_depth(query, Vec::new(), QUARTER).unwrap_err();
        assert_eq!(
            (
                refusal.status,
                refusal.error.as_str(),
                refusal.reason.as_str()
            ),
            (
                400,
                "bad_ask",
                "every under 1 s needs a streamed depth source; this one is polled"
            )
        );
    }

    /// A polled depth refuses `extended`: a poll keeps no levels between books.
    #[tokio::test(start_paused = true)]
    async fn a_polled_depth_refuses_extended() {
        let query = "symbols=equity:SPY&session=24h&ticks=1&extended=1";
        let refusal = polled_depth(query, Vec::new(), Duration::from_secs(1)).unwrap_err();
        assert_eq!(
            (refusal.status, refusal.reason.as_str()),
            (
                400,
                "extended needs a streamed depth source; this one is polled"
            )
        );
    }

    /// A chain stream folds its frames by contract into one snapshot with
    /// its underlying's spot, the first at once and the newest of a later
    /// cell, and ends with the hub's refusal.
    #[tokio::test(start_paused = true)]
    async fn a_chain_stream_folds_its_frames_and_ends_with_the_hubs_refusal() {
        let symbol = "index:$SPX".parse().unwrap();
        let provider = taji_alpaca::provider();
        let (tx, feed) = Feed::fed(DataProduct::Chains, &symbol, EquitySession::H24, provider);
        let (quoted, quotes) =
            Feed::fed(DataProduct::Quotes, &symbol, EquitySession::H24, provider);
        let plane: Arc<dyn HistoryPlane> =
            Arc::new(Fed1(Mutex::new(Some(feed)), Mutex::new(Some(quotes))));
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(|_| Reply::json(200, &serde_json::json!({})));
        let wired = Wired::default();
        let stream = stream_on(wired.clone(), paused());
        let every = Duration::from_secs(60);
        let early = stream(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(every),
            false,
        )
        .unwrap_err();
        assert_eq!((early.status, early.error.as_str()), (503, "starting"));
        wired.set((String::new(), answer, plane)).ok().unwrap();
        let mut fed = stream(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(every),
            false,
        )
        .unwrap();
        quoted.send(quote(6012, 6014)).unwrap();
        tx.send(frame("SPXW C1", 1)).unwrap();
        tx.send(frame("SPXW P1", 2)).unwrap();
        let bids = |arrow: &[u8]| -> Vec<i64> {
            let rows = taji_brokerage::read::decode_ipc(arrow).unwrap();
            (rows.column(1).as_primitive::<arrow::datatypes::Int64Type>())
                .values()
                .to_vec()
        };
        let Some(Fed::Arrow { arrow, .. }) = fed.recv().await else {
            panic!("a snapshot first");
        };
        assert_eq!(bids(&arrow), [1], "the first at once");
        tokio::time::advance(every).await;
        tx.send(frame("SPXW C1", 3)).unwrap();
        let Some(Fed::Arrow { arrow, .. }) = fed.recv().await else {
            panic!("the next cell's");
        };
        let spot = (taji_brokerage::read::decode_ipc(&arrow).unwrap().schema())
            .metadata()
            .get(read_meta::SPOT)
            .cloned();
        assert_eq!(
            spot.as_deref(),
            Some(r#"{"index:$SPX":"6013"}"#),
            "its spot"
        );
        assert_eq!(
            bids(&arrow),
            [3, 2],
            "the newest row a contract, by contract"
        );
        tx.send(TickEvent::Refused {
            status: 400,
            why: "narrow it".into(),
        })
        .unwrap();
        let Some(Fed::End(end)) = fed.recv().await else {
            panic!("its end");
        };
        assert_eq!(
            (end.status, end.error.as_str(), end.reason.as_str()),
            (400, "bad_ask", "narrow it")
        );
    }

    /// A delayed feed's chain frames say how late, by underlying, as a `get/chains` page does;
    /// a live feed's say nothing.
    #[tokio::test(start_paused = true)]
    async fn a_delayed_chain_streams_its_delay() {
        let _vendors = crate::wire::fixture::composed();
        let delay_of = |feed: Option<&'static str>| async move {
            let symbol = "index:$SPX".parse().unwrap();
            let provider = taji_yahoo::provider();
            let (tx, chain) = Feed::fed(DataProduct::Chains, &symbol, EquitySession::H24, provider);
            let (quoted, quotes) =
                Feed::fed(DataProduct::Quotes, &symbol, EquitySession::H24, provider);
            let plane = Fed1(Mutex::new(Some(chain)), Mutex::new(Some(quotes)));
            let mut fed = answered(plane)(
                "chains".into(),
                "symbols=index:$SPX".into(),
                Some(Duration::from_secs(60)),
                false,
            )
            .unwrap();
            quoted.send(quote(6012, 6014)).unwrap();
            let TickEvent::Batch(batch) = frame("SPXW C1", 1) else {
                unreachable!("a batch")
            };
            let meta = feed.map(|feed| (read_meta::FEED.to_string(), feed.to_string()));
            let schema = batch.schema().as_ref().clone().with_metadata(
                meta.into_iter()
                    .collect::<std::collections::HashMap<_, _>>(),
            );
            tx.send(TickEvent::Batch(
                batch.with_schema(Arc::new(schema)).unwrap(),
            ))
            .unwrap();
            let Some(Fed::Arrow { arrow, .. }) = fed.recv().await else {
                panic!("a snapshot");
            };
            let rows = taji_brokerage::read::decode_ipc(&arrow).unwrap();
            rows.schema().metadata().get("delay_s").cloned()
        };
        assert_eq!(
            delay_of(Some("delayed")).await.as_deref(),
            Some(r#"{"index:$SPX":900}"#)
        );
        assert_eq!(delay_of(None).await, None);
    }

    /// UTC from `base` ns, moved by tokio's clock.
    fn from(base: u128) -> Now {
        let at = tokio::time::Instant::now();
        Arc::new(move || base + at.elapsed().as_nanos())
    }

    /// A chain feed on `$SPX` stamping by `now`, with its chain's and its
    /// quote hold's senders.
    fn spx_chain(now: Now) -> (TickTx, TickTx, mpsc::Receiver<Fed>) {
        let symbol = "index:$SPX".parse().unwrap();
        let provider = taji_alpaca::provider();
        let (tx, feed) = Feed::fed(DataProduct::Chains, &symbol, EquitySession::H24, provider);
        let (quoted, quotes) =
            Feed::fed(DataProduct::Quotes, &symbol, EquitySession::H24, provider);
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(|_| Reply::json(200, &serde_json::json!({})));
        let wired = Wired::default();
        let plane = Arc::new(Fed1(Mutex::new(Some(feed)), Mutex::new(Some(quotes))));
        wired.set((String::new(), answer, plane)).ok().unwrap();
        let fed = stream_on(wired, now)(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(Duration::from_secs(60)),
            false,
        )
        .unwrap();
        (tx, quoted, fed)
    }

    fn spot_of(arrow: &[u8]) -> Option<String> {
        let rows = taji_brokerage::read::decode_ipc(arrow).unwrap();
        rows.schema().metadata().get(read_meta::SPOT).cloned()
    }

    /// On a cold open the chain beats the quote: the cell's one frame waits
    /// for the spot that arrives within it.
    #[tokio::test(start_paused = true)]
    async fn a_chain_cell_waits_for_a_spot_arriving_within_it() {
        let (tx, quoted, mut fed) = spx_chain(from(1_700_000_000_000_000_000));
        tx.send(frame("SPXW C1", 1)).unwrap();
        tokio::time::advance(Duration::from_secs(5)).await;
        quoted.send(quote(6012, 6014)).unwrap();
        let Some(Fed::Arrow {
            knowable_utc,
            arrow,
            ..
        }) = fed.recv().await
        else {
            panic!("the chain with its spot");
        };
        assert_eq!(spot_of(&arrow).as_deref(), Some(r#"{"index:$SPX":"6013"}"#));
        assert_eq!(knowable_utc, 1_700_000_005, "when the spot came");
        tx.send(frame("SPXW C1", 2)).unwrap();
        tx.send(TickEvent::Refused {
            status: 400,
            why: "narrow it".into(),
        })
        .unwrap();
        assert!(
            matches!(fed.recv().await, Some(Fed::End(_))),
            "one frame a cell"
        );
    }

    /// A quote's mid never replaces a taken last, as in `latest_spot`.
    #[test]
    fn a_quote_after_a_trade_leaves_the_spot_at_the_trade() {
        let (_tx, quotes) = Feed::fed(
            DataProduct::Quotes,
            &"index:$SPX".parse().unwrap(),
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let mut spot = Spot {
            underlying: "index:$SPX".into(),
            quotes,
            newest: i64::MIN,
            at: None,
        };
        spot.took(&Update::Trade(trade_tick(6010))).unwrap();
        spot.took(&Update::Quote(quote_tick(6012, 6014))).unwrap();
        assert_eq!(spot.at, Some(6010.into()));
    }

    /// A chain whose underlying's quote hold gives no price (an index
    /// off-hours: `Shut` alone) is framed at its cell's close, stating none.
    #[tokio::test(start_paused = true)]
    async fn a_chain_without_a_spot_is_framed_at_its_cells_close() {
        let base = 1_700_000_000_000_000_000;
        let (tx, quoted, mut fed) = spx_chain(from(base));
        let start = tokio::time::Instant::now();
        quoted.send(TickEvent::Shut("closed".into())).unwrap();
        tx.send(frame("SPXW C1", 1)).unwrap();
        let Some(Fed::Arrow {
            knowable_utc,
            arrow,
            ..
        }) = fed.recv().await
        else {
            panic!("the chain at the close");
        };
        assert_eq!(
            tokio::time::Instant::now(),
            start + next_grid(base, Duration::from_secs(60)),
            "at the close"
        );
        assert_eq!(knowable_utc, 1_700_000_000, "when the chain came");
        assert_eq!(spot_of(&arrow).as_deref(), Some(r#"{"index:$SPX":null}"#));
    }

    /// Three transient refusals in a row end the feed with the third: a
    /// fourth cell would be asked, and answered 403.
    #[tokio::test(start_paused = true)]
    async fn three_transient_refusals_in_a_row_end_the_feed() {
        let died = || Reply::refusal(Code::NoAnswer, "the handler died");
        let replies = Mutex::new(VecDeque::from([
            died(),
            died(),
            died(),
            Reply::json(
                403,
                &serde_json::json!({ "error": "plan", "reason": "not on this plan" }),
            ),
        ]));
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
                replies.lock().unwrap().pop_front().expect("scripted reply")
            });
        let wired = Wired::default();
        wired
            .set(("tok".into(), answer, Arc::new(NoChains)))
            .ok()
            .unwrap();
        let mut fed = stream_on(wired, paused())(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(Duration::from_secs(60)),
            false,
        )
        .unwrap();
        let Some(Fed::End(end)) = fed.recv().await else {
            panic!("an end");
        };
        assert_eq!(
            (end.status, end.error.as_str(), end.reason.as_str()),
            (503, "no_answer", "the handler died")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    /// A 429 skips its cell: the next cell's answer goes out and the feed
    /// ends only on a refusal that is not transient.
    #[tokio::test(start_paused = true)]
    async fn a_transient_refusal_skips_its_cell() {
        let every = Duration::from_secs(60);
        let replies = Mutex::new(VecDeque::from([
            Reply::refusal(Code::RateLimited, "slow down"),
            chains_reply(&[1_700_000_060_000_000]),
            Reply::json(
                403,
                &serde_json::json!({ "error": "plan", "reason": "not on this plan" }),
            ),
        ]));
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(move |_| replies.lock().unwrap().pop_front().expect("scripted reply"));
        let wired = Wired::default();
        wired
            .set(("tok".into(), answer, Arc::new(NoChains)))
            .ok()
            .unwrap();
        let start = tokio::time::Instant::now();
        let mut fed = stream_on(wired, paused())(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(every),
            false,
        )
        .unwrap();
        let Some(Fed::Arrow { knowable_utc, .. }) = fed.recv().await else {
            panic!("the next cell's answer, not the 429's end");
        };
        assert_eq!(knowable_utc, 1_700_000_060);
        assert!(
            tokio::time::Instant::now() <= start + every,
            "the next cell"
        );
        let Some(Fed::End(end)) = fed.recv().await else {
            panic!("the 403's end");
        };
        assert_eq!((end.status, end.error.as_str()), (403, "plan"));
    }

    /// Where no source streams chains, the feed polls on the UTC `every` grid:
    /// first snapshot at once, stamped with `snapshot_dt`'s second; a repeated
    /// snapshot sends nothing; a refusal ends the feed with its status.
    #[tokio::test(start_paused = true)]
    async fn a_not_served_chain_stream_polls_on_the_grid_and_ends_on_refusal() {
        let every = Duration::from_secs(60);
        let replies = Arc::new(Mutex::new(VecDeque::from([
            chains_reply(&[1_700_000_000_000_000, 1_700_000_005_999_999]),
            chains_reply(&[1_700_000_060_000_000]),
            chains_reply(&[1_700_000_060_000_000]),
            Reply::json(
                403,
                &serde_json::json!({ "error": "plan", "reason": "not on this plan" }),
            ),
        ])));
        let calls = Arc::new(AtomicUsize::new(0));
        let (q, c) = (replies.clone(), calls.clone());
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(move |req| {
                assert_eq!(req.path, "/get/chains?symbols=index:$SPX&store_only=1");
                assert_eq!(req.scope, taji_plugin::Scope::Local);
                c.fetch_add(1, Ordering::SeqCst);
                q.lock().unwrap().pop_front().expect("scripted reply")
            });
        let plane: Arc<dyn HistoryPlane> = Arc::new(NoChains);
        let wired = Wired::default();
        wired.set(("tok".into(), answer, plane)).ok().unwrap();
        let stream = stream_on(wired, paused());

        let start = tokio::time::Instant::now();
        let mut fed = stream(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(every),
            false,
        )
        .unwrap();

        let Some(Fed::Arrow { knowable_utc, .. }) = fed.recv().await else {
            panic!("first snapshot at once");
        };
        assert_eq!(knowable_utc, 1_700_000_005);
        assert_eq!(tokio::time::Instant::now(), start, "arrived at once");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let Some(Fed::Arrow { knowable_utc, .. }) = fed.recv().await else {
            panic!("second snapshot on next grid tick");
        };
        let second_at = tokio::time::Instant::now();
        assert_eq!(knowable_utc, 1_700_000_060);
        assert!(second_at > start && second_at <= start + every);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        let Some(Fed::End(end)) = fed.recv().await else {
            panic!("repeated snapshot sends nothing, refusal ends the feed");
        };
        assert_eq!(
            (end.status, end.error.as_str(), end.reason.as_str()),
            (403, "plan", "not on this plan")
        );
        assert_eq!(
            tokio::time::Instant::now(),
            second_at + every * 2,
            "one grid tick for the repeat, one for the refusal"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    /// A process's chains stream no source streams polls the store alone,
    /// `store_only=1`, as its `get` of chains reads: a cell fills nothing
    /// from a vendor outside one of its calls (owner call 36).
    #[tokio::test(start_paused = true)]
    async fn a_process_chains_stream_polls_the_store_alone() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(move |req| {
                seen.lock().unwrap().push(req.path);
                chains_reply(&[1_700_000_000_000_000])
            });
        let wired = Wired::default();
        wired
            .set(("tok".into(), answer, Arc::new(NoChains)))
            .ok()
            .unwrap();
        let mut fed = stream_on(wired, paused())(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(Duration::from_secs(1)),
            false,
        )
        .unwrap();
        let Some(Fed::Arrow { .. }) = fed.recv().await else {
            panic!("the stored chain");
        };
        assert_eq!(
            *asked.lock().unwrap(),
            ["/get/chains?symbols=index:$SPX&store_only=1"]
        );
    }

    /// Constraint P4: a `chains` stream begun while the kernel reads one of
    /// the plugin's figures polls the chain now, which a free source fills.
    #[tokio::test(start_paused = true)]
    async fn a_process_chains_stream_begun_inside_a_read_polls_the_chain_now() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(move |req| {
                seen.lock().unwrap().push(req.path);
                chains_reply(&[1_700_000_000_000_000])
            });
        let wired = Wired::default();
        wired
            .set(("tok".into(), answer, Arc::new(NoChains)))
            .ok()
            .unwrap();
        let mut fed = stream_on(wired, paused())(
            "chains".into(),
            "symbols=index:$SPX".into(),
            Some(Duration::from_secs(1)),
            true,
        )
        .unwrap();
        let Some(Fed::Arrow { .. }) = fed.recv().await else {
            panic!("the chain now");
        };
        assert_eq!(*asked.lock().unwrap(), ["/get/chains?symbols=index:$SPX"]);
    }

    /// Past [`HELD`] waiting rows, the rows after are counted in one `Lost`,
    /// sent after the rows held before them.
    #[test]
    fn rows_past_the_held_cap_are_one_loss_after_the_held_rows() {
        let mut tape = Tape::default();
        let teller = Teller::of(&print(1));
        let held = taji_brokerage::read::trades_batch(&vec![print(1); HELD]);
        tape.rows(&held, teller);
        for n in 2..=4 {
            tape.rows(&taji_brokerage::read::trades_batch(&[print(n)]), teller);
        }
        for _ in 0..HELD / FRAME {
            let Some(Fed::Arrow { arrow, .. }) = tape.next(0) else {
                panic!("the held rows first");
            };
            let rows = taji_brokerage::read::decode_ipc(&arrow).unwrap();
            assert_eq!(rows.num_rows(), FRAME);
        }
        assert!(matches!(tape.next(0), Some(Fed::Lost(3))), "one loss");
        assert!(tape.next(0).is_none());
    }

    /// The wall clock jumping while no tokio time passes (the machine slept)
    /// moves the stamps and the cells with it.
    #[tokio::test(start_paused = true)]
    async fn stamps_and_cells_follow_a_wall_clock_that_jumps() {
        let slept = Arc::new(AtomicUsize::new(0));
        let base = 1_700_000_000_000_000_000u128;
        let wall = slept.clone();
        let now: Now = Arc::new(move || base + wall.load(Ordering::SeqCst) as u128 * 1_000_000_000);
        let (tx, quoted, mut fed) = spx_chain(now);
        quoted.send(quote(6012, 6014)).unwrap();
        tx.send(frame("SPXW C1", 1)).unwrap();
        let Some(Fed::Arrow { knowable_utc, .. }) = fed.recv().await else {
            panic!("the first chain");
        };
        assert_eq!(knowable_utc, 1_700_000_000);
        slept.store(8 * 3600, Ordering::SeqCst);
        tx.send(frame("SPXW C1", 2)).unwrap();
        let Some(Fed::Arrow { knowable_utc, .. }) = fed.recv().await else {
            panic!("the chain after the sleep, in a later cell");
        };
        assert_eq!(knowable_utc, 1_700_028_800);
    }

    /// A trades frame and a chain frame state the millisecond they were held,
    /// not the whole second before it.
    #[tokio::test(start_paused = true)]
    async fn trades_and_chain_frames_are_knowable_at_the_millisecond() {
        let at = BASE + 250_000_000;
        let (tx, quoted, mut fed) = spx_chain(from(at));
        quoted.send(quote(6012, 6014)).unwrap();
        tx.send(frame("SPXW C1", 1)).unwrap();
        let Some(Fed::Arrow {
            knowable_utc,
            knowable_ms,
            ..
        }) = fed.recv().await
        else {
            panic!("the chain");
        };
        assert_eq!(
            (knowable_utc, knowable_ms),
            (BASE_MS / 1000, BASE_MS + 250),
            "chain"
        );

        let symbol = "equity:SPY".parse().unwrap();
        let (tx, feed) = Feed::fed(
            DataProduct::Trades,
            &symbol,
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let plane = Fed1(Mutex::new(None), Mutex::new(Some(feed)));
        let mut fed = answered_at(plane, from(at))(
            "trades".into(),
            "symbols=equity:SPY&session=24h".into(),
            None,
            false,
        )
        .unwrap();
        tx.send(TickEvent::Trade(print(1))).unwrap();
        let Some(Fed::Arrow {
            knowable_utc,
            knowable_ms,
            ..
        }) = fed.recv().await
        else {
            panic!("the print");
        };
        assert_eq!(
            (knowable_utc, knowable_ms),
            (BASE_MS / 1000, BASE_MS + 250),
            "trades"
        );
    }

    /// A plane handing out its feeds in order, noting each ask's symbols.
    #[derive(Default)]
    struct Feeds {
        feeds: Mutex<VecDeque<Feed>>,
        asked: Mutex<Vec<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Feeds {
        fn stream(&self, ask: &StreamAsk, _: &Policy) -> Result<Feed, ReadError> {
            let symbols = ask.symbols.iter().map(ToString::to_string).collect();
            self.asked.lock().unwrap().push(symbols);
            Ok((self.feeds.lock().unwrap().pop_front()).expect("a feed for each ask"))
        }
    }

    impl Feeds {
        fn asks(&self) -> Vec<Vec<String>> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// UTC at the first [`depth_on`], on every grid below.
    const BASE: u128 = 1_700_000_000_000_000_000;
    const BASE_MS: i64 = 1_700_000_000_000;
    const QUARTER: Duration = Duration::from_millis(250);

    /// A depth hold on `items`, one hold each, and their senders.
    fn holds(items: &[&str], provider: taji_brokerage::ProviderId) -> (Vec<TickTx>, Feed) {
        let mut held = items.iter().map(|item| {
            let item = item.parse().unwrap();
            Feed::fed(DataProduct::Depth, &item, EquitySession::H24, provider)
        });
        let (tx, first) = held.next().unwrap();
        let mut senders = vec![tx];
        let feed = held.fold(first, |feed, (tx, next)| {
            senders.push(tx);
            feed.and(next)
        });
        (senders, feed)
    }

    /// A depth stream of `query` on `plane`, at UTC [`BASE`].
    fn depth_on(plane: &Arc<Feeds>, query: &str, every: Option<Duration>) -> mpsc::Receiver<Fed> {
        depth_by(plane, query, every, from(BASE))
    }

    /// [`depth_on`] stamping by `now`.
    fn depth_by(
        plane: &Arc<Feeds>,
        query: &str,
        every: Option<Duration>,
        now: Now,
    ) -> mpsc::Receiver<Fed> {
        let answer: Arc<dyn Fn(super::super::Request) -> Reply + Send + Sync> =
            Arc::new(|_| Reply::json(200, &serde_json::json!({})));
        let wired = Wired::default();
        let plane: Arc<dyn HistoryPlane> = plane.clone();
        wired.set((String::new(), answer, plane)).ok().unwrap();
        stream_on(wired, now)("depth".into(), query.into(), every, false).unwrap()
    }

    /// A book received just past a close, before the close's timer fires,
    /// lands in the next slice: the close frames first.
    #[tokio::test(start_paused = true)]
    async fn a_book_just_past_a_close_lands_in_the_next_slice() {
        let past = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let wall = past.clone();
        let now: Now = Arc::new(move || BASE + u128::from(wall.load(Ordering::SeqCst)));
        let plane = Arc::new(Feeds::default());
        let (tx, feed) = holds(&["equity:SPY"], taji_alpaca::provider());
        plane.feeds.lock().unwrap().push_back(feed);
        let query = "symbols=equity:SPY&session=24h&ticks=1";
        let mut fed = depth_by(&plane, query, Some(QUARTER), now);
        tx[0].send(levels("SPY", &[("bid", "100", "1")])).unwrap();
        pass(Duration::ZERO).await;
        // 0.3 ms past the close at +250 ms by the wall, its timer not yet fired.
        past.store(250_300_000, Ordering::SeqCst);
        tx[0].send(levels("SPY", &[("bid", "100", "2")])).unwrap();
        for (close, size) in [(BASE_MS + 250, "1"), (BASE_MS + 500, "2")] {
            let (_, knowable_ms, rows) = depth_frame(&mut fed).await;
            assert_eq!(
                (knowable_ms, ladder(&rows)),
                (close, vec![rung("bid", 0, "100", size, Some(size))])
            );
        }
    }

    /// `symbol`'s book of `(side, price, size)` levels.
    fn levels(symbol: &str, rows: &[(&str, &str, &str)]) -> TickEvent {
        use taji_brokerage::reference::depth;
        let rows: Vec<_> = (rows.iter().enumerate())
            .map(|(level, (side, price, size))| depth::Row {
                symbol: symbol.into(),
                ts_event: 1,
                ts_init: 1,
                side: Some((*side).into()),
                level: i64::try_from(level).unwrap(),
                price: Some(price.parse().unwrap()),
                size: Some(size.parse().unwrap()),
                ..Default::default()
            })
            .collect();
        TickEvent::Batch(depth::to_batch(&rows).unwrap())
    }

    /// The next frame, a depth one: its symbol, `knowable_ms` and rows.
    async fn depth_frame(fed: &mut mpsc::Receiver<Fed>) -> (String, i64, RecordBatch) {
        let Some(Fed::Arrow {
            symbol,
            knowable_ms,
            arrow,
            ..
        }) = fed.recv().await
        else {
            panic!("a depth frame");
        };
        let rows = taji_brokerage::read::decode_ipc(&arrow).unwrap();
        (
            symbol.expect("a depth frame names its symbol"),
            knowable_ms,
            rows,
        )
    }

    type Rung = (String, i64, Decimal, Decimal, Option<Decimal>);

    /// A depth frame's `(side, level, price, size, peak)` rows, in order.
    fn ladder(rows: &RecordBatch) -> Vec<Rung> {
        let dec = |name: &str, i: usize| {
            let col = rows.column_by_name(name).unwrap();
            let col = col.as_any().downcast_ref::<arrow::array::Decimal128Array>();
            taji_brokerage::read::dec_at(col.unwrap(), i)
        };
        let side = rows.column_by_name("side").unwrap().as_string::<i32>();
        let level = rows
            .column_by_name("level")
            .unwrap()
            .as_primitive::<Int64Type>();
        (0..rows.num_rows())
            .map(|i| {
                let (price, size) = (dec("price", i).unwrap(), dec("size", i).unwrap());
                (
                    side.value(i).into(),
                    level.value(i),
                    price,
                    size,
                    dec("peak", i),
                )
            })
            .collect()
    }

    fn rung(side: &str, level: i64, price: &str, size: &str, peak: Option<&str>) -> Rung {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        (side.into(), level, d(price), d(size), peak.map(d))
    }

    /// Moves tokio's clock by `by` and lets the woken tasks run.
    async fn pass(by: Duration) {
        tokio::time::advance(by).await;
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    }

    /// `every=0.25` frames each known book at every close, an unchanged one
    /// included, its rows stamped at the close; with no `every`, a frame a book.
    #[tokio::test(start_paused = true)]
    async fn slices_frame_every_known_book_at_each_close_and_no_every_frames_each_book() {
        let plane = Arc::new(Feeds::default());
        let (tx, feed) = holds(&["equity:SPY", "equity:QQQ"], taji_alpaca::provider());
        plane.feeds.lock().unwrap().push_back(feed);
        let query = "symbols=equity:SPY,equity:QQQ&session=24h";
        let mut fed = depth_on(&plane, query, Some(QUARTER));
        tx[0].send(levels("SPY", &[("bid", "100", "1")])).unwrap();
        tx[1].send(levels("QQQ", &[("bid", "400", "1")])).unwrap();
        for close in [BASE_MS + 250, BASE_MS + 500] {
            let mut framed = Vec::new();
            for _ in 0..2 {
                let (symbol, knowable_ms, rows) = depth_frame(&mut fed).await;
                assert_eq!(knowable_ms, close, "{symbol} at the close");
                let ts = (rows.column_by_name("ts_init").unwrap()).as_primitive::<Int64Type>();
                assert_eq!(
                    ts.values().as_ref(),
                    [close * 1_000_000],
                    "stamped at the close"
                );
                framed.push(symbol);
            }
            framed.sort_unstable();
            assert_eq!(
                framed,
                ["equity:QQQ", "equity:SPY"],
                "QQQ unchanged, framed"
            );
            tx[0].send(levels("SPY", &[("bid", "100", "2")])).unwrap();
        }
        let (tx, feed) = holds(&["equity:SPY"], taji_alpaca::provider());
        plane.feeds.lock().unwrap().push_back(feed);
        let query = "symbols=equity:SPY&session=24h&ticks=1";
        let mut each = depth_on(&plane, query, None);
        let books: [&[_]; 3] = [
            &[("bid", "100", "1"), ("bid", "99.99", "1")],
            &[("bid", "100", "2")],
            &[("bid", "100", "3")],
        ];
        for book in books {
            tx[0].send(levels("SPY", book)).unwrap();
            let (symbol, knowable_ms, rows) = depth_frame(&mut each).await;
            assert_eq!((symbol.as_str(), knowable_ms), ("equity:SPY", BASE_MS));
            let rungs = book.iter().enumerate();
            let want: Vec<_> = rungs
                .map(|(level, (side, price, size))| {
                    rung(side, i64::try_from(level).unwrap(), price, size, None)
                })
                .collect();
            assert_eq!(ladder(&rows), want, "the fold, no peak, no pulled row");
        }
    }

    /// Five symbols frame all five at each close; a consumer slower than a
    /// close loses the slices between, each whole: the one partly sent ends,
    /// then the newest.
    #[tokio::test(start_paused = true)]
    async fn a_slow_consumer_loses_whole_slices_never_one_symbol() {
        let names = ["AAPL", "MSFT", "NVDA", "QQQ", "SPY"];
        let items = names.map(|name| format!("equity:{name}"));
        let plane = Arc::new(Feeds::default());
        let (tx, feed) = holds(
            &items.each_ref().map(String::as_str),
            taji_alpaca::provider(),
        );
        plane.feeds.lock().unwrap().push_back(feed);
        let query = format!("symbols={}&session=24h", items.join(","));
        let mut fed = depth_on(&plane, &query, Some(QUARTER));
        for (tx, name) in tx.iter().zip(names) {
            tx.send(levels(name, &[("bid", "10", "1")])).unwrap();
        }
        // A ms past each close: tokio rounds a timer up to its wheel's ms.
        pass(Duration::from_millis(1)).await;
        for _ in 0..6 {
            pass(QUARTER).await;
        }
        let mut by_close = BTreeMap::<i64, Vec<String>>::new();
        while let Ok(frame) = fed.try_recv() {
            let Fed::Arrow {
                knowable_ms,
                symbol,
                ..
            } = frame
            else {
                panic!("only books");
            };
            by_close
                .entry(knowable_ms)
                .or_default()
                .push(symbol.unwrap());
            pass(Duration::ZERO).await;
        }
        let whole = items.to_vec();
        for symbols in by_close.values_mut() {
            symbols.sort_unstable();
            assert_eq!(*symbols, whole, "a slice is whole");
        }
        assert_eq!(
            by_close.keys().copied().collect::<Vec<_>>(),
            [BASE_MS + 250, BASE_MS + 1500],
            "the first slice, then the newest"
        );
    }

    /// A level pulled within a slice is a row of size 0 with its peak, after
    /// every live row of its side.
    #[tokio::test(start_paused = true)]
    async fn a_level_pulled_within_a_slice_is_a_size_zero_row_after_the_live_ones() {
        let plane = Arc::new(Feeds::default());
        let (tx, feed) = holds(&["equity:SPY"], taji_alpaca::provider());
        plane.feeds.lock().unwrap().push_back(feed);
        let query = "symbols=equity:SPY&session=24h&ticks=1";
        let mut fed = depth_on(&plane, query, Some(QUARTER));
        let first = [
            ("bid", "100.00", "5"),
            ("bid", "99.99", "3"),
            ("ask", "100.01", "4"),
        ];
        tx[0].send(levels("SPY", &first)).unwrap();
        let then = [("bid", "100.00", "6"), ("ask", "100.01", "4")];
        tx[0].send(levels("SPY", &then)).unwrap();
        let (_, _, rows) = depth_frame(&mut fed).await;
        assert_eq!(
            ladder(&rows),
            [
                rung("bid", 0, "100", "6", Some("6")),
                rung("bid", 1, "99.99", "0", Some("3")),
                rung("ask", 0, "100.01", "4", Some("4")),
            ]
        );
    }

    /// A book on another grid closes the slice at once; `levels=2` keeps two
    /// live rows a side.
    #[tokio::test(start_paused = true)]
    async fn a_grid_change_closes_the_slice_and_levels_keeps_n_live_rows() {
        let plane = Arc::new(Feeds::default());
        let (tx, feed) = holds(&["equity:SPY"], taji_alpaca::provider());
        plane.feeds.lock().unwrap().push_back(feed);
        let query = "symbols=equity:SPY&session=24h&ticks=1&levels=2";
        let mut fed = depth_on(&plane, query, Some(QUARTER));
        let dollars = [
            ("bid", "200.00", "1"),
            ("bid", "199.99", "1"),
            ("bid", "199.98", "1"),
            ("ask", "200.01", "1"),
        ];
        tx[0].send(levels("SPY", &dollars)).unwrap();
        let cents = [("bid", "0.50", "7"), ("ask", "0.5002", "7")];
        tx[0].send(levels("SPY", &cents)).unwrap();
        let start = tokio::time::Instant::now();
        let (_, knowable_ms, rows) = depth_frame(&mut fed).await;
        assert_eq!(tokio::time::Instant::now(), start, "at once");
        assert_eq!(knowable_ms, BASE_MS, "at the book's receipt");
        assert_eq!(
            ladder(&rows),
            [
                rung("bid", 0, "200", "1", Some("1")),
                rung("bid", 1, "199.99", "1", Some("1")),
                rung("ask", 0, "200.01", "1", Some("1")),
            ]
        );
        let (_, knowable_ms, rows) = depth_frame(&mut fed).await;
        assert_eq!(knowable_ms, BASE_MS + 250);
        assert_eq!(
            ladder(&rows),
            [
                rung("bid", 0, "0.5", "7", Some("7")),
                rung("ask", 0, "0.5002", "7", Some("7")),
            ]
        );
    }

    /// A lapse frames the symbol's flushed slice, then `shut`, and reopens it
    /// alone after 1 s, doubling while no book comes; then books resume.
    #[tokio::test(start_paused = true)]
    async fn a_lapse_flushes_then_shuts_and_reopens_the_symbol_after_its_backoff() {
        let plane = Arc::new(Feeds::default());
        let mut senders = Vec::new();
        for _ in 0..3 {
            let (tx, feed) = holds(&["equity:SPY"], taji_alpaca::provider());
            plane.feeds.lock().unwrap().push_back(feed);
            senders.extend(tx);
        }
        let query = "symbols=equity:SPY&session=24h&ticks=1";
        let mut fed = depth_on(&plane, query, Some(QUARTER));
        senders[0]
            .send(levels("SPY", &[("bid", "100", "5")]))
            .unwrap();
        let (_, knowable_ms, _) = depth_frame(&mut fed).await;
        assert_eq!(knowable_ms, BASE_MS + 250);
        senders[0]
            .send(levels("SPY", &[("bid", "100", "6")]))
            .unwrap();
        (senders[0].send(TickEvent::Lapsed("the upstream ended".into()))).unwrap();
        let (symbol, knowable_ms, rows) = depth_frame(&mut fed).await;
        assert_eq!(
            (symbol.as_str(), knowable_ms),
            ("equity:SPY", BASE_MS + 250)
        );
        assert_eq!(
            ladder(&rows),
            [rung("bid", 0, "100", "6", Some("6"))],
            "the flush"
        );
        let Some(Fed::Shut {
            knowable_ms,
            symbol,
            reason,
        }) = fed.recv().await
        else {
            panic!("the shut");
        };
        assert_eq!(
            (knowable_ms, symbol.as_str(), reason.as_str()),
            (BASE_MS + 250, "equity:SPY", "the upstream ended")
        );
        for (backoff, asks) in [(1000, 2), (2000, 3)] {
            pass(Duration::from_millis(backoff - 1)).await;
            assert_eq!(plane.asks().len(), asks - 1, "not before {backoff} ms");
            pass(Duration::from_millis(1)).await;
            assert_eq!(plane.asks()[asks - 1], ["equity:SPY"], "reopened alone");
            if asks == 2 {
                senders[1].send(TickEvent::Lapsed("again".into())).unwrap();
                assert!(matches!(fed.recv().await, Some(Fed::Shut { .. })));
            }
        }
        senders[2]
            .send(levels("SPY", &[("bid", "100", "7")]))
            .unwrap();
        let (symbol, knowable_ms, rows) = depth_frame(&mut fed).await;
        assert_eq!(symbol, "equity:SPY");
        assert_eq!(knowable_ms % 250, 0, "on the grid");
        assert_eq!(
            ladder(&rows),
            [rung("bid", 0, "100", "7", Some("7"))],
            "resumed"
        );
    }

    /// Each depth frame states its own symbol's provider's book scope.
    #[tokio::test(start_paused = true)]
    async fn each_depth_frame_states_its_symbols_provider_scope() {
        taji_trading::hub::Vendors::default()
            .add(
                vec![Arc::new(|| {
                    Arc::new(taji_databento::source::Databento::default())
                })],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        let plane = Arc::new(Feeds::default());
        let (spy, spy_feed) = holds(&["equity:SPY"], taji_databento::provider());
        let (qqq, qqq_feed) = holds(&["equity:QQQ"], taji_alpaca::provider());
        plane
            .feeds
            .lock()
            .unwrap()
            .push_back(spy_feed.and(qqq_feed));
        let query = "symbols=equity:SPY,equity:QQQ&session=24h";
        let mut fed = depth_on(&plane, query, None);
        let scope = |rows: &RecordBatch| rows.schema().metadata().get(read_meta::SCOPE).cloned();
        spy[0].send(book("SPY", 1)).unwrap();
        let (symbol, _, rows) = depth_frame(&mut fed).await;
        assert_eq!(symbol, "equity:SPY");
        assert_eq!(
            scope(&rows).as_deref(),
            Some(r#"{"levels":10,"venues":["XNAS"]}"#)
        );
        qqq[0].send(book("QQQ", 2)).unwrap();
        let (symbol, _, rows) = depth_frame(&mut fed).await;
        assert_eq!((symbol.as_str(), scope(&rows)), ("equity:QQQ", None));
    }

    /// A batch's own `scope` reaches its frame ahead of its provider's.
    #[tokio::test(start_paused = true)]
    async fn a_batchs_stated_scope_reaches_its_frame() {
        taji_trading::hub::Vendors::default()
            .add(
                vec![Arc::new(|| {
                    Arc::new(taji_databento::source::Databento::default())
                })],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        let plane = Arc::new(Feeds::default());
        let (spy, feed) = holds(&["equity:SPY"], taji_databento::provider());
        plane.feeds.lock().unwrap().push_back(feed);
        let mut fed = depth_on(&plane, "symbols=equity:SPY&session=24h", None);
        let stated = r#"{"levels":null,"venues":["XNAS"]}"#;
        let TickEvent::Batch(batch) = book("SPY", 1) else {
            unreachable!()
        };
        let mut metadata = batch.schema().metadata().clone();
        metadata.insert(read_meta::SCOPE.to_string(), stated.to_string());
        let schema = batch.schema().as_ref().clone().with_metadata(metadata);
        let batch = batch.with_schema(Arc::new(schema)).unwrap();
        spy[0].send(TickEvent::Batch(batch)).unwrap();
        let (_, _, rows) = depth_frame(&mut fed).await;
        assert_eq!(
            rows.schema()
                .metadata()
                .get(read_meta::SCOPE)
                .map(String::as_str),
            Some(stated)
        );
    }

    /// The databento source, whose equity book holds 10 levels a side.
    fn capped_at_ten() -> taji_brokerage::ProviderId {
        taji_trading::hub::Vendors::default()
            .add(
                vec![Arc::new(|| {
                    Arc::new(taji_databento::source::Databento::default())
                })],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        taji_databento::provider()
    }

    /// SPY's full book at `at` ns: ten bids down from `top` cents, one ask at 101, each level
    /// confirmed at `at`.
    fn ten_bids(top: i64, at: i64) -> TickEvent {
        use taji_brokerage::reference::depth;
        let row = |side: &str, level: i64, cents: i64| depth::Row {
            symbol: "SPY".into(),
            ts_event: at,
            ts_init: at,
            side: Some(side.into()),
            level,
            price: Some(Decimal::new(cents, 2)),
            size: Some(Decimal::ONE),
            confirmed: Some(at),
            ..Default::default()
        };
        let mut rows: Vec<_> = (0..10)
            .map(|level| row("bid", level, top - level))
            .collect();
        rows.push(row("ask", 0, 10_100));
        TickEvent::Batch(depth::to_batch(&rows).unwrap())
    }

    /// A frame's `(price, size, confirmed)` of each bid, in order.
    fn bids_confirmed(rows: &RecordBatch) -> Vec<Bid> {
        let side = rows.column_by_name("side").unwrap().as_string::<i32>();
        let confirmed = (rows.column_by_name("confirmed").unwrap()).as_primitive::<Int64Type>();
        let dec = |name: &str, i: usize| {
            let col = rows.column_by_name(name).unwrap();
            let col = col.as_any().downcast_ref::<arrow::array::Decimal128Array>();
            read::dec_at(col.unwrap(), i).unwrap()
        };
        (0..rows.num_rows())
            .filter(|&i| side.value(i) == "bid")
            .map(|i| {
                let at = confirmed.is_valid(i).then(|| confirmed.value(i));
                (dec("price", i), dec("size", i), at)
            })
            .collect()
    }

    type Bid = (Decimal, Decimal, Option<i64>);

    /// [`BASE`] plus `ms`, in ns.
    fn base_plus(ms: i64) -> i64 {
        (BASE_MS + ms) * 1_000_000
    }

    /// A capped book's bids moving up a cent, on a stream of `query`: the last frame's bids.
    async fn moved_up(query: &str) -> (Vec<Bid>, mpsc::Receiver<Fed>, TickTx) {
        let plane = Arc::new(Feeds::default());
        let (tx, feed) = holds(&["equity:SPY"], capped_at_ten());
        plane.feeds.lock().unwrap().push_back(feed);
        let mut fed = depth_on(&plane, query, Some(QUARTER));
        tx[0].send(ten_bids(10_000, base_plus(10))).unwrap();
        depth_frame(&mut fed).await;
        tx[0].send(ten_bids(10_001, base_plus(260))).unwrap();
        let (_, _, rows) = depth_frame(&mut fed).await;
        let tx = tx.into_iter().next().unwrap();
        (bids_confirmed(&rows), fed, tx)
    }

    /// The ten bids from `top` cents, each of size 1 confirmed at `at`.
    fn stated(top: i64, at: i64) -> Vec<Bid> {
        (0..10)
            .map(|level| (Decimal::new(top - level, 2), Decimal::ONE, Some(at)))
            .collect()
    }

    /// With `extended=1`, the level a full capped side's move pushed past its window frames on
    /// after the live rows, at its last size and the instant of the book that stated it.
    #[tokio::test(start_paused = true)]
    async fn an_extended_depth_stream_serves_levels_that_left_a_capped_window_with_their_instant() {
        let query = "symbols=equity:SPY&session=24h&ticks=1&extended=1";
        let (bids, _fed, _tx) = moved_up(query).await;
        let mut want = stated(10_001, base_plus(260));
        want.push((Decimal::new(9_991, 2), Decimal::ONE, Some(base_plus(10))));
        assert_eq!(bids, want);
    }

    /// The same books with no `extended` frame the level that left as pulled, size 0.
    #[tokio::test(start_paused = true)]
    async fn a_default_depth_stream_of_the_same_books_serves_none() {
        let (bids, _fed, _tx) = moved_up("symbols=equity:SPY&session=24h&ticks=1").await;
        let mut want = stated(10_001, base_plus(260));
        want.push((Decimal::new(9_991, 2), Decimal::ZERO, Some(base_plus(10))));
        assert_eq!(bids, want);
    }

    /// A `shut` drops the slice: the next book frames no level the old one kept.
    #[tokio::test(start_paused = true)]
    async fn a_shut_clears_the_kept_levels() {
        let query = "symbols=equity:SPY&session=24h&ticks=1&extended=1";
        let (bids, mut fed, tx) = moved_up(query).await;
        assert_eq!(bids[10].1, Decimal::ONE, "99.91 kept");
        tx.send(TickEvent::Shut("the session ended".into()))
            .unwrap();
        tx.send(ten_bids(10_001, base_plus(270))).unwrap();
        let rows = loop {
            match fed.recv().await {
                Some(Fed::Shut { .. }) => break depth_frame(&mut fed).await.2,
                Some(Fed::Arrow { .. }) => {}
                _ => panic!("a shut"),
            }
        };
        assert_eq!(bids_confirmed(&rows), stated(10_001, base_plus(270)));
    }

    /// A Rust plugin's stream as `taji-sdk`'s `Depth::of("crypto:BTC/USD").ticks(1).extended()
    /// .every(100 ms)` asks it (its `extended_reaches_the_query`), its `every` split off as the host
    /// splits it, opens.
    #[test]
    fn a_rust_plugins_extended_depth_stream_is_accepted() {
        let every = Some(Duration::from_millis(100));
        let query = "symbols=crypto%3ABTC%2FUSD&ticks=1&extended=1";
        assert!(refusal("depth", query, every).is_none());
    }

    /// `extended` without `every` or without `ticks` has no slice to keep levels in.
    #[test]
    fn extended_without_every_or_ticks_is_refused() {
        let sentence = "extended keeps the levels a slice saw: it needs every and ticks";
        for (query, every) in [
            ("symbols=equity:SPY&ticks=1&extended=1", None),
            ("symbols=equity:SPY&extended=1", Some(QUARTER)),
        ] {
            let refusal = refusal("depth", query, every).expect("refused");
            assert_eq!(
                (refusal.status, refusal.reason.as_str()),
                (400, sentence),
                "{query}"
            );
        }
        assert!(
            refusal(
                "depth",
                "symbols=equity:SPY&ticks=1&extended=1",
                Some(QUARTER)
            )
            .is_none()
        );
    }
}
