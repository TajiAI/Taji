//! [`Hub::history`]: many symbols read as of an instant off the store alone,
//! one symbol's page at a time at the caller's pace. A page is
//! [`get::answer_unpriced`]'s read, the one the wire's `?at=` takes under
//! `store_only` but for its quote, so it fetches, buys and prices nothing: a
//! gap is named with no quote, asking no vendor or its gate. A symbol the
//! store does not hold, or whose read is refused but as a `BadAsk`, is handed
//! out as its whole [`Missing`] entry; a `BadAsk` is the ask's. The page after
//! a clamped one is asked again as the wire's next page asks it
//! ([`get::resumed`]: its part's pin, `store_only`, its joins), never through
//! a cursor, which a caller's pace could leave idle past its life.
//!
//! Each part names every dataset it read and the version it read, all off one
//! state of the store: a page is read inside a [`Window`](store::Window)
//! opened before it, each version read after its rows, and a write queued
//! past the window's watermark that declared one of the part's datasets, or
//! declared none, has the page read again once that write ends, at most
//! [`READS`] times. The ids are derived from the part, the ask and each
//! provider's stated bases, never looked up again, so only the products that
//! name them are read: bars, chains, `series:` and news pinned to a provider;
//! a composed part whose member's basis only held corporate actions name is
//! unstamped.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::read::{meta, open_end};
use taji_brokerage::{
    Answer, DataProduct, EquitySession, Get, InstrumentClass, Interval, Missing, Part, Policy,
    ProviderId, ReadError, Subject,
};
use taji_types::{Adjustment, Timeframe};

use super::plugin::bars_cap;
use super::store::{self, layout};
use super::{HistoryPlane, Hub, compose, get, products, read, series, source};

/// A page's rows a symbol where an ask names no `limit`.
pub const PAGE_ROWS: usize = 10_000;

/// Reads of a page before a write racing each is [`HistoryError::Moving`].
pub const READS: u8 = 3;

/// Many symbols' `product` as of `at`. A read ends through `at`'s second
/// ([`open_end`]), as the wire's `?at=` with no `to` does, or at `to` where
/// that is sooner, so it cannot ask past it.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryAsk {
    pub product: DataProduct,
    pub symbols: Vec<Subject>,
    /// UTC seconds: a row is read only once knowable by it; one to come is now.
    pub at: i64,
    /// UTC seconds; `None` is a bars tail of `limit` rows.
    pub from: Option<i64>,
    /// UTC seconds, exclusive; `None` is through `at`'s second.
    pub to: Option<i64>,
    pub timeframe: Option<Timeframe>,
    pub adjustment: Option<Adjustment>,
    pub session: Option<EquitySession>,
    /// The product's other words, as a `Get`'s.
    pub words: BTreeMap<String, String>,
    /// A pin: only this provider's stored rows.
    pub provider: Option<ProviderId>,
    /// Rows a page, a symbol; `None` is [`PAGE_ROWS`].
    pub limit: Option<usize>,
    /// An order acts on this read: no plugin's process's stored rows answer
    /// it ([`Policy::acts`]).
    pub acts: bool,
}

impl HistoryAsk {
    /// Where its reads end, exclusive.
    fn end(&self) -> i64 {
        let end = open_end(self.at);
        self.to.map_or(end, |to| to.min(end))
    }
}

/// A dataset a part read, at the version it read ([`store::version`]): the
/// same version is not a promise of the same rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub dataset: String,
    pub version: i64,
}

/// One page of one symbol and the datasets it read.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryPart {
    pub part: Part,
    pub read: Vec<Stamp>,
}

/// Why a page, or a part of one, was not handed out.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryError {
    /// The ask's own refusal: of the whole ask, nothing read, or a `BadAsk`
    /// of a symbol's read.
    Read(ReadError),
    /// A symbol the store does not hold over the span, or whose read is
    /// refused but for a `BadAsk`: its entry whole, as the wire's `missing`
    /// lists it.
    Missing(Box<Missing>),
    /// A write to `datasets` (`an undeclared write` where it named none) raced
    /// each of the page's `reads`, or a dataset was not held.
    Moving { datasets: Vec<String>, reads: u8 },
    /// A part whose datasets cannot be named from it and its ask.
    Unstamped { reason: String },
}

/// A [`HistoryAsk`] being read.
pub struct History {
    hub: Arc<Hub>,
    /// The first page's clock, every later page's.
    now: i64,
    policy: Policy,
    /// Each symbol not yet begun, as its first page's read.
    first: VecDeque<Get>,
    /// The symbol being paged: its first page's read and where its next starts.
    paging: Option<(Get, get::Resume)>,
    /// A page's parts not yet handed out (a chain's, one a snapshot), and
    /// its refusals.
    ready: VecDeque<Result<HistoryPart, HistoryError>>,
    /// Called with each try's number after its versions are read, before its
    /// check.
    #[cfg(test)]
    after_read: Option<Box<dyn FnMut(u8) + Send>>,
}

impl Hub {
    /// `ask` read off the store as of `ask.at`, page by page; an ask the wire
    /// would refuse, a `limit` outside 1..=[`get::MAX_LIMIT`] or a `from` not
    /// before the read's end, or one no stamp could name the datasets of, a
    /// product but bars, chains, series and news or news not pinned, is one
    /// `BadAsk` and nothing read.
    pub fn history(self: &Arc<Self>, ask: HistoryAsk) -> History {
        let refused = refusal(&ask);
        let first = (ask.symbols.iter())
            .filter(|_| refused.is_none())
            .map(|symbol| Get {
                product: ask.product,
                provider: ask.provider,
                class: None,
                symbols: vec![symbol.clone()],
                timeframe: ask.timeframe,
                adjustment: ask.adjustment,
                session: ask.session,
                words: ask.words.clone(),
                limit: Some(ask.limit.unwrap_or(PAGE_ROWS)),
                from: ask.from,
                to: ask.end(),
                at: Some(ask.at),
            })
            .collect();
        History {
            hub: Arc::clone(self),
            now: HistoryPlane::now(&**self).as_second(),
            policy: Policy {
                provider: ask.provider,
                store_only: true,
                acts: ask.acts,
                ..Policy::default()
            },
            first,
            paging: None,
            ready: refused
                .map(|refused| Err(HistoryError::Read(refused)))
                .into_iter()
                .collect(),
            #[cfg(test)]
            after_read: None,
        }
    }
}

/// Why the wire's parse would refuse `ask`'s read, or a stamp could not name
/// its datasets, if either would.
fn refusal(ask: &HistoryAsk) -> Option<ReadError> {
    let to = ask.end();
    let stamped = matches!(
        ask.product,
        DataProduct::Bars | DataProduct::Chains | DataProduct::Series | DataProduct::News
    );
    let reason = match (ask.limit, ask.from) {
        _ if !stamped => format!(
            "{}: a history read names a dataset version only for bars, chains, series and news",
            ask.product.wire()
        ),
        _ if ask.product == DataProduct::News && ask.provider.is_none() => {
            "news is read pinned to one provider".into()
        }
        (Some(limit), _) if !(1..=get::MAX_LIMIT).contains(&limit) => {
            format!("limit {limit}: 1..{}", get::MAX_LIMIT)
        }
        (_, Some(from)) if from >= to => format!("from {from} is not before to {to}"),
        _ => return None,
    };
    Some(ReadError::BadAsk { reason })
}

/// A page's parts each with its stamps, or why it has none.
type Stamped = (Answer, Vec<Result<Vec<Stamp>, HistoryError>>);

impl History {
    /// The next page of the symbol being read, else the first of the next
    /// symbol; `None` once every symbol is read. A symbol the store does not
    /// hold or a page refused ([`HistoryError::Missing`], a `BadAsk`
    /// [`HistoryError::Read`]), or one moving through every read, is that
    /// symbol's `Err`, and the read goes on to the next symbol.
    pub async fn next(&mut self) -> Option<Result<HistoryPart, HistoryError>> {
        loop {
            if let Some(part) = self.ready.pop_front() {
                return Some(part);
            }
            let (first, (g, policy)) = match self.paging.take() {
                Some((first, next)) => {
                    let read = get::resumed(&first, &self.policy, next);
                    (first, read)
                }
                None => {
                    let first = self.first.pop_front()?;
                    let first = self.pinned(first);
                    (first.clone(), (first, self.policy))
                }
            };
            let (answer, stamps) = match self.page(&first, &g, &policy).await {
                Ok(stamped) => stamped,
                Err(refused) => return Some(Err(refused)),
            };
            self.paging = (answer.parts.iter())
                .find_map(|part| get::resume(&first, part))
                .map(|next| (first, next));
            let parts = answer.parts.into_iter().zip(stamps);
            self.ready
                .extend(parts.map(|(part, read)| read.map(|read| HistoryPart { part, read })));
            self.ready.extend(
                (answer.missing.into_iter())
                    .map(|missing| Err(HistoryError::Missing(Box::new(missing)))),
            );
        }
    }

    /// `g`, the first page of a symbol, with an unversioned `series:` name
    /// pinned to its newest registration now, so every page of it reads that
    /// one table. Not registered, it is left to the read's own miss.
    fn pinned(&self, mut g: Get) -> Get {
        let [Subject::Series { id }] = g.symbols.as_mut_slice() else {
            return g;
        };
        let pin = match store::series_spec(id) {
            Some((name, None)) => {
                let listed = store::custom_versions(&self.hub.store.root, name);
                store::pick_custom(&listed, name, None)
                    .and_then(|p| p.custom())
                    .map(|custom| format!("{name}@{}", custom.version))
            }
            _ => None,
        };
        if let Some(pin) = pin {
            *id = pin;
        }
        g
    }

    /// One page, `g` of `first` on `policy`, read until no write raced it,
    /// at most [`READS`] times, each try waiting out the write that moved
    /// the one before. A refusal or a miss is handed on unchecked as `first`'s
    /// [`Missing`] entry, but a `BadAsk` as the ask's [`HistoryError::Read`]:
    /// it names no rows.
    async fn page(
        &mut self,
        first: &Get,
        g: &Get,
        policy: &Policy,
    ) -> Result<Stamped, HistoryError> {
        let hub = Arc::clone(&self.hub);
        let symbol = &first.symbols[0];
        let missing = |error| {
            HistoryError::Missing(Box::new(Missing {
                product: g.product,
                symbol: symbol.clone(),
                timeframe: g.timeframe,
                error,
            }))
        };
        let mut moved = BTreeSet::new();
        for n in 1..=READS {
            let window =
                (hub.store.window()).map_err(|reason| HistoryError::Unstamped { reason })?;
            let answer = match get::answer_unpriced(&*hub, &hub.store, g, policy, self.now).await {
                Err(refused @ ReadError::BadAsk { .. }) => return Err(HistoryError::Read(refused)),
                Err(refused) => return Err(missing(refused)),
                Ok(Err(miss)) => return Err(missing(series::refusal(&miss, g.product, symbol))),
                Ok(Ok(answer)) => answer,
            };
            let named: Vec<_> = (answer.parts.iter())
                .map(|part| datasets(part, g, policy))
                .collect();
            let ids: BTreeMap<i64, String> = (named.iter().flatten().flatten())
                .map(|id| (layout::dataset_id(id), id.clone()))
                .collect();
            let mut versions = BTreeMap::new();
            let mut unheld = Vec::new();
            for id in ids.values() {
                match store::version(&hub.store.root, id) {
                    Ok(version) => {
                        versions.insert(id.clone(), version);
                    }
                    Err(_) => unheld.push(id.clone()),
                }
            }
            #[cfg(test)]
            if let Some(after_read) = &mut self.after_read {
                after_read(n);
            }
            let raced = window.untouched(&ids.keys().copied().collect::<Vec<_>>());
            if raced.is_ok() && unheld.is_empty() {
                let stamps = (named.into_iter())
                    .map(|named| match named {
                        Ok(ids) => Ok((ids.into_iter())
                            .map(|dataset| {
                                let version = versions[&dataset];
                                Stamp { dataset, version }
                            })
                            .collect()),
                        Err(reason) => Err(HistoryError::Unstamped { reason }),
                    })
                    .collect();
                return Ok((answer, stamps));
            }
            moved.extend(unheld);
            if let Err(m) = &raced {
                let id = m.dataset.and_then(|dataset| ids.get(&dataset));
                moved.insert(id.map_or_else(|| "an undeclared write".into(), Clone::clone));
            }
            if let Err(m) = raced
                && window.wait_out(&m).await.is_err()
            {
                return Err(HistoryError::Moving {
                    datasets: moved.into_iter().collect(),
                    reads: n,
                });
            }
        }
        Err(HistoryError::Moving {
            datasets: moved.into_iter().collect(),
            reads: READS,
        })
    }
}

/// The ids of the datasets `part`, of `g` read on `policy`, was read from:
/// off the part and the ask alone, never looked up again in the store.
fn datasets(part: &Part, g: &Get, policy: &Policy) -> Result<Vec<String>, String> {
    let product = g.product.wire();
    let symbol = part.symbol.as_ref();
    match (g.product, symbol, part.provider) {
        (DataProduct::Bars, Some(symbol), _) => bars_datasets(part, g, policy, symbol),
        (DataProduct::Chains, Some(symbol), Some(provider)) => {
            Ok(vec![layout::chain_id(symbol, provider)])
        }
        (DataProduct::Series, Some(symbol), _) => match store::series_spec(&symbol.key()) {
            Some((name, Some(version))) => Ok(vec![store::custom_id(name, version)]),
            _ => Err(format!("{symbol}: a series part names no registration")),
        },
        (DataProduct::News, _, Some(provider)) => {
            let unit = read::unit(g, symbol, policy).map_err(|e| format!("{product}: {e:?}"))?;
            Ok(vec![store::product_id(&products::key(&unit, provider))])
        }
        _ => Err(format!("a {product} part names no dataset")),
    }
}

/// The tier `symbol`'s bars of `g` at `tf` were read off: a future's
/// `regular` intraday view folds its Globex tape at [`read::rth_base`]
/// ([`read::Rth::of`]), restamped at `tf`; any other read its own tier.
fn read_tier(g: &Get, symbol: &Subject, tf: Timeframe) -> Interval {
    let rth = tf.is_intraday()
        && g.session == Some(EquitySession::Regular)
        && symbol.class() == Some(InstrumentClass::Future);
    let calendar = SessionCalendar::of_item(symbol);
    let tf = if rth {
        read::rth_base(tf, calendar)
    } else {
        tf
    };
    Interval::of(tf, calendar)
}

/// The basis `provider`'s series of an equity read on `basis` is held on:
/// `basis` where its row serves it, else the one basis its row states, the
/// only one [`source::equity_basis`] can take for it; `None` where the row
/// states several, which only the held corporate actions choose among.
fn member_basis(provider: ProviderId, basis: Adjustment) -> Option<Adjustment> {
    if source::equity_basis_why_not(provider, basis).is_none() {
        return Some(basis);
    }
    match bars_cap(provider)?.adjustments {
        [only] => Some(*only),
        _ => None,
    }
}

/// A bars part's datasets: the one its batch names, else one per segment of
/// a composed part, at the tier it was read off, on the basis each member is
/// read on.
fn bars_datasets(
    part: &Part,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
) -> Result<Vec<String>, String> {
    let batch = (part.rows.batch()).ok_or_else(|| format!("{symbol}: a bars part of no batch"))?;
    if let Some(id) = meta::of(batch, meta::DATASET_ID) {
        return Ok(vec![id.to_string()]);
    }
    let unnamed = || format!("{symbol}: a bars part names no dataset");
    let tier = read_tier(g, symbol, meta::timeframe(batch).ok_or_else(unnamed)?);
    let read_basis = meta::of(batch, meta::ADJUSTMENT).and_then(layout::adjustment_of);
    let mut ids = Vec::new();
    for segment in &part.segments {
        let basis = if symbol.class() == Some(InstrumentClass::Equity) {
            let p = segment.provider;
            member_basis(p, read_basis.ok_or_else(unnamed)?).ok_or_else(|| {
                format!(
                    "{symbol}: {}'s segment is on a basis only held corporate actions name",
                    p.wire()
                )
            })?
        } else {
            compose::series_basis(g, policy, symbol, segment.provider)
        };
        let id = layout::bars_id(segment.provider, &symbol.key(), tier, basis);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err(unnamed());
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use arrow::datatypes::{DataType, Field, Schema};
    use rust_decimal::Decimal;
    use taji_brokerage::{InstrumentClass, Interval};
    use taji_plugin::vendor::VendorError;
    use taji_types::OHLCV;

    use super::super::fake::{
        self, AFTER_CLOSE, Block, D0, DAY, FakeHistory, bars_of, daily, edge_series, hold_product,
        hold_writer, item, micros, minute_at, seed_aapl, seed_off, seed_symbol, store, stored_hub,
        stories,
    };
    use super::super::store::{self, Fetch, Piece, ProductKey, Series, Table, db, write_table};
    use super::super::tests::hold_snapshot_of;
    use super::*;

    const AAPL_D: &str = "bars:alpaca:AAPL:D:split-spinoff";
    /// The last second [`seed_aapl`] holds: all 20 of its bars knowable.
    const THROUGH: i64 = D0 + 20 * DAY - 1;

    /// Daily bars of `symbols` from `from`, as the store holds Alpaca's.
    fn daily_ask(symbols: &[&str], from: i64, at: i64, limit: Option<usize>) -> HistoryAsk {
        HistoryAsk {
            product: DataProduct::Bars,
            symbols: symbols.iter().map(|s| item(s)).collect(),
            at,
            from: Some(from),
            to: None,
            timeframe: Some(Timeframe::Daily),
            adjustment: Some(Adjustment::SplitSpinoff),
            session: Some(EquitySession::Regular),
            words: BTreeMap::new(),
            provider: Some(taji_alpaca::provider()),
            limit,
            acts: false,
        }
    }

    /// `product` of `symbols` off `provider` from `from` as of `at`, no other word.
    fn ask_of(
        product: DataProduct,
        symbols: &[&str],
        (from, at): (i64, i64),
        provider: Option<ProviderId>,
    ) -> HistoryAsk {
        HistoryAsk {
            product,
            symbols: symbols.iter().map(|s| s.parse().expect(s)).collect(),
            at,
            from: Some(from),
            to: None,
            timeframe: None,
            adjustment: None,
            session: Some(EquitySession::Regular),
            words: BTreeMap::new(),
            provider,
            limit: None,
            acts: false,
        }
    }

    /// `symbol`'s `days` daily bars from `from`, held off Alpaca a day past
    /// the last: a read at the day after it reads through that second.
    fn hold(store: &super::super::Store, symbol: &str, from: i64, days: i64) {
        let rows: Vec<_> = (0..days).map(|i| daily(from + i * DAY, 10.0)).collect();
        seed_symbol(
            store,
            (symbol, InstrumentClass::Equity),
            Interval::Daily,
            &rows,
            from + (days + 1) * DAY,
        );
    }

    /// AAPL's 20 daily bars from D0 restated at `base + i`, queued behind
    /// whatever holds the writer, as a fetch writes them.
    fn restate_aapl(store: &super::super::Store, base: f64) -> Vec<OHLCV> {
        let rows: Vec<OHLCV> = (0..20)
            .map(|i| daily(D0 + i * DAY, base + i as f64))
            .collect();
        let fetch = Fetch {
            at_utc: AFTER_CLOSE,
            from: D0,
            to: D0 + 20 * DAY,
            rows: 20,
            cost_usd: Decimal::ZERO,
        };
        store.seed_pull(AAPL_D, &fetch).expect("a pull");
        let series = Series {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            interval: Interval::Daily,
            adjustment: Adjustment::SplitSpinoff,
            provider: taji_alpaca::provider(),
            session: EquitySession::Regular,
        };
        let piece = Piece::new(series, &rows, (D0, D0 + 20 * DAY), AFTER_CLOSE, None, None)
            .expect("a piece");
        store.extend(piece.replacing()).expect("queued");
        rows
    }

    fn version(store: &super::super::Store, id: &str) -> i64 {
        store::version(&store.root, id).expect("held")
    }

    fn stamp(store: &super::super::Store, id: &str) -> Stamp {
        Stamp {
            dataset: id.to_string(),
            version: version(store, id),
        }
    }

    /// The tries `read` makes, recorded as it makes them, `also` run on each.
    fn tries(read: &mut History, mut also: impl FnMut(u8) + Send + 'static) -> Arc<Mutex<Vec<u8>>> {
        let tried = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&tried);
        read.after_read = Some(Box::new(move |n| {
            seen.lock().expect("the tries").push(n);
            also(n);
        }));
        tried
    }

    fn tried(tries: &Mutex<Vec<u8>>) -> Vec<u8> {
        tries.lock().expect("the tries").clone()
    }

    fn closes(part: &Part) -> Vec<Decimal> {
        bars_of(part).iter().map(|bar| bar.close).collect()
    }

    /// Every page of `ask`, each a symbol and its rows' count, or its refusal.
    fn pages(hub: &Arc<Hub>, ask: HistoryAsk) -> Vec<Result<(String, usize), HistoryError>> {
        let mut read = hub.history(ask);
        let mut out = Vec::new();
        while let Some(page) = read.next().block() {
            out.push(page.map(|page| {
                let symbol = page.part.symbol.as_ref().expect("a symbol").key();
                (symbol, page.part.count)
            }));
        }
        out
    }

    /// Every page `read` hands out, in order.
    fn all(read: &mut History) -> Vec<Result<HistoryPart, HistoryError>> {
        std::iter::from_fn(|| read.next().block()).collect()
    }

    #[test]
    fn a_history_read_cuts_every_symbol_at_its_instant() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        hold(&store, "MSFT", D0, 20);
        hold(&store, "NVDA", D0, 20);
        let hub = stored_hub(&runtime, &store);
        // A second before 2024-01-11's 21:00Z close: the read runs through
        // that close, so only `at` leaves the session's bar out.
        let at = D0 + 9 * DAY + 21 * 3_600 - 1;
        let mut read = hub.history(daily_ask(&["AAPL", "MSFT", "NVDA"], D0, at, None));
        let mut read_symbols = Vec::new();
        while let Some(page) = read.next().block() {
            let part = page.expect("a page").part;
            let rows = part.rows.batch().expect("bars");
            let ends = micros(rows, "knowable");
            assert!(ends.iter().all(|&end| end <= at * 1_000_000), "{ends:?}");
            assert_eq!(
                bars_of(&part)
                    .iter()
                    .map(|bar| bar.time)
                    .collect::<Vec<_>>(),
                (0..9).map(|i| D0 + i * DAY).collect::<Vec<_>>(),
                "the 01-11 bar is not knowable before its close"
            );
            read_symbols.push(part.symbol.expect("a symbol").key());
        }
        assert_eq!(read_symbols, ["AAPL", "MSFT", "NVDA"]);
    }

    /// Two `edge` rows are knowable at 08:00 on D0+3d, the read's instant: a
    /// row knowable at `at` is read, as the wire's `?at=` reads it.
    #[test]
    fn a_history_read_keeps_a_row_knowable_at_its_instant() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        edge_series(&store);
        let hub = stored_hub(&runtime, &store);
        let ask = ask_of(
            DataProduct::Series,
            &["series:edge"],
            (D0, D0 + 3 * DAY + 8 * 3_600),
            None,
        );
        assert_eq!(pages(&hub, ask), [Ok(("edge@1".to_string(), 5))]);
    }

    /// A `limit` the wire's `?limit=` refuses is the ask's one refusal.
    #[test]
    fn a_history_ask_with_a_limit_out_of_range_is_refused() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold(&store, "AAPL", D0, 20);
        let hub = stored_hub(&runtime, &store);
        for limit in [0, get::MAX_LIMIT + 1] {
            let read = pages(
                &hub,
                daily_ask(&["AAPL", "MSFT"], D0, D0 + 20 * DAY, Some(limit)),
            );
            let refused = ReadError::BadAsk {
                reason: format!("limit {limit}: 1..{}", get::MAX_LIMIT),
            };
            assert_eq!(read, [Err(HistoryError::Read(refused))]);
        }
    }

    /// A `from` past the read's end, as the wire refuses `from >= to`, is the
    /// ask's one refusal.
    #[test]
    fn a_history_ask_from_past_its_instant_is_refused() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold(&store, "AAPL", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let at = D0 + 10 * DAY;
        let from = D0 + 15 * DAY;
        let read = pages(&hub, daily_ask(&["AAPL", "MSFT"], from, at, None));
        let refused = ReadError::BadAsk {
            reason: format!("from {from} is not before to {}", open_end(at)),
        };
        assert_eq!(read, [Err(HistoryError::Read(refused))]);
    }

    #[test]
    fn a_history_ask_of_an_unstamped_product_is_refused() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let hub = stored_hub(&runtime, &store);
        let ask = ask_of(
            DataProduct::Trades,
            &["equity:AAPL"],
            (D0, D0 + DAY),
            Some(taji_alpaca::provider()),
        );
        let refused = ReadError::BadAsk {
            reason: "trades: a history read names a dataset version only for bars, chains, \
                     series and news"
                .into(),
        };
        assert_eq!(pages(&hub, ask), [Err(HistoryError::Read(refused))]);
    }

    #[test]
    fn an_unpinned_news_ask_is_refused() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold_aapl_news(&store);
        let hub = stored_hub(&runtime, &store);
        let ask = ask_of(
            DataProduct::News,
            &["equity:AAPL"],
            (D0, D0 + 10 * DAY),
            None,
        );
        let refused = ReadError::BadAsk {
            reason: "news is read pinned to one provider".into(),
        };
        assert_eq!(pages(&hub, ask), [Err(HistoryError::Read(refused))]);
    }

    #[test]
    fn a_history_read_fetches_nothing() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold(&store, "AAPL", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let vendor = Arc::new(FakeHistory::new());
        hub.seat(taji_alpaca::provider(), vendor.clone());
        let read = pages(&hub, daily_ask(&["AAPL", "MSFT"], D0, D0 + 20 * DAY, None));
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read[0], Ok(("AAPL".to_string(), 20)));
        assert!(
            matches!(
                &read[1],
                Err(HistoryError::Missing(missing))
                    if matches!(missing.error, ReadError::FetchFirst { .. })
            ),
            "{read:?}"
        );
        assert_eq!(vendor.asked(), [], "the vendor was asked");
        assert_eq!(
            hub.held_spans(Some(DataProduct::Bars), &[item("MSFT")]),
            [],
            "MSFT was stored"
        );
    }

    /// The gaps `page` names unpriced, else what it is.
    fn unpriced_gaps<T: std::fmt::Debug>(
        page: &Result<T, HistoryError>,
    ) -> Vec<(Subject, i64, i64)> {
        let Err(HistoryError::Missing(missing)) = page else {
            panic!("no missing symbol: {page:?}");
        };
        match &missing.error {
            ReadError::FetchFirst {
                gaps,
                quote_usd: None,
                ..
            } => (gaps.iter())
                .map(|gap| (gap.symbol.clone(), gap.from, gap.to))
                .collect(),
            other => panic!("no unpriced fetch_first: {other:?}"),
        }
    }

    /// Alpaca's gate holds every call 25 s, inside an interactive read's 30 s
    /// deadline: a store-only read of MSFT, unheld, names its gap with no
    /// quote before the gate opens, so nothing waits on it.
    #[test]
    fn a_history_read_of_an_unheld_span_answers_while_the_gate_holds_and_prices_nothing() {
        const HELD: Duration = Duration::from_secs(25);
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let hub = stored_hub(&runtime, &store);
        let vendor = Arc::new(FakeHistory::new());
        hub.seat(taji_alpaca::provider(), vendor.clone());
        let gate = fake::gate(&hub, taji_alpaca::provider()).expect("alpaca's gate");
        // Before the not-before is set: a read that waits on the gate takes HELD.
        let started = Instant::now();
        let held = gate.call(async {
            Err::<(), _>(VendorError::RateLimited {
                retry_after_ms: u64::try_from(HELD.as_millis()).expect("ms"),
            })
        });
        assert!(runtime.block_on(held).is_err(), "the gate's not-before");
        let mut read = hub.history(daily_ask(&["MSFT"], D0, D0 + 20 * DAY, None));
        let read: Vec<_> = runtime.block_on(async {
            let mut pages = Vec::new();
            while let Some(page) = read.next().await {
                pages.push(page);
            }
            pages
        });
        let waited = started.elapsed();
        assert!(waited < HELD, "waited {waited:?} on the gate");
        assert_eq!(vendor.costs(), 0, "fetch_cost was asked");
        assert_eq!(read.len(), 1, "{read:?}");
        assert_eq!(
            unpriced_gaps(&read[0]),
            [(item("MSFT"), D0, open_end(D0 + 20 * DAY))]
        );
    }

    /// SPY's chain days are held nowhere, and the one source serving them
    /// prices each read: a store-only read of them asks it no quote.
    #[test]
    fn an_unheld_chains_span_on_a_metered_source_calls_no_cost() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let (hub, source, p) = {
            let _in = runtime.enter();
            fake::metered_chains_hub(&store)
        };
        let mut ask = ask_of(
            DataProduct::Chains,
            &["equity:SPY"],
            (D0, D0 + 3 * DAY),
            Some(p),
        );
        let read = pages(&hub, ask.clone());
        ask.provider = None;
        let unpinned = pages(&hub, ask);
        assert_eq!(source.costs(), 0, "the source quoted");
        for read in [read, unpinned] {
            assert_eq!(read.len(), 1, "{read:?}");
            let days: Vec<_> = unpriced_gaps(&read[0])
                .into_iter()
                .map(|(symbol, from, _)| (symbol.to_string(), from))
                .collect();
            assert_eq!(
                days,
                [
                    ("equity:SPY".to_string(), D0 + 5 * 3_600),
                    ("equity:SPY".to_string(), D0 + DAY + 5 * 3_600),
                    ("equity:SPY".to_string(), D0 + 2 * DAY + 5 * 3_600),
                ],
                "a gap each New York session day"
            );
        }
    }

    /// AAPL held, MSFT and NVDA not: each unheld symbol is handed out as its
    /// own entry, naming the symbol and the read's timeframe.
    #[test]
    fn history_hands_out_each_missing_symbol() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold(&store, "AAPL", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(daily_ask(
            &["MSFT", "AAPL", "NVDA"],
            D0,
            D0 + 20 * DAY,
            None,
        ));
        let read = all(&mut read);
        let handed: Vec<_> = (read.iter())
            .map(|page| match page {
                Ok(page) => Ok(page.part.symbol.clone()),
                Err(HistoryError::Missing(missing)) => {
                    Err((missing.product, missing.symbol.clone(), missing.timeframe))
                }
                Err(other) => panic!("not a missing symbol: {other:?}"),
            })
            .collect();
        let missing = |s| Err((DataProduct::Bars, item(s), Some(Timeframe::Daily)));
        assert_eq!(
            handed,
            [missing("MSFT"), Ok(Some(item("AAPL"))), missing("NVDA")]
        );
    }

    /// A bars ask naming no timeframe is refused as the ask's, `bad_ask`, on
    /// each symbol's read: no symbol is named missing for it.
    #[test]
    fn a_history_bars_ask_with_no_timeframe_is_the_asks_refusal() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold(&store, "AAPL", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let ask = HistoryAsk {
            timeframe: None,
            ..daily_ask(&["AAPL", "MSFT"], D0, D0 + 20 * DAY, None)
        };
        let read = pages(&hub, ask);
        assert_eq!(read.len(), 2, "{read:?}");
        for page in &read {
            assert!(
                matches!(
                    page,
                    Err(HistoryError::Read(ReadError::BadAsk { reason }))
                        if reason == "bars take a timeframe"
                ),
                "{read:?}"
            );
        }
    }

    /// The seq the next write takes, off a write of nothing declared on a
    /// dataset no read names.
    fn next_seq(store: &super::super::Store) -> u64 {
        const NONE_READ: i64 = 7;
        let window = store.window().expect("a window");
        db::write_sync_touching(
            &store.root,
            db::Touches::Some(vec![NONE_READ]),
            db::Applying::default(),
            |_| Ok(()),
            |_, ()| Ok(()),
        )
        .expect("written");
        window.untouched(&[NONE_READ]).expect_err("moved").seq
    }

    #[test]
    fn a_history_read_queues_no_write() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        let hub = stored_hub(&runtime, &store);
        let before = next_seq(&store);
        let read = pages(&hub, daily_ask(&["AAPL", "MSFT"], D0, THROUGH, Some(7)));
        assert_eq!(read.len(), 4, "{read:?}");
        assert_eq!(next_seq(&store), before + 1, "the read queued a write");
    }

    #[test]
    fn a_history_part_names_each_dataset_version_it_read() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        hold(&store, "MSFT", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(daily_ask(&["AAPL", "MSFT"], D0, THROUGH, None));
        let read: Vec<_> = all(&mut read)
            .into_iter()
            .map(|page| page.expect("a page").read)
            .collect();
        let msft = "bars:alpaca:MSFT:D:split-spinoff";
        assert_eq!(read, [[stamp(&store, AAPL_D)], [stamp(&store, msft)]]);
    }

    /// TradeStation's minutes of days 0 and 1 and Alpaca's of days 1 and 2,
    /// one price, read unpinned: one part composed of both series.
    #[test]
    fn a_composed_part_names_each_segments_dataset() {
        /// 09:30 ET Monday 2026-09-14 and its regular session's length.
        const OPEN: i64 = 1_789_392_600;
        const SESSION: i64 = 390 * 60;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let held = |provider, days: std::ops::Range<i64>| {
            let rows: Vec<OHLCV> = days
                .flat_map(|n| (OPEN + n * DAY..OPEN + n * DAY + SESSION).step_by(60))
                .map(|t| minute_at(t, 100.0))
                .collect();
            let to = rows[rows.len() - 1].time + 60;
            seed_off(
                &store,
                provider,
                ("AAPL", InstrumentClass::Equity),
                Interval::OneMinute,
                &rows,
                (to, EquitySession::Regular),
            );
        };
        held(taji_tradestation::provider(), 0..2);
        held(taji_alpaca::provider(), 1..3);
        let hub = stored_hub(&runtime, &store);
        let ask = HistoryAsk {
            timeframe: Some(Timeframe::OneMinute),
            adjustment: Some(Adjustment::SplitSpinoff),
            ..ask_of(
                DataProduct::Bars,
                &["equity:AAPL"],
                (OPEN, OPEN + 2 * DAY + SESSION),
                None,
            )
        };
        let mut read = hub.history(ask);
        let page = read.next().block().expect("a page").expect("composed");
        let providers: Vec<_> = page.part.segments.iter().map(|s| s.provider).collect();
        assert_eq!(
            providers,
            [taji_tradestation::provider(), taji_alpaca::provider()]
        );
        assert_eq!(
            page.read,
            [
                stamp(&store, "bars:tradestation:AAPL:1m:split-spinoff"),
                stamp(&store, "bars:alpaca:AAPL:1m:split-spinoff"),
            ]
        );
    }

    /// 09:30 ET Monday 2026-09-14.
    const MONDAY_OPEN: i64 = 1_789_392_600;

    /// `rows` of `symbol` held off `provider` at `interval` on `adjustment` in
    /// `session`, covered from the first through `to`.
    fn held_off(
        store: &super::super::Store,
        provider: ProviderId,
        symbol: (&str, InstrumentClass),
        (interval, adjustment, session): (Interval, Adjustment, EquitySession),
        rows: &[OHLCV],
        to: i64,
    ) -> Series {
        let series = Series {
            symbol: symbol.0.into(),
            class: symbol.1,
            interval,
            adjustment,
            provider,
            session,
        };
        let fetch = Fetch {
            at_utc: to,
            from: rows[0].time,
            to,
            rows: rows.len(),
            cost_usd: Decimal::ZERO,
        };
        (store.seed(&series, rows, (rows[0].time, to), false, fetch, None, None))
            .expect("the series");
        series
    }

    /// Bars every `step` seconds through the 09:30-16:15 ET hours of each of
    /// `days` from [`MONDAY_OPEN`], each closing at `close`.
    fn rth_bars(days: std::ops::Range<i64>, step: i64, close: f64) -> Vec<OHLCV> {
        const HOURS: i64 = 405 * 60;
        days.flat_map(|n| {
            let open = MONDAY_OPEN + n * DAY;
            (open..open + HOURS).step_by(step as usize)
        })
        .map(|t| minute_at(t, close))
        .collect()
    }

    /// ESZ26's 5m Globex tape held off TradeStation (days 0-1) and Massive
    /// (days 1-2), each provider's 30m series held too at another price: an
    /// unpinned 30m `regular` read folds the composed tape, so it names the
    /// tapes, and TradeStation's rewritten mid-read has it read again.
    #[test]
    fn a_futures_rth_part_names_the_tapes_it_folds() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let future = ("ESZ26", InstrumentClass::Future);
        let (ts, massive) = (taji_tradestation::provider(), taji_massive::provider());
        let mut tapes = Vec::new();
        for (provider, days) in [(ts, 0..2), (massive, 1..3)] {
            let basis = products::basis(Some(provider));
            let tape = rth_bars(days.clone(), 300, 100.0);
            let to = tape[tape.len() - 1].time + 300;
            let on = (Interval::FiveMinute, basis, EquitySession::Extended);
            tapes.push((held_off(&store, provider, future, on, &tape, to), tape, to));
            let thirty = rth_bars(days, 1_800, 7.0);
            let on = (Interval::HalfHour, basis, EquitySession::Regular);
            held_off(&store, provider, future, on, &thirty, to);
        }
        let ts_tape = "bars:tradestation:ESZ26:5m:split-spinoff";
        let massive_tape = "bars:massive:ESZ26:5m:split";
        let old = version(&store, ts_tape);
        let hub = stored_hub(&runtime, &store);
        let ask = HistoryAsk {
            timeframe: Some(Timeframe::ThirtyMinute),
            ..ask_of(
                DataProduct::Bars,
                &["future:ESZ26"],
                (MONDAY_OPEN, MONDAY_OPEN + 2 * DAY + 405 * 60),
                None,
            )
        };
        let mut read = hub.history(ask);
        let writing = store.clone();
        let (series, tape, to) = tapes.remove(0);
        let tries = tries(&mut read, move |n| {
            if n == 1 {
                let piece = Piece::new(series.clone(), &tape, (tape[0].time, to), to, None, None)
                    .expect("a piece");
                writing.extend(piece.replacing()).expect("queued");
            }
        });
        let page = read.next().block().expect("a page").expect("composed");
        assert_eq!(tried(&tries), [1, 2]);
        assert_eq!(
            page.part
                .segments
                .iter()
                .map(|s| s.provider)
                .collect::<Vec<_>>(),
            [ts, massive]
        );
        assert_eq!(closes(&page.part)[0], Decimal::from(100), "the tape's rows");
        assert_ne!(version(&store, ts_tape), old, "the rewrite's pull");
        assert_eq!(
            page.read,
            [stamp(&store, ts_tape), stamp(&store, massive_tape)]
        );
    }

    /// AAPL's corporate actions, held off Alpaca through now.
    fn hold_aapl_actions(store: &super::super::Store, actions: &[(&str, &str)]) {
        let now = taji_types::clock::now().as_second();
        let aapl: Subject = "equity:AAPL".parse().expect("an item");
        let ask = super::super::reference::actions_ask(&aapl, 0, now);
        let unit = read::unit(&ask, Some(&aapl), &Policy::default()).expect("a unit");
        let rows: Vec<(i64, String)> = (actions.iter())
            .map(|&(kind, ex)| {
                let day: jiff::civil::Date = ex.parse().expect("a date");
                let ts = (day.in_tz("America/New_York").expect("a New York day"))
                    .timestamp()
                    .as_second();
                let row = serde_json::json!({
                    "ts_utc": ts, "type": kind, "kind": "forward", "symbol": "AAPL",
                    "source_symbol": "AAPL", "new_symbol": "SPUN", "ex_date": ex,
                });
                (ts, row.to_string())
            })
            .collect();
        let key = products::key(&unit, taji_alpaca::provider());
        (store.write(&key, &rows, (0, now + DAY), now)).expect("held");
        store.settled().expect("landed");
    }

    /// Alpaca's AAPL minutes on split-spinoff (days 0-1) and `member`'s on
    /// its basis (days 1-2), the held corporate actions naming no spinoff, so
    /// none tells split from split-spinoff: the page of an unpinned
    /// split-spinoff read and the tries it took, beside the store it read.
    fn off_basis_read(
        member: (ProviderId, Adjustment),
    ) -> (
        (tempfile::TempDir, super::super::Store),
        Vec<u8>,
        Result<HistoryPart, HistoryError>,
    ) {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (tmp, store) = store();
        hold_aapl_actions(&store, &[("cash_dividend", "2026-09-15")]);
        let aapl = ("AAPL", InstrumentClass::Equity);
        let alpaca = (taji_alpaca::provider(), Adjustment::SplitSpinoff);
        for ((provider, basis), days) in [(alpaca, 0..2), (member, 1..3)] {
            let minutes = rth_bars(days, 60, 100.0);
            let minutes: Vec<_> = (minutes.into_iter())
                .filter(|bar| (bar.time - MONDAY_OPEN).rem_euclid(DAY) < 390 * 60)
                .collect();
            let to = minutes[minutes.len() - 1].time + 60;
            let on = (Interval::OneMinute, basis, EquitySession::Regular);
            held_off(&store, provider, aapl, on, &minutes, to);
        }
        let hub = stored_hub(&runtime, &store);
        let ask = HistoryAsk {
            timeframe: Some(Timeframe::OneMinute),
            adjustment: Some(Adjustment::SplitSpinoff),
            ..ask_of(
                DataProduct::Bars,
                &["equity:AAPL"],
                (MONDAY_OPEN, MONDAY_OPEN + 2 * DAY + 390 * 60),
                None,
            )
        };
        let mut read = hub.history(ask);
        let tries = tries(&mut read, |_| {});
        let page = read.next().block().expect("a page");
        ((tmp, store), tried(&tries), page)
    }

    /// Yahoo states split alone: its segment names the split series.
    #[test]
    fn an_off_basis_member_names_the_series_it_is_held_on() {
        let ((_tmp, store), tries, page) =
            off_basis_read((taji_yahoo::provider(), Adjustment::Split));
        assert_eq!(tries, [1]);
        assert_eq!(
            page.expect("composed").read,
            [
                stamp(&store, "bars:alpaca:AAPL:1m:split-spinoff"),
                stamp(&store, "bars:yahoo:AAPL:1m:split"),
            ]
        );
    }

    /// Massive states raw and split: which its segment is on only the held
    /// corporate actions say, so the part is unstamped on its one read.
    #[test]
    fn a_member_whose_basis_only_held_actions_name_is_unstamped() {
        let (_held, tries, page) = off_basis_read((taji_massive::provider(), Adjustment::Split));
        assert_eq!(tries, [1]);
        let reason =
            "equity:AAPL: massive's segment is on a basis only held corporate actions name";
        assert_eq!(
            page,
            Err(HistoryError::Unstamped {
                reason: reason.into()
            })
        );
    }

    #[test]
    fn a_chain_part_names_its_chain_dataset() {
        /// 2026-10-08 14:30 UTC.
        const SNAPSHOT: i64 = 1_791_469_800;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold_snapshot_of(&store, taji_alpaca::provider(), SNAPSHOT * 1_000_000);
        let hub = stored_hub(&runtime, &store);
        let ask = ask_of(
            DataProduct::Chains,
            &["equity:SPY"],
            (SNAPSHOT - 10, SNAPSHOT + 600),
            Some(taji_alpaca::provider()),
        );
        let mut read = hub.history(ask);
        let read: Vec<_> = all(&mut read)
            .into_iter()
            .map(|page| page.expect("a snapshot").read)
            .collect();
        assert_eq!(read, [[stamp(&store, "chains:alpaca:equity:SPY")]]);
    }

    /// Two Alpaca stories about AAPL, held over D0's ten days.
    fn hold_aapl_news(store: &super::super::Store) {
        hold_product(
            store,
            (DataProduct::News, InstrumentClass::Equity, Some("AAPL")),
            taji_alpaca::provider(),
            (D0, D0 + 10 * DAY),
            &stories(&[D0 + DAY, D0 + 2 * DAY], &["AAPL"]),
            D0 + 10 * DAY,
        );
    }

    fn aapl_news() -> HistoryAsk {
        ask_of(
            DataProduct::News,
            &["equity:AAPL"],
            (D0, D0 + 10 * DAY),
            Some(taji_alpaca::provider()),
        )
    }

    #[test]
    fn a_pinned_news_part_names_its_product_dataset() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold_aapl_news(&store);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(aapl_news());
        let page = read.next().block().expect("a page").expect("the stories");
        assert_eq!(page.part.count, 2);
        assert_eq!(
            page.read,
            [stamp(&store, "news:alpaca:equity:AAPL:regular")]
        );
    }

    /// A restatement of AAPL whose rows committed before the read, its
    /// catalog half held in its batch until the read's first try is done:
    /// the read is made again once it lands, and names the new rows and the
    /// version that holds them.
    #[test]
    fn a_pull_landing_mid_read_is_read_again() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        let hub = stored_hub(&runtime, &store);
        let old = version(&store, AAPL_D);
        let writer = hold_writer(&store);
        let restated = restate_aapl(&store, 50.0);
        let (began, begun) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        db::write_touching(
            &store.root,
            db::Touches::None,
            db::Applying::default(),
            |_| Ok(()),
            move |_, ()| {
                let _ = began.send(());
                let _ = held.recv();
                Ok(())
            },
            |_| {},
        )
        .expect("queued");
        drop(writer);
        begun.recv().expect("the batch's rows committed");
        let mut read = hub.history(daily_ask(&["AAPL"], D0, THROUGH, None));
        let mut release = Some(release);
        let tries = tries(&mut read, move |_| drop(release.take()));
        let page = read.next().block().expect("a page").expect("read");
        assert_eq!(tried(&tries), [1, 2]);
        assert_ne!(version(&store, AAPL_D), old, "the restatement's pull");
        assert_eq!(page.read, [stamp(&store, AAPL_D)]);
        let mut landed = hub.history(daily_ask(&["AAPL"], D0, THROUGH, None));
        let landed = landed.next().block().expect("a page").expect("read");
        assert_eq!(page, landed, "the store as the restatement left it");
        assert_eq!(closes(&page.part)[0], restated[0].close);
    }

    /// A trim of a provider's own products, a write that declares nothing,
    /// landing between the read's rows and its check.
    #[test]
    fn a_trim_landing_mid_read_is_read_again() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        let provider = ProviderId::register("history-toy").expect("an id");
        let levels = DataProduct::register(
            "history-toy.levels",
            "",
            &[],
            Arc::new(Schema::new(vec![Field::new(
                "ts_utc",
                DataType::Int64,
                false,
            )])),
        )
        .expect("registered");
        let toy = ProductKey {
            provider,
            product: levels,
            class: InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: EquitySession::Regular,
            asked: Some("lens=a".into()),
        };
        store
            .write(&toy, &[(10, "{\"ts_utc\":10}".into())], (10, 11), 0)
            .expect("written");
        store.settled().expect("landed");
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(daily_ask(&["AAPL"], D0, THROUGH, None));
        let trimming = store.clone();
        let tries = tries(&mut read, move |n| {
            if n == 1 {
                trimming.trim(provider, 0).expect("queued");
            }
        });
        let page = read.next().block().expect("a page").expect("read");
        assert_eq!(tried(&tries), [1, 2]);
        assert_eq!(page.read, [stamp(&store, AAPL_D)]);
        assert_eq!(store.load(&toy, 0, 100).expect("loaded"), []);
    }

    /// AAPL's stories forgotten between the read's rows and its check: the
    /// read again finds none held.
    #[test]
    fn a_forget_landing_mid_read_is_read_again() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold_aapl_news(&store);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(aapl_news());
        let forgetting = store.clone();
        let tries = tries(&mut read, move |n| {
            if n == 1 {
                let key = ProductKey {
                    provider: taji_alpaca::provider(),
                    product: DataProduct::News,
                    class: InstrumentClass::Equity,
                    symbol: Some("AAPL".into()),
                    session: EquitySession::Regular,
                    asked: None,
                };
                forgetting.forget(&key).expect("queued");
            }
        });
        let page = read.next().block();
        assert_eq!(tried(&tries), [1]);
        assert!(
            matches!(
                &page,
                Some(Err(HistoryError::Missing(missing)))
                    if missing.product == DataProduct::News
                        && matches!(missing.error, ReadError::NotServed { .. })
            ),
            "{page:?}"
        );
    }

    #[test]
    fn a_write_to_another_dataset_mid_read_reads_once() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(daily_ask(&["AAPL"], D0, THROUGH, None));
        let writing = store.clone();
        let tries = tries(&mut read, move |_| hold(&writing, "MSFT", D0, 20));
        let page = read.next().block().expect("a page").expect("read");
        assert_eq!(tried(&tries), [1]);
        assert_eq!(page.read, [stamp(&store, AAPL_D)]);
    }

    /// AAPL written again during each of its three reads is `Moving`; the
    /// read goes on to MSFT.
    #[test]
    fn a_dataset_written_through_every_read_is_moving_after_three() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        hold(&store, "MSFT", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(daily_ask(&["AAPL", "MSFT"], D0, THROUGH, None));
        let writing = store.clone();
        let mut calls = 0;
        let tries = tries(&mut read, move |_| {
            calls += 1;
            if calls <= 3 {
                seed_aapl(&writing);
            }
        });
        let read = all(&mut read);
        assert_eq!(tried(&tries), [1, 2, 3, 1]);
        assert_eq!(
            read[0],
            Err(HistoryError::Moving {
                datasets: vec![AAPL_D.to_string()],
                reads: 3,
            })
        );
        let msft = read[1].as_ref().expect("MSFT read");
        assert_eq!(msft.part.symbol, Some(item("MSFT")));
        assert_eq!(read.len(), 2, "{read:?}");
    }

    /// A restatement of AAPL queued behind a held writer while the caller
    /// holds its first page: the second is read again once it lands, and
    /// names the version the first did not.
    #[test]
    fn a_write_while_the_caller_waits_reads_the_next_page_again() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        seed_aapl(&store);
        let hub = stored_hub(&runtime, &store);
        let mut read = hub.history(daily_ask(&["AAPL"], D0, THROUGH, Some(7)));
        let first = read.next().block().expect("a page").expect("read");
        assert_eq!(first.read, [stamp(&store, AAPL_D)]);
        let writer = hold_writer(&store);
        let restated = restate_aapl(&store, 50.0);
        let mut writer = Some(writer);
        let tries = tries(&mut read, move |_| drop(writer.take()));
        let second = read.next().block().expect("a page").expect("read");
        assert_eq!(tried(&tries), [1, 2]);
        assert_ne!(second.read, first.read);
        assert_eq!(second.read, [stamp(&store, AAPL_D)]);
        assert_eq!(
            closes(&second.part),
            restated[7..14]
                .iter()
                .map(|bar| bar.close)
                .collect::<Vec<_>>()
        );
    }

    /// `edge@2` registered after the first page: every page reads `edge@1`.
    #[test]
    fn an_unversioned_series_is_read_at_one_registration() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        edge_series(&store);
        let hub = stored_hub(&runtime, &store);
        let ask = HistoryAsk {
            limit: Some(4),
            ..ask_of(
                DataProduct::Series,
                &["series:edge"],
                (D0, D0 + 20 * DAY),
                None,
            )
        };
        let mut read = hub.history(ask);
        let mut pages = vec![read.next().block().expect("a page").expect("edge")];
        let mut second = store::custom_versions(&store.root, "edge").remove(0);
        second.id = store::custom_id("edge", 2);
        second.rows = 1;
        if let store::Origin::Custom(custom) = &mut second.origin {
            custom.version = 2;
        }
        let table = Table {
            columns: vec!["value".into()],
            rows: vec![(D0 + 6 * DAY, vec![99.0])],
        };
        write_table(&store.root, &second, &table).expect("edge@2");
        pages.extend(all(&mut read).into_iter().map(|page| page.expect("edge")));
        let pinned: Subject = "series:edge@1".parse().expect("a pin");
        let edge = stamp(&store, "series:edge@1");
        for page in &pages {
            assert_eq!(page.part.symbol.as_ref(), Some(&pinned));
            assert_eq!(page.read, std::slice::from_ref(&edge));
        }
        assert!(pages.len() > 1, "paged");
        let rows: usize = pages.iter().map(|page| page.part.count).sum();
        assert_eq!(rows, 12, "edge@1's rows, each once");
    }

    #[test]
    fn a_history_read_pages_a_symbol_past_its_limit() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        hold(&store, "AAPL", D0, 20);
        hold(&store, "MSFT", D0, 20);
        let hub = stored_hub(&runtime, &store);
        let ask = daily_ask(&["AAPL", "MSFT"], D0, D0 + 20 * DAY, Some(7));
        let mut read = hub.history(ask);
        let mut seen = Vec::new();
        let mut msft = Vec::new();
        while let Some(page) = read.next().block() {
            let part = page.expect("a page").part;
            let symbol = part.symbol.as_ref().expect("a symbol").key();
            if symbol == "MSFT" {
                msft.extend(bars_of(&part).iter().map(|bar| bar.time));
            }
            seen.push((symbol, part.count, part.clamped));
        }
        let page = |symbol: &str, count, clamped| (symbol.to_string(), count, clamped);
        assert_eq!(
            seen,
            [
                page("AAPL", 7, true),
                page("AAPL", 7, true),
                page("AAPL", 6, false),
                page("MSFT", 7, true),
                page("MSFT", 7, true),
                page("MSFT", 6, false),
            ]
        );
        assert_eq!(
            msft,
            (0..20).map(|i| D0 + i * DAY).collect::<Vec<_>>(),
            "each bar once, in order"
        );
    }

    #[test]
    fn a_history_read_without_a_limit_pages_at_the_default() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let days = PAGE_ROWS as i64 + 50;
        let from = D0 - days * DAY;
        hold(&store, "SPY", from, days);
        let hub = stored_hub(&runtime, &store);
        let read = pages(&hub, daily_ask(&["SPY"], from, D0, None));
        let spy = |count| Ok(("SPY".to_string(), count));
        assert_eq!(read, [spy(PAGE_ROWS), spy(50)]);
    }

    /// The read's seconds, printed under `--nocapture`: 20 symbols of 2 000
    /// daily bars, a page each.
    #[test]
    fn a_twenty_symbol_read_prints_its_seconds() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let days = 2_000;
        let from = D0 - days * DAY;
        let symbols: Vec<String> = (b'A'..b'U').map(|c| format!("TKR{}", c as char)).collect();
        for symbol in &symbols {
            hold(&store, symbol, from, days);
        }
        let hub = stored_hub(&runtime, &store);
        let symbols: Vec<&str> = symbols.iter().map(String::as_str).collect();
        let started = Instant::now();
        let read = pages(&hub, daily_ask(&symbols, from, D0, None));
        let seconds = started.elapsed().as_secs_f64();
        println!("20 symbols, {days} daily bars each, read in {seconds:.3} s");
        let whole: Vec<_> = symbols
            .iter()
            .map(|symbol| Ok((symbol.to_string(), days as usize)))
            .collect();
        assert_eq!(read, whole);
    }
}
