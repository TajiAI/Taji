//! [`Hub::get`]: the stored products, `bars` and `chains`, as Arrow
//! rows ([`bars_schema`], [`chains_schema`]) or a [`Miss`], quotes now and
//! the tick spans as [`HistoryPlane::fetch`] answers them ([`quotes_schema`],
//! [`super::reference`]), and
//! [`Hub::held_spans`], what the store holds of them.
//!
//! Bars go down [`Hub::fetch`]'s one path: a gap a free provider fills is
//! fetched, then read (interactive reads keep that spend rule); a gap it
//! refuses (`fetch_first`), or any gap under `store_only`, is a `Miss` priced
//! by the same path's `dry_run`, but a history read's ([`answer_unpriced`]),
//! named with no quote, asking no vendor. A chain `Get` with `from == to` and
//! no `at` is the chain now, `Hub::fetch`'s now read, held as served; any other is
//! the held snapshots in `[from, to]` (a snapshot is an instant, so `to` is
//! inclusive), one part each, each New York day off its first holder
//! ([`store::chain_day`]; pinned, the pin's alone), a session day none holds
//! its gap, and under `store_only` through now over shut days alone, none
//! held, today its gap.
//! Under `at` rows are cut where they become knowable: a bar's `knowable`, a
//! snapshot's held instant, `snapshot_dt` (a null `knowable` never). A page is `limit` rows
//! a symbol (a chain's whole snapshots, never ending inside a second); a
//! clamped one mints a cursor ([`page`], [`next_page`]). A `series` read is
//! registered tables' rows off the store alone, cut on when each row is
//! knowable, never on its own timestamp ([`series`], [`series_schema`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use arrow::array::{
    ArrayRef, BooleanArray, Float64Array, RecordBatch, StringArray, TimestampMicrosecondArray,
};
use arrow::datatypes::SchemaRef;
use rust_decimal::Decimal;
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::chain::{Chain, ChainRow};
use taji_brokerage::data_request::Ties;
use taji_brokerage::read::{
    ChainMeta, QuoteRow, Subject, bars_schema, chain_rows, chains_schema, meta, open_end,
    quotes_batch, quotes_schema, series_schema,
};
use taji_brokerage::{
    Answer, DataProduct, EquitySession, Gap, Get, Got, HeldSpan, InstrumentClass, Interval, Miss,
    Missing, Part, Policy, ProviderId, ReadError, Rows, SessionSpan, Source,
};
use taji_types::Adjustment;

use super::compose::{self, Member, Plan};
use super::store::chain::ChainKeep;
use super::store::{self, Origin, Paid, Provenance, StampedRow, Store, knowable};
use super::{HistoryPlane, Hub, pieces, products, source, tail_start};

/// A read's page, a symbol's rows, where it names no `limit`.
pub const DEFAULT_LIMIT: usize = 5_000;
/// The most a `limit` may ask.
pub const MAX_LIMIT: usize = 10_000;
/// Cursors held at once; the least recently read goes first.
const MAX_CURSORS: usize = 64;
/// A cursor unread this long is gone.
const CURSOR_IDLE: Duration = Duration::from_secs(60);

impl Hub {
    /// `g` at `now` as the wire's `Answer`, or what the store lacks of it: a
    /// part per symbol, a chain's per snapshot ([`got`] as rows). One task of its own ([`Hub::detached`]): the
    /// store's gaps, the vendor's fill, the write, the cut read.
    ///
    /// # Errors
    /// `bad_ask` for another product or a tail that is no bars', `lookahead`
    /// for a `to` past `at`, and a refusal of the whole read.
    pub async fn get(
        &self,
        g: &Get,
        policy: &Policy,
        now: i64,
    ) -> Result<Result<Answer, Miss>, ReadError> {
        self.get_in(self.store.clone(), g, policy, now).await
    }

    /// [`Hub::get`] read through `store`: a reader's landing
    /// ([`Store::landing`]) sees what its earlier reads queued.
    ///
    /// # Errors
    /// As [`Hub::get`].
    pub async fn get_in(
        &self,
        store: Store,
        g: &Get,
        policy: &Policy,
        now: i64,
    ) -> Result<Result<Answer, Miss>, ReadError> {
        let (g, policy) = (g.clone(), *policy);
        self.detached(policy.lane, move |hub| async move {
            if let Some(answered) = super::gate::within(
                policy.lane,
                products::unclassed_answer(&hub, &g, policy.provider, now),
            )
            .await
            {
                return answered.map(Ok);
            }
            answer(&*hub, &store, &g, &policy, now).await
        })
        .await
    }

    /// Every held series of `product` (both stored products where `None`)
    /// over `symbols` (every one where empty).
    #[must_use]
    pub fn held_spans(&self, product: Option<DataProduct>, symbols: &[Subject]) -> Vec<HeldSpan> {
        held_spans(&self.store.root, product, symbols)
    }

    /// [`Self::held_spans`], each beside the id of the dataset the store
    /// holds it as.
    #[must_use]
    pub fn held_datasets(
        &self,
        product: Option<DataProduct>,
        symbols: &[Subject],
    ) -> Vec<(HeldSpan, String)> {
        held_datasets(&self.store.root, product, symbols)
    }

    /// `item`'s newest stored row of `g.product` before `before` (s): its `ts_utc`, via
    /// [`Store::newest`], keyed as the plugin host records it ([`store::ProductKey::own`]).
    #[must_use]
    pub fn newest_before(&self, g: &Get, item: &Subject, before: i64) -> Option<i64> {
        let (plugin, _) = g.product.wire().split_once('.')?;
        let key = store::ProductKey::own(
            ProviderId::from_wire(plugin)?,
            g.product,
            item.class()?,
            Some(item.key()),
            &g.words,
        );
        self.store.newest(&key, before - 1).map(|(ts, _)| ts)
    }
}

/// `answer` as rows: a symbol refused is the read's refusal, never partial
/// rows.
///
/// # Errors
/// `answer`'s, else the first `missing` entry's.
pub fn got(
    product: DataProduct,
    answer: Result<Result<Answer, Miss>, ReadError>,
) -> Result<Got, ReadError> {
    match answer? {
        Err(miss) => Ok(Got::Miss(miss)),
        Ok(answer) => match answer.missing.first() {
            Some(missing) => Err(missing.error.clone()),
            None => Ok(Got::Rows(batch(product, &answer))),
        },
    }
}

/// Whether a read's gaps are quoted: the wire's [`answer`] prices what buying
/// them costs; [`answer_unpriced`] names them alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quote {
    Priced,
    Unpriced,
}

/// `g` read through `plane` at `now`, its gaps off `store`. Only `at` cuts:
/// without it a span keeps its running bar, as [`Hub::fetch`] answers it.
///
/// # Errors
/// As [`Hub::get`].
pub async fn answer<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    now: i64,
) -> Result<Result<Answer, Miss>, ReadError> {
    let read = answer_in(plane, store, g, policy, now, Quote::Priced);
    super::gate::within(policy.lane, read).await
}

/// [`answer`] off `store` alone, each gap named with no quote (`quote_usd`
/// `None`): no vendor, gate, `fetch_cost` or `cost` is asked. A history read's.
///
/// # Errors
/// As [`Hub::get`].
pub async fn answer_unpriced<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    now: i64,
) -> Result<Result<Answer, Miss>, ReadError> {
    let policy = Policy {
        store_only: true,
        ..*policy
    };
    let read = answer_in(plane, store, g, &policy, now, Quote::Unpriced);
    super::gate::within(policy.lane, read).await
}

/// [`answer`] inside its read, its gaps priced as `quote` says.
async fn answer_in<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    now: i64,
    quote: Quote,
) -> Result<Result<Answer, Miss>, ReadError> {
    if g.product == DataProduct::Quotes && g.from.is_none() && g.at.is_some() {
        return Err(ReadError::BadAsk {
            reason: "a quotes get is now: it names no at".into(),
        });
    }
    if let Some(refused) = lookahead(g) {
        return Err(refused);
    }
    // A bar ending in (now, at] has not closed: an `at` to come is now.
    let cut = g.at.map(|at| at.min(now));
    if g.product == DataProduct::Series {
        return series(store, g, cut.unwrap_or(now)).map(Ok);
    }
    if g.product == DataProduct::Quotes && g.from.is_none() {
        return quotes(plane, g, policy).await.map(Ok);
    }
    if super::reference::answers(g) {
        let policy = Policy {
            provider: g.provider.or(policy.provider),
            ..*policy
        };
        let mut answer = super::reference::answer(plane, g, &policy, now).await?;
        super::listings::name(store, g, now, &mut answer);
        return Ok(Ok(answer));
    }
    let resolved;
    let g = match unasked_basis(plane, g, policy) {
        Some(basis) => {
            resolved = Get {
                adjustment: Some(basis),
                ..g.clone()
            };
            &resolved
        }
        None => g,
    };
    if let Some((rth, tape, rest)) = super::read::Rth::of(g, now, g.at.is_some())? {
        let tape = Box::pin(answer_in(plane, store, &tape, policy, now, quote)).await;
        let rest = match rest {
            Some(rest) => Some(Box::pin(answer_in(plane, store, &rest, policy, now, quote)).await),
            None => None,
        };
        return rth.got(tape, rest);
    }
    if g.from.is_none() {
        return tail(plane, store, g, policy, (now, quote)).await;
    }
    // A `to` to come is through now.
    let to = g.to.min(open_end(now));
    match g.product {
        DataProduct::Bars => {
            bars(
                plane,
                store,
                g,
                policy,
                (to, g.at.is_none() && g.to >= now, now),
                (cut, quote),
            )
            .await
        }
        // A chain's `to` is an instant, a clamped one all of now's second ([`chains`]).
        DataProduct::Chains => {
            let to = to.min(now);
            chains(
                plane,
                store,
                g,
                policy,
                (to, g.at.is_none() && g.to >= now),
                (cut, quote),
            )
            .await
        }
        DataProduct::Economic => Err(ReadError::NotServed {
            tried: Vec::new(),
            product: DataProduct::Economic,
            class: Some(InstrumentClass::Equity),
            skipped: Vec::new(),
            reason: "economic is read live off its provider, not off a store or a replay".into(),
        }),
        other => Err(ReadError::BadAsk {
            reason: format!("get reads bars, chains and quotes; not {}", other.wire()),
        }),
    }
}

/// `g`'s registered tables off `store`, each at its version (`<name>@<n>`,
/// else its newest): the rows knowable by `cut` (inclusive) and before `to`,
/// from `from` where named, else the last `limit`. From `from`, a page is
/// `limit` rows ending on a whole `knowable` second, clamped where rows
/// remain (a first second wider than `limit` is the page whole, as
/// [`products`] pages a range); `through_utc` is past its last row.
pub fn series(store: &Store, g: &Get, cut: i64) -> Result<Answer, ReadError> {
    let mut answer = Answer {
        product: DataProduct::Series,
        parts: Vec::new(),
        missing: Vec::new(),
    };
    for asked in &g.symbols {
        let name = asked.key();
        let held = match store::series_spec(&name) {
            Some((table, version)) => {
                let listed = store::custom_versions(&store.root, table);
                store::stamped(&store.root, &listed, table, version).map_err(|e| {
                    ReadError::BadAsk {
                        reason: format!("{name}: {e}"),
                    }
                })?
            }
            None => None,
        };
        let Some((columns, rows)) = held else {
            answer.missing.push(Missing {
                product: DataProduct::Series,
                symbol: asked.clone(),
                timeframe: None,
                error: ReadError::BadAsk {
                    reason: format!("data_register {name} first"),
                },
            });
            continue;
        };
        let mut kept: Vec<_> = rows
            .into_iter()
            .filter(|(k, _, _)| *k <= cut && *k < g.to && g.from.is_none_or(|from| *k >= from))
            .collect();
        let mut clamped = false;
        match (g.from, g.limit) {
            (None, Some(n)) => {
                kept.drain(..kept.len().saturating_sub(n));
            }
            (Some(_), Some(n)) if kept.len() > n => {
                let (first, edge) = (kept[0].0, kept[n].0);
                let end = if edge == first { first + 1 } else { edge };
                let all = kept.len();
                kept.retain(|(k, _, _)| *k < end);
                clamped = kept.len() < all;
            }
            _ => {}
        }
        let mut values = vec![Vec::with_capacity(kept.len()); columns.len()];
        let (mut t, mut knowable_utc) = (Vec::new(), Vec::new());
        for (k, ts, row) in kept {
            knowable_utc.push(k);
            t.push(ts);
            for (column, value) in values.iter_mut().zip(row) {
                column.push(value);
            }
        }
        answer.parts.push(Part {
            tried: Vec::new(),
            symbol: Some(asked.clone()),
            class: Some(g.class.unwrap_or(InstrumentClass::Equity)),
            provider: None,
            source: Source::Store,
            fetched_at_utc: None,
            through_utc: knowable_utc.last().map(|k| k + 1),
            count: t.len(),
            clamped,
            rows: Rows::Series {
                columns,
                t,
                knowable_utc,
                values,
            },
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        });
    }
    Ok(answer)
}

/// `lookahead` for a `to` past `g`'s `at`'s second ([`open_end`]).
pub fn lookahead(g: &Get) -> Option<ReadError> {
    let at = g.at?;
    (g.to > open_end(at)).then(|| ReadError::Lookahead {
        at,
        to: g.to,
        reason: format!("to {} is past at {at}", g.to),
    })
}

/// `g`'s quotes now, as [`HistoryPlane::fetch`] answers them.
async fn quotes<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
) -> Result<Answer, ReadError> {
    let now = Get {
        class: g.class,
        words: g.words.clone(),
        at: Some(taji_types::clock::now().as_second()),
        limit: g.limit,
        ..Get::new(DataProduct::Quotes, g.symbols.clone(), g.to)
    };
    plane.fetch(&now, policy, &Paid::default()).await
}

/// A span's `from`; a tail is cut into spans ([`tail`]) before a reader sees it.
pub(super) fn from(g: &Get) -> i64 {
    g.from.unwrap_or(i64::MIN)
}

/// `g`'s last `limit` rows a symbol ending at `to`, as a backtest's tail
/// reads them: each symbol's span from [`tail_start`] counted off its newest
/// bar knowable at `at` ([`knowable::tail_end`]); where that span holds
/// fewer, read again off its part's provider from the bar its series' last
/// `limit + 1` start at ([`store::bars::read_tail`]), else its first held
/// instant. A miss or refusal of any read, the second included, is the read's.
async fn tail<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    (now, quote): (i64, Quote),
) -> Result<Result<Answer, Miss>, ReadError> {
    let (DataProduct::Bars, Some(n), Some(timeframe)) = (g.product, g.limit, g.timeframe) else {
        return Err(ReadError::BadAsk {
            reason: "a read with no from is a bars tail: it names a limit and a timeframe".into(),
        });
    };
    let end = g.to.min(now);
    let cut = g.at.map(|at| at.min(now));
    // Each span ends at its symbols' newest bar: under a cut, what is not
    // knowable yet is no part of it, so no gap.
    let mut starts: std::collections::BTreeMap<(i64, i64), Vec<Subject>> = Default::default();
    let mut newest: HashMap<Subject, i64> = HashMap::new();
    for asked in &g.symbols {
        let (symbol, class) = (asked.key(), super::read::classed(g, asked)?);
        let newest = *newest.entry(asked.clone()).or_insert_with(|| {
            cut.map_or(end, |cut| {
                knowable::tail_end(timeframe, &symbol, class, g.session_for(class), end, cut)
            })
        });
        starts
            .entry((
                tail_start(&symbol, class, timeframe, g.session_for(class), n, newest),
                newest,
            ))
            .or_default()
            .push(asked.clone());
    }
    let mut parts: HashMap<Subject, Part> = HashMap::new();
    let mut missing = Vec::new();
    let mut misses: Vec<Miss> = Vec::new();
    for ((start, to), symbols) in starts {
        let span = Get {
            symbols,
            from: Some(start),
            to,
            limit: None,
            ..g.clone()
        };
        // Boxed: `answer_in` reads a tail through here.
        let read = match Box::pin(answer_in(plane, store, &span, policy, now, quote)).await? {
            Ok(read) => read,
            Err(miss) => {
                misses.push(miss);
                continue;
            }
        };
        missing.extend(read.missing);
        for mut part in read.parts {
            let Some(asked) = part.symbol.clone() else {
                continue;
            };
            // A composed part is read again composed, off every provider it
            // reads; any other pinned to its one.
            let pin = part.pin();
            let providers: Vec<ProviderId> = match pin {
                Some(provider) => vec![provider],
                None => part.segments.iter().map(|s| s.provider).collect(),
            };
            let to = newest.get(&asked).copied().unwrap_or(end);
            let earlier = || {
                (providers.iter())
                    .filter_map(|&provider| {
                        let series = held_series(store, g, policy, &asked, provider, timeframe)?;
                        let &(first, _) =
                            series.held().first().filter(|(first, _)| *first < start)?;
                        Some(
                            (store.read_tail(&series, timeframe, to, n + 1).ok())
                                .filter(|rows| rows.len() > n)
                                .map_or(first, |rows| rows[0].time.max(first)),
                        )
                    })
                    .min()
            };
            if part.count < n
                && let Some(from) = earlier()
            {
                let (again, pinned) = on_provider(&span, policy, &asked, pin);
                let again = Get {
                    from: Some(from),
                    ..again
                };
                match Box::pin(answer_in(plane, store, &again, &pinned, now, quote)).await? {
                    Err(miss) => {
                        misses.push(miss);
                        continue;
                    }
                    Ok(again) => {
                        missing.extend(again.missing);
                        match again.parts.into_iter().next() {
                            Some(longer) => part = longer,
                            None => continue,
                        }
                    }
                }
            }
            keep_last(&mut part, n);
            parts.insert(asked, part);
        }
    }
    if !misses.is_empty() {
        return Ok(Err(missed(misses)));
    }
    Ok(Ok(Answer {
        product: DataProduct::Bars,
        parts: (g.symbols.iter()).filter_map(|s| parts.remove(s)).collect(),
        missing,
    }))
}

/// `misses` as one: their quotes summed, the first reason, every gap.
pub fn missed(misses: Vec<Miss>) -> Miss {
    Miss {
        quote_usd: misses.iter().map(|m| m.quote_usd).sum(),
        reason: misses.iter().find_map(|m| m.reason.clone()),
        gaps: misses.into_iter().flat_map(|m| m.gaps).collect(),
    }
}

/// `provider`'s series of `symbol`, on the basis [`compose::plan`] reads.
fn held_series(
    store: &Store,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    provider: ProviderId,
    timeframe: taji_types::Timeframe,
) -> Option<Provenance> {
    store.find(
        &symbol.key(),
        Interval::of_item(timeframe, symbol),
        compose::series_basis(g, policy, symbol, provider),
        Some(provider),
        super::read::session_of(g, symbol),
    )
}

/// `g` for `symbol` alone pinned to `provider` (the policy's where `None`): an
/// equity's bars on the basis `g` read, so a pin never moves it.
fn on_provider(
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    provider: Option<ProviderId>,
) -> (Get, Policy) {
    let equity = g.product == DataProduct::Bars && symbol.class() == Some(InstrumentClass::Equity);
    (
        Get {
            adjustment: if equity {
                Some(compose::basis(g, policy))
            } else {
                g.adjustment
            },
            symbols: vec![symbol.clone()],
            ..g.clone()
        },
        Policy {
            provider: provider.or(policy.provider),
            ..*policy
        },
    )
}

/// `part`'s bars cut to their last `n`.
pub fn keep_last(part: &mut Part, n: usize) {
    let Rows::Batch(batch) = &mut part.rows else {
        return;
    };
    let cut = batch.num_rows().saturating_sub(n);
    *batch = batch.slice(cut, batch.num_rows() - cut);
    part.count = batch.num_rows();
    part.clamped = false;
}

/// `g`'s bars fetched to `to`, the running bar kept.
fn bars_ask(g: &Get, to: i64) -> Get {
    Get {
        from: Some(from(g)),
        to,
        at: None,
        ..g.clone()
    }
}

/// `g`'s bars to `to`, `live` where that is `now` and nothing cuts them. A read
/// whose every symbol is composed ([`compose::members`]) fills its gaps off
/// its members, then answers what they hold, each span still lacking its
/// symbol's `missing` entry: linking more never answers less.
async fn bars<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    (to, live, now): (i64, bool, i64),
    (cut, quote): (Option<i64>, Quote),
) -> Result<Result<Answer, Miss>, ReadError> {
    // What this read's fetches queue, its later store reads see.
    let store = &store.landing();
    let ask = bars_ask(g, to);
    let timeframe = g.timeframe.ok_or_else(|| ReadError::BadAsk {
        reason: "bars take a timeframe".into(),
    })?;
    super::read::sessioned(g, timeframe)?;
    let grants = &plane.grants();
    let basis = compose::basis(g, policy);
    let members: Vec<Vec<Member>> = (g.symbols.iter())
        .map(|symbol| compose::members(plane, store, g, policy, symbol, (to, now)))
        .collect();
    let composed = !g.symbols.is_empty() && members.iter().all(|m| !m.is_empty());
    // Not every symbol composed, each reads one series.
    let plans = || -> Vec<(&Subject, Plan)> {
        (g.symbols.iter())
            .map(|symbol| {
                let plan = compose::plan(store, g, policy, symbol, (to, now), &[], grants);
                (symbol, plan)
            })
            .collect()
    };
    if composed {
        let mut answer = Answer {
            product: DataProduct::Bars,
            parts: Vec::new(),
            missing: Vec::new(),
        };
        // Each symbol fills at once, its parts built in the order asked.
        let ask = &ask;
        let fills = (g.symbols.iter().zip(&members)).map(|(symbol, members)| async move {
            let (mut parts, mut lost) = (Vec::new(), Vec::new());
            let filled = compose::fill(plane, store, g, policy, symbol, (to, now), members).await?;
            let asking = compose::asking(members, &filled.refused);
            let mut plan = compose::plan(store, g, policy, symbol, (to, now), &asking, grants);
            let missing = |error| Missing {
                product: DataProduct::Bars,
                symbol: symbol.clone(),
                timeframe: g.timeframe,
                error,
            };
            let tail = (plan.lacking.last())
                .filter(|&&(from_utc, end)| live && end == to && from_utc > from(g));
            let at = match tail {
                Some(&(from_utc, _)) => read_at(g, symbol, timeframe, from_utc, to)?,
                // The read's own clock: a later one makes `to` past, which drops the forming bar.
                None => now,
            };
            if compose::inside_a_bar(store, grants, g, policy, symbol, to) {
                plan.lacking.clear();
            }
            // The forming bars the fetch answered are served, never lacking.
            if filled.forming.is_some() && plan.lacking.last().is_some_and(|&(_, end)| end == to) {
                plan.lacking.pop();
            }
            if !plan.runs.is_empty() || filled.forming.is_some() || plan.lacking.is_empty() {
                let one = one(ask, symbol, Some(basis));
                match compose::answer(plane, store, &one, policy, symbol, members, &filled, at)
                    .await
                {
                    Ok(part) if part.count > 0 || plan.lacking.is_empty() => parts.push(part),
                    Ok(_) => {}
                    Err(error) => lost.push(missing(error)),
                }
            }
            if !plan.lacking.is_empty() {
                let refused = |p: ProviderId| filled.refused.iter().any(|(r, _)| *r == p);
                let read = super::read::session_of(g, symbol);
                let unrefused = members.iter().find(|m| {
                    !refused(m.provider)
                        && (plan.lacking.iter()).any(|&gap| compose::asks(m, read, gap))
                });
                let first = (filled.refused.iter())
                    .find(|(_, e)| matches!(e, ReadError::FetchFirst { .. }))
                    .or(filled.refused.first());
                let error = match (unrefused, first) {
                    (None, Some((_, refusal))) => refusal.clone(),
                    (member, _) => {
                        let plan = Plan {
                            provider: member.map(|m| m.provider).or(plan.provider),
                            ..plan
                        };
                        let asked = member.is_some();
                        lacking(plane, (ask, g), policy, symbol, &plan, (asked, quote)).await?
                    }
                };
                lost.push(missing(error));
            }
            Ok::<_, ReadError>((parts, lost))
        });
        for filled in futures_util::future::join_all(fills).await {
            let (parts, lost) = filled?;
            answer.parts.extend(parts);
            answer.missing.extend(lost);
        }
        return Ok(Ok(cut_bars(answer, cut)));
    }
    let read = if policy.store_only {
        None
    } else {
        Some(plane.fetch(&ask, policy, &store.paid()).await)
    };
    // Unpinned, a read no linked provider serves (none linked, or its basis
    // passed over) is `not_served` where the store lacks a span of it; where
    // the store holds it all, it reads.
    let unserved = policy.provider.is_none()
        && match &read {
            Some(Err(e)) => not_served(e),
            Some(Ok(answer)) => {
                answer.parts.is_empty()
                    && !answer.missing.is_empty()
                    && answer.missing.iter().all(|m| not_served(&m.error))
            }
            None => false,
        };
    let (read, unserved) = if unserved { (None, read) } else { (read, None) };
    let Some(read) = read else {
        let plans = plans();
        let lacks = plans.iter().any(|(_, plan)| !plan.lacking.is_empty());
        if let Some(refused) = unserved
            && lacks
        {
            return refused.map(Ok);
        }
        let (mut gaps, mut unlinked) = (Vec::new(), Vec::new());
        for (symbol, plan) in &plans {
            gaps.extend(plan_gaps(
                plane,
                &ask,
                g,
                policy,
                symbol,
                plan,
                &mut unlinked,
            )?);
        }
        // Read to now, a store holding each symbol but its live tail (what
        // came out after the series' last fetch held all there was) answers
        // the held part, each tail its symbol's `fetch_first`.
        let live_tail = |gap: &Gap| {
            gap.to == to
                && gap.from > from(g)
                && plans.iter().any(|(symbol, plan)| match plan.provider {
                    Some(provider) if **symbol == gap.symbol => {
                        plan.lacking.len() == 1
                            && super::read::class_for(g, Some(symbol)).is_some_and(|class| {
                                held_series(store, g, policy, symbol, provider, timeframe)
                                    .is_some_and(|series| {
                                        gap.from
                                            >= super::held_through(
                                                provider,
                                                (&symbol.key(), class, g.session_for(class)),
                                                Interval::of_item(timeframe, symbol),
                                                grants,
                                                series.fetched_at_utc,
                                            )
                                    })
                            })
                    }
                    _ => false,
                })
        };
        let tails = live && gaps.iter().all(live_tail);
        if !gaps.is_empty() && !tails {
            let miss = miss(plane, &ask, Some(basis), gaps, (None, quote)).await;
            return Ok(Err(unpriced_if(miss, &unlinked, &plane.off())));
        }
        let mut answer = held_read(store, &ask, policy, &plans, cut, (grants, now))?;
        for tail in gaps {
            let held = Get {
                to: tail.from,
                ..ask.clone()
            };
            let asked = tail.symbol.clone();
            let at = read_at(g, &asked, timeframe, tail.from, to)?;
            let plan = compose::plan(store, g, policy, &asked, (tail.from, now), &[], grants);
            match read_one(store, &held, policy, &asked, &plan, (grants, at)) {
                Ok(part) => answer.parts.push(part),
                Err(error) => answer.missing.push(Missing {
                    product: DataProduct::Bars,
                    symbol: asked.clone(),
                    timeframe: g.timeframe,
                    error,
                }),
            }
            let priced = unpriced_if(
                miss(plane, &ask, Some(basis), vec![tail.clone()], (None, quote)).await,
                &unlinked,
                &plane.off(),
            );
            answer.missing.push(Missing {
                product: DataProduct::Bars,
                symbol: tail.symbol.clone(),
                timeframe: g.timeframe,
                error: ReadError::FetchFirst {
                    provider: tail.provider,
                    from: tail.from,
                    to: tail.to,
                    gaps: vec![tail.clone()],
                    quote_usd: priced.quote_usd,
                    reason: priced.reason.unwrap_or_else(|| {
                        format!(
                            "held to {}: fetch the rest from {}",
                            tail.from,
                            tail.provider.wire()
                        )
                    }),
                },
            });
        }
        let order =
            |symbol: &Option<Subject>| (g.symbols.iter()).position(|s| symbol.as_ref() == Some(s));
        answer.parts.sort_by_key(|part| order(&part.symbol));
        return Ok(Ok(answer));
    };
    let (refused, reason) = match read {
        // The read stops at its first refusal: every symbol the store does
        // not hold is that refusal's; where it holds them all, they read.
        Err(ReadError::FetchFirst {
            provider,
            from: from_utc,
            to: to_utc,
            reason,
            ..
        }) => {
            let plans = plans();
            let refused: Vec<_> = plans
                .iter()
                .filter(|(_, plan)| !plan.lacking.is_empty())
                .map(|(s, ..)| ((*s).clone(), provider, (from_utc, to_utc)))
                .collect();
            if refused.is_empty() {
                return held_read(store, &ask, policy, &plans, cut, (grants, now)).map(Ok);
            }
            (refused, reason)
        }
        Err(e) => return Err(e),
        Ok(answer) => match fetch_firsts(&answer.missing) {
            Some(refused) => refused,
            None => return Ok(Ok(cut_bars(answer, cut))),
        },
    };
    let gaps = refused
        .into_iter()
        .flat_map(|(asked, provider, span)| {
            provider_gaps(store, g, &asked, provider, timeframe, to, span)
        })
        .collect();
    Ok(Err(miss(
        plane,
        &ask,
        Some(basis),
        gaps,
        (Some(reason), quote),
    )
    .await))
}

/// Each symbol of `plans` whose plan holds it whole, read off its one series:
/// any provider's where none is pinned, an equity's on the read's one basis.
///
/// # Errors
/// As [`read_one`].
fn held_read(
    store: &Store,
    ask: &Get,
    policy: &Policy,
    plans: &[(&Subject, Plan)],
    cut: Option<i64>,
    at: (&super::grants::Grants, i64),
) -> Result<Answer, ReadError> {
    let mut answer = Answer {
        product: DataProduct::Bars,
        parts: Vec::new(),
        missing: Vec::new(),
    };
    for (symbol, plan) in plans {
        if !plan.lacking.is_empty() {
            continue;
        }
        let part = read_one(store, ask, policy, symbol, plan, at)?;
        answer.parts.push(part);
    }
    Ok(cut_bars(answer, cut))
}

/// `symbol`'s one-series `plan` read off the store over `ask` as at `now`.
///
/// # Errors
/// The read's refusal.
fn read_one(
    store: &Store,
    ask: &Get,
    policy: &Policy,
    symbol: &Subject,
    plan: &Plan,
    (grants, now): (&super::grants::Grants, i64),
) -> Result<Part, ReadError> {
    let provider = plan.runs.first().and_then(|(provider, ..)| *provider);
    let one = one(ask, symbol, Some(compose::basis(ask, policy)));
    let pinned = Policy {
        provider: provider.or(policy.provider),
        store_only: true,
        ..*policy
    };
    super::read::sole_part(super::read::held_bars_at(
        store, &one, &pinned, false, grants, now,
    ))
}

/// The instant a read ending at a live tail starting `from_utc` is read as
/// of: the tail's start while the bar holding it still runs, so it is the
/// forming bar; past it, `to`, so a reach ends inside it.
///
/// # Errors
/// A symbol of no class.
fn read_at(
    g: &Get,
    symbol: &Subject,
    timeframe: taji_types::Timeframe,
    from_utc: i64,
    to: i64,
) -> Result<i64, ReadError> {
    let (key, class) = (symbol.key(), super::read::classed(g, symbol)?);
    let start = if timeframe.is_intraday() {
        super::bar_start(&key, class, g.session_for(class), from_utc, timeframe)
    } else {
        taji_types::bar_start(from_utc, timeframe)
    };
    let forming = super::shown_forming(&key, class, timeframe, g.session_for(class), start, to);
    Ok(if forming { from_utc } else { to })
}

/// Each span `symbol`'s `plan` lacks as a gap off the provider
/// [`gap_source`] picks, each one passed over for want of a link noted in
/// `unlinked`.
///
/// # Errors
/// No source for a span.
fn plan_gaps<P: HistoryPlane + ?Sized>(
    plane: &P,
    ask: &Get,
    g: &Get,
    policy: &Policy,
    symbol: &Subject,
    plan: &Plan,
    unlinked: &mut Vec<(ProviderId, Vec<String>)>,
) -> Result<Vec<Gap>, ReadError> {
    let class = super::read::classed(g, symbol)?;
    let basis = compose::basis(g, policy);
    let mut gaps = Vec::new();
    for &(from_utc, to_utc) in &plan.lacking {
        let span = Get {
            from: Some(from_utc),
            to: to_utc,
            ..one(ask, symbol, Some(basis))
        };
        let (provider, passed) = gap_source(plane, &span, class, policy, plan.provider)?;
        note_unlinked(unlinked, provider, passed);
        let basis = compose::series_basis(g, policy, symbol, provider);
        gaps.push(gap(g, symbol, provider, basis, (from_utc, to_utc)));
    }
    Ok(gaps)
}

/// What a composed `plan` still lacks after its fill, as its symbol's
/// refusal: a `fetch_first` over its spans, priced as `quote` says.
///
/// # Errors
/// No source for a span.
async fn lacking<P: HistoryPlane + ?Sized>(
    plane: &P,
    (ask, g): (&Get, &Get),
    policy: &Policy,
    symbol: &Subject,
    plan: &Plan,
    (asked, quote): (bool, Quote),
) -> Result<ReadError, ReadError> {
    let gaps = plan_gaps(plane, ask, g, policy, symbol, plan, &mut Vec::new())?;
    let basis = compose::basis(g, policy);
    let priced = miss(plane, ask, Some(basis), gaps.clone(), (None, quote)).await;
    let (first, last) = (gaps[0].clone(), gaps[gaps.len() - 1].clone());
    Ok(ReadError::FetchFirst {
        provider: first.provider,
        from: first.from,
        to: last.to,
        reason: priced
            .reason
            .clone()
            .unwrap_or_else(|| unheld_reason(gaps.len(), asked)),
        gaps,
        quote_usd: priced.quote_usd,
    })
}

/// A lacking span's words: `asked`, a member that fetches had it to answer and
/// no bar came (an untraded OTC stock's 5m), so it is no failure of the store.
fn unheld_reason(spans: usize, asked: bool) -> String {
    if asked {
        format!("no linked provider has bars for {spans} span(s) of this read")
    } else {
        format!("the store does not hold {spans} span(s) of this read and nothing may fetch them")
    }
}

/// The basis an equity bars read asking none and pinning no provider is on
/// ([`source::unasked_basis`] off `plane`'s order), so the store's series
/// and gaps are read on the one the walk answers, a store-only tail's too
/// ([`super::read::held_bars_at`]); `None` for any other read, one nothing
/// linked serves, and one mixing classes, whose equities the walk's own
/// choice serves.
pub(super) fn unasked_basis<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
) -> Option<Adjustment> {
    let equities = (g.symbols.iter()).all(|item| item.class() == Some(InstrumentClass::Equity));
    if g.product != DataProduct::Bars
        || g.adjustment.is_some()
        || policy.provider.is_some()
        || !equities
    {
        return None;
    }
    let ranked = plane
        .source(g, source::span(g), InstrumentClass::Equity, policy)
        .ok()?;
    Some(source::unasked_basis(&ranked))
}

/// `symbol`'s bars gap as `fetch` buys it: the base interval of `timeframe`,
/// on `adjustment`, in `g`'s session.
fn gap(
    g: &Get,
    symbol: &Subject,
    provider: ProviderId,
    adjustment: Adjustment,
    (from, to): (i64, i64),
) -> Gap {
    Gap {
        product: DataProduct::Bars,
        provider,
        symbol: symbol.clone(),
        timeframe: g
            .timeframe
            .map(|tf| Interval::of_item(tf, symbol).timeframe()),
        from,
        to,
        adjustment: Some(adjustment),
        session: super::read::session_of(g, symbol),
    }
}

/// What `provider`'s series of `symbol` lacks of the read, else the span its
/// refusal named.
fn provider_gaps(
    store: &Store,
    g: &Get,
    symbol: &Subject,
    provider: ProviderId,
    timeframe: taji_types::Timeframe,
    to: i64,
    refused: (i64, i64),
) -> Vec<Gap> {
    let basis = source::bars_basis(g.adjustment, symbol.class(), Some(provider));
    let held = store
        .find(
            &symbol.key(),
            Interval::of_item(timeframe, symbol),
            basis,
            Some(provider),
            super::read::session_of(g, symbol),
        )
        .map(|p| p.held().to_vec())
        .unwrap_or_default();
    let mut lacking = pieces(&held, from(g), to, 0, i64::MAX);
    if lacking.is_empty() {
        lacking = vec![refused];
    }
    lacking
        .into_iter()
        .map(|span| gap(g, symbol, provider, basis, span))
        .collect()
}

fn provider_of(p: &Provenance) -> Option<ProviderId> {
    match &p.origin {
        Origin::Provider { provider, .. } => Some(*provider),
        Origin::Custom(_) => None,
    }
}

/// The provider a gap of `class` would be bought from, and `None` where it is
/// linked: [`Hub::source`]'s first, else, with none linked that serves it, the
/// source rule's first were every provider not linked here linked, with why
/// each linked one that reads the class's product passed the gap over, one
/// `"<p>: <why>"` each (none with none linked).
fn first_source<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    class: InstrumentClass,
    policy: &Policy,
) -> Result<(ProviderId, Option<Vec<String>>), ReadError> {
    let span = source::span(g);
    let linked = plane.source(g, span, class, policy);
    if let Some(first) = linked.as_ref().ok().and_then(|order| order.first()) {
        return Ok((*first, None));
    }
    let passed = match &linked {
        Err(ReadError::NotServed { skipped, .. }) => skipped
            .iter()
            .filter(|s| {
                products::reads(s.provider)
                    .iter()
                    .any(|&(c, product, _)| (c, product) == (class, g.product))
            })
            .map(|s| source::said(s.provider, &s.reason))
            .collect(),
        _ => Vec::new(),
    };
    let held = plane.linked();
    let unlinked = source::Held {
        ties: plane.hub().map_or(&Ties::NONE, |hub| hub.ties),
        ..source::Held::linked(
            (super::capped().into_iter())
                .map(|(p, _)| p)
                .filter(|p| !held.contains(p))
                .collect(),
        )
    };
    match source::order(g, span, class, policy, &unlinked)
        .ok()
        .and_then(|order| order.first().copied())
    {
        Some(first) => Ok((first, Some(passed))),
        None => Err(linked
            .err()
            .unwrap_or_else(|| source::unlinked(g.product, Some(class)))),
    }
}

/// The provider a bars gap `span` is fetched from, and `None` where it is
/// linked, else why the linked ones passed it over:
/// `held`, the provider of the series it extends, where `fetch`'s rule
/// ([`HistoryPlane::source`] pinned to it) takes the span, else
/// [`first_source`].
fn gap_source<P: HistoryPlane + ?Sized>(
    plane: &P,
    span: &Get,
    class: InstrumentClass,
    policy: &Policy,
    held: Option<ProviderId>,
) -> Result<(ProviderId, Option<Vec<String>>), ReadError> {
    if let Some(held) = held {
        let pinned = Policy {
            provider: Some(held),
            ..*policy
        };
        if plane
            .source(span, source::span(span), class, &pinned)
            .is_ok()
        {
            return Ok((held, None));
        }
    }
    first_source(plane, span, class, policy)
}

fn not_served(e: &ReadError) -> bool {
    matches!(e, ReadError::NotServed { .. })
}

/// `provider` noted unlinked once, with every distinct why the linked ones
/// passed its gaps over, where `passed` says it is not linked.
fn note_unlinked(
    unlinked: &mut Vec<(ProviderId, Vec<String>)>,
    provider: ProviderId,
    passed: Option<Vec<String>>,
) {
    let Some(passed) = passed else { return };
    let at = unlinked
        .iter()
        .position(|(p, _)| *p == provider)
        .unwrap_or_else(|| {
            unlinked.push((provider, Vec::new()));
            unlinked.len() - 1
        });
    let whys = &mut unlinked[at].1;
    for why in passed {
        if !whys.contains(&why) {
            whys.push(why);
        }
    }
}

/// `miss` with no quote where a gap's provider is `unlinked`: nothing prices
/// it, and its reason says why each linked provider passed it over, then, for each in `off` (linked, its data switched off),
/// where to turn it on, and names the rest to link.
fn unpriced_if(mut miss: Miss, unlinked: &[(ProviderId, Vec<String>)], off: &[ProviderId]) -> Miss {
    if !unlinked.is_empty() {
        miss.quote_usd = None;
        let (switched, names): (Vec<ProviderId>, Vec<ProviderId>) = unlinked
            .iter()
            .map(|(p, _)| *p)
            .partition(|p| off.contains(p));
        let mut said: Vec<String> = Vec::new();
        for why in unlinked.iter().flat_map(|(_, whys)| whys) {
            if !said.contains(why) {
                said.push(why.clone());
            }
        }
        said.extend(switched.into_iter().map(source::off_words));
        if !names.is_empty() {
            let (serve, are, it) = if names.len() == 1 {
                ("serves", "is", "it")
            } else {
                ("serve", "are", "them")
            };
            let names: Vec<&str> = names.iter().map(|p| p.wire()).collect();
            said.push(format!(
                "{} {serve} this read and {are} not linked: taji link {it}",
                names.join(" and ")
            ));
        }
        miss.reason
            .get_or_insert_with(|| format!("{}, then fetch the span", said.join("; ")));
    }
    miss
}

/// `ask` for `symbol` alone, an equity's bars on `basis` unless one is asked.
fn one(ask: &Get, symbol: &Subject, basis: Option<Adjustment>) -> Get {
    let mut one = Get {
        symbols: vec![symbol.clone()],
        ..ask.clone()
    };
    if let Some(basis) = basis
        && symbol.class() == Some(InstrumentClass::Equity)
    {
        one.adjustment.get_or_insert(basis);
    }
    one
}

/// `gaps` with what buying them costs: each priced by the read's `dry_run`
/// under its provider, an equity's bars on `basis`; `None` where any is not
/// priced, and unasked where `quote` is [`Quote::Unpriced`].
async fn miss<P: HistoryPlane + ?Sized>(
    plane: &P,
    ask: &Get,
    basis: Option<Adjustment>,
    gaps: Vec<Gap>,
    (reason, quote): (Option<String>, Quote),
) -> Miss {
    if quote == Quote::Unpriced {
        return Miss {
            gaps,
            quote_usd: None,
            reason,
        };
    }
    let mut quotes = Vec::new();
    for gap in &gaps {
        let quoted = async {
            let priced = Get {
                from: Some(gap.from),
                to: gap.to,
                at: Some(taji_types::clock::now().as_second()),
                ..one(ask, &gap.symbol, basis)
            };
            let policy = Policy {
                provider: Some(gap.provider),
                dry_run: true,
                buy: true,
                ..Policy::default()
            };
            let answer = plane.fetch(&priced, &policy, &Paid::default()).await.ok()?;
            answer
                .parts
                .iter()
                .map(|part| part.cost_usd)
                .sum::<Option<Decimal>>()
                .filter(|_| answer.missing.is_empty() && !answer.parts.is_empty())
        };
        quotes.push(quoted.await);
    }
    let quote_usd = quotes.into_iter().sum::<Option<Decimal>>();
    Miss {
        gaps,
        quote_usd,
        reason,
    }
}

/// Each bars part's rows not yet knowable at `cut` dropped, its
/// `through_utc` the first one dropped.
fn cut_bars(mut answer: Answer, cut: Option<i64>) -> Answer {
    let Some(cut) = cut else {
        return answer;
    };
    for part in &mut answer.parts {
        let Rows::Batch(batch) = &mut part.rows else {
            continue;
        };
        let knowable = taji_brokerage::read::knowable(batch);
        let Some(first) = knowable.iter().position(|&k| k > cut) else {
            continue;
        };
        part.through_utc = batch
            .column_by_name("start_dt")
            .and_then(|c| c.as_any().downcast_ref::<TimestampMicrosecondArray>())
            .map(|start| start.value(first).div_euclid(1_000_000));
        let keep = BooleanArray::from(knowable.iter().map(|&k| k <= cut).collect::<Vec<_>>());
        *batch = arrow::compute::filter_record_batch(batch, &keep).expect("a mask of its rows");
        part.count = batch.num_rows();
    }
    answer
}

/// `g`'s chains from `from` to `to`; now where `from` is `None`.
fn chain_ask(g: &Get, from: Option<i64>, to: i64) -> Get {
    Get {
        class: g.class,
        words: g.words.clone(),
        from,
        ..Get::new(DataProduct::Chains, g.symbols.clone(), to)
    }
}

async fn chains<P: HistoryPlane + ?Sized>(
    plane: &P,
    store: &Store,
    g: &Get,
    policy: &Policy,
    (to, to_now): (i64, bool),
    (cut, quote): (Option<i64>, Quote),
) -> Result<Result<Answer, Miss>, ReadError> {
    let now = g.at.is_none() && g.from == Some(g.to);
    if now && !policy.store_only {
        return chain_now(plane, g, policy).await;
    }
    let ask = chain_ask(g, Some(from(g)), to);
    let keep = super::options::keep_of(&g.words)?;
    let mut answer = Answer {
        product: DataProduct::Chains,
        parts: Vec::new(),
        missing: Vec::new(),
    };
    let (mut gaps, mut unlinked) = (Vec::new(), Vec::new());
    for symbol in &g.symbols {
        let underlying = taji_brokerage::chain::bare_underlying(&symbol.key());
        let class = super::read::classed(g, symbol)?;
        let pinned = policy
            .provider
            .and_then(|provider| store::find_id(&store.root, &store::chain_id(symbol, provider)));
        let mut days = Vec::new();
        let mut lacking = Vec::new();
        let calendar = SessionCalendar::of_item(symbol);
        let spans = et_days(from(g), to);
        for &(date, span) in &spans {
            let held = match policy.provider {
                Some(_) => pinned.clone().filter(|p| holds(p, span)),
                None => store::chain_day(&store.root, symbol, &date.to_string()),
            };
            match held {
                Some(p) => days.push((date, p)),
                None if calendar.is_none_or(|c| c.is_session_day(date)) => lacking.push(span),
                None => {}
            }
        }
        // A store-alone read through now over shut days alone, holding none
        // of them, lacks today's: a chain read now would hold one, and an
        // empty answer would leave a polled stream of it yielding nothing.
        if policy.store_only
            && to_now
            && days.is_empty()
            && lacking.is_empty()
            && let Some(&(_, today)) = spans.last()
        {
            lacking.push(today);
        }
        if !lacking.is_empty() {
            // A held chain now no linked provider serves refuses as the chain now does.
            if now {
                let chain = chain_ask(g, None, g.to);
                plane.source(&chain, source::span(&chain), class, policy)?;
            }
            let held = pinned
                .as_ref()
                .or(days.first().map(|(_, p)| p))
                .and_then(provider_of);
            let (provider, passed) =
                gap_source(plane, &one(&ask, symbol, None), class, policy, held)?;
            note_unlinked(&mut unlinked, provider, passed);
            gaps.extend(lacking.into_iter().map(|(from, to)| Gap {
                product: DataProduct::Chains,
                provider,
                symbol: symbol.clone(),
                timeframe: None,
                from,
                to,
                adjustment: None,
                session: EquitySession::Regular,
            }));
            continue;
        }
        let mut rows = 0;
        'days: for (date, p) in days {
            // A bound clamped to now (an instant to come) is all of now's
            // second: a snapshot taken inside it is held as of now.
            let us = |bound: i64, asked: i64| {
                bound * 1_000_000 + if asked > bound { 999_999 } else { 0 }
            };
            let (from_us, to_us) = (from(g).saturating_mul(1_000_000), us(to, g.to));
            let cut_us = cut.zip(g.at).map_or(i64::MAX, |(cut, at)| us(cut, at));
            let held = match store::read_chain(
                &store.root,
                &p.id,
                &date.to_string(),
                from_us,
                to_us,
                cut_us,
            ) {
                Ok(held) => held,
                // An unfit held row refuses its symbol, as a bar does.
                Err(e) => {
                    answer
                        .parts
                        .retain(|part| part.symbol.as_ref() != Some(symbol));
                    answer.missing.push(Missing {
                        product: DataProduct::Chains,
                        symbol: symbol.clone(),
                        timeframe: None,
                        error: super::unreadable(&p, policy.provider, &e),
                    });
                    break 'days;
                }
            };
            let feeds = store::read_chain_feeds(&store.root, &p.id, &date.to_string())
                .unwrap_or_else(|why| {
                    log::warn!("hub: {}'s feeds on {date} unread ({why})", p.id);
                    HashMap::new()
                });
            let mut listed: Vec<StampedRow> = products::chain_input(g, held)
                .map_err(|e| ReadError::BadAsk {
                    reason: e.to_string(),
                })?
                .into_iter()
                .filter(|r| r.2.listed)
                .collect();
            listed.sort_by_key(|r| r.0);
            for snapshot in listed.chunk_by(|a, b| a.0 == b.0) {
                // The next page starts at the second after this one's, so a
                // page never ends inside a second.
                let second = |us: i64| us.div_euclid(1_000_000);
                let same_second = answer.parts.last().and_then(|part| part.through_utc)
                    == Some(second(snapshot[0].0) + 1);
                if g.limit.is_some_and(|limit| rows >= limit) && !same_second {
                    if let Some(last) = answer.parts.last_mut() {
                        last.clamped = true;
                    }
                    break 'days;
                }
                rows += snapshot.len();
                let feed = feeds.get(&snapshot[0].0).cloned();
                match snapshot_part(symbol, &underlying, class, &p, date, snapshot, feed, &keep) {
                    Ok(part) => answer.parts.push(part),
                    // An unfit held row refuses its symbol, as a bar does.
                    Err(error) => {
                        answer
                            .parts
                            .retain(|part| part.symbol.as_ref() != Some(symbol));
                        answer.missing.push(Missing {
                            product: DataProduct::Chains,
                            symbol: symbol.clone(),
                            timeframe: None,
                            error,
                        });
                        break 'days;
                    }
                }
            }
        }
    }
    let failed = |s: &Subject| {
        answer.missing.iter().any(|m| m.symbol == *s) || gaps.iter().any(|gap| gap.symbol == *s)
    };
    if gaps.is_empty() {
        Ok(Ok(answer))
    } else if let Some(unfit) = answer.missing.first()
        && g.symbols.iter().all(failed)
    {
        // Every symbol failed: an unfit held row refuses over the gaps' miss.
        Err(unfit.error.clone())
    } else {
        Ok(Err(unpriced_if(
            miss(plane, &ask, None, gaps, (None, quote)).await,
            &unlinked,
            &plane.off(),
        )))
    }
}

/// Whether `p` holds the whole of `span`.
fn holds(p: &Provenance, (from, to): (i64, i64)) -> bool {
    p.held()
        .iter()
        .any(|&(start, end)| start <= from && to <= end)
}

/// One held snapshot as a chain part, `through_utc` past its second, its held `feed`.
///
/// # Errors
/// A row no chain column carries.
#[allow(clippy::too_many_arguments)]
fn snapshot_part(
    symbol: &Subject,
    underlying: &str,
    class: InstrumentClass,
    p: &Provenance,
    date: jiff::civil::Date,
    snapshot: &[StampedRow],
    feed: Option<String>,
    keep: &ChainKeep,
) -> Result<Part, ReadError> {
    let mut rows: Vec<ChainRow> = snapshot.iter().map(|r| r.2.row.clone()).collect();
    rows.sort_by(|a, b| {
        (a.expiry, &a.root, a.strike, a.right).cmp(&(b.expiry, &b.root, b.strike, b.right))
    });
    let provider = provider_of(p);

    let meta = ChainMeta {
        underlying: underlying.to_string(),
        provider,
        snapshot_dt: snapshot[0].0,
        spot: snapshot[0].2.spot,
        expiries: Chain::expiries_of(&rows, date),
        feed,
    };
    let batch = super::options::batch(meta, rows, keep)?;
    Ok(Part {
        tried: Vec::new(),
        symbol: Some(symbol.clone()),
        class: Some(class),
        provider,
        source: Source::Store,
        fetched_at_utc: Some(p.fetched_at_utc),
        through_utc: Some(snapshot[0].0.div_euclid(1_000_000) + 1),
        count: batch.num_rows(),
        clamped: false,
        rows: Rows::Batch(batch),
        error: None,
        cost_usd: None,
        segments: Vec::new(),
    })
}

/// The chain now, as `get/chains` reads it; a `fetch_first` its miss.
async fn chain_now<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
) -> Result<Result<Answer, Miss>, ReadError> {
    let ask = Get {
        at: Some(taji_types::clock::now().as_second()),
        ..chain_ask(g, None, g.to)
    };
    let refused = |symbol: Subject, provider, from, to| Gap {
        product: DataProduct::Chains,
        provider,
        symbol,
        timeframe: None,
        from,
        to,
        adjustment: None,
        session: EquitySession::Regular,
    };
    let (gaps, reason): (Vec<Gap>, String) = match plane.fetch(&ask, policy, &Paid::default()).await
    {
        Err(ReadError::FetchFirst {
            provider,
            from: from_utc,
            to: to_utc,
            reason,
            ..
        }) => (
            g.symbols
                .iter()
                .map(|s| refused(s.clone(), provider, from_utc, to_utc))
                .collect(),
            reason,
        ),
        Err(e) => return Err(e),
        Ok(answer) => match fetch_firsts(&answer.missing) {
            Some((symbols, reason)) => (
                symbols
                    .iter()
                    .map(|(s, provider, (from, to))| refused(s.clone(), *provider, *from, *to))
                    .collect(),
                reason,
            ),
            None => return Ok(Ok(answer)),
        },
    };
    Ok(Err(miss(
        plane,
        &ask,
        None,
        gaps,
        (Some(reason), Quote::Priced),
    )
    .await))
}

/// A symbol refused as `fetch_first`, with its provider and span.
type FetchFirst = (Subject, ProviderId, (i64, i64));

/// Each symbol `missing` refuses as `fetch_first`, with its provider and span,
/// and the first refusal's reason; `None` where none is.
fn fetch_firsts(missing: &[Missing]) -> Option<(Vec<FetchFirst>, String)> {
    let mut reason = None;
    let refused = missing
        .iter()
        .filter_map(|m| match &m.error {
            ReadError::FetchFirst {
                provider,
                from,
                to,
                reason: why,
                ..
            } => {
                reason.get_or_insert_with(|| why.clone());
                Some((m.symbol.clone(), *provider, (*from, *to)))
            }
            _ => None,
        })
        .collect();
    Some((refused, reason?))
}

/// Each New York date from `from`'s to `to`'s, with its UTC bounds.
pub fn et_days(from: i64, to: i64) -> Vec<(jiff::civil::Date, (i64, i64))> {
    let Ok(tz) = jiff::tz::TimeZone::get("America/New_York") else {
        return Vec::new();
    };
    let date = |at: i64| {
        jiff::Timestamp::from_second(at)
            .ok()
            .map(|t| t.to_zoned_datetime(tz.clone()).date())
    };
    let start = |d: jiff::civil::Date| {
        d.to_zoned_datetime(tz.clone())
            .ok()
            .map(|z| z.timestamp().as_second())
    };
    let (Some(mut day), Some(last)) = (date(from), date(to)) else {
        return Vec::new();
    };
    let mut days = Vec::new();
    while day <= last {
        let Ok(next) = day.tomorrow() else { break };
        if let (Some(a), Some(b)) = (start(day), start(next)) {
            days.push((day, (a, b)));
        }
        day = next;
    }
    days
}

/// A chain row's book time: its `ts` where its provider's is the vendor's
/// ([`super::plugin::Facts::stamps_book`]), else of unknown age (stamped on
/// receipt, or when a snapshot answered); a spread's leg then falls back to
/// its real-time last print ([`crate::hub::net_book_ts`]).
pub(super) fn book_ts(provider: Option<ProviderId>, row: &ChainRow) -> Option<jiff::Timestamp> {
    super::plugin::facts(provider?)
        .is_some_and(|facts| facts.stamps_book)
        .then_some(row.ts)
        .flatten()
}

/// A quote part's row: a quote batch's first, an option's its chain
/// batch's first row, `delayed` off its feed and `book_ts` its
/// [`book_ts`]; `None` where it states no price.
#[must_use]
pub fn quote_row(part: &Part) -> Option<QuoteRow> {
    let batch = part.rows.batch()?;
    let row = match QuoteRow::of(batch, 0) {
        Some(row) => row,
        None => {
            let r = chain_rows(&batch.slice(0, batch.num_rows().min(1)))
                .ok()?
                .into_iter()
                .next();
            QuoteRow {
                delayed: meta::of(batch, meta::FEED).map(super::plugin::delayed_feed),
                ts: r
                    .as_ref()
                    .and_then(|r| r.ts)
                    .map_or(0, jiff::Timestamp::as_microsecond),
                ts_init: part.fetched_at_utc?.saturating_mul(1_000_000_000),
                provider: part.provider,
                bid: r.as_ref().and_then(|r| r.bid),
                ask: r.as_ref().and_then(|r| r.ask),
                last: r.as_ref().and_then(|r| r.last),
                book_ts: r
                    .as_ref()
                    .and_then(|r| book_ts(part.provider, r))
                    .map(jiff::Timestamp::as_microsecond),
                ..QuoteRow::default()
            }
        }
    };
    row.priced().then_some(row)
}

/// A quote answer's rows: each of a part's quote rows (one now, priced; a
/// span's every tick), an option's off its chain row, each named by its
/// item's key.
fn quote_rows(answer: &Answer) -> RecordBatch {
    let rows: Vec<QuoteRow> = answer
        .parts
        .iter()
        .flat_map(|part| {
            let symbol = part.symbol.as_ref().map(Subject::key).unwrap_or_default();
            let rows: Vec<QuoteRow> = match part.rows.batch() {
                Some(batch)
                    if batch.schema().fields()
                        == taji_brokerage::read::quotes_schema().fields() =>
                {
                    (0..batch.num_rows())
                        .filter_map(|i| QuoteRow::of(batch, i))
                        .collect()
                }
                _ => quote_row(part).into_iter().collect(),
            };
            rows.into_iter().map(move |row| QuoteRow {
                symbol: symbol.clone(),
                ..row
            })
        })
        .collect();
    quotes_batch(&rows)
}

/// `answer`'s rows in `product`'s schema: bars, chains, the reference and
/// tick products and a `trades` span its parts' batches (a `trades` tape's on
/// its own schema), quotes now a row a part, a `quotes` span its rows.
///
/// # Panics
/// Never: the columns are the schema's.
#[must_use]
pub fn batch(product: DataProduct, answer: &Answer) -> RecordBatch {
    let utc = |v: Vec<i64>| -> ArrayRef {
        Arc::new(TimestampMicrosecondArray::from(v).with_timezone("UTC"))
    };
    let floats = |v: Vec<f64>| -> ArrayRef { Arc::new(Float64Array::from(v)) };
    if product == DataProduct::Quotes {
        return quote_rows(answer);
    }
    if product == DataProduct::Series {
        let (mut names, mut known, mut at, mut keys, mut cells) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for part in &answer.parts {
            let Rows::Series {
                columns,
                t,
                knowable_utc,
                values,
            } = &part.rows
            else {
                continue;
            };
            let name = part.symbol.as_ref().map(Subject::key).unwrap_or_default();
            for (i, (&ts, &k)) in t.iter().zip(knowable_utc).enumerate() {
                for (column, value) in columns.iter().zip(values) {
                    names.push(name.clone());
                    known.push(k * 1_000_000);
                    at.push(ts * 1_000_000);
                    keys.push(column.as_str());
                    cells.push(value[i]);
                }
            }
        }
        let columns: Vec<ArrayRef> = vec![
            Arc::new(StringArray::from(names)),
            utc(known),
            utc(at),
            Arc::new(StringArray::from(keys)),
            floats(cells),
        ];
        return RecordBatch::try_new(series_schema(), columns)
            .expect("the series schema's columns");
    }
    let batches: Vec<&RecordBatch> = answer.parts.iter().filter_map(|p| p.rows.batch()).collect();
    let tape = taji_brokerage::read::trades_tape_schema();
    let schema = match batches.first() {
        Some(first) if first.schema().fields() == tape.fields() => tape,
        _ => schema(product).unwrap_or_else(bars_schema),
    };
    arrow::compute::concat_batches(&schema, batches).expect("batches of the product's schema")
}

/// The schema [`batch`] builds `product`'s answer in; `None` for an
/// unregistered product.
#[must_use]
pub fn schema(product: DataProduct) -> Option<SchemaRef> {
    match product {
        DataProduct::Bars => Some(bars_schema()),
        DataProduct::Chains => Some(chains_schema()),
        DataProduct::Quotes => Some(quotes_schema()),
        DataProduct::Series => Some(series_schema()),
        product => super::reference::schema(product),
    }
}

/// Every held series under `root` of `product` (both where `None`) over
/// `symbols` (all where empty): a bars series' `held`, a chain's one span a
/// New York day it holds, each named by its item (a chain is stored under its
/// underlying's, a bars series under its class and key). A registered
/// dataset is no product's.
#[must_use]
pub fn held_spans(root: &Path, product: Option<DataProduct>, symbols: &[Subject]) -> Vec<HeldSpan> {
    (held_datasets(root, product, symbols).into_iter())
        .map(|(held, _)| held)
        .collect()
}

/// [`held_spans`], each beside the id of the dataset the store holds it as.
#[must_use]
pub fn held_datasets(
    root: &Path,
    product: Option<DataProduct>,
    symbols: &[Subject],
) -> Vec<(HeldSpan, String)> {
    let wanted = |p: DataProduct| product.is_none_or(|asked| asked == p);
    let mut out = Vec::new();
    for (kind, word) in [(DataProduct::Bars, "bars"), (DataProduct::Chains, "chains")] {
        if !wanted(kind) {
            continue;
        }
        for p in store::list_product(root, word) {
            let Origin::Provider {
                request, provider, ..
            } = &p.origin
            else {
                continue;
            };
            let chain = kind == DataProduct::Chains;
            let Some(item) = Some(request.item.clone())
                .filter(|item| symbols.is_empty() || symbols.contains(item))
            else {
                continue;
            };
            let span = |from, to, session| SessionSpan { from, to, session };
            let spans = if chain {
                p.held()
                    .iter()
                    .flat_map(|&(from, to)| et_days(from, to - 1))
                    .map(|(_, (from, to))| span(from, to, None))
                    .collect()
            } else if p.sessions().is_empty() {
                p.held()
                    .iter()
                    .map(|&(from, to)| span(from, to, None))
                    .collect()
            } else {
                p.sessions()
                    .iter()
                    .map(|&(session, from, to)| span(from, to, Some(session)))
                    .collect()
            };
            let held = HeldSpan {
                product: kind,
                provider: *provider,
                symbol: item,
                timeframe: (!chain).then(|| request.interval.timeframe()),
                adjustment: request.adjustment,
                spans,
                rows: p.rows,
            };
            out.push((held, p.id));
        }
    }
    out
}

/// A read with no hub behind it.
pub(super) fn unlinked(g: &Get) -> ReadError {
    source::unlinked(g.product, super::read::class_of(g))
}

/// One page of a read: its answer, and the cursor to the next where a part
/// was clamped.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub answer: Answer,
    pub cursor: Option<String>,
}

/// Where the page after a clamped part starts: its symbol (`None`, a part
/// keyed by none: the market's news), the provider it is pinned to, the
/// `from` it starts at, whether the store answered its bars, so every
/// later page reads there, and the basis its bars state, so a read asking
/// none stays on its first page's. A composed part (one with segments) is neither
/// pinned nor stored: its next page is read on the first's policy, so it may
/// fetch the windows of the joins it checks from its `from` on.
pub(super) type Resume = (
    Option<Subject>,
    Option<ProviderId>,
    i64,
    bool,
    Option<Adjustment>,
);

/// Where the page after `part` of `g` starts; `None` where `part` was not
/// clamped.
pub(super) fn resume(g: &Get, part: &Part) -> Option<Resume> {
    if !part.clamped {
        return None;
    }
    Some((
        part.symbol.clone(),
        part.pin(),
        part.through_utc?,
        g.product == DataProduct::Bars && part.source == Source::Store && part.segments.is_empty(),
        (part.rows.batch())
            .and_then(|batch| meta::of(batch, meta::ADJUSTMENT))
            .and_then(taji_brokerage::adjustment_of_word),
    ))
}

/// The read of the page a [`Resume`] names, after the first page of `get`
/// on `policy`.
pub(super) fn resumed(
    get: &Get,
    policy: &Policy,
    (asked, provider, from, stored, basis): Resume,
) -> (Get, Policy) {
    let get = &Get {
        adjustment: get.adjustment.or(basis),
        ..get.clone()
    };
    let (g, pinned) = match &asked {
        Some(asked) => on_provider(get, policy, asked, provider),
        None => (
            get.clone(),
            Policy {
                provider: provider.or(policy.provider),
                ..*policy
            },
        ),
    };
    let g = Get {
        from: Some(from),
        ..g
    };
    // A chain page whose `from` reached `to` is the held snapshot at `to`,
    // not the chain now ([`chains`]). A bars page checks the join at its
    // `from`, the instant the page before stopped short of.
    let held = Policy {
        store_only: policy.store_only
            || stored
            || (g.product == DataProduct::Chains && g.from == Some(g.to)),
        joins: (g.product == DataProduct::Bars).then_some((from, get.to.saturating_sub(1))),
        ..pinned
    };
    (g, held)
}

struct Cursor {
    get: Get,
    policy: Policy,
    /// Each clamped part's next page.
    next: Vec<Resume>,
    /// The first page's clock, every later page's: no page answers a row
    /// knowable after it.
    now: i64,
    touched: Instant,
}

static CURSOR_MAP: LazyLock<Mutex<HashMap<String, Cursor>>> = LazyLock::new(Mutex::default);

/// `g`'s first page off `plane` at `now`.
///
/// # Errors
/// [`HistoryPlane::get`]'s.
pub async fn page(
    plane: &dyn HistoryPlane,
    g: &Get,
    policy: &Policy,
    now: i64,
) -> Result<Result<Page, Miss>, ReadError> {
    Ok(plane
        .get(g, policy, now)
        .await?
        .map(|answer| paged(g, policy, answer, now)))
}

/// The page after cursor `id`'s at its first page's `now`, `None` where it
/// is unknown or idle past [`CURSOR_IDLE`]. A cursor answers one page, then
/// is gone; its page mints the next, and a refusal or miss leaves it to ask
/// again.
pub async fn next_page(
    plane: &dyn HistoryPlane,
    id: &str,
) -> Option<Result<Result<Page, Miss>, ReadError>> {
    let (get, policy, next, now) = {
        let mut held = super::lock(&CURSOR_MAP);
        if held.get(id)?.touched.elapsed() >= CURSOR_IDLE {
            held.remove(id);
            return None;
        }
        let cursor = &held[id];
        (
            cursor.get.clone(),
            cursor.policy,
            cursor.next.clone(),
            cursor.now,
        )
    };
    let mut answer = Answer {
        product: get.product,
        parts: Vec::new(),
        missing: Vec::new(),
    };
    for next in next {
        let (g, held) = resumed(&get, &policy, next);
        match plane.get(&g, &held, now).await {
            Err(e) => return Some(Err(e)),
            Ok(Err(miss)) => return Some(Ok(Err(miss))),
            Ok(Ok(page)) => {
                answer.parts.extend(page.parts);
                answer.missing.extend(page.missing);
            }
        }
    }
    super::lock(&CURSOR_MAP).remove(id)?;
    Some(Ok(Ok(paged(&get, &policy, answer, now))))
}

/// `answer` as `g`'s page at `now`, a cursor minted where a part is clamped.
pub fn paged(g: &Get, policy: &Policy, answer: Answer, now: i64) -> Page {
    let next: Vec<Resume> = (answer.parts.iter())
        .filter_map(|part| resume(g, part))
        .collect();
    let cursor = (!next.is_empty()).then(|| {
        let id = taji_types::ids::mint("cursor").simple().to_string();
        let mut held = super::lock(&CURSOR_MAP);
        held.retain(|_, c| c.touched.elapsed() < CURSOR_IDLE);
        while held.len() >= MAX_CURSORS {
            let Some(oldest) = held
                .iter()
                .min_by_key(|(_, c)| c.touched)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            held.remove(&oldest);
        }
        held.insert(
            id.clone(),
            Cursor {
                get: g.clone(),
                policy: *policy,
                next,
                now,
                touched: Instant::now(),
            },
        );
        id
    });
    Page { answer, cursor }
}

/// Cursor `id` idle past [`CURSOR_IDLE`]: a test's expiry. Tests only.
#[cfg(any(test, feature = "test-support"))]
pub fn age_cursor(id: &str) {
    if let Some(cursor) = super::lock(&CURSOR_MAP).get_mut(id) {
        cursor.touched = Instant::now()
            .checked_sub(CURSOR_IDLE)
            .unwrap_or(cursor.touched);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A held chain snapshot reads back the feed its provider served it on; one held with no
    /// feed reads none.
    #[test]
    fn a_held_chain_snapshot_keeps_its_feed() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = crate::hub::fake::store();
        let spy: Subject = "equity:SPY".parse().expect("an item");
        // 2024-01-02 15:00 and 15:01 UTC, one New York day.
        let (late, plain) = (1_704_207_600, 1_704_207_660);
        let held = |at: i64, feed: Option<&str>| {
            let mut row = ChainRow::listing("SPY", "SPY240119C00470000").expect("an OCC id");
            row.bid = Some(Decimal::ONE);
            row.ask = Some(Decimal::TWO);
            Chain {
                underlying: "SPY".into(),
                provider: taji_yahoo::provider(),
                spot: Some(Decimal::from(470)),
                ts: jiff::Timestamp::from_second(at).expect("an instant"),
                expiries: Vec::new(),
                rows: vec![row.with_mid()],
                warnings: Vec::new(),
                feed: feed.map(str::to_string),
            }
        };
        store
            .put_chain(&held(late, Some("delayed")), &spy)
            .expect("held");
        store.put_chain(&held(plain, None), &spy).expect("held");
        store.settled().expect("landed");
        let hub = crate::hub::fake::stored_hub(&rt, &store);
        let g = Get {
            from: Some(late),
            at: Some(plain),
            ..Get::new(DataProduct::Chains, vec![spy], plain)
        };
        let answer = rt
            .block_on(hub.get(&g, &Policy::default(), plain + 60))
            .expect("an answer")
            .expect("no miss");
        let feeds: Vec<Option<String>> = (answer.parts.iter())
            .map(|part| meta::of(part.rows.batch().expect("rows"), meta::FEED).map(str::to_string))
            .collect();
        assert_eq!(feeds, [Some("delayed".to_string()), None]);
    }

    /// `at` plays now: a `to` through `at`'s own second is no lookahead, one
    /// past it is.
    #[test]
    fn lookahead_refuses_a_to_past_ats_second() {
        let at = 1_000;
        let read = |to| Get {
            at: Some(at),
            ..Get::new(DataProduct::Trades, Vec::new(), to)
        };
        assert_eq!(lookahead(&read(open_end(at))), None);
        assert!(matches!(
            lookahead(&read(open_end(at) + 1)),
            Some(ReadError::Lookahead { .. })
        ));
    }

    /// The row a plugin stored before the instant, under the words asked, a word the ask
    /// omits at its default; a product of no words under none.
    #[tokio::test]
    async fn newest_before_reads_the_stored_row_before_the_instant() {
        use arrow::datatypes::{DataType, Field, Schema};
        let schema = || {
            Arc::new(Schema::new(vec![Field::new(
                "ts_utc",
                DataType::Int64,
                false,
            )]))
        };
        let lensed = DataProduct::register(
            "fold-own.bbo",
            "A toy feed",
            &[("lens".to_string(), "gamma".to_string())],
            schema(),
        )
        .expect("registered");
        let plain = DataProduct::register("fold-own.plain", "A toy feed", &[], schema())
            .expect("registered");
        let provider = ProviderId::register("fold-own").expect("a plugin id");
        let store = Store::temp();
        let hub = Hub::sourced(
            Vec::new(),
            Vec::new(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        let item: Subject = "index:$TOY".parse().expect("an index");
        let write = |product, lens: Option<&str>, at: &[i64]| {
            let words = (lens.into_iter())
                .map(|lens| ("lens".to_owned(), lens.to_owned()))
                .collect();
            let key = store::ProductKey::own(
                provider,
                product,
                InstrumentClass::Index,
                Some(item.key()),
                &words,
            );
            let rows: Vec<(i64, String)> = (at.iter())
                .map(|&t| (t, format!(r#"{{"ts_utc":{t}}}"#)))
                .collect();
            store
                .write(&key, &rows, (at[0], at[at.len() - 1] + 1), 400)
                .expect("written");
        };
        write(lensed, Some("gamma"), &[100, 200, 300]);
        write(lensed, Some("beta"), &[150]);
        write(plain, None, &[120]);
        store.settled().expect("settled");
        let ask = |product, lens: Option<&str>| Get {
            words: (lens.into_iter())
                .map(|lens| ("lens".to_owned(), lens.to_owned()))
                .collect(),
            ..Get::new(product, vec![item.clone()], 1_000)
        };
        let before = |g: &Get, at| hub.newest_before(g, &item, at);
        assert_eq!(before(&ask(lensed, None), 301), Some(300));
        assert_eq!(before(&ask(lensed, None), 300), Some(200));
        assert_eq!(before(&ask(lensed, None), 100), None);
        assert_eq!(before(&ask(lensed, Some("gamma")), 1_000), Some(300));
        assert_eq!(before(&ask(lensed, Some("beta")), 1_000), Some(150));
        assert_eq!(before(&ask(plain, None), 1_000), Some(120));
        let other: Subject = "index:$OTHER".parse().expect("an index");
        assert_eq!(hub.newest_before(&ask(lensed, None), &other, 1_000), None);
    }

    /// A second gap's different why for the same unlinked provider is kept
    /// beside the first's, each said once.
    #[test]
    fn an_unlinked_provider_keeps_each_distinct_why() {
        let mut unlinked = Vec::new();
        let (depth, other) = ("schwab: serves 1-minute bars for 48 days", "ibkr: other");
        note_unlinked(
            &mut unlinked,
            taji_alpaca::provider(),
            Some(vec![depth.into()]),
        );
        note_unlinked(&mut unlinked, taji_alpaca::provider(), None);
        note_unlinked(
            &mut unlinked,
            taji_alpaca::provider(),
            Some(vec![other.into(), depth.into()]),
        );
        assert_eq!(
            unlinked,
            [(
                taji_alpaca::provider(),
                vec![depth.to_string(), other.to_string()]
            )]
        );
        let miss = Miss {
            gaps: Vec::new(),
            quote_usd: Some(Decimal::ONE),
            reason: None,
        };
        let miss = unpriced_if(miss, &unlinked, &[]);
        assert_eq!(miss.quote_usd, None);
        assert_eq!(
            miss.reason.as_deref(),
            Some(
                "schwab: serves 1-minute bars for 48 days; ibkr: other; alpaca serves this read and is not linked: taji link it, then fetch the span"
            )
        );
    }

    /// A provider linked but switched off is said off, never asked to be
    /// linked.
    #[test]
    fn an_off_provider_is_said_off_not_unlinked() {
        let miss = |unlinked: &[(ProviderId, Vec<String>)], off: &[ProviderId]| {
            let miss = Miss {
                gaps: Vec::new(),
                quote_usd: Some(Decimal::ONE),
                reason: None,
            };
            unpriced_if(miss, unlinked, off).reason
        };
        let alpaca = (taji_alpaca::provider(), Vec::new());
        assert_eq!(
            miss(std::slice::from_ref(&alpaca), &[taji_alpaca::provider()]).as_deref(),
            Some("alpaca data is off: turn it on in Connections, then fetch the span")
        );
        assert_eq!(
            miss(
                &[alpaca, (taji_massive::provider(), Vec::new())],
                &[taji_alpaca::provider()]
            )
            .as_deref(),
            Some(
                "alpaca data is off: turn it on in Connections; massive serves this read and is not linked: taji link it, then fetch the span"
            )
        );
    }

    /// A chain row is dated only off a provider known to date its book;
    /// every other, and none, leaves it of unknown age.
    #[test]
    fn only_a_provider_that_dates_its_book_dates_a_chain_row() {
        let mut row = ChainRow::listing("AAPL", "AAPL261016C00300000").expect("a contract");
        let at = jiff::Timestamp::from_second(1_800_000_000).expect("an instant");
        row.ts = Some(at);
        for provider in [
            taji_alpaca::provider(),
            taji_schwab::provider(),
            taji_massive::provider(),
            taji_databento::provider(),
            taji_robinhood::provider(),
        ] {
            assert_eq!(book_ts(Some(provider), &row), Some(at), "{provider:?}");
        }
        for provider in [
            taji_tradestation::provider(),
            taji_ibkr::provider(),
            taji_tradovate::provider(),
            ProviderId::SYNTHETIC,
        ] {
            assert_eq!(book_ts(Some(provider), &row), None, "{provider:?}");
        }
        assert_eq!(book_ts(None, &row), None);
    }

    /// An unpinned chain span is stitched per New York day off whoever holds
    /// each; pinned, a day only another provider holds is its gap.
    #[test]
    fn an_unpinned_chain_span_is_stitched_per_day() {
        use crate::hub::tests::{Block, hold_snapshot_of, store as temp_store};
        const OCT_8_1430: i64 = 1_791_469_800;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = temp_store();
        hold_snapshot_of(&store, taji_alpaca::provider(), OCT_8_1430 * 1_000_000);
        hold_snapshot_of(
            &store,
            taji_databento::provider(),
            (OCT_8_1430 + 86_400) * 1_000_000,
        );
        let hub = Hub::stored(Vec::new(), runtime.handle().clone(), store.clone());
        let g = |provider| Get {
            provider,
            from: Some(OCT_8_1430 - 10),
            ..Get::new(
                DataProduct::Chains,
                vec!["equity:SPY".parse().unwrap()],
                OCT_8_1430 + 86_400 + 60,
            )
        };
        let held = |provider| Policy {
            store_only: true,
            provider,
            ..Policy::default()
        };
        let now = OCT_8_1430 + 7 * 86_400;
        let stitched = hub
            .get(&g(None), &held(None), now)
            .block()
            .expect("an answer")
            .expect("both days held");
        let providers: Vec<_> = stitched.parts.iter().map(|p| p.provider).collect();
        assert_eq!(
            providers,
            [
                Some(taji_alpaca::provider()),
                Some(taji_databento::provider())
            ]
        );
        let alpaca = Some(taji_alpaca::provider());
        let miss = hub
            .get(&g(alpaca), &held(alpaca), now)
            .block()
            .expect("an answer")
            .expect_err("Oct 9 is Alpaca's gap");
        let oct_9 = store::layout::ny_day(jiff::civil::date(2026, 10, 9)).expect("a day");
        let spans: Vec<(i64, i64)> = miss.gaps.iter().map(|gap| (gap.from, gap.to)).collect();
        assert_eq!(spans, [oct_9], "{miss:?}");
    }

    /// A chain span over a weekend lacks no day the market is shut: Friday's
    /// and Monday's snapshots answer it whole.
    #[test]
    fn a_chain_span_over_a_weekend_lacks_no_shut_day() {
        use crate::hub::tests::{Block, hold_snapshot_of, store as temp_store};
        const OCT_9_1430: i64 = 1_791_556_200;
        const MONDAY: i64 = OCT_9_1430 + 3 * 86_400;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = temp_store();
        for at in [OCT_9_1430, MONDAY] {
            hold_snapshot_of(&store, taji_alpaca::provider(), at * 1_000_000);
        }
        let hub = Hub::stored(Vec::new(), runtime.handle().clone(), store.clone());
        let g = Get {
            from: Some(OCT_9_1430 - 10),
            ..Get::new(
                DataProduct::Chains,
                vec!["equity:SPY".parse().unwrap()],
                MONDAY + 60,
            )
        };
        let held = Policy {
            store_only: true,
            ..Policy::default()
        };
        let answer = hub
            .get(&g, &held, MONDAY + 7 * 86_400)
            .block()
            .expect("an answer")
            .expect("Saturday and Sunday are no gap");
        assert_eq!(answer.parts.len(), 2);
    }

    /// A store-alone chain read through now on a shut day, holding no
    /// chain, is a miss over today, not an empty answer a polled stream of it
    /// would yield nothing from for good; holding today's, it answers it.
    #[test]
    fn a_store_alone_chain_read_now_on_a_shut_day_holding_none_misses_today() {
        use crate::hub::tests::{Block, hold_snapshot_of, store as temp_store};
        // Saturday 2026-10-10, 14:30Z.
        const SATURDAY: i64 = 1_791_556_200 + 86_400;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = temp_store();
        let hub = Hub::stored(Vec::new(), runtime.handle().clone(), store.clone());
        let saturday = store::layout::ny_day(jiff::civil::date(2026, 10, 10)).expect("a day");
        let g = Get {
            from: Some(saturday.0),
            ..Get::new(
                DataProduct::Chains,
                vec!["equity:SPY".parse().unwrap()],
                open_end(SATURDAY),
            )
        };
        let held = Policy {
            store_only: true,
            ..Policy::default()
        };
        let miss = hub
            .get(&g, &held, SATURDAY)
            .block()
            .expect("an answer")
            .expect_err("Saturday holds no chain");
        let spans: Vec<(i64, i64)> = miss.gaps.iter().map(|gap| (gap.from, gap.to)).collect();
        assert_eq!(spans, [saturday], "{miss:?}");
        // A past span of shut days alone is no gap.
        let past = Get {
            from: Some(saturday.0),
            ..Get::new(DataProduct::Chains, g.symbols.clone(), saturday.1 - 1)
        };
        let answer = hub
            .get(&past, &held, SATURDAY + 7 * 86_400)
            .block()
            .expect("an answer")
            .expect("a shut day is no gap");
        assert!(answer.parts.is_empty());
        hold_snapshot_of(&store, taji_alpaca::provider(), (SATURDAY - 60) * 1_000_000);
        let answer = hub
            .get(&g, &held, SATURDAY)
            .block()
            .expect("an answer")
            .expect("today's held snapshot");
        assert_eq!(answer.parts.len(), 1);
    }

    /// An `at` to come reads a snapshot taken inside now's second; an `at` of
    /// now's own instant does not.
    #[test]
    fn an_at_to_come_reads_a_snapshot_taken_inside_nows_second() {
        use crate::hub::tests::{Block, hold_snapshot_of, store as temp_store};
        const OCT_8_1430: i64 = 1_791_469_800;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = temp_store();
        hold_snapshot_of(
            &store,
            taji_alpaca::provider(),
            OCT_8_1430 * 1_000_000 + 250_000,
        );
        let hub = Hub::stored(Vec::new(), runtime.handle().clone(), store.clone());
        let parts = |at: i64| {
            let g = Get {
                at: Some(at),
                from: Some(OCT_8_1430 - 60),
                ..Get::new(DataProduct::Chains, vec!["equity:SPY".parse().unwrap()], at)
            };
            hub.get(&g, &Policy::default(), OCT_8_1430)
                .block()
                .expect("an answer")
                .expect("the day held")
                .parts
                .len()
        };
        assert_eq!(parts(OCT_8_1430 + 1), 1);
        assert_eq!(parts(OCT_8_1430), 0);
    }

    /// 09:30 ET Monday 2026-09-14 and its regular session.
    const OPEN: i64 = 1_789_392_600;
    const SESSION: i64 = 390 * 60;
    const NONE: &[&str] = &[];

    type Fut<'a, T> = std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<T, taji_brokerage::BrokerageError>> + Send + 'a,
        >,
    >;

    /// A vendor's first session at one price for any symbol; `slow` symbols
    /// answer `delay` late, `silent` ones never.
    struct Tape {
        delay: Duration,
        slow: &'static [&'static str],
        silent: &'static [&'static str],
    }

    impl taji_brokerage::traits::HistoricalData for Tape {
        fn get_bars(
            &self,
            item: &Subject,
            _: taji_types::Timeframe,
            start: i64,
            end: i64,
        ) -> Fut<'_, Vec<taji_types::OHLCV>> {
            let name = item.key().to_string();
            let (slow, silent) = (self.slow.contains(&&*name), self.silent.contains(&&*name));
            let delay = self.delay;
            let bars = (OPEN..OPEN + SESSION)
                .step_by(60)
                .filter(|&t| (start..end).contains(&t))
                .map(|time| {
                    let px = Decimal::from(100);
                    taji_types::OHLCV {
                        time,
                        open: px,
                        high: px,
                        low: px,
                        close: px,
                        volume: Decimal::from(1_000),
                        ..Default::default()
                    }
                })
                .collect();
            Box::pin(async move {
                if silent {
                    std::future::pending::<()>().await;
                }
                if slow {
                    tokio::time::sleep(delay).await;
                }
                Ok(bars)
            })
        }
    }

    /// `symbols` read off a hub linking TradeStation as `ts` and Alpaca as
    /// `alpaca`, timed on the paused clock: each part's symbol, and how long.
    async fn timed(ts: Tape, alpaca: Tape, symbols: &[&str]) -> (Vec<String>, Duration) {
        let (_tmp, store) = crate::hub::tests::store();
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.seat(taji_tradestation::provider(), Arc::new(ts));
        hub.seat(taji_alpaca::provider(), Arc::new(alpaca));
        *crate::hub::lock(&hub.wanted) =
            vec![taji_tradestation::provider(), taji_alpaca::provider()];
        let g = Get {
            timeframe: Some(taji_types::Timeframe::OneMinute),
            from: Some(OPEN),
            ..Get::new(
                DataProduct::Bars,
                symbols
                    .iter()
                    .map(|s| format!("equity:{s}").parse().expect("an item"))
                    .collect(),
                OPEN + SESSION,
            )
        };
        let start = tokio::time::Instant::now();
        let answer = tokio::time::timeout(
            Duration::from_secs(60),
            hub.get(&g, &Policy::default(), taji_types::clock::now().as_second()),
        )
        .await
        .expect("an answer")
        .expect("a read")
        .expect("rows, no miss");
        let took = start.elapsed();
        let parts = (answer.parts.iter())
            .map(|part| {
                assert_eq!(part.count, 390, "{:?}", part.symbol);
                part.symbol.as_ref().expect("a symbol").key().to_string()
            })
            .collect();
        (parts, took)
    }

    /// Two symbols on a member answering 1 s late answer in 1 s, parts in the
    /// order asked.
    #[tokio::test(start_paused = true)]
    async fn composed_symbols_fill_at_once() {
        let ts = Tape {
            delay: Duration::from_secs(1),
            slow: &["MSFT", "AAPL"],
            silent: NONE,
        };
        let alpaca = Tape {
            delay: Duration::ZERO,
            slow: NONE,
            silent: NONE,
        };
        let (parts, took) = timed(ts, alpaca, &["MSFT", "AAPL"]).await;
        assert_eq!(parts, ["MSFT", "AAPL"]);
        assert_eq!(took, Duration::from_secs(1));
    }

    /// The first symbol's member silent: the second symbol's answer waits no
    /// longer than the 5 s hedge, which hands the first to Alpaca.
    #[tokio::test(start_paused = true)]
    async fn a_silent_symbol_holds_no_other_past_the_hedge() {
        let ts = Tape {
            delay: Duration::from_secs(1),
            slow: &["MSFT"],
            silent: &["AAPL"],
        };
        let alpaca = Tape {
            delay: Duration::ZERO,
            slow: NONE,
            silent: NONE,
        };
        let (parts, took) = timed(ts, alpaca, &["AAPL", "MSFT"]).await;
        assert_eq!(parts, ["AAPL", "MSFT"]);
        assert_eq!(took, Duration::from_secs(5));
    }

    /// Every provider asked and none with a bar is the instrument's, not the
    /// store's: `NQMLF` at 5m read "the store does not hold" on a red chart.
    #[test]
    fn a_span_no_provider_has_says_so() {
        let answered = super::unheld_reason(1, true);
        assert!(
            answered.contains("no linked provider has bars"),
            "{answered}"
        );
        assert!(!answered.contains("store"), "{answered}");
        assert!(super::unheld_reason(1, false).contains("the store does not hold"));
    }
}
