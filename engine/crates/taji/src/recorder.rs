//! The recorder: what the kernel reads and holds open of its own, window or
//! none, so the store keeps what cannot be bought back; `recorder_off` in the
//! settings stops it, and `GET /read/recorder` lists what it holds.
//!
//! - At each US equities session close, the whole chain of every symbol on any
//!   watchlist, in a position or a plugin names (`record`), once: a `chains` read on the bulk lane, as
//!   [`taji_trading::hub::Hub::prefetch_chain`] reads one, one at a time per
//!   provider, which the store holds as served. The close is due once strictly
//!   after the last poll ([`last_close`]), so a symbol is read once a New
//!   York date and a refusal is not asked again that day.
//! - A subscription to each `store = true` product of shape `values` a layer of
//!   any Desk's layouts binds, on that pane's symbol under the layer's words,
//!   or a Desk names ([`products`]), whose rows the host records as they are
//!   pushed.
//! - The tape: of each symbol `recorder_tape` names, and of each pane's,
//!   active or shelved, holding a layer that draws the book or the prints
//!   live ([`booked`]), the quotes and the prints streamed live and unbilled,
//!   folded into a row a second in the store ([`tape`]); its book and its
//!   prints recorded into `flow.db` by the minute ([`book`]), whose hour and
//!   day tiers are rolled on the first pass and each minute after. On the
//!   first pass and at each close, rows older than the `recorder_tape_days`
//!   recorded before the newest day are pruned, then `flow.db`'s oldest
//!   recorded days until it fits `recorder_tape_gb`. Both run on one blocking
//!   thread, one pass at a time ([`Upkeep`]), never on the loop.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use taji_brokerage::alerts::{self, AlertFire};
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::read::{Lane, chain_class};
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Policy, ProviderId, StreamAsk, Subject,
};
use taji_pane_layout::{ColumnRef, Desk, persist};
use taji_plugin::{Manifest, Shape};
use taji_trading::TradingModel;
use taji_trading::hub::products::metered;
use taji_trading::hub::store::{Paid, Store};
use taji_trading::hub::{Feed, HistoryPlane, PREFETCH, held_spans, source};
use taji_types::DeskId;
use tokio::sync::Semaphore;

use crate::study::Spec;
use crate::study::runs::Kept;
use crate::wire::ws::Stamper;
use crate::wire::{Reply, Request};

mod book;
mod tape;

/// Seconds between two passes over what the Desks bind and list.
const REFRESH_S: i64 = 5;

/// The latest US equities session close at or before `now`, UTC seconds:
/// where the recorder reads chains and a kept study runs again. `None` past
/// the calendar's reach.
#[must_use]
pub fn last_close(now: i64) -> Option<i64> {
    last(AlertFire::BeforeSessionEnd { minutes: 0 }, now)
}

/// The latest 09:00 New York on a US equities session day at or before
/// `now`, UTC seconds: where a view kept `pre_open` runs again. `None` past
/// the calendar's reach.
#[must_use]
pub fn last_pre_open(now: i64) -> Option<i64> {
    last(AlertFire::EtWall { hour: 9, minute: 0 }, now)
}

/// The latest instant `fire` names on a US equities session day at or before `now`.
fn last(fire: AlertFire, now: i64) -> Option<i64> {
    // Each instant lands on its New York date's UTC date, so UTC dates walk them.
    let today = Timestamp::from_second(now)
        .ok()?
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    (0..16)
        .filter_map(|back| today.checked_sub(jiff::Span::new().days(back)).ok())
        .filter_map(|date| alerts::fire_instant(fire, SessionCalendar::UsEquities, date))
        .map(|at| at.as_second())
        .find(|&at| at <= now)
}

/// A product a layer binds, on one symbol under its words.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bound {
    pub product: DataProduct,
    pub symbol: Subject,
    pub words: BTreeMap<String, String>,
}

/// The products a tape symbol is held open on.
const TAPED: [DataProduct; 3] = [DataProduct::Quotes, DataProduct::Depth, DataProduct::Trades];

/// Days of tape kept where `recorder_tape_days` is no positive integer.
const TAPE_DAYS: u32 = 30;
/// The recorded flow store's cap where `recorder_tape_gb` is no positive number.
const TAPE_GB: f64 = 20.0;

/// `gb` gigabytes in bytes, a positive cap that saturates.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`gb` is positive; `as` saturates past u64"
)]
fn bytes_of(gb: f64) -> u64 {
    (gb * 1e9).round() as u64
}

/// What the trader names to tape: `recorder_tape`, `recorder_tape_days` and
/// `recorder_tape_gb`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tape {
    pub items: BTreeSet<Subject>,
    /// Each entry that is no item, as written.
    pub bad: Vec<String>,
    pub days: u32,
    pub gb: f64,
}

impl Default for Tape {
    fn default() -> Self {
        Self {
            items: BTreeSet::new(),
            bad: Vec::new(),
            days: TAPE_DAYS,
            gb: TAPE_GB,
        }
    }
}

impl Tape {
    /// The settings' `recorder_tape` list, `recorder_tape_days` and
    /// `recorder_tape_gb`, each `None` unset.
    #[must_use]
    pub fn of(list: Option<&Value>, days: Option<&Value>, gb: Option<&Value>) -> Self {
        let mut tape = Self::default();
        for entry in list.and_then(Value::as_array).into_iter().flatten() {
            match entry.as_str().map(str::parse::<Subject>) {
                Some(Ok(item)) => {
                    tape.items.insert(item);
                }
                Some(Err(_)) => tape
                    .bad
                    .push(entry.as_str().unwrap_or_default().to_string()),
                None => tape.bad.push(entry.to_string()),
            }
        }
        if let Some(days) = (days.and_then(Value::as_u64))
            .filter(|&days| days > 0)
            .and_then(|days| u32::try_from(days).ok())
        {
            tape.days = days;
        }
        if let Some(gb) = (gb.and_then(Value::as_f64)).filter(|&gb| gb > 0.0) {
            tape.gb = gb;
        }
        tape
    }

    /// A `recorder_tape` list as stored: each entry that parses as its item's
    /// name, so the window finds it among the recorder's rows; any other as written.
    #[must_use]
    pub fn canonical(list: Value) -> Value {
        let Value::Array(entries) = list else {
            return list;
        };
        (entries.into_iter())
            .map(|entry| match entry.as_str().map(str::parse::<Subject>) {
                Some(Ok(item)) => Value::String(item.to_string()),
                _ => entry,
            })
            .collect()
    }

    /// Each stream the tape holds open.
    fn streams(&self) -> impl Iterator<Item = Bound> + '_ {
        self.items.iter().flat_map(|item| {
            TAPED.map(|product| Bound {
                product,
                symbol: item.clone(),
                words: BTreeMap::new(),
            })
        })
    }
}

/// What the kernel wants recorded now: nothing where `off`.
#[derive(Default)]
pub struct Ask {
    pub off: bool,
    /// Whose chains a close reads.
    pub symbols: BTreeSet<Subject>,
    pub bound: BTreeSet<Bound>,
    pub tape: Tape,
}

impl Ask {
    /// The watchlist and position symbols ([`symbols`]) with each item a
    /// plugin asks the chain of held (`recorded`), the products `desks` bind
    /// or name ([`bound`]) among `manifests`' products, and `tape` with each
    /// pane's order-flow symbol ([`booked`]); `study` is a desk's stored
    /// study's spec, by id.
    #[must_use]
    pub fn of(
        desks: &[Desk],
        models: &[TradingModel],
        recorded: impl IntoIterator<Item = Subject>,
        manifests: &[Manifest],
        off: bool,
        mut tape: Tape,
        study: impl Fn(DeskId, &str) -> Option<Spec>,
    ) -> Self {
        tape.items.extend(booked(desks, manifests));
        let mut symbols = symbols(desks, models);
        symbols.extend(recorded);
        Self {
            off,
            symbols,
            bound: bound(desks, manifests, study),
            tape,
        }
    }
}

/// What the recorder holds, shared with the connection thread that answers
/// `GET /read/recorder`.
#[derive(Clone, Default)]
pub struct Listing(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    off: bool,
    chains: BTreeSet<Subject>,
    /// Each bound product, the provider holding it (`None` where off and none
    /// is known) or why none streams it.
    products: Vec<(Bound, Result<Option<ProviderId>, String>)>,
    tape: Tape,
    /// Each tape stream, the provider it is open on or why it was refused;
    /// empty while off.
    taped: HashMap<Bound, Result<ProviderId, String>>,
}

/// A tape stream's fold task, aborted as it drops.
struct Taped(tokio::task::JoinHandle<()>);

impl Drop for Taped {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct Recorder {
    /// The last poll's instant.
    since: Timestamp,
    /// When the Desks were last read, `None` before the first poll and once
    /// [`Self::stale`].
    refreshed: Option<Timestamp>,
    /// The switch as the last read saw it.
    off: bool,
    /// `recorder_tape` and `recorder_tape_days` as the last read saw them.
    taping: Tape,
    /// Each provider's one recorder read at a time.
    gates: HashMap<ProviderId, Arc<Semaphore>>,
    /// Each bound product's subscription, or why it was refused.
    streams: HashMap<Bound, Result<(Feed, ProviderId), String>>,
    /// Each tape stream's fold task and its provider, or why it was refused.
    tape: HashMap<Bound, Result<(Taped, ProviderId), String>>,
    /// Whether the tape is due a prune.
    unpruned: bool,
    /// The minute the last [`Upkeep`] started in.
    kept_up: Option<i64>,
    /// The last [`Upkeep`]'s run.
    upkeep: Option<tokio::task::JoinHandle<()>>,
    /// Through when `flow.db` is rolled, UTC ms, `None` until a roll of all of it succeeds.
    rolled: Arc<Mutex<Option<i64>>>,
    listing: Listing,
    /// Where a flipped switch frames `changed recorder`.
    changes: Stamper,
}

/// One pass of the store's own upkeep, which reads and deletes for seconds.
struct Upkeep {
    store: Store,
    /// Where due: the UTC day now, the days kept before the newest, and `flow.db`'s cap in bytes.
    prune: Option<(i64, usize, u64)>,
    /// What `flow.db` holds whole: its windows closed by then are rolled.
    sealed_ms: i64,
    /// [`Recorder::rolled`].
    rolled: Arc<Mutex<Option<i64>>>,
}

impl Upkeep {
    fn run(self) {
        if let Some((today, kept, cap)) = self.prune {
            let flow = self.store.flow();
            let mut days = self.store.tape_days();
            days.extend(flow.iter().flat_map(|flow| flow.recorded_days()));
            // Counted in days recorded, not off a clock that may be wrong: a day
            // under a wrong date is one day, not the age of every other.
            let before = (days.range(..=today).rev())
                .nth(kept)
                .map_or(0, |day| day * 86_400);
            if let Err(why) = self.store.prune_tape(before) {
                log::warn!("recorder: the tape not pruned: {why}");
            }
            if let Err(why) = flow.and_then(|flow| flow.prune(before * 1_000, cap)) {
                log::warn!("recorder: flow not pruned: {why}");
            }
        }
        let mut rolled = self.rolled.lock().unwrap_or_else(PoisonError::into_inner);
        let roll = |flow: Arc<taji_trading::hub::flow::db::Flow>| match *rolled {
            Some(at) => flow.roll_since(at, self.sealed_ms),
            None => flow.roll(self.sealed_ms),
        };
        match self.store.flow().and_then(roll) {
            Ok(()) => *rolled = Some(self.sealed_ms),
            Err(why) => log::warn!("recorder: flow not rolled: {why}"),
        }
    }
}

impl Recorder {
    /// A recorder whose first close is the first after `now`: one missed
    /// while Taji was down is not read.
    #[must_use]
    pub fn new(now: Timestamp, listing: Listing, changes: Stamper) -> Self {
        Self {
            since: now,
            refreshed: None,
            off: false,
            taping: Tape::default(),
            gates: HashMap::new(),
            streams: HashMap::new(),
            tape: HashMap::new(),
            unpruned: true,
            kept_up: None,
            upkeep: None,
            rolled: Arc::default(),
            listing,
            changes,
        }
    }

    /// What the Desks bind may have changed (a verb was applied): the next
    /// poll reads them.
    pub fn stale(&mut self) {
        self.refreshed = None;
    }

    /// The poll at `now`: at a session close and every [`REFRESH_S`], `ask`
    /// is read; at the close each of its symbols' chains is read as a task on
    /// `runtime`, and each pass holds a subscription to every product it
    /// binds and each tape stream folding into `store`, one refused or ended
    /// tried again, and drops the rest; each minute starts an [`Upkeep`] once
    /// the last is done, the first and each after a close pruning the tape; `off` flipped or `tape` changed since the last read is read
    /// at once and framed `changed recorder` once the listing holds it.
    #[expect(clippy::too_many_arguments)]
    pub fn poll(
        &mut self,
        now: Timestamp,
        off: bool,
        tape: &Tape,
        ask: impl FnOnce() -> Ask,
        plane: &Arc<dyn HistoryPlane>,
        store: &Store,
        runtime: &tokio::runtime::Handle,
    ) {
        let since = std::mem::replace(&mut self.since, now);
        let closed = last_close(now.as_second()).is_some_and(|at| at > since.as_second());
        if !closed
            && off == self.off
            && *tape == self.taping
            && (self.refreshed).is_some_and(|at| now.as_second() - at.as_second() < REFRESH_S)
        {
            return;
        }
        self.refreshed = Some(now);
        let flipped = std::mem::replace(&mut self.off, off) != off;
        let retaped = std::mem::replace(&mut self.taping, tape.clone()) != *tape;
        let ask = ask();
        if closed && !ask.off {
            for item in &ask.symbols {
                self.read_chain(item.clone(), now.as_second(), plane, runtime);
            }
        }
        self.streams
            .retain(|bound, _| !ask.off && ask.bound.contains(bound));
        for bound in ask.bound.iter().filter(|_| !ask.off) {
            if matches!(self.streams.get(bound), Some(Ok(_))) {
                continue;
            }
            let words = &bound.words;
            let opened =
                crate::indicators::watch_product(&bound.symbol, bound.product, words, &**plane)
                    .and_then(|feed| {
                        let provider = (feed.provider_of(&bound.symbol))
                            .ok_or_else(|| "no provider streams it".to_string())?;
                        Ok((feed, provider))
                    });
            self.streams.insert(bound.clone(), opened);
        }
        let taped: BTreeSet<Bound> = (ask.tape.streams()).filter(|_| !ask.off).collect();
        self.tape.retain(|bound, _| taped.contains(bound));
        for bound in taped {
            if matches!(self.tape.get(&bound), Some(Ok((task, _))) if !task.0.is_finished()) {
                continue;
            }
            let opened = open_tape(&bound, plane, store, runtime);
            self.tape.insert(bound, opened);
        }
        self.unpruned |= closed;
        let minute = now.as_millisecond().div_euclid(60_000);
        let idle = (self.upkeep.as_ref()).is_none_or(tokio::task::JoinHandle::is_finished);
        if !ask.off && idle && (self.unpruned || self.kept_up != Some(minute)) {
            self.kept_up = Some(minute);
            let upkeep = Upkeep {
                store: store.clone(),
                prune: std::mem::take(&mut self.unpruned).then(|| {
                    let today = now.as_second().div_euclid(86_400);
                    (today, ask.tape.days as usize, bytes_of(ask.tape.gb))
                }),
                // A window's last minute seals after the minute ends; roll a minute behind so it has landed.
                sealed_ms: now.as_millisecond() - 60_000,
                rolled: self.rolled.clone(),
            };
            self.upkeep = Some(runtime.spawn_blocking(move || upkeep.run()));
        }
        let mut held = self
            .listing
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *held = Held {
            off: ask.off,
            chains: ask.symbols,
            products: if ask.off {
                (ask.bound.iter())
                    .map(|bound| (bound.clone(), Ok(plugin_of(bound.product))))
                    .collect()
            } else {
                (self.streams.iter())
                    .map(|(bound, state)| {
                        let state = state.as_ref().map(|(_, p)| Some(*p)).map_err(Clone::clone);
                        (bound.clone(), state)
                    })
                    .collect()
            },
            taped: (self.tape.iter())
                .map(|(bound, state)| {
                    let state = state.as_ref().map(|(_, p)| *p).map_err(Clone::clone);
                    (bound.clone(), state)
                })
                .collect(),
            tape: ask.tape,
        };
        drop(held);
        if flipped || retaped {
            self.changes.send(taji_trading::ModelEvent::Changed {
                path: "recorder".into(),
            });
        }
    }

    /// `item`'s whole chain at `now` off the first provider that serves it,
    /// after that provider's read before it; a refusal is one debug line.
    fn read_chain(
        &mut self,
        item: Subject,
        now: i64,
        plane: &Arc<dyn HistoryPlane>,
        runtime: &tokio::runtime::Handle,
    ) {
        let Some(class) = chain_class(&item) else {
            return;
        };
        let g = Get {
            words: (PREFETCH.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            ..Get::new(DataProduct::Chains, vec![item.clone()], now)
        };
        let bulk = Policy {
            lane: Lane::Bulk,
            ..Policy::default()
        };
        let provider = match plane.source(&g, source::span(&g), class, &bulk) {
            Ok(order) => order.first().copied(),
            Err(why) => {
                log::debug!("recorder: no chain of {item}: {why:?}");
                None
            }
        };
        let Some(provider) = provider else {
            return;
        };
        let gate = (self.gates.entry(provider))
            .or_insert_with(|| Arc::new(Semaphore::new(1)))
            .clone();
        let policy = Policy {
            provider: Some(provider),
            ..bulk
        };
        let plane = plane.clone();
        runtime.spawn(async move {
            let Ok(_one) = gate.acquire_owned().await else {
                return;
            };
            let refused = match plane.fetch(&g, &policy, &Paid::default()).await {
                Ok(answer) => answer.missing.into_iter().next().map(|m| m.error),
                Err(why) => Some(why),
            };
            if let Some(why) = refused {
                log::debug!("recorder: {item} chain not read: {why:?}");
            }
        });
    }
}

/// `bound`'s tape stream, live and unbilled, folding into `store` as a task on
/// `runtime`: a dry run first names the provider that would serve it, and
/// one that bills is refused before anything opens. A book is recorded into
/// `flow.db` alone, refused where that will not open; prints go to both, the
/// tape's row alone where it will not.
fn open_tape(
    bound: &Bound,
    plane: &Arc<dyn HistoryPlane>,
    store: &Store,
    runtime: &tokio::runtime::Handle,
) -> Result<(Taped, ProviderId), String> {
    let item = &bound.symbol;
    let writer = |product| {
        let flow = store.flow()?;
        // Refused here for an item the store keeps none of.
        flow.find(product, item)?;
        Ok::<_, String>(book::Writer {
            flow,
            product,
            item: item.clone(),
        })
    };
    let book = match bound.product {
        DataProduct::Depth => Some(writer(DataProduct::Depth)?),
        _ => None,
    };
    let equity = item.class() == Some(InstrumentClass::Equity);
    let ask = StreamAsk {
        product: bound.product,
        symbols: vec![item.clone()],
        timeframe: None,
        since_utc: None,
        words: BTreeMap::new(),
        // The hold filters the session: every hour is one upstream.
        session: (equity && bound.product != DataProduct::Depth).then_some(EquitySession::H24),
    };
    let live = Policy {
        live_only: true,
        ..Policy::default()
    };
    let serving = |policy: &Policy| {
        let feed = plane
            .stream(&ask, policy)
            .map_err(|why| taji_trading::hub::reason(&why).to_string())?;
        let provider =
            (feed.provider_of(item)).ok_or_else(|| "no provider streams it".to_string())?;
        if metered(provider) {
            return Err(format!(
                "{} bills for its stream; the recorder buys none",
                provider.wire()
            ));
        }
        Ok((feed, provider))
    };
    serving(&Policy {
        dry_run: true,
        ..live
    })?;
    let (feed, provider) = serving(&live)?;
    let task = if let Some(writer) = book {
        let recording = book::Recording::new(bound.product, provider);
        runtime.spawn(book::run(feed, writer, recording))
    } else {
        let prints = (bound.product == DataProduct::Trades)
            .then(|| writer(DataProduct::Trades))
            .and_then(|writer| {
                writer
                    .inspect_err(|why| log::warn!("recorder: {item}'s prints not kept: {why}"))
                    .ok()
            })
            .map(|writer| (book::Recording::new(bound.product, provider), writer));
        let fold = tape::Fold::new(bound.product, item.clone(), provider);
        runtime.spawn(tape::run(feed, store.clone(), fold, prints))
    };
    Ok((Taped(task), provider))
}

/// Every symbol on any of `desks`' watchlists, shelved lists included, and
/// the underlying of every position `models` book.
#[must_use]
pub fn symbols(desks: &[Desk], models: &[TradingModel]) -> BTreeSet<Subject> {
    let listed = desks.iter().flat_map(Desk::items).cloned();
    let held = models.iter().flat_map(TradingModel::book).map(|row| {
        let item = Subject::Instrument(row.instrument);
        item.underlying().unwrap_or(item)
    });
    listed.chain(held).collect()
}

/// A product `desk` names, under its words, on one symbol.
#[derive(Debug, PartialEq)]
pub struct Named {
    pub product: String,
    pub words: BTreeMap<String, Value>,
    pub symbol: Subject,
}

/// Each product `desk` names, on each symbol it is read on: a product
/// column the desk names ([`Desk::columns`]), and what a kept card's study
/// reads besides bars ([`Spec::products`]) on the symbol a feature names,
/// else the study's; `study` is the desk's stored study's spec, by id.
pub fn products(desk: &Desk, study: impl Fn(&str) -> Option<Spec>) -> Vec<Named> {
    let named = |product: &str, words: Option<&BTreeMap<String, Value>>, symbol: &Subject| Named {
        product: product.to_owned(),
        words: crate::indicators::canonical_words(product, words.unwrap_or(&BTreeMap::new())),
        symbol: symbol.clone(),
    };
    let mut out = Vec::new();
    for one in desk.columns() {
        if let ColumnRef::Product(column) = one.column {
            out.extend(
                (one.symbols.into_iter()).map(|s| named(&column.name, Some(&column.words), s)),
            );
        }
    }
    let specs = (crate::stock_panes::named(desk).into_iter()).filter_map(|view| match view {
        Kept::Study(id) => study(&id),
        Kept::Table(_) => None,
    });
    for spec in specs {
        let symbols = spec.symbols();
        for read in spec.products() {
            let on = read.on.map_or(&symbols[..], std::slice::from_ref);
            out.extend(
                on.iter()
                    .map(|symbol| named(read.product, read.words, symbol)),
            );
        }
    }
    out
}

/// `words` as a [`Bound`] holds them: a string as itself, else its JSON.
fn worded(words: impl IntoIterator<Item = (String, Value)>) -> BTreeMap<String, String> {
    (words.into_iter())
        .map(|(word, v)| match v {
            Value::String(s) => (word, s),
            v => (word, v.to_string()),
        })
        .collect()
}

/// Each `store = true` product of shape `values` that a layer of any layout of
/// `desks`, active or shelved, binds, on its pane's symbol under the words
/// its params give, or a desk names ([`products`], `study` a desk's stored
/// study's spec, by id), under the words it gives; a binding whose params
/// the layer refuses is left out.
#[must_use]
pub fn bound(
    desks: &[Desk],
    manifests: &[Manifest],
    study: impl Fn(DeskId, &str) -> Option<Spec>,
) -> BTreeSet<Bound> {
    let mut stored = HashMap::new();
    for m in manifests {
        for p in &m.products {
            let name = format!("{}.{}", m.id, p.name);
            if let (true, Some(Shape::Values), Some(word)) =
                (p.store, p.shape, DataProduct::of_wire(&name))
            {
                stored.insert(name, (word, p));
            }
        }
    }
    let mut layers = HashMap::new();
    for m in manifests {
        for decl in m.ui.iter().flat_map(|ui| &ui.layers) {
            let Some(&(word, product)) = stored.get(&decl.product) else {
                continue;
            };
            let layer = taji_indicators_host::Layer {
                decl: decl.clone(),
                words: product.words.clone(),
                model: product.model.clone(),
            };
            layers.insert(decl.id.clone(), (word, layer));
        }
    }
    let mut out = BTreeSet::new();
    for desk in desks {
        for pane in &panes(desk) {
            let Some(symbol) = &pane.symbol else {
                continue;
            };
            for ind in &pane.indicators {
                let Some((product, layer)) = layers.get(&ind.snapshot.definition) else {
                    continue;
                };
                let Ok(words) = layer.words(&ind.snapshot.params) else {
                    continue;
                };
                out.insert(Bound {
                    product: *product,
                    symbol: symbol.clone(),
                    words: worded(words),
                });
            }
        }
        for named in products(desk, |id| study(desk.id, id)) {
            if let Some(&(product, _)) = stored.get(&named.product) {
                out.insert(Bound {
                    product,
                    symbol: named.symbol,
                    words: worded(named.words),
                });
            }
        }
    }
    out
}

/// The symbol of every pane of `desks`, active or shelved, holding a layer
/// whose product reads `depth` or `trades` live: the book and prints it draws
/// from are taped. A `values` product's layer adds none: [`bound`] keeps its rows.
#[must_use]
pub fn booked(desks: &[Desk], manifests: &[Manifest]) -> BTreeSet<Subject> {
    let reads_flow = |product: &str| {
        manifests.iter().any(|m| {
            m.products.iter().any(|p| {
                format!("{}.{}", m.id, p.name) == product
                    && p.shape != Some(Shape::Values)
                    && (p.needs.iter()).any(|need| {
                        need.span == "live" && ["depth", "trades"].contains(&need.product.as_str())
                    })
            })
        })
    };
    let layers: BTreeSet<&str> = (manifests.iter())
        .flat_map(|m| m.ui.iter().flat_map(|ui| &ui.layers))
        .filter(|decl| reads_flow(&decl.product))
        .map(|decl| decl.id.as_str())
        .collect();
    (desks.iter().flat_map(panes))
        .filter(|pane| {
            (pane.indicators.iter()).any(|ind| layers.contains(ind.snapshot.definition.as_str()))
        })
        .filter_map(|pane| pane.symbol)
        .collect()
}

/// Every pane of `desk`, its active layout's and each shelved one's.
fn panes(desk: &Desk) -> Vec<persist::PaneRecord> {
    let (_, record) = persist::capture(desk);
    let shelved = (record.layouts.into_iter())
        .filter_map(|slot| slot.shelved)
        .flat_map(|shelf| shelf.panes);
    record.panes.into_iter().chain(shelved).collect()
}

/// The plugin a registered `product` is named for, which holds its rows;
/// `None` for a core product, whose holder only a stream names.
fn plugin_of(product: DataProduct) -> Option<ProviderId> {
    ProviderId::from_wire(product.wire().split_once('.')?.0)
}

/// `product`'s title as the catalog's row for it words it.
fn label(product: DataProduct) -> String {
    let word = match product.wire().split_once('.') {
        Some((_, name)) => name,
        None => crate::plugin::readiness::words::of(product),
    };
    crate::catalog::titled(word)
}

/// What the recorder holds, as `GET /read/recorder` answers it.
#[derive(Serialize, JsonSchema)]
pub struct Recordings {
    /// Whether `recorder_off` in the settings stops it; `rows` is what is
    /// held all the same.
    pub off: bool,
    /// The bytes the store takes on disk, all it holds and not the recorder's
    /// alone; `0` for a store in memory.
    pub bytes: u64,
    /// The bytes of row text the tape holds, uncompressed.
    pub tape_bytes: u64,
    /// The bytes of the books and prints the flow store recorded, compressed.
    pub flow_bytes: u64,
    /// The days of tape kept.
    pub tape_days: u32,
    /// The gigabytes of recorded books and prints kept, all symbols.
    pub tape_gb: f64,
    /// Each chain it reads at a close, one row per provider holding it, then
    /// each product it holds a subscription to, then each tape stream (one
    /// row per provider holding it, and one for the stream where it is
    /// refused or its provider holds no row yet), then each `recorder_tape`
    /// entry that is no item.
    pub rows: Vec<RecordedItem>,
}

/// One thing the recorder keeps.
#[derive(Serialize, JsonSchema)]
pub struct RecordedItem {
    /// `chains`, or the product's word.
    pub product: String,
    /// The product's title as the catalog words it.
    pub label: String,
    /// The item, `equity:AAPL`.
    pub symbol: String,
    /// The product's words as its layer binds them; empty on a chain.
    pub words: BTreeMap<String, String>,
    /// The provider it is held off, `null` where none holds it.
    pub provider: Option<String>,
    /// Why no provider streams a product, `null` while one does and on a
    /// chain, which is read at each close.
    pub refused: Option<String>,
    /// The New York date of the first row held, `null` before any.
    pub since: Option<String>,
    /// The rows held.
    pub rows: usize,
}

/// `GET /read/recorder` off `listing` and what `store` holds; `None` is
/// "not this route".
#[must_use]
pub fn intercept(request: &Request, listing: &Listing, store: &Store) -> Option<Reply> {
    let route = request.path.split('?').next().unwrap_or_default();
    (request.method == "GET" && route == "/read/recorder")
        .then(|| Reply::of(200, &recordings(listing, store)))
}

fn recordings(listing: &Listing, store: &Store) -> Recordings {
    let held = listing.0.lock().unwrap_or_else(PoisonError::into_inner);
    let mut rows = Vec::new();
    for symbol in &held.chains {
        if chain_class(symbol).is_none() {
            continue;
        }
        let spans = held_spans(
            &store.root,
            Some(DataProduct::Chains),
            std::slice::from_ref(symbol),
        );
        let row = |provider: Option<ProviderId>, since: Option<i64>, rows: usize| RecordedItem {
            product: DataProduct::Chains.wire().to_string(),
            label: label(DataProduct::Chains),
            symbol: symbol.to_string(),
            words: BTreeMap::new(),
            provider: provider.map(|p| p.wire().to_string()),
            refused: None,
            since: since.and_then(ny_date),
            rows,
        };
        if spans.is_empty() {
            rows.push(row(None, None, 0));
        }
        for span in spans {
            let first = span.spans.first().map(|s| s.from);
            rows.push(row(Some(span.provider), first, span.rows));
        }
    }
    for (bound, state) in &held.products {
        let provider = state.as_ref().ok().copied().flatten();
        let kept = provider.and_then(|p| store.held_of(bound.product, p, &bound.symbol));
        // Off, the provider is the product's plugin: it holds the item only where rows are kept.
        let provider = provider.filter(|_| !held.off || kept.is_some());
        rows.push(RecordedItem {
            product: bound.product.wire().to_string(),
            label: label(bound.product),
            symbol: bound.symbol.to_string(),
            words: bound.words.clone(),
            provider: provider.map(|p| p.wire().to_string()),
            refused: state.as_ref().err().cloned(),
            since: kept.and_then(|(from, _)| ny_date(from)),
            rows: kept.map_or(0, |(_, rows)| rows),
        });
    }
    let flow = store
        .flow()
        .map_err(|why| log::warn!("recorder: {why}"))
        .ok();
    for bound in held.tape.streams() {
        let holders = match (bound.product, &flow) {
            (DataProduct::Depth, Some(flow)) => flow.held(bound.product, &bound.symbol),
            (DataProduct::Depth, None) => Vec::new(),
            _ => store.tape_holders(bound.product, &bound.symbol),
        };
        let row = |provider: Option<ProviderId>, refused, since: Option<i64>, rows| RecordedItem {
            product: bound.product.wire().to_string(),
            label: label(bound.product),
            symbol: bound.symbol.to_string(),
            words: BTreeMap::new(),
            provider: provider.map(|p| p.wire().to_string()),
            refused,
            since: since.and_then(ny_date),
            rows,
        };
        for &(provider, first, kept) in &holders {
            rows.push(row(Some(provider), None, Some(first), kept));
        }
        match held.taped.get(&bound) {
            Some(Err(why)) => rows.push(row(None, Some(why.clone()), None, 0)),
            Some(Ok(p)) if !holders.iter().any(|&(holder, ..)| holder == *p) => {
                rows.push(row(Some(*p), None, None, 0));
            }
            None if holders.is_empty() => rows.push(row(None, None, None, 0)),
            _ => {}
        }
    }
    for written in &held.tape.bad {
        rows.push(RecordedItem {
            product: DataProduct::Quotes.wire().to_string(),
            label: label(DataProduct::Quotes),
            symbol: written.clone(),
            words: BTreeMap::new(),
            provider: None,
            refused: Some("not an item".into()),
            since: None,
            rows: 0,
        });
    }
    let flow_bytes = flow.as_ref().map_or(0, |flow| flow.bytes().0);
    Recordings {
        off: held.off,
        bytes: store.disk_bytes(),
        tape_bytes: store.tape_bytes(),
        flow_bytes,
        tape_days: held.tape.days,
        tape_gb: held.tape.gb,
        rows,
    }
}

/// `utc`'s New York date, `2026-11-13`.
pub(crate) fn ny_date(utc: i64) -> Option<String> {
    let ny = jiff::tz::TimeZone::get("America/New_York").ok()?;
    Some(
        Timestamp::from_second(utc)
            .ok()?
            .to_zoned_datetime(ny)
            .date()
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use taji_brokerage::{Answer, InstrumentClass, ReadError};
    use taji_pane_layout::Listed;
    use taji_trading::hub::flow::codec::{Body, Delta};
    use taji_trading::hub::flow::db::{Origin, Run, Segment};

    use super::*;

    /// Fri 2026-11-13, 16:00 ET.
    const CLOSE: i64 = 1_794_603_600;

    /// A plane every chain is served by `fake`, each read counted, its
    /// overlap measured, refused where `refuse`.
    #[derive(Default)]
    struct Chains {
        refuse: bool,
        asked: Mutex<Vec<(String, Option<ProviderId>, Lane)>>,
        running: AtomicUsize,
        most: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Chains {
        fn source(
            &self,
            g: &Get,
            _: taji_trading::hub::products::Span,
            class: InstrumentClass,
            _: &Policy,
        ) -> Result<Vec<ProviderId>, ReadError> {
            assert_eq!(
                (g.product, class),
                (DataProduct::Chains, InstrumentClass::Option)
            );
            Ok(vec![ProviderId::register("fake").expect("a provider id")])
        }

        async fn fetch(&self, g: &Get, policy: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.running.fetch_sub(1, Ordering::SeqCst);
            (self.asked.lock().unwrap()).push((
                g.symbols[0].to_string(),
                policy.provider,
                policy.lane,
            ));
            if self.refuse {
                return Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: g.product,
                    class: None,
                    skipped: Vec::new(),
                    reason: "refused".into(),
                });
            }
            Ok(taji_trading::hub::bars_answer(g, None, &[]))
        }
    }

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn items(items: &[&str]) -> BTreeSet<Subject> {
        items.iter().map(|s| s.parse().expect(s)).collect()
    }

    /// `polls` at each instant, off where `off`, over AAPL, MSFT, an index
    /// and a crypto pair: the reads `plane` was asked once every read the
    /// polls spawned is done. The runtime runs nothing until driven, and a
    /// marker spawned after them takes the provider's one-at-a-time gate
    /// after every one of them has. Its clock is paused, so each read's
    /// sleep yields to the others without a real wait.
    fn run(
        plane: &Arc<Chains>,
        polls: &[i64],
        off: bool,
    ) -> Vec<(String, Option<ProviderId>, Lane)> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        let mut recorder = Recorder::new(at(polls[0] - 1), Listing::default(), Stamper::booted());
        let dyn_plane: Arc<dyn HistoryPlane> = plane.clone();
        for &second in polls {
            recorder.poll(
                at(second),
                off,
                &Tape::default(),
                || Ask {
                    off,
                    symbols: items(&["equity:AAPL", "equity:MSFT", "index:$SPX", "crypto:BTC/USD"]),
                    bound: BTreeSet::new(),
                    tape: Tape::default(),
                },
                &dyn_plane,
                &Store::own_memory(),
                rt.handle(),
            );
        }
        let fake = ProviderId::register("fake").expect("a provider id");
        if let Some(gate) = recorder.gates.get(&fake).cloned() {
            let marker = rt
                .handle()
                .spawn(async move { gate.acquire_owned().await.map(drop) });
            rt.block_on(marker).unwrap().unwrap();
        }
        plane.asked.lock().unwrap().clone()
    }

    /// At the close each listed symbol with options is read once, one at a
    /// time on the bulk lane, pinned to its provider; not before the close
    /// and not again that day.
    #[test]
    fn each_chain_is_read_once_at_the_close() {
        let plane = Arc::new(Chains::default());
        let mut asked = run(&plane, &[CLOSE - 1, CLOSE, CLOSE + 1, CLOSE + 3_600], false);
        asked.sort_by(|a, b| a.0.cmp(&b.0));
        let fake = Some(ProviderId::register("fake").unwrap());
        assert_eq!(
            asked,
            [
                ("equity:AAPL".to_string(), fake, Lane::Bulk),
                ("equity:MSFT".to_string(), fake, Lane::Bulk),
                ("index:$SPX".to_string(), fake, Lane::Bulk),
            ]
        );
        assert_eq!(plane.most.load(Ordering::SeqCst), 1);
    }

    /// A refused read is not asked again that day, and is the next day.
    #[test]
    fn a_refusal_is_not_retried_that_day() {
        let plane = Arc::new(Chains {
            refuse: true,
            ..Chains::default()
        });
        let monday = CLOSE + 3 * 86_400;
        let asked = run(&plane, &[CLOSE, CLOSE + 600, monday - 600, monday], false);
        assert_eq!(asked.len(), 6, "{asked:?}");
    }

    /// `GET /read/recorder` answers the store's bytes on disk.
    #[test]
    fn the_listing_answers_the_stores_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().join("store"));
        store.connect().expect("opens");
        let request = crate::kernel::app_fixture::ask("GET", "/read/recorder", &Value::Null);
        let reply = intercept(&request, &Listing::default(), &store).expect("the route");
        let body: Value = serde_json::from_slice(&reply.body).expect("json");
        assert!(store.disk_bytes() > 0);
        assert_eq!(body["bytes"], store.disk_bytes());
    }

    /// `recorder_off: true` in the settings is the switch, and it stops the reads.
    #[test]
    fn the_switch_stops_it() {
        let state = tempfile::tempdir().unwrap();
        assert!(!crate::wire::settings::recorder_off(state.path()));
        std::fs::write(
            state.path().join("settings.json"),
            r#"{"recorder_off":true}"#,
        )
        .unwrap();
        assert!(crate::wire::settings::recorder_off(state.path()));
        let plane = Arc::new(Chains::default());
        assert_eq!(run(&plane, &[CLOSE - 1, CLOSE], true), []);
    }

    /// Off reads and streams nothing, and the listing still lists what the
    /// Desks bind, each product named as the catalog titles it.
    #[test]
    fn off_lists_what_is_held_with_each_products_title() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let plane: Arc<dyn HistoryPlane> = Arc::new(Chains::default());
        let listing = Listing::default();
        let mut recorder = Recorder::new(at(CLOSE - 1), listing.clone(), Stamper::booted());
        let bound = BTreeSet::from([on("levels", "equity:AAPL", &[("kind", "gex")])]);
        recorder.poll(
            at(CLOSE),
            true,
            &Tape::default(),
            || Ask {
                off: true,
                symbols: items(&["equity:AAPL"]),
                bound,
                tape: Tape::default(),
            },
            &plane,
            &Store::own_memory(),
            rt.handle(),
        );
        assert!(recorder.streams.is_empty());
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().join("store"));
        store.connect().expect("opens");
        let rows = recordings(&listing, &store);
        assert!(rows.off);
        let seen: Vec<_> = (rows.rows.iter())
            .map(|r| (r.product.as_str(), r.label.as_str(), r.refused.clone()))
            .collect();
        assert_eq!(
            seen,
            [
                ("chains", "Option chains", None),
                ("toy-k14.levels", "Levels", None)
            ]
        );
    }

    /// Off, a product's plugin is its provider only where the store keeps its
    /// rows of the item.
    #[test]
    fn off_names_a_products_plugin_only_where_its_rows_are_kept() {
        use taji_plugin::vendor::ProductKey;
        let plugin = ProviderId::register("toy-k14").expect("a provider id");
        let store = Store::own_memory();
        let key = ProductKey::own(
            plugin,
            product("levels"),
            InstrumentClass::Equity,
            Some("AAPL".into()),
            &BTreeMap::new(),
        );
        store
            .append(&key, 1_704_292_200, &serde_json::json!({"v": 1.0}))
            .expect("queued");
        store.settled().expect("landed");
        let listing = Listing::default();
        *listing.0.lock().unwrap() = Held {
            off: true,
            products: vec![
                (on("levels", "equity:AAPL", &[]), Ok(Some(plugin))),
                (on("levels", "equity:MSFT", &[]), Ok(Some(plugin))),
            ],
            ..Held::default()
        };
        let rows = recordings(&listing, &store).rows;
        let seen: Vec<_> = (rows.iter())
            .map(|r| {
                (
                    r.symbol.as_str(),
                    r.provider.as_deref(),
                    r.since.as_deref(),
                    r.rows,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("equity:AAPL", Some("toy-k14"), Some("2024-01-03"), 1),
                ("equity:MSFT", None, None, 0)
            ]
        );
    }

    /// Between two refreshes, a flipped switch and a verb that may have
    /// changed the Desks are each read at the next poll.
    #[test]
    fn a_switch_and_a_verb_are_read_at_the_next_poll() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let plane: Arc<dyn HistoryPlane> = Arc::new(Chains::default());
        let listing = Listing::default();
        let changes = Stamper::booted();
        let mut framed = changes.subscribe();
        let mut recorder = Recorder::new(at(CLOSE - 10), listing.clone(), changes);
        let asked = std::cell::Cell::new(0);
        let poll = |recorder: &mut Recorder, second: i64, off: bool| {
            recorder.poll(
                at(second),
                off,
                &Tape::default(),
                || {
                    asked.set(asked.get() + 1);
                    Ask {
                        off,
                        ..Ask::default()
                    }
                },
                &plane,
                &Store::own_memory(),
                rt.handle(),
            );
        };
        let recorders = |framed: &mut tokio::sync::broadcast::Receiver<_>| {
            std::iter::from_fn(|| framed.try_recv().ok())
                .filter(|crate::wire::ws::Stamped(_, event)| {
                    matches!(event, taji_trading::ModelEvent::Changed { path } if path == "recorder")
                })
                .count()
        };
        poll(&mut recorder, CLOSE - 9, false);
        poll(&mut recorder, CLOSE - 8, false);
        assert_eq!(asked.get(), 1);
        assert_eq!(
            recorders(&mut framed),
            0,
            "an unflipped switch frames nothing"
        );
        poll(&mut recorder, CLOSE - 7, true);
        assert!(listing.0.lock().unwrap().off);
        assert_eq!(
            recorders(&mut framed),
            1,
            "the flip frames `changed recorder`"
        );
        recorder.stale();
        poll(&mut recorder, CLOSE - 6, true);
        assert_eq!(asked.get(), 3);
    }

    /// Between two refreshes, a changed tape list or days is read at the next
    /// poll and framed `changed recorder` once the listing holds it.
    #[test]
    fn a_changed_tape_is_read_and_framed_at_the_next_poll() {
        let rt = runtime();
        let plane: Arc<dyn HistoryPlane> = Arc::new(Chains::default());
        let store = Store::own_memory();
        let listing = Listing::default();
        let changes = Stamper::booted();
        let mut framed = changes.subscribe();
        let mut recorder = Recorder::new(at(CLOSE - 10), listing.clone(), changes);
        let recorders = |framed: &mut tokio::sync::broadcast::Receiver<_>| {
            std::iter::from_fn(|| framed.try_recv().ok())
                .filter(|crate::wire::ws::Stamped(_, event)| {
                    matches!(event, taji_trading::ModelEvent::Changed { path } if path == "recorder")
                })
                .count()
        };
        let none = Tape::default();
        tape_poll(&mut recorder, CLOSE - 9, false, &none, &plane, &store, &rt);
        tape_poll(&mut recorder, CLOSE - 8, false, &none, &plane, &store, &rt);
        assert_eq!(
            recorders(&mut framed),
            0,
            "an unchanged tape frames nothing"
        );
        let spy_tape = listed(serde_json::json!(["equity:SPY"]));
        tape_poll(
            &mut recorder,
            CLOSE - 7,
            false,
            &spy_tape,
            &plane,
            &store,
            &rt,
        );
        assert_eq!(
            listing.0.lock().unwrap().tape.items,
            BTreeSet::from([spy()])
        );
        assert_eq!(recorders(&mut framed), 1, "a new item frames at once");
        let week = Tape::of(
            Some(&serde_json::json!(["equity:SPY"])),
            Some(&serde_json::json!(7)),
            None,
        );
        tape_poll(&mut recorder, CLOSE - 6, false, &week, &plane, &store, &rt);
        assert_eq!(listing.0.lock().unwrap().tape.days, 7);
        assert_eq!(recorders(&mut framed), 1, "new days frame at once");
    }

    /// A stream asked: product, session, dry run, live only.
    type Asked = (DataProduct, Option<EquitySession>, bool, bool);

    /// A listing row: product, symbol, provider, refused, rows.
    type Shown<'a> = (&'a str, &'a str, Option<&'a str>, Option<&'a str>, usize);

    /// A plane whose one streamed product is `quotes`, off `provider`: each
    /// stream asked is logged, and the last live quotes feed's sender kept.
    struct Taping {
        provider: ProviderId,
        asked: Mutex<Vec<Asked>>,
        tx: Mutex<Option<taji_plugin::vendor::TickTx>>,
    }

    impl Taping {
        fn new(provider: ProviderId) -> Arc<Self> {
            Arc::new(Self {
                provider,
                asked: Mutex::default(),
                tx: Mutex::default(),
            })
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Taping {
        fn source(
            &self,
            _: &Get,
            _: taji_trading::hub::products::Span,
            _: InstrumentClass,
            _: &Policy,
        ) -> Result<Vec<ProviderId>, ReadError> {
            Ok(vec![self.provider])
        }

        async fn fetch(&self, g: &Get, _: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            Ok(taji_trading::hub::bars_answer(g, None, &[]))
        }

        fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
            (self.asked.lock().unwrap()).push((
                ask.product,
                ask.session,
                policy.dry_run,
                policy.live_only,
            ));
            if ask.product != DataProduct::Quotes {
                return Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: None,
                    skipped: Vec::new(),
                    reason: "none streams it".into(),
                });
            }
            let session = ask.session.unwrap_or(EquitySession::Regular);
            let (tx, feed) = Feed::fed(ask.product, &ask.symbols[0], session, self.provider);
            if !policy.dry_run {
                *self.tx.lock().unwrap() = Some(tx);
            }
            Ok(feed)
        }
    }

    const NS: i64 = 1_000_000_000;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }

    fn listed(list: Value) -> Tape {
        Tape::of(Some(&list), None, None)
    }

    fn quote(second: i64, provider: ProviderId) -> taji_plugin::vendor::TickEvent {
        taji_plugin::vendor::TickEvent::Quote(taji_brokerage::read::QuoteTick {
            volume: None,
            day: None,
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider,
            bid_price: Some(1.into()),
            ask_price: Some(2.into()),
            bid_size: Some(1.into()),
            ask_size: Some(1.into()),
            ts_event: Some(second * NS),
            ts_init: second * NS,
            delayed: Some(false),
            halted: None,
            session: None,
        })
    }

    /// One poll at `now` over `tape`, off where `off`.
    fn tape_poll(
        recorder: &mut Recorder,
        now: i64,
        off: bool,
        tape: &Tape,
        plane: &Arc<dyn HistoryPlane>,
        store: &Store,
        rt: &tokio::runtime::Runtime,
    ) {
        recorder.poll(
            at(now),
            off,
            tape,
            || Ask {
                off,
                tape: tape.clone(),
                ..Ask::default()
            },
            plane,
            store,
            rt.handle(),
        );
    }

    /// The upkeep the last poll started, done.
    fn kept_up(recorder: &mut Recorder, rt: &tokio::runtime::Runtime) {
        let run = recorder.upkeep.take().expect("an upkeep");
        rt.block_on(run).expect("it ran");
    }

    fn tape_rows(rows: &[RecordedItem]) -> Vec<Shown<'_>> {
        (rows.iter())
            .map(|r| {
                (
                    r.product.as_str(),
                    r.symbol.as_str(),
                    r.provider.as_deref(),
                    r.refused.as_deref(),
                    r.rows,
                )
            })
            .collect()
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// `recorder_tape` and `recorder_tape_days` as the settings file holds
    /// them; an entry that is no item is kept as written, and days that are no
    /// positive integer read as 30.
    #[test]
    fn the_tape_is_read_off_the_settings() {
        let state = tempfile::tempdir().unwrap();
        assert_eq!(crate::wire::settings::tape(state.path()), Tape::default());
        std::fs::write(
            state.path().join("settings.json"),
            r#"{"recorder_tape": ["equity:SPY", "not an item", 5], "recorder_tape_days": 7}"#,
        )
        .unwrap();
        let tape = crate::wire::settings::tape(state.path());
        assert_eq!(tape.items, BTreeSet::from([spy()]));
        assert_eq!(tape.bad, ["not an item", "5"]);
        assert_eq!(tape.days, 7);
        for days in [
            serde_json::json!(0),
            serde_json::json!(-3),
            serde_json::json!("7"),
        ] {
            assert_eq!(Tape::of(None, Some(&days), None).days, 30);
        }
    }

    /// `recorder_tape_gb` as the settings file holds it; a value that is no
    /// positive number reads as 20.
    #[test]
    fn the_tape_cap_is_read_off_the_settings() {
        let state = tempfile::tempdir().unwrap();
        assert_eq!(crate::wire::settings::tape(state.path()).gb, 20.0);
        std::fs::write(
            state.path().join("settings.json"),
            r#"{"recorder_tape_gb": 2.5}"#,
        )
        .unwrap();
        assert_eq!(crate::wire::settings::tape(state.path()).gb, 2.5);
        for gb in [
            serde_json::json!(0),
            serde_json::json!(-3),
            serde_json::json!("7"),
        ] {
            assert_eq!(Tape::of(None, None, Some(&gb)).gb, 20.0);
        }
    }

    /// A taped symbol's depth row is what the flow store holds of it, and the
    /// listing states the flow store's bytes and the cap.
    #[test]
    fn a_taped_books_row_is_what_the_flow_store_holds() {
        use taji_trading::hub::flow::codec::{Body, Delta};
        use taji_trading::hub::flow::db::{Origin, Run, Segment};
        let fake = ProviderId::register("fake").expect("a provider id");
        let store = Store::temp();
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &spy()).expect("a dataset");
        let from_ms = CLOSE * 1_000;
        let delta = |ts_ms, bid| Delta {
            ts_ms,
            bid,
            price: 100 * 10_000_000_000,
            size: 10_000_000_000,
            peak: 10_000_000_000,
            count: None,
        };
        let run = Run {
            provider: fake,
            origin: Origin::Recorded,
            pull: None,
        };
        let segment = Segment {
            tier_ms: 100,
            from_ms,
            to_ms: from_ms + 60_000,
            body: Body::Book(vec![
                delta(from_ms + 100, true),
                delta(from_ms + 200, false),
            ]),
        };
        flow.seal(ds, &run, &[segment]).expect("sealed");
        let listing = Listing::default();
        listing.0.lock().unwrap().tape = listed(serde_json::json!(["equity:SPY"]));
        let listed = recordings(&listing, &store);
        let rows = tape_rows(&listed.rows);
        let depth = (listed.rows.iter())
            .find(|r| r.product == "depth")
            .expect("a depth row");
        assert_eq!(
            (depth.provider.as_deref(), depth.rows, depth.since.clone()),
            (Some("fake"), 2, ny_date(CLOSE)),
            "{rows:?}"
        );
        assert_eq!(rows.iter().filter(|r| r.0 == "depth").count(), 1);
        assert!(listed.flow_bytes > 0);
        assert_eq!(listed.tape_gb, 20.0);
    }

    /// A plane that streams quotes records rows the listing shows under its
    /// provider; depth and prints, which none streams, are listed refused,
    /// and an entry that is no item is listed and opens nothing.
    #[test]
    fn a_taped_symbols_quotes_are_recorded_and_listed() {
        let rt = runtime();
        let fake = ProviderId::register("fake").expect("a provider id");
        let taping = Taping::new(fake);
        let plane: Arc<dyn HistoryPlane> = taping.clone();
        let store = Store::temp();
        let listing = Listing::default();
        let mut recorder = Recorder::new(at(CLOSE - 10), listing.clone(), Stamper::booted());
        let tape = listed(serde_json::json!(["equity:SPY", "??"]));
        tape_poll(&mut recorder, CLOSE - 9, false, &tape, &plane, &store, &rt);
        let asked = taping.asked.lock().unwrap().clone();
        let h24 = Some(EquitySession::H24);
        assert_eq!(asked.len(), 4, "{asked:?}");
        for one in [
            (DataProduct::Quotes, h24, true, true),
            (DataProduct::Quotes, h24, false, true),
            (DataProduct::Depth, None, true, true),
            (DataProduct::Trades, h24, true, true),
        ] {
            assert!(asked.contains(&one), "{asked:?}");
        }
        let tx = taping.tx.lock().unwrap().take().expect("quotes opened");
        let base = taji_types::clock::now().as_second() + 30;
        for second in base..base + 4 {
            tx.send(quote(second, fake)).expect("held");
        }
        tx.send(taji_plugin::vendor::TickEvent::Lapsed("gone".into()))
            .expect("held");
        let quotes = Bound {
            product: DataProduct::Quotes,
            symbol: spy(),
            words: BTreeMap::new(),
        };
        rt.block_on(taji_types::testing::until_async(
            "the fold never ended",
            || matches!(recorder.tape.get(&quotes), Some(Ok((task, _))) if task.0.is_finished()),
        ));
        store.settled().expect("landed");
        let listed = recordings(&listing, &store);
        let rows = tape_rows(&listed.rows);
        assert_eq!(rows[0], ("quotes", "equity:SPY", Some("fake"), None, 3));
        assert_eq!(listed.rows[0].since, ny_date(base));
        // A refusal's own words, as every read serves them.
        let why = Some("none streams it");
        assert!(
            rows[1].0 == "depth" && rows[1].2.is_none() && rows[1].3 == why,
            "{rows:?}"
        );
        assert!(
            rows[2].0 == "trades" && rows[2].2.is_none() && rows[2].3 == why,
            "{rows:?}"
        );
        assert_eq!(rows[3], ("quotes", "??", None, Some("not an item"), 0));
        assert_eq!(rows.len(), 4);
        assert!(listed.tape_bytes > 0);
        assert_eq!(listed.tape_days, 30);
    }

    /// A provider that bills for its stream is refused after the dry run,
    /// nothing opened.
    #[test]
    fn a_billing_provider_is_refused_unopened() {
        taji_trading::hub::Vendors::default()
            .add(
                vec![Arc::new(|| {
                    Arc::new(taji_databento::source::Databento::default())
                })],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        let billing = taji_databento::provider();
        assert!(metered(billing), "the premise: databento bills");
        let rt = runtime();
        let taping = Taping::new(billing);
        let plane: Arc<dyn HistoryPlane> = taping.clone();
        let store = Store::temp();
        let listing = Listing::default();
        let mut recorder = Recorder::new(at(CLOSE - 10), listing.clone(), Stamper::booted());
        let tape = listed(serde_json::json!(["equity:SPY"]));
        tape_poll(&mut recorder, CLOSE - 9, false, &tape, &plane, &store, &rt);
        assert!(
            (taping.asked.lock().unwrap().iter()).all(|&(_, _, dry_run, _)| dry_run),
            "only dry runs"
        );
        assert!(taping.tx.lock().unwrap().is_none());
        let listed = recordings(&listing, &store);
        assert_eq!(
            listed.rows[0].refused.as_deref(),
            Some("databento bills for its stream; the recorder buys none")
        );
    }

    /// The switch off aborts the folds, and the listing still lists the rows
    /// the store holds.
    #[test]
    fn off_aborts_the_tape_and_lists_what_is_held() {
        let rt = runtime();
        let fake = ProviderId::register("fake").expect("a provider id");
        let taping = Taping::new(fake);
        let plane: Arc<dyn HistoryPlane> = taping.clone();
        let store = Store::temp();
        let listing = Listing::default();
        let mut recorder = Recorder::new(at(CLOSE - 10), listing.clone(), Stamper::booted());
        let tape = listed(serde_json::json!(["equity:SPY"]));
        tape_poll(&mut recorder, CLOSE - 9, false, &tape, &plane, &store, &rt);
        let tx = taping.tx.lock().unwrap().take().expect("quotes opened");
        let key = taji_plugin::vendor::ProductKey::tape(fake, DataProduct::Quotes, &spy())
            .expect("a key");
        let rows = [
            (CLOSE - 100, "{}".to_string()),
            (CLOSE - 99, "{}".to_string()),
        ];
        store.keep(&key, &rows, CLOSE).expect("queued");
        store.settled().expect("landed");
        tape_poll(&mut recorder, CLOSE - 8, true, &tape, &plane, &store, &rt);
        assert!(recorder.tape.is_empty());
        rt.block_on(tokio::task::yield_now());
        assert!(tx.send(quote(CLOSE, fake)).is_err(), "the fold is gone");
        let listed = recordings(&listing, &store);
        assert!(listed.off);
        assert_eq!(
            tape_rows(&listed.rows),
            [
                ("quotes", "equity:SPY", Some("fake"), None, 2),
                ("depth", "equity:SPY", None, None, 0),
                ("trades", "equity:SPY", None, None, 0),
            ]
        );
    }

    /// The first pass prunes the tape to the newest day and the days kept before
    /// it, counted as recorded.
    #[test]
    fn the_first_pass_prunes_the_tape() {
        let rt = runtime();
        let fake = ProviderId::register("fake").expect("a provider id");
        let plane: Arc<dyn HistoryPlane> = Taping::new(fake);
        let store = Store::temp();
        let key = taji_plugin::vendor::ProductKey::tape(fake, DataProduct::Quotes, &spy())
            .expect("a key");
        let day = 86_400;
        let rows = [
            (CLOSE - 9 * day, "{}".to_string()),
            (CLOSE - 6 * day, "{}".to_string()),
            (CLOSE - 3 * day, "{}".to_string()),
            (CLOSE - 100, "{}".to_string()),
        ];
        store.keep(&key, &rows, CLOSE).expect("queued");
        store.settled().expect("landed");
        let mut recorder = Recorder::new(at(CLOSE - 10), Listing::default(), Stamper::booted());
        let tape = Tape {
            days: 2,
            ..Tape::default()
        };
        tape_poll(&mut recorder, CLOSE - 9, false, &tape, &plane, &store, &rt);
        kept_up(&mut recorder, &rt);
        store.settled().expect("landed");
        let held: Vec<i64> = (store.load(&key, 0, i64::MAX).expect("loaded"))
            .into_iter()
            .map(|(at, _)| at)
            .collect();
        assert_eq!(held, [CLOSE - 6 * day, CLOSE - 3 * day, CLOSE - 100]);
    }

    /// A minute of recorded depth from `from_ms`.
    fn minute(from_ms: i64) -> Segment {
        Segment {
            tier_ms: 100,
            from_ms,
            to_ms: from_ms + 60_000,
            body: Body::Book(
                (0..50)
                    .map(|i| Delta {
                        ts_ms: from_ms + 100 * i,
                        bid: i % 2 == 0,
                        price: i128::from(100 + i) * 10_000_000_000,
                        size: 10_000_000_000,
                        peak: 10_000_000_000,
                        count: None,
                    })
                    .collect(),
            ),
        }
    }

    /// A clock set far ahead prunes nothing, on its first start or on a later
    /// one, once rows were recorded under its date.
    #[test]
    fn a_clock_set_ahead_prunes_nothing() {
        let rt = runtime();
        let fake = ProviderId::register("fake").expect("a provider id");
        let plane: Arc<dyn HistoryPlane> = Taping::new(fake);
        let store = Store::temp();
        let key = taji_plugin::vendor::ProductKey::tape(fake, DataProduct::Quotes, &spy())
            .expect("a key");
        let rows = [(CLOSE - 100, "{}".to_string())];
        store.keep(&key, &rows, CLOSE).expect("queued");
        store.settled().expect("landed");
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &spy()).expect("a dataset");
        let run = Run {
            provider: fake,
            origin: Origin::Recorded,
            pull: None,
        };
        let from_ms = (CLOSE - 600).div_euclid(60) * 60_000;
        flow.seal(ds, &run, &[minute(from_ms)]).expect("sealed");
        let ahead = CLOSE + 400 * 86_400;
        let mut recorder = Recorder::new(at(ahead - 10), Listing::default(), Stamper::booted());
        let tape = Tape {
            days: 2,
            gb: 1.0,
            ..Tape::default()
        };
        tape_poll(&mut recorder, ahead, false, &tape, &plane, &store, &rt);
        kept_up(&mut recorder, &rt);
        store.settled().expect("landed");
        assert_eq!(store.load(&key, 0, i64::MAX).as_deref(), Ok(&rows[..]));
        assert_eq!(flow.covered(ds, 0, i64::MAX).map(|runs| runs.len()), Ok(1));

        let misdated = [(ahead, "{}".to_string())];
        store.keep(&key, &misdated, ahead).expect("queued");
        flow.seal(ds, &run, &[minute(ahead.div_euclid(60) * 60_000)])
            .expect("sealed");
        store.settled().expect("landed");
        let later = ahead + 120;
        let mut recorder = Recorder::new(at(later - 10), Listing::default(), Stamper::booted());
        tape_poll(&mut recorder, later, false, &tape, &plane, &store, &rt);
        kept_up(&mut recorder, &rt);
        store.settled().expect("landed");
        assert_eq!(
            store.load(&key, 0, i64::MAX),
            Ok([rows, misdated].concat()),
            "the tape"
        );
        assert_eq!(flow.covered(ds, 0, i64::MAX).map(|runs| runs.len()), Ok(2));
    }

    /// The first pass prunes the flow store's recorded days older than the
    /// days kept, then its oldest days until it fits `recorder_tape_gb`.
    #[test]
    fn the_first_pass_prunes_the_flow_store_to_the_days_and_the_cap() {
        let rt = runtime();
        let fake = ProviderId::register("fake").expect("a provider id");
        let plane: Arc<dyn HistoryPlane> = Taping::new(fake);
        let store = Store::temp();
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &spy()).expect("a dataset");
        let run = Run {
            provider: fake,
            origin: Origin::Recorded,
            pull: None,
        };
        let day_ms = 86_400_000;
        let start = |at: i64| at * 1_000 - (at * 1_000).rem_euclid(60_000);
        let (old, yesterday, today) = (
            start(CLOSE - 3 * 86_400),
            start(CLOSE - 86_400),
            start(CLOSE - 600),
        );
        flow.seal(ds, &run, &[minute(today)]).expect("sealed");
        let (one, _) = flow.bytes();
        flow.seal(ds, &run, &[minute(old), minute(yesterday)])
            .expect("sealed");
        let mut recorder = Recorder::new(at(CLOSE - 10), Listing::default(), Stamper::booted());
        let tape = Tape {
            days: 2,
            gb: (one + 1) as f64 / 1e9,
            ..Tape::default()
        };
        tape_poll(&mut recorder, CLOSE - 9, false, &tape, &plane, &store, &rt);
        kept_up(&mut recorder, &rt);
        let kept = flow
            .covered(ds, 0, i64::MAX)
            .expect("covered")
            .iter()
            .map(|s| s.from_ms)
            .collect::<Vec<_>>();
        assert_eq!(kept, [today], "{:?}", (old / day_ms, yesterday / day_ms));
    }

    /// The upkeep never runs on the thread that polls, and one waits for the
    /// last: with the blocking thread taken, polls return with nothing pruned
    /// or rolled and one upkeep queued. A close passed meanwhile is pruned at
    /// by the next.
    #[test]
    fn the_upkeep_runs_off_the_polling_thread_one_at_a_time() {
        use taji_trading::hub::flow::codec::Body;
        use taji_trading::hub::flow::db::{Origin, Run, Segment};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let fake = ProviderId::register("fake").expect("a provider id");
        let plane: Arc<dyn HistoryPlane> = Taping::new(fake);
        let store = Store::temp();
        let flow = store.flow().expect("flow.db");
        let ds = flow.dataset(DataProduct::Depth, &spy()).expect("a dataset");
        let run = Run {
            provider: fake,
            origin: Origin::Recorded,
            pull: None,
        };
        let day = 86_400;
        let hour = |at: i64| (at - at.rem_euclid(3_600)) * 1_000;
        let (old, yesterday, today) = (
            hour(CLOSE - 3 * day),
            hour(CLOSE - day),
            hour(CLOSE - 7_200),
        );
        for from_ms in [old, yesterday, today] {
            let segment = |tier_ms| Segment {
                tier_ms,
                from_ms,
                to_ms: from_ms + 60_000,
                body: Body::Book(Vec::new()),
            };
            flow.seal(ds, &run, &[segment(100), segment(15_000)])
                .expect("sealed");
        }
        let rolled = || -> Vec<i64> {
            (flow.segments(ds, 60_000, 0, i64::MAX, None).expect("read"))
                .iter()
                .map(|(span, _)| span.from_ms)
                .collect()
        };
        let (free, taken) = std::sync::mpsc::channel::<()>();
        rt.spawn_blocking(move || taken.recv());

        let tape = |days| Tape {
            days,
            ..Tape::default()
        };
        let mut recorder = Recorder::new(at(CLOSE - 100), Listing::default(), Stamper::booted());
        let poll = |recorder: &mut Recorder, now, days| {
            tape_poll(recorder, now, false, &tape(days), &plane, &store, &rt);
        };
        poll(&mut recorder, CLOSE - 90, 30);
        let first = recorder.upkeep.as_ref().expect("an upkeep").id();
        poll(&mut recorder, CLOSE + 60, 1);
        assert_eq!(rolled(), [0; 0], "rolled on the polling thread");
        assert_eq!(recorder.upkeep.as_ref().map(|run| run.id()), Some(first));

        free.send(()).expect("the thread waits");
        kept_up(&mut recorder, &rt);
        assert_eq!(rolled(), [old, yesterday, today]);
        poll(&mut recorder, CLOSE + 70, 1);
        kept_up(&mut recorder, &rt);
        assert_eq!(rolled(), [yesterday, today], "the close's prune");
    }

    /// The order-flow manifest: a heatmap's `cells` and a `values` product,
    /// each reading the book live, each a layer.
    const BOOKED: &str = r#"
id = "toy-of"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "toy-of"
reads = [{ class = "equity", product = ["toy-of.heat", "toy-of.bbo"], span = "live", delay_s = 0 }]

[[products]]
name = "heat"
description = "Heat."
needs = [{ product = "depth", span = "live" }]
shape = "cells"
store = true
columns = [
  { name = "ts_utc", type = "int" },
  { name = "ts_ms", type = "int" },
  { name = "span_ms", type = "int" },
  { name = "step", type = "decimal", unit = "price" },
  { name = "price", type = "list<decimal>", unit = "price" },
  { name = "value", type = "list<float>" },
]

[[products]]
name = "bbo"
description = "Bbo."
needs = [{ product = "depth", span = "live" }]
shape = "values"
store = true
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]

[[ui.layers]]
id = "toy-of.heat"
label = "Heat"
product = "toy-of.heat"
renderer = "ui/heat.js"

[[ui.layers]]
id = "toy-of.bbo"
label = "Bbo"
product = "toy-of.bbo"
renderer = "ui/bbo.js"
"#;

    /// A desk whose shelved layout's one pane shows `symbol` with `layer`.
    fn shelved_with(layer: &str, symbol: &str) -> Desk {
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        let mut shelf = persist::capture_shelf(&desk);
        let mut pane = persist::PaneRecord::of_kind(1, persist::PaneKindRecord::Chart);
        pane.symbol = Some(symbol.parse().unwrap());
        pane.indicators = vec![persist::IndicatorRecord {
            id: taji_chart_objects::ObjectId::new(),
            snapshot: taji_chart_objects::IndicatorBindingSnapshot {
                definition: layer.into(),
                params: serde_json::json!({}),
            },
            z_index: 0,
            visible: true,
            locked: false,
        }];
        shelf.panes = vec![pane];
        desk.layouts.push(persist::LayoutSlot {
            id: 2,
            name: "shelved".into(),
            shelved: Some(shelf),
        });
        desk
    }

    /// A shelved pane's heatmap symbol is taped.
    #[test]
    fn a_shelved_panes_heatmap_symbol_is_taped() {
        let desk = shelved_with("toy-of.heat", "equity:SIMA");
        assert_eq!(
            booked(&[desk], &[Manifest::parse(BOOKED)]),
            items(&["equity:SIMA"])
        );
    }

    /// A `values` layer, which `bound` keeps as rows, tapes nothing.
    #[test]
    fn a_values_only_layer_adds_none() {
        let desk = shelved_with("toy-of.bbo", "equity:SIMA");
        assert_eq!(booked(&[desk], &[Manifest::parse(BOOKED)]), BTreeSet::new());
    }

    #[test]
    fn the_symbols_are_every_list_and_position_underlying() {
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        desk.watchlist = vec![
            Listed::Section("tech".into()),
            Listed::Item("equity:AAPL".parse().unwrap()),
        ];
        desk.watchlists.shelved.push(taji_pane_layout::ShelvedList {
            name: "other".into(),
            rows: vec![Listed::Item("index:$SPX".parse().unwrap())],
        });
        assert_eq!(symbols(&[desk], &[]), items(&["equity:AAPL", "index:$SPX"]));
    }

    /// A chain a plugin asks held is read at the close as a listed one is.
    #[test]
    fn a_plugins_recorded_chains_are_read_with_the_lists() {
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        desk.watchlist = vec![Listed::Item("equity:AAPL".parse().unwrap())];
        let recorded = items(&["equity:SPY", "equity:AAPL"]);
        let ask = Ask::of(
            &[desk],
            &[],
            recorded,
            &[],
            false,
            Tape::default(),
            |_, _| None,
        );
        assert_eq!(ask.symbols, items(&["equity:AAPL", "equity:SPY"]));
    }

    /// `toy-k14.levels` stored, `toy-k14.flows` not, both `values`.
    const MANIFEST: &str = r#"
id = "toy-k14"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "toy-k14"
reads = [
    { class = "equity", product = "toy-k14.levels", span = "live", delay_s = 0 },
    { class = "equity", product = "toy-k14.flows", span = "live", delay_s = 0 },
]

[[products]]
name = "levels"
description = "Levels."
shape = "values"
store = true
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]

[[products]]
name = "flows"
description = "Flows."
shape = "values"
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]
"#;

    /// [`MANIFEST`]'s products, registered once.
    fn product(name: &str) -> DataProduct {
        use arrow::datatypes::{DataType, Field, Schema};
        static REGISTERED: std::sync::Once = std::sync::Once::new();
        REGISTERED.call_once(|| {
            for word in ["toy-k14.levels", "toy-k14.flows"] {
                let schema = Arc::new(Schema::new(vec![
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("v", DataType::Float64, true),
                ]));
                DataProduct::register(word, "Toy.", &[], schema).expect("registers");
            }
        });
        DataProduct::of_wire(&format!("toy-k14.{name}")).expect("registered")
    }

    /// What the recorder holds of `desk` off [`MANIFEST`], `spec` every
    /// stored study's.
    fn held(desk: &Desk, spec: Option<Spec>) -> BTreeSet<Bound> {
        product("levels");
        let manifests = [Manifest::parse(MANIFEST)];
        bound(std::slice::from_ref(desk), &manifests, |_, _| spec.clone())
    }

    fn on(name: &str, symbol: &str, words: &[(&str, &str)]) -> Bound {
        Bound {
            product: product(name),
            symbol: symbol.parse().unwrap(),
            words: (words.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        }
    }

    /// A desk whose one pane is a card kept on a study.
    fn carded() -> Desk {
        let mut grid = taji_pane_layout::PaneLayout::create();
        let props = serde_json::json!({"study": "6f1d2c1e-55b0-4c6b-9a43-0d6a3c1f2b7e"});
        grid.insert_pane_with(1, |id| {
            Box::new(taji_pane_layout::KindPane {
                id,
                kind: taji_pane_layout::PaneKindRecord::Plugin(crate::stock_panes::CARD.into()),
                props,
                unread: None,
            })
        });
        grid.set_workspace_layout(taji_pane_layout::Tree::single(1))
            .unwrap();
        Desk::new(grid)
    }

    fn study_of(name: &str) -> Spec {
        serde_json::from_value(serde_json::json!({
            "events": {"product": format!("toy-k14.{name}"), "symbols": ["equity:SIMA", "equity:SIMB"]},
        }))
        .expect("a spec")
    }

    fn alerted(name: &str) -> Desk {
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        let trigger = serde_json::from_value(serde_json::json!({
            "symbol": "equity:SIMA", "when": "above", "session": "regular", "price": 1.0,
            "of": {"product": {"name": format!("toy-k14.{name}"), "column": "v", "words": {"dte": 45}}},
        }))
        .expect("a trigger");
        let alert = taji_pane_layout::Alert::default();
        desk.watches.push(crate::watches::new(trigger, alert, 0));
        desk
    }

    fn columned(name: &str) -> Desk {
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        desk.watchlist = vec![Listed::Item("equity:SIMA".parse().unwrap())];
        desk.watchlists.shelved.push(taji_pane_layout::ShelvedList {
            name: "other".into(),
            rows: vec![Listed::Item("equity:SIMB".parse().unwrap())],
        });
        let column =
            serde_json::json!({"product": {"name": format!("toy-k14.{name}"), "column": "v"}});
        (desk.watchlists.columns).push(serde_json::from_value(column).expect("a column"));
        desk
    }

    /// Decision 12: a kept card's study's product is held on each symbol the
    /// study measures.
    #[test]
    fn a_kept_cards_study_product_is_held() {
        assert_eq!(
            held(&carded(), Some(study_of("levels"))),
            [
                on("levels", "equity:SIMA", &[]),
                on("levels", "equity:SIMB", &[])
            ]
            .into()
        );
    }

    /// Decision 12: an alert's product operand is held on the alert's symbol
    /// under its words.
    #[test]
    fn an_alerts_product_operand_is_held() {
        assert_eq!(
            held(&alerted("levels"), None),
            [on("levels", "equity:SIMA", &[("dte", "45")])].into()
        );
    }

    /// Decision 12: a product watchlist column is held on every listed item.
    #[test]
    fn a_product_watchlist_column_is_held() {
        assert_eq!(
            held(&columned("levels"), None),
            [
                on("levels", "equity:SIMA", &[]),
                on("levels", "equity:SIMB", &[])
            ]
            .into()
        );
    }

    /// A product with `store = false` is not held, whichever source names it.
    #[test]
    fn a_product_not_stored_is_not_held() {
        assert_eq!(held(&carded(), Some(study_of("flows"))), BTreeSet::new());
        assert_eq!(held(&alerted("flows"), None), BTreeSet::new());
        assert_eq!(held(&columned("flows"), None), BTreeSet::new());
    }

    /// An alert and a watchlist column on one product's column, one added
    /// with no words and one with its default written, are one subscription.
    #[test]
    fn an_alert_and_a_column_at_one_products_defaults_are_held_once() {
        crate::indicators::tests::toy_walls();
        let manifest = Manifest::parse(
            r#"
id = "toy-k2"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "toy-k2"
reads = [{ class = "equity", product = "toy-k2.walls", span = "live", delay_s = 0 }]

[[products]]
name = "walls"
description = "Walls."
shape = "values"
store = true
words = [{ name = "rate_pct", type = "float", default = 4, min = 0, max = 20 }]
columns = [{ name = "ts_utc", type = "int" }, { name = "call_wall", type = "float" }]
"#,
        );
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        desk.watchlist = vec![Listed::Item("equity:SIMA".parse().unwrap())];
        let column = |words: Value| serde_json::json!({"name": "toy-k2.walls", "column": "call_wall", "words": words});
        let body = serde_json::json!({"symbol": "equity:SIMA", "when": "above", "price": 1.0,
            "of": {"product": column(serde_json::json!({}))}, "interval": "D"});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).unwrap(), 0).unwrap();
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS),
            DeskId::new(),
            taji_pane_layout::desk::BarSession::Regular,
            true,
        )
        .unwrap();
        desk.watches.push(crate::watches::new(trigger, alert, 0));
        let mut edit = crate::watchlist::Edit::Set {
            columns: Some(vec![
                serde_json::from_value(serde_json::json!({
                    "product": column(serde_json::json!({"rate_pct": 4}))
                }))
                .unwrap(),
            ]),
            add: None,
            logo: None,
            show: None,
        };
        crate::watchlist::labelled(&mut edit, &[], None).unwrap();
        let crate::watchlist::Edit::Set {
            columns: Some(columns),
            ..
        } = edit
        else {
            unreachable!("a set")
        };
        desk.watchlists.columns = columns;
        let held = bound(std::slice::from_ref(&desk), &[manifest], |_, _| None);
        assert_eq!(held.len(), 1, "{held:?}");
    }
}
