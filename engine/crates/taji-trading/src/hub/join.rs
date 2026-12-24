//! A product joined per row across providers (`docs/architecture/data.md` § Which provider
//! answers?). Rows are stored per provider, unchanged; the join is read time
//! only. The spine (the row set, dates, timing, EPS) is the unpinned read's
//! [`super::source`] walk; each field group of [`products::group_rank`] then
//! fills per row from its own order, the user's list first ([`ranked`]), each
//! candidate read pinned through
//! [`reference::answer`] (so its walk refuses one off, unlinked, locked or
//! plan-refused, and the join passes over it) and cut at the read's instant
//! first. A pinned read never joins. A figure is one provider's, never
//! averaged; a surprise its pair's one provider's own, else computed off that
//! pair ([`derived::surprise`]). A figure the kernel worked out ([`TAJI`])
//! gives way to one any provider asked states; a filled line's `ttm` no
//! provider states is off its joined quarters ([`refigure`]).
//!
//! A read at now answers each candidate from the store (a held span and its
//! tail, [`products::held_tail`]), then reads it behind
//! ([`HistoryPlane::behind`]), once per symbol (a market read once whole),
//! span and [`products::behind_epoch`]: a candidate holding nothing yet is
//! absent, so the group's next provider fills, and while its read runs it is
//! a `pending` error part; its landing frames `changed get/<product>`, so the
//! refetch takes it. A candidate no spine row shapes is read behind as the
//! spine is asked ([`ahead`]). `wait`, `store_only` or a past instant reads
//! every candidate inline.
//!
//! A [`products::UNIONS`] product joins rows, not fields ([`union`]): each
//! row whose key no provider before it in the unpinned walk states is added
//! whole off the next, naming its `provider`, and a symbol the spine refused
//! is asked of every candidate; `corporate_actions`' key is (symbol, `caev`,
//! `ex_date`) exactly, so two vendors a day apart show twice, `earnings`'
//! (symbol, `report_date` within [`SAME_REPORT_DAYS`] days: after the close
//! one vendor stamps the next day), `ipos`' the symbol alone (a postponed offering's
//! `listing_date` moves), `search`' (class, symbol), `statistics`' (symbol,
//! `stat`) on a row stating a figure, so each stat is one provider's every row
//! in the span, its ratios and ranks figured off its own. A `news` story is one row
//! by its canonical URL or its folded headline on its UTC date, newest first
//! and cut to the read's `limit` after the union. A now-only candidate is asked only for a span
//! reaching now. `earnings` then joins its groups over the unioned rows,
//! each candidate read once for both.
//!
//! `earnings`: an earnings-row candidate matches a spine row on (symbol,
//! `report_date` within [`SAME_REPORT_DAYS`] days), a row naming a period other than a quarter
//! (a full year's) none. A market read (no `symbols`) asks only a
//! [`products::market_wide`] row candidate, over the same span: a week is
//! hundreds of symbols, each a statement read. A statement
//! candidate's quarter (`fundamentals` `kind=income`, quarterly `revenue` in
//! usd, its earliest vintage not restated) is the first spine report after
//! its period's end within [`WITHIN_DAYS`]; a filings source's Q4 is the year less nine
//! months, known at the annual filing, and it, its full read not held, reads only
//! the filings of the quarters the spine can take ([`PERIODS_FROM`]), then the
//! full read behind them. Anything else is null.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arrow::array::{Array, AsArray, BooleanArray, Decimal128Array, RecordBatch};
use arrow::datatypes::{Date32Type, Int64Type};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::earnings::{self, Row};
use taji_brokerage::reference::{
    Currency, FundamentalKind, Line, Period, TAJI, Unit, fundamentals,
};
use taji_brokerage::{
    Answer, DataProduct, Get, Part, Policy, ProviderId, ReadError, Rows, Subject, Tried,
};

use super::{Behind, HistoryPlane, derived, lock, products, read, reference, source};
use taji_plugin::vendor::Stated;

/// How long after a quarter's end its report may come: COST's 16-week Q4
/// reports some 25 days after it, and the next quarter's report is past 95.
const WITHIN_DAYS: u64 = 95;

/// A candidate read behind a joined read: its provider, product, words,
/// symbol, `from` and the New York date of its `to`.
pub(crate) type Key = (
    ProviderId,
    DataProduct,
    BTreeMap<String, String>,
    String,
    Option<i64>,
    String,
);

/// `ask`'s key, its first item's `Display` form (a market read's `""`).
pub(crate) fn key(provider: ProviderId, ask: &Get) -> Key {
    (
        provider,
        ask.product,
        ask.words.clone(),
        ask.symbols
            .first()
            .map(ToString::to_string)
            .unwrap_or_default(),
        ask.from,
        super::contracts::today(ask.to),
    )
}

/// Each candidate read behind its joined read, by key, with the epoch
/// ([`products::behind_epoch`]) it started in; one at a time per provider.
#[derive(Default)]
pub(crate) struct Ledger {
    states: Mutex<HashMap<Key, (String, Behind)>>,
    gates: Mutex<HashMap<ProviderId, Arc<tokio::sync::Semaphore>>>,
}

impl Ledger {
    /// `key`'s state in `epoch`, `None` where this ask starts it (then
    /// `Running`).
    pub(crate) fn ask(&self, key: &Key, epoch: &str) -> Option<Behind> {
        let mut states = lock(&self.states);
        if let Some((started, state)) = states.get(key)
            && started == epoch
        {
            return Some(state.clone());
        }
        states.insert(key.clone(), (epoch.to_string(), Behind::Running));
        None
    }

    pub(crate) fn land(&self, key: Key, epoch: &str, state: Behind) {
        lock(&self.states).insert(key, (epoch.to_string(), state));
    }

    /// `provider`'s one background read at a time.
    pub(crate) fn gate(&self, provider: ProviderId) -> Arc<tokio::sync::Semaphore> {
        lock(&self.gates)
            .entry(provider)
            .or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(1)))
            .clone()
    }

    /// `provider`'s candidate states and gate dropped.
    pub(crate) fn forget(&self, provider: ProviderId) {
        lock(&self.states).retain(|(p, ..), _| *p != provider);
        lock(&self.gates).remove(&provider);
    }

    /// Whether `states` and `gates` hold entries for `provider`. Tests only.
    #[cfg(test)]
    pub(super) fn holds(&self, provider: ProviderId) -> (bool, bool) {
        (
            lock(&self.states).keys().any(|(p, ..)| *p == provider),
            lock(&self.gates).contains_key(&provider),
        )
    }
}

const ESTIMATE: &str = "revenue_estimate";
const ACTUAL: &str = "revenue_actual";

/// Where `provider` states `group`: [`ACTUAL`] where its facts say
/// ([`super::plugin::Facts::revenue_actual`]), every other on its own rows.
fn stated(provider: ProviderId, group: &str) -> Stated {
    match super::plugin::facts(provider) {
        Some(facts) if group == ACTUAL => facts.revenue_actual,
        _ => Stated::Row,
    }
}

/// A [`Stated::Filings`] candidate's word: its report less [`WITHIN_DAYS`].
pub(crate) use taji_plugin::vendor::read::PERIODS_FROM;

/// One spine row's place: its part and its index there.
type At = (usize, usize);

/// A candidate's figures per spine row.
type Figures = HashMap<At, Decimal>;

/// [`products::group_rank`] of `g`'s product under the user's list for its
/// class: its own, else its spine `parts`'.
fn ranked<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    parts: &[Part],
    group: &str,
) -> Vec<ProviderId> {
    let class = read::class_of(g).or_else(|| parts.iter().find_map(|part| part.class));
    let listed = class.map_or_else(Vec::new, |class| plane.preferred(g.product, class));
    products::group_rank(g.product, group, &listed)
}

/// `answer`, an unpinned `earnings` read of `g` at `now` that [`union`] read
/// `reads` for, with each row's groups joined in.
pub(crate) async fn join<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
    now: i64,
    answer: &mut Answer,
    reads: &Reads,
) {
    // A market read fills only off a market calendar `union` read.
    if g.symbols.is_empty() && reads.is_empty() {
        return;
    }
    let cut = reference::cut(g, now);
    let today = jiff::Timestamp::from_second(cut)
        .ok()
        .and_then(|t| t.in_tz("America/New_York").ok())
        .and_then(|z| {
            let d = z.date();
            NaiveDate::from_ymd_opt(
                i32::from(d.year()),
                u32::from(d.month().unsigned_abs()),
                u32::from(d.day().unsigned_abs()),
            )
        })
        .unwrap_or_default();
    let mut spine: Vec<(Option<ProviderId>, Vec<Row>)> = answer
        .parts
        .iter()
        .map(|part| {
            (
                part.provider,
                part.rows.batch().map(rows_of).unwrap_or_default(),
            )
        })
        .collect();
    let mut errors = Vec::new();
    let mut read: HashMap<(ProviderId, Stated), Figured> = HashMap::new();
    for group in [ESTIMATE, ACTUAL] {
        let order = ranked(plane, g, &answer.parts, group);
        let open = |row: &Row| group != ACTUAL || row.report_date.is_some_and(|d| d <= today);
        // A row's own figure counts at its own provider's place in the order:
        // a part holds the rows [`union`] added off others.
        let mut own: HashMap<At, Decimal> = HashMap::new();
        for (i, (_, rows)) in spine.iter_mut().enumerate() {
            for (j, row) in rows.iter_mut().enumerate() {
                if let Some(v) = take(row, group) {
                    own.insert((i, j), v);
                }
            }
        }
        let mut filled: HashMap<At, (Decimal, ProviderId)> = HashMap::new();
        for &p in &order {
            let how = stated(p, group);
            let mut asked = false;
            for (i, (_, rows)) in spine.iter().enumerate() {
                for (j, row) in rows.iter().enumerate() {
                    if !open(row) || filled.contains_key(&(i, j)) {
                        continue;
                    }
                    match own.get(&(i, j)) {
                        Some(v) if provider_of(row) == Some(p) => {
                            filled.insert((i, j), (*v, p));
                        }
                        _ => asked |= how != Stated::Row || provider_of(row) != Some(p),
                    }
                }
            }
            if !asked {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(e) = read.entry((p, how)) {
                let mut got = candidate(
                    plane,
                    (g, policy, now),
                    (p, how),
                    reads,
                    &answer.parts,
                    &spine,
                )
                .await;
                errors.append(&mut got.errors);
                e.insert(got);
            }
            for (&at, &v) in read[&(p, how)].of(group) {
                if open(&spine[at.0].1[at.1]) {
                    filled.entry(at).or_insert((v, p));
                }
            }
        }
        // A row whose own provider the order does not name keeps its figure.
        for (at, v) in own {
            if open(&spine[at.0].1[at.1])
                && let Some(p) = provider_of(&spine[at.0].1[at.1]).filter(|p| !order.contains(p))
            {
                filled.entry(at).or_insert((v, p));
            }
        }
        for (at, (v, p)) in filled {
            put(&mut spine[at.0].1[at.1], group, v, p);
        }
    }
    for (i, ((_, mut rows), part)) in spine.into_iter().zip(&mut answer.parts).enumerate() {
        if part.rows.batch().is_none() {
            continue;
        }
        for (j, row) in rows.iter_mut().enumerate() {
            // A revenue surprise is its pair's provider's, not the row's.
            let word = (row.revenue_estimate_provider.as_deref())
                .filter(|word| row.revenue_actual_provider.as_deref() == Some(*word));
            if word.is_some() && word == row.provider.as_deref() {
                continue;
            }
            (row.revenue_surprise, row.revenue_surprise_pct) = word
                .and_then(ProviderId::from_wire)
                .and_then(|p| read.get(&(p, Stated::Row))?.surprise.get(&(i, j)))
                .copied()
                .unwrap_or_default();
        }
        derived::surprise(&mut rows);
        part.rows = Rows::Batch(earnings::to_batch(&rows).expect("rows the schema took"));
    }
    answer.parts.extend(errors);
}

/// The `fundamentals` field group: every statement line.
const LINES: &str = "lines";

/// How far a candidate's period end may lie from the spine's: a 52/53-week
/// year's ends are up to 21 days off a calendar's, its quarters at least 84
/// apart.
const NEAR_DAYS: i64 = 31;

/// `answer`, an unpinned `fundamentals` read of `g` at `now`, a statement
/// `kind`'s, with each spine period's lacking lines filled in the group's
/// order.
pub(crate) async fn lines<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
    now: i64,
    answer: &mut Answer,
) {
    use FundamentalKind::{Balance, CashFlow, Income};
    let kind = g
        .words
        .get("kind")
        .and_then(|k| FundamentalKind::of_word(k));
    if !matches!(kind, Some(Income | Balance | CashFlow)) {
        return;
    }
    let mut spine: Vec<(Option<ProviderId>, Vec<fundamentals::Row>)> = answer
        .parts
        .iter()
        .map(|part| {
            (
                part.provider,
                part.rows.batch().map(derived::rows_of).unwrap_or_default(),
            )
        })
        .collect();
    let mut errors = Vec::new();
    for p in ranked(plane, g, &answer.parts, LINES) {
        let symbols: Vec<Subject> = answer
            .parts
            .iter()
            .filter(|part| part.provider != Some(p) && part.count > 0)
            .filter_map(|part| part.symbol.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if symbols.is_empty() {
            continue;
        }
        let ask = Get {
            symbols,
            ..g.clone()
        };
        let (parts, mut refused, _) = pinned(plane, (g, policy, now), p, &ask, &answer.parts).await;
        errors.append(&mut refused);
        let mut got: Vec<fundamentals::Row> =
            batches(&parts).iter().flat_map(derived::rows_of).collect();
        // A filled line's growth is off its own provider's year before.
        derived::growth(&mut got);
        for (provider, rows) in &mut spine {
            if *provider != Some(p) {
                fill(rows, &got, p);
            }
        }
    }
    for ((provider, mut rows), part) in spine.into_iter().zip(&mut answer.parts) {
        if part.rows.batch().is_none() {
            continue;
        }
        refigure(&mut rows, provider);
        part.count = rows.len();
        part.rows = Rows::Batch(fundamentals::to_batch(&rows).expect("rows the schema took"));
    }
    answer.parts.extend(errors);
}

/// How long a search waits on its candidates: the window asks on every typing
/// pause, and the spine's rows are already an answer.
pub(crate) const SEARCH_CANDIDATES: Duration = Duration::from_secs(1);

/// A search's rows where its read names no `limit`.
const SEARCH_LIMIT: usize = 25;

/// Each candidate's rows [`union`] read, by provider, for [`join`].
pub(crate) type Reads = HashMap<ProviderId, Vec<RecordBatch>>;

/// `answer`, an unpinned [`products::UNIONS`] read of `g` at `now`, with
/// each candidate's rows of no key ([`keys`]) a provider before it in the
/// walk states added whole to the part of their symbol; a symbol the spine
/// refused or left pending takes the first candidate answering it as its
/// part, and leaves `missing`. A candidate row of no key is dropped, a spine
/// row always kept. A `news` part is then [`newest`]. An unclassed read
/// (`ipos`) is read as its spine part's class. A search only tops up: no
/// candidate once the spine holds its limit, the rest asked together under
/// [`SEARCH_CANDIDATES`], a late or refusing one adding nothing. Its reads.
pub(crate) async fn union<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
    now: i64,
    answer: &mut Answer,
) -> Reads {
    let mut reads = Reads::new();
    let Some(order) = read::class_of(g)
        .or_else(|| answer.parts.iter().find_map(|part| part.class))
        .and_then(|class| plane.source(g, source::span(g), class, policy).ok())
    else {
        return reads;
    };
    let news = g.product == DataProduct::News;
    let mut spine: Vec<usize> = (0..answer.parts.len())
        .filter(|&i| answer.parts[i].rows.batch().is_some())
        .collect();
    let mut shared = HashSet::new();
    let mut seen = HashSet::new();
    for batch in spine.iter().filter_map(|&i| answer.parts[i].rows.batch()) {
        let rows = keys(g.product, batch);
        shared.extend(twice(&rows));
        seen.extend(rows.into_iter().flatten());
    }
    let mut at: HashMap<Option<Subject>, usize> = (spine.iter())
        .map(|&i| (answer.parts[i].symbol.clone(), i))
        .collect();
    let mut added: BTreeMap<usize, Vec<RecordBatch>> = BTreeMap::new();
    let mut errors = Vec::new();
    let mut trail: Vec<(Option<Subject>, Tried)> = Vec::new();
    let search = g.product == DataProduct::Search;
    let limit = g.limit.unwrap_or(SEARCH_LIMIT);
    let held: usize = spine.iter().map(|&i| answer.parts[i].count).sum();
    if search && held >= limit {
        return reads;
    }
    let mut topped: HashMap<ProviderId, Vec<Part>> = if search {
        let parts = &answer.parts;
        let asks = (order.iter().copied())
            .filter(|p| parts.iter().all(|part| part.provider != Some(*p)))
            .map(|p| async move {
                let ask = pinned(plane, (g, policy, now), p, g, parts);
                (
                    p,
                    tokio::time::timeout(plane.search_candidates(), ask).await,
                )
            });
        (futures_util::future::join_all(asks).await.into_iter())
            .filter_map(|(p, read)| Some((p, read.ok()?.0)))
            .collect()
    } else {
        HashMap::new()
    };
    for p in order {
        // A now-only vendor states the next event as of now: a past block
        // holds none of its rows.
        if products::now_only(p, g.class, g.product) && g.to < now - products::NOW_SLACK {
            continue;
        }
        let others: Vec<&Part> = (spine.iter())
            .map(|&i| &answer.parts[i])
            .filter(|part| part.provider != Some(p))
            .collect();
        if others.is_empty() && answer.missing.is_empty() {
            continue;
        }
        let ask = Get {
            symbols: (others.iter())
                .filter_map(|part| part.symbol.clone())
                .chain(answer.missing.iter().map(|m| m.symbol.clone()))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            ..g.clone()
        };
        let (mut got, mut refused, mut tried) = if search {
            (
                topped.remove(&p).unwrap_or_default(),
                Vec::new(),
                Vec::new(),
            )
        } else {
            pinned(plane, (g, policy, now), p, &ask, &answer.parts).await
        };
        errors.append(&mut refused);
        trail.append(&mut tried);
        reads.insert(p, batches(&got));
        // A story tagged with two symbols stays in the first one's part.
        got.sort_by_key(|part| at.get(&part.symbol).copied().unwrap_or(usize::MAX));
        let mut stated = HashSet::new();
        for part in got {
            let Some(batch) = part.rows.batch() else {
                continue;
            };
            let home = at.get(&part.symbol).copied();
            let span = home
                .map(|i| &answer.parts[i])
                .filter(|home| news && home.clamped)
                .map(|home| {
                    (
                        g.from.unwrap_or(i64::MIN),
                        home.through_utc.unwrap_or(i64::MAX),
                    )
                });
            let times = published(batch);
            let rows = keys(g.product, batch);
            shared.extend(twice(&rows));
            let keep: BooleanArray = (rows.into_iter().zip(times))
                .map(|(row, time)| {
                    // A story is one row within one provider too; two of one
                    // vendor's actions on a key (a regular and a special
                    // dividend) both stand.
                    let fresh = !row.is_empty()
                        && !row.iter().any(|k| {
                            !shared.contains(k)
                                && (seen.contains(k) || (news && stated.contains(k)))
                        })
                        && span.is_none_or(|(from, through)| (from..through).contains(&time));
                    if fresh {
                        stated.extend(row);
                    }
                    Some(fresh)
                })
                .collect();
            let rows = arrow::compute::filter_record_batch(batch, &keep)
                .expect("a mask of the batch's length");
            match home {
                Some(i) if rows.num_rows() > 0 => added.entry(i).or_default().push(rows),
                Some(_) => {}
                None => {
                    let Some(symbol) = (part.symbol.clone())
                        .filter(|symbol| answer.missing.iter().any(|m| m.symbol == *symbol))
                    else {
                        continue;
                    };
                    answer.missing.retain(|m| m.symbol != symbol);
                    at.insert(Some(symbol), answer.parts.len());
                    spine.push(answer.parts.len());
                    answer.parts.push(Part {
                        count: rows.num_rows(),
                        rows: Rows::Batch(rows),
                        ..part
                    });
                }
            }
        }
        seen.extend(stated);
    }
    for (i, batches) in added {
        let part = &mut answer.parts[i];
        let spine = part.rows.batch().expect("a spine part's rows").clone();
        let batches: Vec<RecordBatch> = if g.product == DataProduct::Search {
            batches.iter().map(|b| served_as(&spine, b)).collect()
        } else {
            batches
        };
        let mut rows =
            arrow::compute::concat_batches(&spine.schema(), [&spine].into_iter().chain(&batches))
                .expect("one product's schema");
        if g.product == DataProduct::Search {
            rows = rows.slice(0, rows.num_rows().min(limit));
        }
        part.count = rows.num_rows();
        part.rows = Rows::Batch(rows);
    }
    if news {
        for &i in &spine {
            newest(&mut answer.parts[i], g.limit);
        }
    }
    // A symbol no candidate answered rows names each one tried, and why.
    for (symbol, tried) in trail {
        if let Some(m) = (answer.missing.iter_mut()).find(|m| symbol.as_ref() == Some(&m.symbol)) {
            if let Some(slot) = m.error.tried_mut() {
                slot.push(tried);
            }
            continue;
        }
        for &i in &spine {
            let part = &mut answer.parts[i];
            if part.count == 0 && (symbol.is_none() || part.symbol == symbol) {
                part.tried.push(tried.clone());
            }
        }
    }
    answer.parts.extend(errors);
    reads
}

/// `added`, a pinned candidate's search rows, naming the `served_by` only an
/// unpinned read states: `spine`'s, the same for every row of a class.
fn served_as(spine: &RecordBatch, added: &RecordBatch) -> RecordBatch {
    let Some(at) = spine
        .schema()
        .index_of("served_by")
        .ok()
        .filter(|_| spine.num_rows() > 0)
    else {
        return added.clone();
    };
    let first = arrow::array::UInt32Array::from(vec![0; added.num_rows()]);
    let served = arrow::compute::take(spine.column(at), &first, None).expect("a row of the spine");
    let mut columns = added.columns().to_vec();
    columns[at] = served;
    RecordBatch::try_new(added.schema(), columns).expect("one product's schema")
}

/// Each row's keys in a [`union`]: one held already makes it a duplicate,
/// none drops a candidate's. `corporate_actions`': (symbol, `caev`,
/// `ex_date`); `earnings`': one per day within [`SAME_REPORT_DAYS`] of the
/// `report_date`, of (symbol, day); `ipos`': the symbol;
/// `search`': (`class`, bare symbol); `statistics`': (symbol, `stat`) on a
/// row stating a `price` or `quantity`. `news`': its [`canonical`] `url`, and
/// its [`folded`] headline on its `published_utc` UTC date.
fn keys(product: DataProduct, batch: &RecordBatch) -> Vec<Vec<String>> {
    fn at(i: usize, column: Option<&arrow::array::StringArray>) -> Option<&str> {
        column.filter(|c| c.is_valid(i)).map(|c| c.value(i))
    }
    let text = |name: &str| batch.column_by_name(name).map(|c| c.as_string::<i32>());
    let day = |name: &str, i: usize| {
        (batch.column_by_name(name))
            .map(|c| c.as_primitive::<Date32Type>())
            .filter(|c| c.is_valid(i))
            .map(|c| c.value(i))
    };
    let figure = |name: &str| batch.column_by_name(name);
    let (symbols, rows) = (text("symbol"), 0..batch.num_rows());
    match product {
        DataProduct::News => {
            let (urls, heads, times) = (text("url"), text("headline"), published(batch));
            rows.map(|i| {
                let url = at(i, urls)
                    .and_then(canonical)
                    .map(|url| format!("u {url}"));
                let head = at(i, heads)
                    .map(folded)
                    .filter(|head| !head.is_empty())
                    .map(|head| format!("h {} {head}", times[i].div_euclid(86_400)));
                url.into_iter().chain(head).collect()
            })
            .collect()
        }
        DataProduct::CorporateActions => {
            let caevs = text("caev");
            rows.map(
                |i| match (at(i, symbols), at(i, caevs), day("ex_date", i)) {
                    (Some(symbol), Some(caev), Some(day)) => {
                        vec![format!("{symbol}\t{caev}\t{day}")]
                    }
                    _ => Vec::new(),
                },
            )
            .collect()
        }
        DataProduct::Earnings => rows
            .map(|i| match (at(i, symbols), day("report_date", i)) {
                (Some(symbol), Some(day)) => (day - SAME_REPORT_DAYS..=day + SAME_REPORT_DAYS)
                    .map(|day| format!("{symbol}\t{day}"))
                    .collect(),
                _ => Vec::new(),
            })
            .collect(),
        DataProduct::Search => {
            let classes = text("class");
            rows.map(|i| match (at(i, classes), at(i, symbols)) {
                (Some(class), Some(symbol)) => {
                    vec![format!("{class}\t{}", super::listings::bare(symbol))]
                }
                _ => Vec::new(),
            })
            .collect()
        }
        DataProduct::Statistics => {
            let (stats, figures) = (text("stat"), [figure("price"), figure("quantity")]);
            rows.map(|i| match (at(i, symbols), at(i, stats)) {
                (Some(symbol), Some(stat)) if figures.iter().flatten().any(|c| c.is_valid(i)) => {
                    vec![format!("{symbol}\t{stat}")]
                }
                _ => Vec::new(),
            })
            .collect()
        }
        DataProduct::Ipos => rows
            .map(|i| {
                (at(i, symbols).filter(|symbol| !symbol.is_empty()))
                    .map(str::to_string)
                    .into_iter()
                    .collect()
            })
            .collect(),
        _ => vec![Vec::new(); batch.num_rows()],
    }
}

/// How many days apart two vendors may date one report: a symbol's reports
/// lie at least a month apart.
const SAME_REPORT_DAYS: i32 = 2;

/// The story URLs two of one provider's rows share, which name no one story
/// (Benzinga's `www.benzinga.com/quote/AAPL` heads each of its briefs): no key
/// anywhere in the union.
fn twice(rows: &[Vec<String>]) -> HashSet<String> {
    let mut once = HashSet::new();
    (rows.iter().flatten())
        .filter(|k| k.starts_with("u ") && !once.insert(k.as_str()))
        .cloned()
        .collect()
}

/// Each `news` row's `published_utc`; 0 for another product's.
fn published(batch: &RecordBatch) -> Vec<i64> {
    batch
        .column_by_name("published_utc")
        .map(|c| c.as_primitive::<Int64Type>().values().to_vec())
        .unwrap_or_else(|| vec![0; batch.num_rows()])
}

/// `url` with its scheme, query, fragment and a trailing `/` dropped, its host
/// lower-cased; `None` where nothing is left.
fn canonical(url: &str) -> Option<String> {
    let url = url.trim();
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = url.split_once('/').unwrap_or((url, ""));
    let url = format!("{}/{path}", host.to_lowercase());
    let url = url.trim_end_matches('/');
    (!url.is_empty()).then(|| url.to_string())
}

/// `headline` lower-cased, each run of other than letters and digits one
/// space, trimmed.
fn folded(headline: &str) -> String {
    headline
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A `news` part's rows newest first, a tie in walk order, at most `limit`:
/// a clamped page keeps its oldest, the direction it pages in, and pages on
/// from the first second it drops.
fn newest(part: &mut Part, limit: Option<usize>) {
    let Some(batch) = part.rows.batch() else {
        return;
    };
    let times = published(batch);
    let mut order: Vec<usize> = (0..batch.num_rows()).collect();
    if let (true, Some(limit)) = (part.clamped, limit)
        && order.len() > limit
    {
        order.sort_by_key(|&i| times[i]);
        let next = times[order[limit]];
        if times[order[0]] < next {
            order.retain(|&i| times[i] < next);
            part.through_utc = Some(part.through_utc.map_or(next, |through| through.min(next)));
        }
    }
    order.sort_by_key(|&i| std::cmp::Reverse(times[i]));
    order.truncate(limit.unwrap_or(usize::MAX));
    let order = arrow::array::UInt32Array::from_iter_values(
        order
            .into_iter()
            .map(|i| u32::try_from(i).expect("a batch's row")),
    );
    let rows = arrow::compute::take_record_batch(batch, &order).expect("rows of the batch");
    part.count = rows.num_rows();
    part.rows = Rows::Batch(rows);
}

/// `parts`' rows.
fn batches(parts: &[Part]) -> Vec<RecordBatch> {
    (parts.iter())
        .filter_map(|part| part.rows.batch().cloned())
        .collect()
}

/// `spine`'s `ttm` rows over its joined quarters: a line another provider
/// filled has the `ttm` row the kernel summed (off the spine's quarters
/// alone) figured again ([`derived::ttm`]); a stated one, and every other
/// line's, stands.
fn refigure(spine: &mut Vec<fundamentals::Row>, provider: Option<ProviderId>) {
    let word = provider.map(ProviderId::wire);
    let filled: BTreeSet<(String, &str, &str)> = spine
        .iter()
        .filter(|r| r.provider.as_deref() != word && !made(r))
        .filter_map(|r| Some((r.symbol.clone(), r.kind?.word(), r.line?.word())))
        .collect();
    if filled.is_empty() {
        return;
    }
    spine.retain(|r| {
        r.period != Some(Period::Ttm)
            || !made(r)
            || !r.kind.zip(r.line).is_some_and(|(kind, line)| {
                filled.contains(&(r.symbol.clone(), kind.word(), line.word()))
            })
    });
    let figured = derived::ttm(spine);
    spine.extend(figured);
}

/// Whether the kernel worked `row` out.
fn made(row: &fundamentals::Row) -> bool {
    row.provider.as_deref() == Some(TAJI)
}

/// One statement period: symbol, kind, period, end.
type Of = (String, &'static str, &'static str, NaiveDate);

/// Onto `spine`'s periods, each line none states (absent, null or [`made`],
/// whose row it replaces) off `provider`'s `got` rows of the nearest period of its symbol, kind and
/// period within [`NEAR_DAYS`] (a tie none), in the unit the spine's money
/// is in; the spine's end, fiscal year and quarter kept.
fn fill(spine: &mut Vec<fundamentals::Row>, got: &[fundamentals::Row], provider: ProviderId) {
    let of = |r: &fundamentals::Row| -> Option<Of> {
        Some((
            r.symbol.clone(),
            r.kind?.word(),
            r.period?.word(),
            r.period_end_date?,
        ))
    };
    let mut theirs: HashMap<(String, &str, &str), BTreeMap<NaiveDate, Vec<&fundamentals::Row>>> =
        HashMap::new();
    for r in got.iter().filter(|r| r.value.is_some()) {
        if let Some((symbol, kind, period, end)) = of(r) {
            theirs
                .entry((symbol, kind, period))
                .or_default()
                .entry(end)
                .or_default()
                .push(r);
        }
    }
    // Each spine period's fiscal year and quarter, currency and stated lines.
    type Held = (
        Option<i64>,
        Option<i64>,
        Option<Currency>,
        BTreeSet<&'static str>,
    );
    let mut ours: BTreeMap<Of, Held> = BTreeMap::new();
    for r in spine.iter() {
        let Some(at) = of(r) else { continue };
        let held =
            ours.entry(at)
                .or_insert((r.fiscal_year, r.fiscal_quarter, None, BTreeSet::new()));
        if let (Some(line), Some(_)) = (r.line, r.value) {
            if !made(r) {
                held.3.insert(line.word());
            }
            held.2 = held.2.or(r.unit.and_then(Unit::currency));
        }
    }
    let mut added = Vec::new();
    for ((symbol, kind, period, end), (year, quarter, currency, stated)) in &ours {
        let Some(by) = theirs.get(&(symbol.clone(), *kind, *period)) else {
            continue;
        };
        let near: Vec<(i64, NaiveDate)> = by
            .keys()
            .map(|e| ((*e - *end).num_days().abs(), *e))
            .filter(|(days, _)| *days <= NEAR_DAYS)
            .collect();
        let Some(&(nearest, at)) = near.iter().min() else {
            continue;
        };
        if near.iter().filter(|(days, _)| *days == nearest).count() > 1 {
            continue;
        }
        for r in &by[&at] {
            let Some(line) = r.line.filter(|l| !stated.contains(l.word())) else {
                continue;
            };
            let unit = match line.unit() {
                Unit::Money(_) => currency.map(|c| line.unit_in(c)),
                unit => Some(unit),
            };
            if unit.is_some() && r.unit == unit {
                added.push(fundamentals::Row {
                    period_end_date: Some(*end),
                    fiscal_year: *year,
                    fiscal_quarter: *quarter,
                    provider: Some(provider.wire().to_string()),
                    ..(*r).clone()
                });
            }
        }
    }
    let filled: BTreeSet<(Of, &str)> = added
        .iter()
        .filter_map(|r| Some((of(r)?, r.line?.word())))
        .collect();
    spine.retain(|r| {
        (r.value.is_some() && !made(r))
            || !of(r)
                .zip(r.line)
                .is_some_and(|(at, line)| filled.contains(&(at, line.word())))
    });
    spine.extend(added);
}

/// One candidate's figures per spine row and group, its revenue surprise and
/// that in percent where its own row gives both figures, and its refusals as
/// error parts.
#[derive(Default)]
struct Figured {
    estimate: Figures,
    actual: Figures,
    surprise: HashMap<At, (Option<Decimal>, Option<Decimal>)>,
    errors: Vec<Part>,
}

impl Figured {
    fn of(&self, group: &str) -> &Figures {
        if group == ESTIMATE {
            &self.estimate
        } else {
            &self.actual
        }
    }
}

/// `row`'s `group` figure, taken out with its provider.
fn take(row: &mut Row, group: &str) -> Option<Decimal> {
    if group == ESTIMATE {
        row.revenue_estimate_provider = None;
        row.revenue_estimate.take()
    } else {
        row.revenue_actual_provider = None;
        row.revenue_actual.take()
    }
}

fn put(row: &mut Row, group: &str, value: Decimal, provider: ProviderId) {
    let word = Some(provider.wire().to_string());
    if group == ESTIMATE {
        (row.revenue_estimate, row.revenue_estimate_provider) = (Some(value), word);
    } else {
        (row.revenue_actual, row.revenue_actual_provider) = (Some(value), word);
    }
}

/// `provider`'s read where it states its groups `how`, pinned, for every
/// spine symbol (but those it is the spine's provider of, for its own
/// earnings rows), or the market's, placed on the spine rows; its earnings
/// rows [`union`]'s read where it made one.
async fn candidate<P: HistoryPlane + ?Sized>(
    plane: &P,
    (g, policy, now): (&Get, &Policy, i64),
    (provider, how): (ProviderId, Stated),
    reads: &Reads,
    parts: &[Part],
    spine: &[(Option<ProviderId>, Vec<Row>)],
) -> Figured {
    let mut figured = Figured::default();
    if how == Stated::Row
        && let Some(batches) = reads.get(&provider)
    {
        place_rows(batches, spine, &mut figured);
        return figured;
    }
    let market = g.symbols.is_empty();
    if market && (how != Stated::Row || !products::market_wide(provider).contains(&g.product)) {
        return figured;
    }
    let symbols: Vec<Subject> = (g.symbols.iter())
        .filter(|item| {
            parts.iter().any(|part| {
                part.symbol.as_ref() == Some(*item)
                    && (how != Stated::Row || part.provider != Some(provider))
            })
        })
        .cloned()
        .collect();
    if symbols.is_empty() && !market {
        return figured;
    }
    let pin = Policy {
        provider: Some(provider),
        ..*policy
    };
    let full = statements(g, now, symbols.clone(), None);
    let mut top_up = false;
    let ask = match how {
        Stated::Row => Get {
            symbols,
            ..g.clone()
        },
        Stated::Statement => full.clone(),
        Stated::Filings => {
            // A full read the store holds (Financials', or a top-up's) answers
            // whole; else the spine's quarters alone, the full read following
            // behind once they land, for a Financials read after the chart.
            let held = Policy {
                store_only: true,
                ..pin
            };
            let whole = boxed(plane, &full, &held, now).await.is_ok_and(|got| {
                (symbols.iter()).all(|s| got.parts.iter().any(|p| p.symbol.as_ref() == Some(s)))
            });
            let first = (spine.iter().flat_map(|(_, rows)| rows)).filter_map(|row| row.report_date);
            match first.min() {
                Some(first) if !whole => {
                    top_up = !inline(g, policy, now);
                    let from = first - chrono::Days::new(WITHIN_DAYS);
                    statements(g, now, symbols, Some(from))
                }
                _ => full.clone(),
            }
        }
    };
    let (got, errors, _) = pinned(plane, (g, policy, now), provider, &ask, parts).await;
    let rows = batches(&got);
    if top_up {
        for symbol in &full.symbols {
            if !errors.iter().any(|e| e.symbol.as_ref() == Some(symbol)) {
                let one = Get {
                    symbols: vec![symbol.clone()],
                    ..full.clone()
                };
                plane.behind(g.product, &one, &pin);
            }
        }
    }
    match how {
        Stated::Row => place_rows(&rows, spine, &mut figured),
        Stated::Statement | Stated::Filings => place_statements(&rows, spine, &mut figured),
    }
    figured.errors = errors;
    figured
}

/// A statement candidate's ask: `symbols`' income statements, the periods
/// ending from `from` alone where set.
fn statements(g: &Get, now: i64, symbols: Vec<Subject>, from: Option<NaiveDate>) -> Get {
    let mut words = BTreeMap::from([("kind".to_string(), "income".to_string())]);
    if let Some(from) = from {
        words.insert(PERIODS_FROM.to_string(), from.to_string());
    }
    Get {
        class: g.class,
        words,
        ..Get::new(DataProduct::Fundamentals, symbols, reference::cut(g, now))
    }
}

/// Whether a joined read `g` reads its candidates inline: under `wait`,
/// `store_only` or a past cut.
fn inline(g: &Get, policy: &Policy, now: i64) -> bool {
    policy.wait || policy.store_only || reference::past_cut(g, now).is_some()
}

/// Each candidate of an unpinned `earnings` read at now whose ask the spine's
/// rows do not shape ([`Stated::Statement`]), read behind as the spine is
/// asked, so it runs beside the spine, not after it; the join's own ask then
/// finds it running or landed.
pub(crate) fn ahead<P: HistoryPlane + ?Sized>(plane: &P, g: &Get, policy: &Policy, now: i64) {
    if g.product != DataProduct::Earnings || policy.provider.is_some() || inline(g, policy, now) {
        return;
    }
    for provider in ranked(plane, g, &[], ACTUAL) {
        if stated(provider, ACTUAL) != Stated::Statement {
            continue;
        }
        let ask = statements(g, now, g.symbols.clone(), None);
        let pin = Policy {
            provider: Some(provider),
            ..*policy
        };
        let readable = read::class_of(&ask)
            .is_some_and(|class| plane.source(&ask, source::span(&ask), class, &pin).is_ok());
        for symbol in ask.symbols.iter().filter(|_| readable) {
            let one = Get {
                symbols: vec![symbol.clone()],
                ..ask.clone()
            };
            plane.behind(g.product, &one, &pin);
        }
    }
}

/// `provider`'s pinned read of `ask` ([`boxed`]), a joined read
/// `g`'s candidate: inline under `wait`, `store_only` or a past cut, else
/// what the store holds while each symbol is read behind. Its parts of rows,
/// and its refusals as error parts on the spine `parts` of their symbols (none
/// for a provider unlinked, locked, switched off or not listing it), and each
/// symbol's (`None` every symbol's) refusal or empty answer as [`Tried`].
async fn pinned<P: HistoryPlane + ?Sized>(
    plane: &P,
    (g, policy, now): (&Get, &Policy, i64),
    provider: ProviderId,
    ask: &Get,
    parts: &[Part],
) -> (Vec<Part>, Vec<Part>, Vec<(Option<Subject>, Tried)>) {
    let pinned = Policy {
        provider: Some(provider),
        ..*policy
    };
    let mut refusals: Vec<(Option<Subject>, ReadError)> = Vec::new();
    let got = if inline(g, policy, now) {
        match boxed(plane, ask, &pinned, now).await {
            Ok(got) => Some(got),
            Err(e) => {
                refusals.push((None, e));
                None
            }
        }
    } else {
        // An unclassed read (`ipos`) is read as its spine part's class.
        let Some(class) = read::class_of(ask).or_else(|| parts.iter().find_map(|part| part.class))
        else {
            return (Vec::new(), Vec::new(), Vec::new());
        };
        if let Err(e) = plane.source(ask, source::span(ask), class, &pinned) {
            let tried = Tried {
                provider,
                why: read::reason(&e).to_string(),
            };
            return (Vec::new(), Vec::new(), vec![(None, tried)]);
        }
        let held = Policy {
            store_only: true,
            ..pinned
        };
        let miss = |e: &ReadError| {
            matches!(
                e,
                ReadError::NotServed { .. } | ReadError::FetchFirst { .. }
            )
        };
        let got = match boxed(plane, ask, &held, now).await {
            Ok(got) => Some(got),
            Err(e) => {
                if !miss(&e) {
                    refusals.push((None, e));
                }
                None
            }
        };
        // A market read is read behind whole.
        let ones: Vec<(Option<Subject>, Get)> = if ask.symbols.is_empty() {
            vec![(None, ask.clone())]
        } else {
            (ask.symbols.iter())
                .map(|symbol| {
                    let one = Get {
                        symbols: vec![symbol.clone()],
                        ..ask.clone()
                    };
                    (Some(symbol.clone()), one)
                })
                .collect()
        };
        for (symbol, one) in ones {
            let holds = got.as_ref().is_some_and(|got| {
                got.parts
                    .iter()
                    .any(|part| symbol.is_none() || part.symbol == symbol)
            });
            match plane.behind(g.product, &one, &pinned) {
                Behind::Running if !holds => refusals.push((
                    symbol.clone(),
                    ReadError::Pending {
                        provider,
                        reason: format!(
                            "read behind; changed get/{} frames when it lands",
                            g.product.wire()
                        ),
                    },
                )),
                // A held answer whose refresh failed still answers.
                Behind::Refused(e) if !holds => refusals.push((symbol, e)),
                _ => {}
            }
        }
        got.map(|mut got| {
            got.missing.retain(|m| !miss(&m.error));
            got
        })
    };
    let mut rows = Vec::new();
    if let Some(got) = got {
        rows.extend(
            got.parts
                .into_iter()
                .filter(|part| part.rows.batch().is_some()),
        );
        refusals.extend(got.missing.into_iter().map(|m| (Some(m.symbol), m.error)));
    }
    let said = |why: &str| Tried {
        provider,
        why: why.to_string(),
    };
    let mut tried: Vec<(Option<Subject>, Tried)> = (rows.iter())
        .filter(|part| part.count == 0)
        .map(|part| (part.symbol.clone(), said("empty")))
        .collect();
    tried.extend((refusals.iter()).map(|(symbol, e)| (symbol.clone(), said(read::reason(e)))));
    let mut errors = Vec::new();
    for (symbol, error) in refusals {
        if matches!(
            error,
            ReadError::NotLinked { .. }
                | ReadError::VaultLocked { .. }
                | ReadError::NotServed { .. }
                | ReadError::NotListed { .. }
        ) {
            continue;
        }
        if !matches!(error, ReadError::Pending { .. }) {
            log::warn!(
                "{} join: {} refused: {error:?}",
                g.product.wire(),
                provider.wire()
            );
        }
        for part in parts
            .iter()
            .filter(|part| symbol.is_none() || part.symbol == symbol)
            .filter(|part| part.symbol.as_ref().is_none_or(|s| ask.symbols.contains(s)))
        {
            errors.push(Part {
                provider: Some(provider),
                source: taji_brokerage::Source::Vendor,
                count: 0,
                clamped: false,
                rows: Rows::Batch(
                    reference::empty(g.product).expect("a joined product is a reference product"),
                ),
                error: Some(error.clone()),
                cost_usd: None,
                ..part.clone()
            });
        }
    }
    (rows, errors, tried)
}

/// [`reference::stated`] boxed, a `statistics` read [`reference::answer`]:
/// its ratios and ranks are each provider's own, figured before the union.
/// Boxed, as it shares [`reference::answer`]'s body, which calls the joins.
fn boxed<'a, P: HistoryPlane + ?Sized>(
    plane: &'a P,
    g: &'a Get,
    policy: &'a Policy,
    now: i64,
) -> Pin<Box<dyn Future<Output = Result<Answer, ReadError>> + Send + 'a>> {
    match g.product {
        DataProduct::Statistics => Box::pin(reference::answer(plane, g, policy, now)),
        _ => Box::pin(reference::stated(plane, g, policy, now)),
    }
}

/// Each candidate earnings row's revenue onto the spine row of its symbol
/// and `report_date` (within [`SAME_REPORT_DAYS`]), but a row naming a period other than a quarter.
fn place_rows(
    batches: &[RecordBatch],
    spine: &[(Option<ProviderId>, Vec<Row>)],
    figured: &mut Figured,
) {
    let mut by: HashMap<&str, Vec<(NaiveDate, &Row)>> = HashMap::new();
    let rows: Vec<Row> = batches.iter().flat_map(rows_of).collect();
    for row in &rows {
        // A calendar naming no period: each of its rows is a quarter's.
        let quarter = row
            .fiscal_period
            .as_deref()
            .is_none_or(|period| matches!(period, "Q1" | "Q2" | "Q3" | "Q4"));
        if let (true, Some(day)) = (quarter, row.report_date) {
            by.entry(row.symbol.as_str()).or_default().push((day, row));
        }
    }
    for (i, (_, rows)) in spine.iter().enumerate() {
        for (j, row) in rows.iter().enumerate() {
            let Some(got) = row.report_date.and_then(|d| {
                let near = |(day, _): &&(NaiveDate, &Row)| {
                    (*day - d).num_days().abs() <= i64::from(SAME_REPORT_DAYS)
                };
                (by.get(row.symbol.as_str()))?
                    .iter()
                    .find(near)
                    .map(|(_, row)| *row)
            }) else {
                continue;
            };
            if let Some(v) = got.revenue_estimate {
                figured.estimate.insert((i, j), v);
            }
            if let Some(v) = got.revenue_actual {
                figured.actual.insert((i, j), v);
            }
            if got.revenue_estimate.is_some() && got.revenue_actual.is_some() {
                let surprise = (got.revenue_surprise, got.revenue_surprise_pct);
                figured.surprise.insert((i, j), surprise);
            }
        }
    }
}

/// Each statement quarter's revenue onto its symbol's first spine report
/// after the quarter's end, within [`WITHIN_DAYS`].
fn place_statements(
    batches: &[RecordBatch],
    spine: &[(Option<ProviderId>, Vec<Row>)],
    figured: &mut Figured,
) {
    let mut quarters: HashMap<(String, NaiveDate), (i64, Decimal)> = HashMap::new();
    for row in batches.iter().flat_map(derived::rows_of) {
        let (Some(end), Some(value)) = (row.period_end_date, row.value) else {
            continue;
        };
        if row.kind != Some(FundamentalKind::Income)
            || row.period != Some(Period::Quarterly)
            || row.line != Some(Line::Revenue)
            || row.unit != Some(Unit::USD)
            || row.restated == Some(true)
        {
            continue;
        }
        let held = quarters
            .entry((row.symbol, end))
            .or_insert((row.knowable_utc, value));
        if row.knowable_utc < held.0 {
            *held = (row.knowable_utc, value);
        }
    }
    let mut placed: HashMap<At, (NaiveDate, Decimal)> = HashMap::new();
    for ((symbol, end), (_, value)) in quarters {
        let last = end + chrono::Days::new(WITHIN_DAYS);
        let first = spine
            .iter()
            .enumerate()
            .flat_map(|(i, (_, rows))| rows.iter().enumerate().map(move |(j, row)| ((i, j), row)))
            .filter(|(_, row)| row.symbol == symbol)
            .filter_map(|(at, row)| Some((row.report_date?, at)))
            .filter(|(day, _)| *day > end)
            .min();
        if let Some((_, at)) = first.filter(|(day, _)| *day <= last)
            && placed.get(&at).is_none_or(|(held, _)| *held < end)
        {
            placed.insert(at, (end, value));
        }
    }
    figured
        .actual
        .extend(placed.into_iter().map(|(at, (_, value))| (at, value)));
}

/// `row`'s own provider.
fn provider_of(row: &Row) -> Option<ProviderId> {
    row.provider.as_deref().and_then(ProviderId::from_wire)
}

/// An `earnings` batch as its rows.
fn rows_of(batch: &RecordBatch) -> Vec<Row> {
    let text = |name: &str| batch.column_by_name(name).map(|c| c.as_string::<i32>());
    let int = |name: &str| {
        batch
            .column_by_name(name)
            .map(|c| c.as_primitive::<Int64Type>())
    };
    let dec = |name: &str| {
        batch
            .column_by_name(name)
            .and_then(|c| c.as_any().downcast_ref::<Decimal128Array>())
    };
    let word = |name: &str, i: usize| {
        text(name)
            .filter(|c| !c.is_null(i))
            .map(|c| c.value(i).to_string())
    };
    let number = |name: &str, i: usize| int(name).filter(|c| !c.is_null(i)).map(|c| c.value(i));
    let figure = |name: &str, i: usize| dec(name).and_then(|c| dec_at(c, i));
    let day = batch
        .column_by_name("report_date")
        .map(|c| c.as_primitive::<Date32Type>());
    let verified = batch.column_by_name("verified").map(|c| c.as_boolean());
    (0..batch.num_rows())
        .map(|i| Row {
            symbol: word("symbol", i).unwrap_or_default(),
            item: word("item", i).unwrap_or_default(),
            knowable_utc: number("knowable_utc", i).unwrap_or_default(),
            report_date: day.filter(|c| !c.is_null(i)).and_then(|c| {
                chrono::DateTime::from_timestamp(i64::from(c.value(i)) * 86_400, 0)
                    .map(|t| t.date_naive())
            }),
            timing: word("timing", i),
            fiscal_year: number("fiscal_year", i),
            fiscal_period: word("fiscal_period", i),
            eps_estimate: figure("eps_estimate", i),
            eps_actual: figure("eps_actual", i),
            eps_surprise: figure("eps_surprise", i),
            eps_surprise_pct: figure("eps_surprise_pct", i),
            revenue_estimate: figure("revenue_estimate", i),
            revenue_actual: figure("revenue_actual", i),
            revenue_surprise: figure("revenue_surprise", i),
            revenue_surprise_pct: figure("revenue_surprise_pct", i),
            verified: verified.filter(|c| !c.is_null(i)).map(|c| c.value(i)),
            provider: word("provider", i),
            revenue_estimate_provider: word("revenue_estimate_provider", i),
            revenue_actual_provider: word("revenue_actual_provider", i),
            name: None,
            primary: None,
            call_utc: number("call_utc", i),
            call_url: word("call_url", i),
            report_time: word("report_time", i),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Mutex;

    use arrow::array::RecordBatch;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use serde_json::{Value, json};
    use taji_brokerage::reference::earnings::Row;
    use taji_brokerage::reference::{
        Caev, FundamentalKind, Line, Period, Stat, Unit, corporate_actions, fundamentals, ipos,
        news, search, statistics,
    };
    use taji_brokerage::{
        Answer, DataProduct, Get, InstrumentClass, Part, Policy, ProviderId, ReadError, Rows,
        Source, Subject,
    };

    use super::super::products::Span;
    use super::super::store::Paid;
    use super::super::{Behind, HistoryPlane};

    /// What a pinned provider answers: a vendor body, typed rows, a
    /// refusal, or each symbol missing on that error. A pin the plane holds
    /// nothing for is not linked.
    #[derive(Clone)]
    enum Serve {
        Body(Value),
        Rows(RecordBatch),
        Refuse(ReadError),
        Missing(ReadError),
        /// Never answers.
        Stall,
    }

    /// Yahoo's earnings `spine`, pinned and (with no `order`) unpinned,
    /// `served` pinned, held in the store but by a `cold` provider, whose
    /// read behind is in the state it names, `rereading`'s, whose read behind
    /// runs over what it holds, and of a `narrow` one only for an ask from
    /// [`super::PERIODS_FROM`]; an unpinned read of an `order`
    /// walks it, its first served the spine; every ask logged with its
    /// product and `store_only`, and with its words, and every read behind
    /// with its ask and the asks before it. `preferred` is the user's list for
    /// every product.
    struct Plane {
        spine: Vec<Value>,
        served: HashMap<(ProviderId, DataProduct), Serve>,
        cold: Mutex<HashMap<ProviderId, Behind>>,
        narrow: BTreeSet<ProviderId>,
        rereading: Vec<ProviderId>,
        order: Vec<ProviderId>,
        preferred: Vec<ProviderId>,
        asked: Mutex<Vec<(Option<ProviderId>, DataProduct, bool)>>,
        words: Mutex<Vec<Worded>>,
        behind: Mutex<Vec<(ProviderId, Get, usize)>>,
    }

    /// An ask's provider, `store_only` and words.
    type Worded = (Option<ProviderId>, bool, BTreeMap<String, String>);

    fn now() -> i64 {
        taji_types::clock::now().as_second()
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Plane {
        fn preferred(&self, _: DataProduct, _: InstrumentClass) -> Vec<ProviderId> {
            self.preferred.clone()
        }

        fn source(
            &self,
            g: &Get,
            _: Span,
            _: InstrumentClass,
            policy: &Policy,
        ) -> Result<Vec<ProviderId>, ReadError> {
            let Some(p) = policy.provider else {
                return Ok(self.order.clone());
            };
            match self.served.get(&(p, g.product)) {
                None if (p, g.product) == (taji_yahoo::provider(), DataProduct::Earnings) => {
                    Ok(vec![p])
                }
                None => Err(super::super::source::not_linked(p, &[])),
                Some(Serve::Refuse(e @ ReadError::NotLinked { .. })) => Err(e.clone()),
                Some(_) => Ok(vec![p]),
            }
        }

        fn behind(&self, _: DataProduct, ask: &Get, policy: &Policy) -> Behind {
            let p = policy.provider.expect("a candidate is pinned");
            let before = self.asked.lock().unwrap().len();
            (self.behind.lock().unwrap()).push((p, ask.clone(), before));
            if self.rereading.contains(&p) {
                return Behind::Running;
            }
            self.cold
                .lock()
                .unwrap()
                .get(&p)
                .cloned()
                .unwrap_or(Behind::Done)
        }

        async fn fetch(&self, ask: &Get, policy: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            self.asked
                .lock()
                .unwrap()
                .push((policy.provider, ask.product, policy.store_only));
            (self.words.lock().unwrap()).push((
                policy.provider,
                policy.store_only,
                ask.words.clone(),
            ));
            let narrow = |p: &ProviderId| {
                self.narrow.contains(p) && !ask.words.contains_key(super::PERIODS_FROM)
            };
            if policy.store_only
                && let Some(p) = policy
                    .provider
                    .filter(|p| self.cold.lock().unwrap().contains_key(p) || narrow(p))
            {
                return Err(super::super::source::not_served(
                    ask.product,
                    Some(InstrumentClass::Equity),
                    vec![(p, "the store holds none".into())],
                ));
            }
            let (provider, serve) = match policy.provider {
                None if !self.order.is_empty() => {
                    let p = self.order[0];
                    (p, self.served[&(p, ask.product)].clone())
                }
                p if p.is_none_or(|p| p == taji_yahoo::provider())
                    && ask.product == DataProduct::Earnings =>
                {
                    (
                        taji_yahoo::provider(),
                        Serve::Body(json!({ "rows": self.spine })),
                    )
                }
                // EDGAR leads an unpinned statement read.
                None => match self.served.get(&(taji_edgar::provider(), ask.product)) {
                    Some(serve) if ask.product == DataProduct::Fundamentals => {
                        (taji_edgar::provider(), serve.clone())
                    }
                    _ => {
                        return Err(ReadError::BadAsk {
                            reason: "unpinned".into(),
                        });
                    }
                },
                Some(p) => match self.served.get(&(p, ask.product)) {
                    Some(serve) => (p, serve.clone()),
                    None => return Err(super::super::source::not_linked(p, &[])),
                },
            };
            let rows = match serve {
                Serve::Refuse(e) => return Err(e),
                Serve::Stall => std::future::pending().await,
                Serve::Missing(error) => {
                    return Ok(Answer {
                        product: ask.product,
                        parts: Vec::new(),
                        missing: (ask.symbols.iter())
                            .map(|symbol| taji_brokerage::Missing {
                                product: ask.product,
                                symbol: symbol.clone(),
                                timeframe: None,
                                error: error.clone(),
                            })
                            .collect(),
                    });
                }
                Serve::Rows(batch) => Rows::Batch(batch),
                Serve::Body(mut body) => {
                    body["provider"] = provider.wire().into();
                    body["fetched_at_utc"] = now().into();
                    Rows::Native(vec![body])
                }
            };
            // A market read is one part of no symbol.
            let symbols: Vec<Option<Subject>> = if ask.symbols.is_empty() {
                vec![None]
            } else {
                ask.symbols.iter().cloned().map(Some).collect()
            };
            let parts = symbols
                .into_iter()
                .map(|symbol| Part {
                    tried: Vec::new(),
                    symbol,
                    class: Some(InstrumentClass::Equity),
                    provider: Some(provider),
                    source: Source::Vendor,
                    fetched_at_utc: Some(now()),
                    through_utc: None,
                    count: 0,
                    clamped: false,
                    rows: rows.clone(),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                })
                .collect();
            Ok(Answer {
                product: ask.product,
                parts,
                missing: Vec::new(),
            })
        }
    }

    impl Plane {
        fn new(spine: Vec<Value>) -> Self {
            Self {
                spine,
                served: HashMap::new(),
                cold: Mutex::new(HashMap::new()),
                narrow: BTreeSet::new(),
                rereading: Vec::new(),
                order: Vec::new(),
                preferred: Vec::new(),
                asked: Mutex::new(Vec::new()),
                words: Mutex::new(Vec::new()),
                behind: Mutex::new(Vec::new()),
            }
        }

        fn serve(mut self, provider: ProviderId, product: DataProduct, serve: Serve) -> Self {
            self.served.insert((provider, product), serve);
            self
        }

        fn narrow(mut self, provider: ProviderId) -> Self {
            self.narrow.insert(provider);
            self
        }

        fn cold(self, provider: ProviderId, behind: Behind) -> Self {
            self.cold.lock().unwrap().insert(provider, behind);
            self
        }

        fn asked(&self, provider: ProviderId) -> bool {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .any(|(p, ..)| *p == Some(provider))
        }

        fn asked_for(&self, provider: ProviderId, product: DataProduct) -> bool {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .any(|(p, of, _)| (*p, *of) == (Some(provider), product))
        }

        /// Whether `provider` was asked of its vendor, not only its store.
        fn fetched(&self, provider: ProviderId) -> bool {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .any(|(p, _, held)| *p == Some(provider) && !held)
        }
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn utc(s: &str) -> i64 {
        day(s).and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp()
    }

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    /// A Yahoo earnings row reported `date` after the close.
    fn yahoo(symbol: &str, date: &str, eps: (f64, Option<f64>), revenue: Option<i64>) -> Value {
        json!({ "symbol": symbol, "day": date, "timing": "amc", "estimate": eps.0,
            "actual": eps.1, "revenue_estimate": revenue })
    }

    /// One provider's quarterly revenue `(period end, value, knowable,
    /// restated)` as typed `fundamentals` rows.
    fn statements(symbol: &str, quarters: &[(&str, i64, &str, bool)]) -> Serve {
        let rows: Vec<fundamentals::Row> = quarters
            .iter()
            .map(|(end, value, known, restated)| fundamentals::Row {
                symbol: symbol.into(),
                knowable_utc: utc(known),
                kind: Some(FundamentalKind::Income),
                period: Some(Period::Quarterly),
                period_end_date: Some(day(end)),
                line: Some(Line::Revenue),
                value: Some(Decimal::from(*value)),
                unit: Some(Unit::USD),
                restated: Some(*restated),
                ..Default::default()
            })
            .collect();
        Serve::Rows(fundamentals::to_batch(&rows).unwrap())
    }

    /// Massive's AAPL rows `(date, fiscal period, revenue estimate, actual)`.
    fn massive(rows: &[(&str, &str, Option<i64>, Option<i64>)]) -> Serve {
        let rows: Vec<Value> = rows
            .iter()
            .map(|(date, period, estimate, actual)| {
                json!({ "ticker": "AAPL", "date": date, "time": "16:30:00", "fiscal_year": 2025,
                    "fiscal_period": period, "estimated_eps": 1.0, "actual_eps": 1.1,
                    "estimated_revenue": estimate, "actual_revenue": actual })
            })
            .collect();
        Serve::Body(json!({ "rows": rows }))
    }

    fn ask(symbol: &str, at: Option<i64>) -> Get {
        let item = format!("equity:{symbol}").parse().expect("an equity");
        Get {
            from: Some(utc("2024-01-01")),
            at,
            ..Get::new(DataProduct::Earnings, vec![item], 2_000_000_000)
        }
    }

    fn read(plane: &Plane, g: &Get, policy: &Policy) -> Answer {
        futures_util::FutureExt::now_or_never(super::reference::answer(plane, g, policy, now()))
            .expect("a sync plane")
            .expect("an answer")
    }

    /// The first part's rows by report date.
    fn rows(answer: &Answer) -> HashMap<NaiveDate, Row> {
        super::rows_of(answer.parts[0].rows.batch().unwrap())
            .into_iter()
            .map(|r| (r.report_date.unwrap(), r))
            .collect()
    }

    fn actual(rows: &HashMap<NaiveDate, Row>, date: &str) -> (Option<Decimal>, Option<String>) {
        let r = &rows[&day(date)];
        (r.revenue_actual, r.revenue_actual_provider.clone())
    }

    fn estimate(rows: &HashMap<NaiveDate, Row>, date: &str) -> (Option<Decimal>, Option<String>) {
        let r = &rows[&day(date)];
        (r.revenue_estimate, r.revenue_estimate_provider.clone())
    }

    fn by(value: &str, provider: &str) -> (Option<Decimal>, Option<String>) {
        (Some(d(value)), Some(provider.into()))
    }

    /// AAPL's FY2025 on Yahoo's spine, the next report in 2030.
    fn aapl() -> Vec<Value> {
        vec![
            yahoo("AAPL", "2025-05-01", (1.62, Some(1.65)), None),
            yahoo("AAPL", "2025-07-31", (1.43, Some(1.57)), None),
            yahoo("AAPL", "2025-10-30", (1.77, Some(1.85)), None),
            yahoo("AAPL", "2026-01-29", (2.67, Some(2.84)), None),
            yahoo("AAPL", "2030-01-30", (2.5, None), Some(140_000_000_000)),
        ]
    }

    /// EDGAR's 10-Q quarters and the 10-K's derived Q4, a later restated
    /// vintage beside the first; FY2026 Q1 not yet filed.
    fn edgar() -> Serve {
        statements(
            "AAPL",
            &[
                ("2025-03-29", 91_359_000_000, "2025-05-02", false),
                ("2025-03-29", 91_000_000_000, "2025-08-01", true),
                ("2025-06-28", 90_036_000_000, "2025-08-01", false),
                ("2025-09-27", 100_000_000_000, "2025-10-31", false),
            ],
        )
    }

    /// Yahoo's statements, FY2026 Q1 included.
    fn yahoo_statements() -> Serve {
        statements(
            "AAPL",
            &[
                ("2025-06-28", 90_000_000_000, "2026-01-30", false),
                ("2025-12-27", 110_000_000_000, "2026-01-30", false),
            ],
        )
    }

    fn keyless() -> Plane {
        Plane::new(aapl())
            .serve(taji_edgar::provider(), DataProduct::Fundamentals, edgar())
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                yahoo_statements(),
            )
    }

    const NONE: (Option<Decimal>, Option<String>) = (None, None);

    /// Each reported quarter takes EDGAR's revenue, Yahoo's before the 10-Q;
    /// the next report Yahoo's estimate and no actual; no surprise off two
    /// providers; every row named Yahoo's.
    #[test]
    fn yahoo_and_edgar_fill_each_quarter_from_its_own_order() {
        let plane = keyless();
        let got = read(&plane, &ask("AAPL", None), &Policy::default());
        assert!(got.missing.is_empty() && got.parts.len() == 1, "{got:?}");
        let rows = rows(&got);
        assert_eq!(actual(&rows, "2025-05-01"), by("91359000000", "edgar"));
        assert_eq!(actual(&rows, "2025-07-31"), by("90036000000", "edgar"));
        assert_eq!(actual(&rows, "2025-10-30"), by("100000000000", "edgar"));
        assert_eq!(actual(&rows, "2026-01-29"), by("110000000000", "yahoo"));
        assert_eq!(actual(&rows, "2030-01-30"), NONE);
        assert_eq!(estimate(&rows, "2030-01-30"), by("140000000000", "yahoo"));
        for row in rows.values() {
            assert_eq!(row.provider.as_deref(), Some("yahoo"));
            assert_eq!(
                (row.revenue_surprise, row.revenue_surprise_pct),
                (None, None)
            );
        }
        assert_eq!(rows[&day("2025-05-01")].eps_surprise, Some(d("0.03")));
    }

    /// Each `periods_from` a provider's statement asks carried, in order:
    /// those of the store and vendor, and those read behind.
    fn periods(plane: &Plane, p: ProviderId) -> (Vec<Option<String>>, Vec<Option<String>>) {
        let from = |words: &BTreeMap<String, String>| words.get(super::PERIODS_FROM).cloned();
        let asked = (plane.words.lock().unwrap().iter())
            .filter(|(asked, _, words)| *asked == Some(p) && words.contains_key("kind"))
            .map(|(_, _, words)| from(words))
            .collect();
        let behind = (plane.behind.lock().unwrap().iter())
            .filter(|(asked, ..)| *asked == p)
            .map(|(_, ask, _)| from(&ask.words))
            .collect();
        (asked, behind)
    }

    /// Without its full read held, EDGAR is asked for the quarters ending
    /// from the spine's first report less 95 days alone, then the full read
    /// behind them; Yahoo, whose statements are one read, for all.
    #[test]
    fn edgar_is_asked_only_the_quarters_the_spine_takes() {
        let plane = keyless().narrow(taji_edgar::provider());
        let got = read(&plane, &ask("AAPL", None), &Policy::default());
        let from = Some("2025-01-26".to_string());
        assert_eq!(
            periods(&plane, taji_edgar::provider()),
            (vec![None, from.clone()], vec![from, None])
        );
        assert!(
            periods(&plane, taji_yahoo::provider())
                .0
                .iter()
                .all(Option::is_none)
        );
        assert_eq!(
            actual(&rows(&got), "2025-05-01"),
            by("91359000000", "edgar")
        );
    }

    /// EDGAR's full read held (Financials') answers whole: no quarters' read.
    #[test]
    fn a_held_full_read_answers_edgar_whole() {
        let plane = keyless();
        let got = read(&plane, &ask("AAPL", None), &Policy::default());
        assert_eq!(
            periods(&plane, taji_edgar::provider()),
            (vec![None, None], vec![None])
        );
        assert_eq!(
            actual(&rows(&got), "2025-05-01"),
            by("91359000000", "edgar")
        );
    }

    /// Yahoo's statements, whose ask no spine row shapes, are read behind
    /// before the spine is asked; a pinned read starts none.
    #[test]
    fn yahoo_statements_are_read_beside_the_spine() {
        let plane = keyless();
        read(&plane, &ask("AAPL", None), &Policy::default());
        let first = (plane.behind.lock().unwrap().iter())
            .find(|(p, ask, _)| *p == taji_yahoo::provider() && ask.words.contains_key("kind"))
            .map(|(.., before)| *before);
        assert_eq!(first, Some(0));

        let pinned = keyless();
        let yahoo = Policy {
            provider: Some(taji_yahoo::provider()),
            ..Policy::default()
        };
        read(&pinned, &ask("AAPL", None), &yahoo);
        assert!(pinned.behind.lock().unwrap().is_empty());
    }

    /// Massive's quarter on the spine's report date gives both figures and
    /// so the surprise; its estimate outranks Yahoo's; a row of Massive's more
    /// than [`SAME_REPORT_DAYS`] days off, or a fiscal year's, joins nothing.
    #[test]
    fn a_massive_pair_carries_its_surprise() {
        let plane = keyless().serve(
            taji_massive::provider(),
            DataProduct::Earnings,
            massive(&[
                (
                    "2025-07-31",
                    "Q3",
                    Some(85_300_000_000),
                    Some(90_040_000_000),
                ),
                ("2025-05-05", "Q2", Some(1), Some(2)),
                ("2025-10-30", "FY", Some(3), Some(4)),
                ("2030-01-30", "Q1", Some(141_000_000_000), None),
            ]),
        );
        let rows = rows(&read(&plane, &ask("AAPL", None), &Policy::default()));
        let q3 = &rows[&day("2025-07-31")];
        assert_eq!(actual(&rows, "2025-07-31"), by("90040000000", "massive"));
        assert_eq!(estimate(&rows, "2025-07-31"), by("85300000000", "massive"));
        assert_eq!(q3.revenue_surprise, Some(d("4740000000")));
        assert_eq!(q3.revenue_surprise_pct, Some(d("5.5569")));
        assert_eq!(actual(&rows, "2025-05-01"), by("91359000000", "edgar"));
        assert_eq!(estimate(&rows, "2025-05-01"), NONE);
        assert_eq!(actual(&rows, "2025-10-30"), by("100000000000", "edgar"));
        assert_eq!(estimate(&rows, "2025-10-30"), NONE);
        assert_eq!(estimate(&rows, "2030-01-30"), by("141000000000", "massive"));
        assert_eq!(rows[&day("2030-01-30")].revenue_surprise, None);
    }

    /// Massive's own revenue surprise rides its pair onto Yahoo's row, where
    /// Yahoo's EPS surprise stands; an actual of another provider's leaves the
    /// revenue surprise out.
    #[test]
    fn a_stated_surprise_rides_its_pair() {
        let report = |date: &str, actual: Option<i64>| {
            json!({ "ticker": "AAPL", "date": date, "time": "16:30:00", "fiscal_year": 2025,
                "fiscal_period": "Q3", "estimated_eps": 1.0, "actual_eps": 1.1,
                "eps_surprise": 0.1, "eps_surprise_percent": 0.1,
                "estimated_revenue": 1_000, "actual_revenue": actual,
                "revenue_surprise": 101, "revenue_surprise_percent": 0.101 })
        };
        let mut spine = aapl();
        spine[1]["surprise_pct"] = json!(9.75);
        let mut plane = keyless().serve(
            taji_massive::provider(),
            DataProduct::Earnings,
            Serve::Body(json!({ "rows": [
                report("2025-07-31", Some(1_100)),
                report("2025-10-30", None),
            ] })),
        );
        plane.spine = spine;
        let rows = rows(&read(&plane, &ask("AAPL", None), &Policy::default()));
        let surprises = |date: &str| {
            let r = &rows[&day(date)];
            (r.revenue_surprise, r.revenue_surprise_pct)
        };
        assert_eq!(surprises("2025-07-31"), (Some(d("101")), Some(d("10.1"))));
        let q3 = &rows[&day("2025-07-31")];
        assert_eq!(
            (q3.eps_surprise, q3.eps_surprise_pct),
            (Some(d("0.14")), Some(d("9.75")))
        );
        assert_eq!(estimate(&rows, "2025-10-30"), by("1000", "massive"));
        assert_eq!(actual(&rows, "2025-10-30"), by("100000000000", "edgar"));
        assert_eq!(surprises("2025-10-30"), (None, None));
    }

    /// COST's 12/12/12/16-week year: the quarter ended 2026-05-10 is the
    /// report of 2026-05-28, never 2026-03-05's.
    #[test]
    fn costs_third_quarter_is_its_may_report() {
        let plane = Plane::new(vec![
            yahoo("COST", "2026-03-05", (4.55, Some(4.58)), None),
            yahoo("COST", "2026-05-28", (4.9, Some(4.98)), None),
        ])
        .serve(
            taji_edgar::provider(),
            DataProduct::Fundamentals,
            statements(
                "COST",
                &[
                    ("2026-02-15", 60_000_000_000, "2026-03-11", false),
                    ("2026-05-10", 65_000_000_000, "2026-06-04", false),
                ],
            ),
        );
        let rows = rows(&read(&plane, &ask("COST", None), &Policy::default()));
        assert_eq!(actual(&rows, "2026-03-05"), by("60000000000", "edgar"));
        assert_eq!(actual(&rows, "2026-05-28"), by("65000000000", "edgar"));
    }

    /// A reported quarter no statement states yet is null, never the quarter
    /// before; a quarter whose first report after it is past 95 days joins
    /// none.
    #[test]
    fn an_unfiled_quarter_is_null_and_a_late_report_joins_none() {
        let december = || {
            statements(
                "AAPL",
                &[("2024-12-28", 120_000_000_000, "2025-01-31", false)],
            )
        };
        let plane = Plane::new(vec![
            yahoo("AAPL", "2025-01-30", (2.35, Some(2.4)), None),
            yahoo("AAPL", "2025-05-01", (1.62, Some(1.65)), None),
        ])
        .serve(
            taji_edgar::provider(),
            DataProduct::Fundamentals,
            december(),
        );
        let got = rows(&read(&plane, &ask("AAPL", None), &Policy::default()));
        assert_eq!(actual(&got, "2025-01-30"), by("120000000000", "edgar"));
        assert_eq!(actual(&got, "2025-05-01"), NONE);

        let late = Plane::new(vec![yahoo("AAPL", "2025-05-01", (1.62, Some(1.65)), None)]).serve(
            taji_edgar::provider(),
            DataProduct::Fundamentals,
            december(),
        );
        let got = rows(&read(&late, &ask("AAPL", None), &Policy::default()));
        assert_eq!(actual(&got, "2025-05-01"), NONE);
    }

    /// Read at an instant before the 10-Q, the quarter's revenue is absent
    /// while its EPS stands.
    #[test]
    fn a_statement_knowable_after_the_read_is_absent() {
        let plane = keyless();
        let got = read(
            &plane,
            &ask("AAPL", Some(utc("2025-05-02") - 3_600)),
            &Policy::default(),
        );
        let rows = rows(&got);
        assert_eq!(rows.len(), 1);
        assert_eq!(actual(&rows, "2025-05-01"), NONE);
        assert_eq!(rows[&day("2025-05-01")].eps_actual, Some(d("1.65")));
    }

    /// A candidate the store holds nothing of while its read runs behind is
    /// a `pending` part naming it, and the group's next provider fills; the
    /// EPS stands.
    #[test]
    fn a_cold_candidate_is_pending_and_the_next_provider_fills() {
        let plane = keyless().cold(taji_edgar::provider(), Behind::Running);
        let got = read(&plane, &ask("AAPL", None), &Policy::default());
        assert_eq!(got.parts.len(), 2, "{got:?}");
        let pending = &got.parts[1];
        assert_eq!(pending.provider, Some(taji_edgar::provider()));
        assert_eq!(pending.symbol, Some("equity:AAPL".parse().unwrap()));
        assert!(matches!(
            pending.error,
            Some(ReadError::Pending { provider: p, .. }) if p == taji_edgar::provider()
        ));
        let rows = rows(&got);
        assert_eq!(actual(&rows, "2025-05-01"), NONE);
        assert_eq!(actual(&rows, "2025-07-31"), by("90000000000", "yahoo"));
        assert_eq!(actual(&rows, "2026-01-29"), by("110000000000", "yahoo"));
        assert_eq!(rows[&day("2025-05-01")].eps_actual, Some(d("1.65")));
        assert!(!plane.fetched(taji_edgar::provider()));
    }

    /// `wait` reads every candidate inline: no read behind.
    #[test]
    fn wait_reads_every_candidate_inline() {
        let plane = keyless().cold(taji_edgar::provider(), Behind::Running);
        let wait = Policy {
            wait: true,
            ..Policy::default()
        };
        let got = read(&plane, &ask("AAPL", None), &wait);
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert!(plane.behind.lock().unwrap().is_empty());
        assert_eq!(
            actual(&rows(&got), "2025-05-01"),
            by("91359000000", "edgar")
        );
    }

    /// A key starts once a New York date, its state held; a new date starts
    /// it again.
    #[test]
    fn the_ledger_starts_a_key_once_a_date() {
        let ledger = super::Ledger::default();
        let key = super::key(taji_edgar::provider(), &ask("AAPL", None));
        assert_eq!(ledger.ask(&key, "2026-10-27"), None);
        assert_eq!(ledger.ask(&key, "2026-10-27"), Some(Behind::Running));
        ledger.land(key.clone(), "2026-10-27", Behind::Done);
        assert_eq!(ledger.ask(&key, "2026-10-27"), Some(Behind::Done));
        assert_eq!(ledger.ask(&key, "2026-10-28"), None);
        let other = super::key(taji_edgar::provider(), &ask("COST", None));
        assert_eq!(ledger.ask(&other, "2026-10-28"), None);
    }

    /// An unlinked or switched-off provider is passed over without a word;
    /// a vendor's own refusal rides an error part naming it, the rows still
    /// served.
    #[test]
    fn a_vendor_refusal_is_an_error_part_and_an_unlinked_one_none() {
        let off = keyless().serve(
            taji_massive::provider(),
            DataProduct::Earnings,
            Serve::Refuse(super::super::source::off(taji_massive::provider())),
        );
        let got = read(&off, &ask("AAPL", None), &Policy::default());
        assert_eq!(got.parts.len(), 1);
        assert_eq!(
            actual(&rows(&got), "2025-05-01"),
            by("91359000000", "edgar")
        );

        let failing = keyless().cold(
            taji_edgar::provider(),
            Behind::Refused(ReadError::Vendor {
                tried: Vec::new(),
                provider: taji_edgar::provider(),
                reason: "503".into(),
            }),
        );
        let got = read(&failing, &ask("AAPL", None), &Policy::default());
        assert!(failing.asked(taji_edgar::provider()) && !failing.fetched(taji_edgar::provider()));
        assert_eq!(got.parts.len(), 2);
        let error = &got.parts[1];
        assert_eq!(error.provider, Some(taji_edgar::provider()));
        assert_eq!(error.symbol, Some("equity:AAPL".parse().unwrap()));
        assert!(matches!(error.error, Some(ReadError::Vendor { .. })));
        assert_eq!(error.rows.batch().map(RecordBatch::num_rows), Some(0));
        let rows = rows(&got);
        assert_eq!(rows.len(), 5);
        assert_eq!(actual(&rows, "2025-05-01"), NONE);
        assert_eq!(actual(&rows, "2025-07-31"), by("90000000000", "yahoo"));
    }

    /// A statement row `(period, end, line, value, unit, fiscal year, quarter)`.
    type Statement = (Period, &'static str, Line, i64, Unit, i64, Option<i64>);

    /// One provider's statement rows of `symbol`, known 2025-06-15.
    fn lines(symbol: &str, rows: &[Statement]) -> Serve {
        let rows: Vec<fundamentals::Row> = rows
            .iter()
            .map(
                |(period, end, line, value, unit, year, quarter)| fundamentals::Row {
                    symbol: symbol.into(),
                    knowable_utc: utc("2025-06-15"),
                    kind: Some(FundamentalKind::Income),
                    period: Some(*period),
                    period_end_date: Some(day(end)),
                    fiscal_year: Some(*year),
                    fiscal_quarter: *quarter,
                    line: Some(*line),
                    value: Some(Decimal::from(*value)),
                    unit: Some(*unit),
                    ..Default::default()
                },
            )
            .collect();
        Serve::Rows(fundamentals::to_batch(&rows).unwrap())
    }

    fn fundamentals_ask(kind: &str) -> Get {
        Get {
            class: Some(InstrumentClass::Equity),
            words: [("kind".to_string(), kind.to_string())].into(),
            ..Get::new(
                DataProduct::Fundamentals,
                vec!["equity:COST".parse().unwrap()],
                2_000_000_000,
            )
        }
    }

    /// COST on EDGAR: two quarters and a year stating revenue alone.
    fn cost_edgar() -> Serve {
        use Period::{Annual, Quarterly};
        lines(
            "COST",
            &[
                (
                    Quarterly,
                    "2025-05-11",
                    Line::Revenue,
                    63_205,
                    Unit::USD,
                    2025,
                    Some(3),
                ),
                (
                    Quarterly,
                    "2025-02-16",
                    Line::Revenue,
                    63_723,
                    Unit::USD,
                    2025,
                    Some(2),
                ),
                (
                    Annual,
                    "2024-09-01",
                    Line::Revenue,
                    254_453,
                    Unit::USD,
                    2024,
                    None,
                ),
            ],
        )
    }

    /// COST on Yahoo in `unit`: its month ends, 20 days off EDGAR's quarter
    /// and one off its year; a quarter 40 days off EDGAR's February one.
    fn cost_yahoo(unit: Unit) -> Serve {
        use Period::{Annual, Quarterly};
        lines(
            "COST",
            &[
                (
                    Quarterly,
                    "2025-05-31",
                    Line::Revenue,
                    63_000,
                    unit,
                    2025,
                    Some(4),
                ),
                (
                    Quarterly,
                    "2025-05-31",
                    Line::OperatingIncome,
                    2_216,
                    unit,
                    2025,
                    Some(4),
                ),
                (
                    Quarterly,
                    "2025-03-28",
                    Line::OperatingIncome,
                    2_000,
                    unit,
                    2025,
                    Some(3),
                ),
                (
                    Annual,
                    "2024-08-31",
                    Line::OperatingIncome,
                    9_285,
                    unit,
                    2024,
                    None,
                ),
            ],
        )
    }

    fn statement_rows(answer: &Answer) -> Vec<fundamentals::Row> {
        super::derived::rows_of(answer.parts[0].rows.batch().unwrap())
    }

    /// `(period end, value, provider, fiscal quarter)` of `line`'s rows.
    fn on(
        rows: &[fundamentals::Row],
        line: Line,
    ) -> Vec<(NaiveDate, Decimal, String, Option<i64>)> {
        let mut got: Vec<_> = rows
            .iter()
            .filter(|r| r.line == Some(line) && r.period != Some(Period::Ttm))
            .map(|r| {
                (
                    r.period_end_date.unwrap(),
                    r.value.unwrap(),
                    r.provider.clone().unwrap(),
                    r.fiscal_quarter,
                )
            })
            .collect();
        got.sort();
        got
    }

    /// A line EDGAR leaves out fills from Yahoo's period 20 days off and its
    /// year one day off, on EDGAR's end and fiscal quarter; a Yahoo period 40
    /// days off fills none; EDGAR's own revenue stands.
    #[test]
    fn a_lacking_line_fills_from_the_nearest_period() {
        let plane = Plane::new(Vec::new())
            .serve(
                taji_edgar::provider(),
                DataProduct::Fundamentals,
                cost_edgar(),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                cost_yahoo(Unit::USD),
            );
        let got = read(&plane, &fundamentals_ask("income"), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        let rows = statement_rows(&got);
        let edgar = |end: &str, v: i64, q| (day(end), Decimal::from(v), "edgar".into(), q);
        assert_eq!(
            on(&rows, Line::Revenue),
            [
                edgar("2024-09-01", 254_453, None),
                edgar("2025-02-16", 63_723, Some(2)),
                edgar("2025-05-11", 63_205, Some(3)),
            ]
        );
        let yahoo = |end: &str, v: i64, q| (day(end), Decimal::from(v), "yahoo".into(), q);
        assert_eq!(
            on(&rows, Line::OperatingIncome),
            [
                yahoo("2024-09-01", 9_285, None),
                yahoo("2025-05-11", 2_216, Some(3))
            ]
        );
    }

    /// 2025's four quarters of `line`, each `(quarter, value)` held.
    fn quarters(line: Line, held: &[(i64, i64)]) -> Vec<Statement> {
        const ENDS: [&str; 4] = ["2025-03-31", "2025-06-30", "2025-09-30", "2025-12-31"];
        held.iter()
            .map(|&(q, v)| {
                (
                    Period::Quarterly,
                    ENDS[usize::try_from(q - 1).unwrap()],
                    line,
                    v,
                    Unit::USD,
                    2025,
                    Some(q),
                )
            })
            .collect()
    }

    /// `line`'s `ttm` rows as `(period end, value, provider)`.
    fn ttm_of(rows: &[fundamentals::Row], line: Line) -> Vec<(NaiveDate, Decimal, Option<String>)> {
        rows.iter()
            .filter(|r| r.line == Some(line) && r.period == Some(Period::Ttm))
            .map(|r| {
                (
                    r.period_end_date.unwrap(),
                    r.value.unwrap(),
                    r.provider.clone(),
                )
            })
            .collect()
    }

    /// EDGAR's 2025 revenue and `edgar_operating` quarters beside Yahoo's
    /// `yahoo_operating`, joined.
    fn joined_ttm(
        edgar_operating: &[(i64, i64)],
        yahoo_operating: &[(i64, i64)],
    ) -> Vec<fundamentals::Row> {
        let revenue = [(1, 100), (2, 110), (3, 120), (4, 130)];
        let edgar = [
            quarters(Line::Revenue, &revenue),
            quarters(Line::OperatingIncome, edgar_operating),
        ]
        .concat();
        let plane = Plane::new(Vec::new())
            .serve(
                taji_edgar::provider(),
                DataProduct::Fundamentals,
                lines("COST", &edgar),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                lines("COST", &quarters(Line::OperatingIncome, yahoo_operating)),
            );
        let rows = statement_rows(&read(
            &plane,
            &fundamentals_ask("income"),
            &Policy::default(),
        ));
        let taji = Some("taji".to_string());
        assert_eq!(
            ttm_of(&rows, Line::Revenue),
            [(day("2025-12-31"), Decimal::from(460), taji)],
            "off EDGAR's own quarters"
        );
        rows
    }

    /// A line Yahoo fills in all four quarters has their sum as its `ttm`,
    /// naming Taji, which summed them.
    #[test]
    fn a_filled_line_has_the_ttm_of_its_joined_quarters() {
        let rows = joined_ttm(&[], &[(1, 10), (2, 20), (3, 30), (4, 40)]);
        let taji = Some("taji".to_string());
        assert_eq!(
            ttm_of(&rows, Line::OperatingIncome),
            [(day("2025-12-31"), Decimal::from(100), taji)]
        );
    }

    /// EDGAR's three quarters and Yahoo's fourth sum to a `ttm` naming Taji;
    /// Yahoo's quarters EDGAR states never enter it.
    #[test]
    fn a_mixed_run_of_four_quarters_sums_naming_taji() {
        let rows = joined_ttm(
            &[(1, 11), (2, 12), (3, 13)],
            &[(1, 90), (2, 90), (3, 90), (4, 14)],
        );
        let taji = Some("taji".to_string());
        assert_eq!(
            ttm_of(&rows, Line::OperatingIncome),
            [(day("2025-12-31"), Decimal::from(50), taji)]
        );
    }

    /// `edgar`'s and `yahoo`'s income rows, joined.
    fn joined(edgar: &[Statement], yahoo: &[Statement]) -> Vec<fundamentals::Row> {
        let plane = Plane::new(Vec::new())
            .serve(
                taji_edgar::provider(),
                DataProduct::Fundamentals,
                lines("COST", edgar),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                lines("COST", yahoo),
            );
        statement_rows(&read(
            &plane,
            &fundamentals_ask("income"),
            &Policy::default(),
        ))
    }

    /// `line` over the twelve months to 2025-12-31.
    const fn year(line: Line, value: i64) -> Statement {
        (
            Period::Ttm,
            "2025-12-31",
            line,
            value,
            Unit::USD,
            2025,
            Some(4),
        )
    }

    /// A stated line stands over the one Taji works out, a `ttm` and a gross
    /// profit alike: EDGAR's `ttm` over a run whose fourth quarter Yahoo fills,
    /// and Yahoo's over Taji's off EDGAR's own quarters, which stand.
    #[test]
    fn a_stated_line_stands_over_tajis() {
        use Line::{CostOfRevenue, GrossProfit, OperatingIncome, Revenue};
        let filed = [
            quarters(Revenue, &[(1, 100), (2, 110), (3, 120), (4, 130)]),
            quarters(CostOfRevenue, &[(4, -50)]),
        ]
        .concat();
        let spine = [
            quarters(OperatingIncome, &[(1, 11), (2, 12), (3, 13)]),
            quarters(Revenue, &[(4, 130)]),
            vec![year(OperatingIncome, 77)],
        ]
        .concat();
        let stated = [
            quarters(Revenue, &[(4, 999)]),
            quarters(GrossProfit, &[(4, 81)]),
            vec![year(Revenue, 470)],
        ]
        .concat();
        for (case, edgar, yahoo, (line, value, whose), lists) in [
            (
                "EDGAR's over a filled quarter",
                &spine,
                quarters(OperatingIncome, &[(4, 14)]),
                (OperatingIncome, 77, "edgar"),
                vec![(
                    OperatingIncome,
                    vec![
                        (1, 11, "edgar"),
                        (2, 12, "edgar"),
                        (3, 13, "edgar"),
                        (4, 14, "yahoo"),
                    ],
                )],
            ),
            (
                "none stated",
                &filed,
                Vec::new(),
                (Revenue, 460, "taji"),
                vec![(GrossProfit, vec![(4, 80, "taji")])],
            ),
            (
                "Yahoo's over Taji's",
                &filed,
                stated,
                (Revenue, 470, "yahoo"),
                vec![
                    (GrossProfit, vec![(4, 81, "yahoo")]),
                    (
                        Revenue,
                        vec![
                            (1, 100, "edgar"),
                            (2, 110, "edgar"),
                            (3, 120, "edgar"),
                            (4, 130, "edgar"),
                        ],
                    ),
                ],
            ),
        ] {
            let rows = joined(edgar, &yahoo);
            let ttm = (
                day("2025-12-31"),
                Decimal::from(value),
                Some(whose.to_string()),
            );
            assert_eq!(ttm_of(&rows, line), [ttm], "{case}");
            for (line, held) in lists {
                let row = |(q, v, whose): (i64, i64, &str)| {
                    let (_, end, ..) = quarters(line, &[(q, v)])[0];
                    (day(end), Decimal::from(v), whose.to_string(), Some(q))
                };
                let held: Vec<_> = held.into_iter().map(row).collect();
                assert_eq!(on(&rows, line), held, "{case}: {line:?}");
            }
        }
    }

    /// A joined run with a quarter missing has no `ttm`: never a sum of three.
    #[test]
    fn a_gap_in_the_joined_quarters_gives_no_ttm() {
        let rows = joined_ttm(&[(1, 11)], &[(2, 20), (4, 40)]);
        assert!(ttm_of(&rows, Line::OperatingIncome).is_empty());
    }

    /// Yahoo's lines in another currency than EDGAR's never fill.
    #[test]
    fn a_unit_mismatch_never_fills() {
        let jpy = Unit::Money(taji_brokerage::reference::Currency::of_code("jpy").unwrap());
        let plane = Plane::new(Vec::new())
            .serve(
                taji_edgar::provider(),
                DataProduct::Fundamentals,
                cost_edgar(),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                cost_yahoo(jpy),
            );
        let rows = statement_rows(&read(
            &plane,
            &fundamentals_ask("income"),
            &Policy::default(),
        ));
        assert!(on(&rows, Line::OperatingIncome).is_empty());
        assert!(rows.iter().all(|r| r.provider.as_deref() == Some("edgar")));
    }

    /// `ratios` and a pinned read ask no other provider.
    #[test]
    fn ratios_and_a_pin_never_join() {
        let plane = Plane::new(Vec::new())
            .serve(
                taji_edgar::provider(),
                DataProduct::Fundamentals,
                cost_edgar(),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                cost_yahoo(Unit::USD),
            );
        read(&plane, &fundamentals_ask("ratios"), &Policy::default());
        assert!(!plane.asked(taji_yahoo::provider()));
        let pinned = Policy {
            provider: Some(taji_edgar::provider()),
            ..Policy::default()
        };
        let rows = statement_rows(&read(&plane, &fundamentals_ask("income"), &pinned));
        assert!(!plane.asked(taji_yahoo::provider()));
        assert!(on(&rows, Line::OperatingIncome).is_empty());
        assert!(rows.iter().all(|r| r.provider.as_deref() == Some("edgar")));
    }

    /// Yahoo holding nothing while its read runs behind is a `pending` part,
    /// asked of its store only; once it lands the refetch fills.
    #[test]
    fn a_cold_candidate_is_pending_then_fills_once_landed() {
        let plane = Plane::new(Vec::new())
            .serve(
                taji_edgar::provider(),
                DataProduct::Fundamentals,
                cost_edgar(),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Fundamentals,
                cost_yahoo(Unit::USD),
            )
            .cold(taji_yahoo::provider(), Behind::Running);
        let got = read(&plane, &fundamentals_ask("income"), &Policy::default());
        assert_eq!(got.parts.len(), 2, "{got:?}");
        let pending = &got.parts[1];
        assert_eq!(
            (pending.provider, pending.symbol.clone()),
            (
                Some(taji_yahoo::provider()),
                Some("equity:COST".parse().unwrap())
            )
        );
        assert!(matches!(
            pending.error,
            Some(ReadError::Pending { provider: p, .. }) if p == taji_yahoo::provider()
        ));
        assert_eq!(
            pending.rows.batch().map(RecordBatch::schema),
            Some(fundamentals::schema())
        );
        assert!(on(&statement_rows(&got), Line::OperatingIncome).is_empty());
        assert!(!plane.fetched(taji_yahoo::provider()));

        plane.cold.lock().unwrap().clear();
        let got = read(&plane, &fundamentals_ask("income"), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(on(&statement_rows(&got), Line::OperatingIncome).len(), 2);
    }

    /// The user's list leads each group's order, and the build's order fills
    /// what it leaves: Yahoo's estimate over Massive's, its actuals over
    /// EDGAR's where it states one, and a listed source that states no
    /// earnings figure leaves no hole.
    #[test]
    fn a_list_leads_each_group_and_the_next_fills_what_it_leaves() {
        let plane = |preferred: Vec<ProviderId>| {
            Plane {
                preferred,
                ..keyless()
            }
            .serve(
                taji_massive::provider(),
                DataProduct::Earnings,
                massive(&[("2030-01-30", "Q1", Some(141_000_000_000), None)]),
            )
        };
        let joined = |preferred| {
            let plane = plane(preferred);
            rows(&read(&plane, &ask("AAPL", None), &Policy::default()))
        };
        let unlisted = joined(Vec::new());
        assert_eq!(
            estimate(&unlisted, "2030-01-30"),
            by("141000000000", "massive")
        );
        assert_eq!(actual(&unlisted, "2025-07-31"), by("90036000000", "edgar"));
        // Alpaca reads no earnings.
        for list in [
            vec![taji_yahoo::provider()],
            vec![taji_alpaca::provider(), taji_yahoo::provider()],
        ] {
            let got = joined(list);
            assert_eq!(estimate(&got, "2030-01-30"), by("140000000000", "yahoo"));
            assert_eq!(actual(&got, "2025-07-31"), by("90000000000", "yahoo"));
            assert_eq!(actual(&got, "2025-05-01"), by("91359000000", "edgar"));
        }
    }

    /// A pin answers its provider's rows alone; a `prefer` still joins.
    #[test]
    fn a_pin_never_joins_and_a_prefer_does() {
        let plane = keyless();
        let pinned = Policy {
            provider: Some(taji_yahoo::provider()),
            ..Policy::default()
        };
        let got = rows(&read(&plane, &ask("AAPL", None), &pinned));
        assert!(!plane.asked(taji_edgar::provider()));
        assert!(got.values().all(|r| r.revenue_actual.is_none()));
        assert_eq!(estimate(&got, "2030-01-30"), by("140000000000", "yahoo"));

        let plane = keyless();
        let prefer = Policy {
            prefer: Some(taji_massive::provider()),
            ..Policy::default()
        };
        let got = rows(&read(&plane, &ask("AAPL", None), &prefer));
        assert!(plane.asked(taji_edgar::provider()));
        assert_eq!(actual(&got, "2025-05-01"), by("91359000000", "edgar"));
    }

    const ACTIONS: DataProduct = DataProduct::CorporateActions;

    /// `provider`'s AAPL `(caev, ex date, amount)` rows, knowable on their ex
    /// date; `""` states no ex date.
    fn actions(provider: ProviderId, rows: &[(Caev, &str, &str)]) -> Serve {
        let rows: Vec<corporate_actions::Row> = (rows.iter().enumerate())
            .map(|(i, (caev, ex, amount))| corporate_actions::Row {
                id: format!("{}:AAPL:{}:{i}", provider.wire(), caev.word()),
                symbol: "AAPL".into(),
                knowable_utc: if ex.is_empty() { 1 } else { utc(ex) },
                caev: Some(*caev),
                ex_date: (!ex.is_empty()).then(|| day(ex)),
                amount: Some(d(amount)),
                ..Default::default()
            })
            .collect();
        Serve::Rows(corporate_actions::to_batch(&rows).unwrap())
    }

    /// An unpinned AAPL `corporate_actions` read from `from` to `to`.
    fn actions_ask(from: &str, to: i64) -> Get {
        Get {
            from: Some(utc(from)),
            class: Some(InstrumentClass::Equity),
            ..Get::new(ACTIONS, vec!["equity:AAPL".parse().unwrap()], to)
        }
    }

    /// A plane walking `order` for an unpinned read.
    fn walking(order: &[ProviderId]) -> Plane {
        Plane {
            order: order.to_vec(),
            ..Plane::new(Vec::new())
        }
    }

    /// The first part's `(ex date, amount, provider)` rows, by ex date.
    fn told(answer: &Answer) -> Vec<(String, String, String)> {
        use arrow::array::{Array, AsArray, Decimal128Array};
        use arrow::datatypes::Date32Type;
        let batch = answer.parts[0].rows.batch().unwrap();
        let days = batch
            .column_by_name("ex_date")
            .unwrap()
            .as_primitive::<Date32Type>();
        let amounts = batch
            .column_by_name("amount")
            .unwrap()
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .unwrap();
        let providers = batch.column_by_name("provider").unwrap().as_string::<i32>();
        let mut got: Vec<_> = (0..batch.num_rows())
            .map(|i| {
                (
                    days.value_as_date(i).unwrap().to_string(),
                    taji_brokerage::read::dec_at(amounts, i)
                        .unwrap()
                        .normalize()
                        .to_string(),
                    providers.value(i).to_string(),
                )
            })
            .collect();
        got.sort();
        got
    }

    fn row(ex: &str, amount: &str, provider: &str) -> (String, String, String) {
        (ex.into(), amount.into(), provider.into())
    }

    /// Alpaca's corpus from 2016 the spine, Yahoo's whole history beside it:
    /// each key Alpaca lacks is added off Yahoo whole and named; a key both
    /// state is Alpaca's alone; a Yahoo row of no ex date is dropped.
    #[test]
    fn a_union_adds_each_absent_key_and_the_spine_wins_a_shared_one() {
        use Caev::{Dvca, Splf};
        let plane = walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
            .serve(
                taji_alpaca::provider(),
                ACTIONS,
                actions(
                    taji_alpaca::provider(),
                    &[(Dvca, "2016-02-04", "0.52"), (Dvca, "2024-08-12", "0.25")],
                ),
            )
            .serve(
                taji_yahoo::provider(),
                ACTIONS,
                actions(
                    taji_yahoo::provider(),
                    &[
                        (Dvca, "2012-08-09", "2.65"),
                        (Splf, "2014-06-09", "7"),
                        (Dvca, "2024-08-12", "0.2499"),
                        (Dvca, "", "1"),
                    ],
                ),
            );
        let got = read(
            &plane,
            &actions_ask("2010-01-01", 2_000_000_000),
            &Policy::default(),
        );
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(
            told(&got),
            [
                row("2012-08-09", "2.65", "yahoo"),
                row("2014-06-09", "7", "yahoo"),
                row("2016-02-04", "0.52", "alpaca"),
                row("2024-08-12", "0.25", "alpaca"),
            ]
        );
        assert_eq!(got.parts[0].count, 4);
    }

    /// Two spine rows on one key (a regular and a special dividend) both
    /// stand, and a candidate's row of that key adds none.
    #[test]
    fn a_spine_tie_adds_none() {
        use Caev::Dvca;
        let plane = walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
            .serve(
                taji_alpaca::provider(),
                ACTIONS,
                actions(
                    taji_alpaca::provider(),
                    &[(Dvca, "2012-08-09", "0.5"), (Dvca, "2012-08-09", "2")],
                ),
            )
            .serve(
                taji_yahoo::provider(),
                ACTIONS,
                actions(taji_yahoo::provider(), &[(Dvca, "2012-08-09", "2.5")]),
            );
        let got = read(
            &plane,
            &actions_ask("2010-01-01", 2_000_000_000),
            &Policy::default(),
        );
        assert_eq!(
            told(&got),
            [
                row("2012-08-09", "0.5", "alpaca"),
                row("2012-08-09", "2", "alpaca")
            ]
        );
    }

    /// A candidate the store holds nothing of while its read runs behind is
    /// a `pending` part of the product's schema, asked of its store only;
    /// once landed the refetch adds its rows.
    #[test]
    fn a_cold_union_candidate_is_pending_then_fills() {
        use Caev::Dvca;
        let plane = walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
            .serve(
                taji_alpaca::provider(),
                ACTIONS,
                actions(taji_alpaca::provider(), &[(Dvca, "2016-02-04", "0.52")]),
            )
            .serve(
                taji_yahoo::provider(),
                ACTIONS,
                actions(taji_yahoo::provider(), &[(Dvca, "2012-08-09", "2.65")]),
            )
            .cold(taji_yahoo::provider(), Behind::Running);
        let ask = actions_ask("2010-01-01", 2_000_000_000);
        let got = read(&plane, &ask, &Policy::default());
        assert_eq!(got.parts.len(), 2, "{got:?}");
        let pending = &got.parts[1];
        assert_eq!(
            (pending.provider, pending.symbol.clone()),
            (
                Some(taji_yahoo::provider()),
                Some("equity:AAPL".parse().unwrap())
            )
        );
        assert!(matches!(
            pending.error,
            Some(ReadError::Pending { provider: p, .. }) if p == taji_yahoo::provider()
        ));
        assert_eq!(
            pending.rows.batch().map(RecordBatch::schema),
            Some(corporate_actions::schema())
        );
        assert_eq!(told(&got), [row("2016-02-04", "0.52", "alpaca")]);
        assert!(!plane.fetched(taji_yahoo::provider()));

        plane.cold.lock().unwrap().clear();
        let got = read(&plane, &ask, &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(
            told(&got),
            [
                row("2012-08-09", "2.65", "yahoo"),
                row("2016-02-04", "0.52", "alpaca")
            ]
        );
    }

    /// The chart's five-year blocks of one symbol are keys of their own, so
    /// a second block is read behind the same day; one span asked twice is
    /// one key.
    #[test]
    fn a_second_span_the_same_day_is_read_behind() {
        let ledger = super::Ledger::default();
        let epoch = "2026-10-28/9";
        let first = super::key(
            taji_yahoo::provider(),
            &actions_ask("2010-01-01", utc("2014-12-31")),
        );
        let second = super::key(
            taji_yahoo::provider(),
            &actions_ask("2015-01-01", utc("2019-12-31")),
        );
        assert_eq!(ledger.ask(&first, epoch), None);
        assert_eq!(ledger.ask(&second, epoch), None);
        assert_eq!(ledger.ask(&first, epoch), Some(Behind::Running));
        let again = super::key(
            taji_yahoo::provider(),
            &actions_ask("2010-01-01", utc("2014-12-31") + 60),
        );
        assert_eq!(again, first);
    }

    /// A market read (no symbols) unions too: its candidate is read behind
    /// once, whole, a `pending` part while it runs; once landed its rows join
    /// the market part.
    #[test]
    fn a_market_read_is_read_behind() {
        use Caev::Splf;
        let plane = walking(&[taji_yahoo::provider(), taji_massive::provider()])
            .serve(
                taji_yahoo::provider(),
                ACTIONS,
                actions(taji_yahoo::provider(), &[(Splf, "2026-10-26", "2")]),
            )
            .serve(
                taji_massive::provider(),
                ACTIONS,
                actions(taji_massive::provider(), &[(Splf, "2026-10-27", "3")]),
            )
            .cold(taji_massive::provider(), Behind::Running);
        let market = Get {
            from: Some(utc("2026-10-26")),
            class: Some(InstrumentClass::Equity),
            ..Get::new(ACTIONS, Vec::new(), 2_000_000_000)
        };
        let got = read(&plane, &market, &Policy::default());
        assert_eq!(got.parts.len(), 2, "{got:?}");
        assert!(matches!(
            got.parts[1].error,
            Some(ReadError::Pending { provider: p, .. }) if p == taji_massive::provider()
        ));
        let behind = plane.behind.lock().unwrap().clone();
        assert_eq!(behind.len(), 1);
        assert_eq!(behind[0].0, taji_massive::provider());
        assert!(behind[0].1.symbols.is_empty());

        plane.cold.lock().unwrap().clear();
        let got = read(&plane, &market, &Policy::default());
        assert_eq!(
            told(&got),
            [
                row("2026-10-26", "2", "yahoo"),
                row("2026-10-27", "3", "massive")
            ]
        );
    }

    /// IBKR states only the next dividend as of now: a block ending before
    /// now never asks it, one reaching now does.
    #[test]
    fn a_now_only_candidate_is_not_asked_for_a_past_block() {
        use Caev::Dvca;
        let plane = walking(&[taji_alpaca::provider(), taji_ibkr::provider()])
            .serve(
                taji_alpaca::provider(),
                ACTIONS,
                actions(taji_alpaca::provider(), &[(Dvca, "2016-02-04", "0.52")]),
            )
            .serve(
                taji_ibkr::provider(),
                ACTIONS,
                actions(taji_ibkr::provider(), &[(Dvca, "2026-08-11", "0.26")]),
            );
        read(
            &plane,
            &actions_ask("2010-01-01", utc("2014-12-31")),
            &Policy::default(),
        );
        assert!(!plane.asked(taji_ibkr::provider()));
        read(
            &plane,
            &actions_ask("2025-01-01", 2_000_000_000),
            &Policy::default(),
        );
        assert!(plane.asked(taji_ibkr::provider()));
    }

    fn robinhood_provider() -> ProviderId {
        taji_robinhood::provider()
    }

    /// Robinhood's `(symbol, report date)` rows: EPS alone, no revenue.
    fn robinhood(rows: &[(&str, &str)]) -> Serve {
        let rows: Vec<Row> = (rows.iter())
            .map(|(symbol, date)| Row {
                symbol: (*symbol).into(),
                knowable_utc: 1,
                report_date: Some(day(date)),
                fiscal_period: Some("Q3".into()),
                eps_estimate: Some(d("1")),
                provider: Some(robinhood_provider().wire().into()),
                ..Default::default()
            })
            .collect();
        Serve::Rows(super::earnings::to_batch(&rows).unwrap())
    }

    /// The market's earnings week from 2026-10-26: Robinhood's AAPL and
    /// MSFT the spine, Yahoo's calendar AAPL's (revenue estimated) and
    /// NVDA's; statements and Massive served, though none reads a market week.
    fn market_week() -> Plane {
        Plane {
            order: vec![robinhood_provider(), taji_yahoo::provider()],
            ..Plane::new(vec![
                yahoo("AAPL", "2026-10-30", (1.8, None), Some(102_000_000_000)),
                yahoo("NVDA", "2026-10-28", (1.1, None), Some(50_000_000_000)),
            ])
        }
        .serve(
            robinhood_provider(),
            DataProduct::Earnings,
            robinhood(&[("AAPL", "2026-10-30"), ("MSFT", "2026-10-29")]),
        )
        .serve(taji_edgar::provider(), DataProduct::Fundamentals, edgar())
        .serve(
            taji_yahoo::provider(),
            DataProduct::Fundamentals,
            yahoo_statements(),
        )
        .serve(
            taji_massive::provider(),
            DataProduct::Earnings,
            massive(&[("2026-10-30", "Q4", Some(1), None)]),
        )
    }

    fn week(product: DataProduct) -> Get {
        Get {
            from: Some(utc("2026-10-26")),
            class: Some(InstrumentClass::Equity),
            ..Get::new(product, Vec::new(), 2_000_000_000)
        }
    }

    /// The first part's `(symbol, provider, revenue estimate, its provider)`.
    fn calendar(answer: &Answer) -> Vec<(String, String, Option<Decimal>, Option<String>)> {
        let mut got: Vec<_> = super::rows_of(answer.parts[0].rows.batch().unwrap())
            .into_iter()
            .map(|r| {
                (
                    r.symbol,
                    r.provider.unwrap(),
                    r.revenue_estimate,
                    r.revenue_estimate_provider,
                )
            })
            .collect();
        got.sort();
        got
    }

    /// A market week unions Yahoo's rows on (symbol, report date): its NVDA
    /// added whole and named, its AAPL Robinhood's, which takes Yahoo's
    /// revenue estimate named Yahoo's. No statement provider, nor Massive
    /// (no market calendar), is asked.
    #[test]
    fn a_market_week_unions_yahoo_and_fills_robinhoods_revenue() {
        let plane = market_week();
        let got = read(&plane, &week(DataProduct::Earnings), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        let (rh, yahoo) = (robinhood_provider().wire().to_string(), "yahoo".to_string());
        assert_eq!(
            calendar(&got),
            [
                (
                    "AAPL".into(),
                    rh.clone(),
                    Some(d("102000000000")),
                    Some(yahoo.clone())
                ),
                ("MSFT".into(), rh, None, None),
                (
                    "NVDA".into(),
                    yahoo.clone(),
                    Some(d("50000000000")),
                    Some(yahoo)
                ),
            ]
        );
        assert_eq!(got.parts[0].count, 3);
        assert!(!plane.asked(taji_edgar::provider()) && !plane.asked(taji_massive::provider()));
        assert!(!plane.asked_for(taji_yahoo::provider(), DataProduct::Fundamentals));
    }

    /// One report two vendors date a day apart (after-close, so one stamps
    /// the next day) is one row: Robinhood's, which takes Yahoo's revenue
    /// estimate.
    #[test]
    fn two_vendors_dating_one_report_days_apart_are_one_row() {
        let plane = Plane {
            order: vec![robinhood_provider(), taji_yahoo::provider()],
            ..Plane::new(vec![yahoo(
                "AAPL",
                "2026-10-31",
                (1.8, None),
                Some(102_000_000_000),
            )])
        }
        .serve(
            robinhood_provider(),
            DataProduct::Earnings,
            robinhood(&[("AAPL", "2026-10-30")]),
        );
        let got = read(&plane, &week(DataProduct::Earnings), &Policy::default());
        assert_eq!(
            calendar(&got),
            [(
                "AAPL".into(),
                robinhood_provider().wire().to_string(),
                Some(d("102000000000")),
                Some("yahoo".to_string())
            )]
        );
        assert_eq!(got.parts[0].count, 1);
    }

    /// The current week while Yahoo's market read runs behind (once, of no
    /// symbol) is Robinhood's rows and a `pending` part; once it lands, the
    /// week answers Yahoo's rows off its store, no vendor call.
    #[test]
    fn a_market_week_answers_yahoos_landed_rows_from_the_store() {
        let plane = market_week().cold(taji_yahoo::provider(), Behind::Running);
        let ask = week(DataProduct::Earnings);
        let got = read(&plane, &ask, &Policy::default());
        assert_eq!(got.parts.len(), 2, "{got:?}");
        assert!(matches!(
            got.parts[1].error,
            Some(ReadError::Pending { provider: p, .. }) if p == taji_yahoo::provider()
        ));
        assert_eq!(got.parts[1].symbol, None);
        assert_eq!(calendar(&got).len(), 2);
        let behind = plane.behind.lock().unwrap().clone();
        assert_eq!(behind.len(), 1);
        assert!(behind[0].0 == taji_yahoo::provider() && behind[0].1.symbols.is_empty());

        plane.cold.lock().unwrap().clear();
        let got = read(&plane, &ask, &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(calendar(&got).len(), 3);
        assert!(!plane.fetched(taji_yahoo::provider()));
    }

    /// A Massive FY row a symbol read unions into Robinhood's part keeps its
    /// own revenue, named off the row, not the part.
    #[test]
    fn a_rows_provider_is_its_own_not_its_parts() {
        let plane = walking(&[robinhood_provider(), taji_massive::provider()])
            .serve(
                robinhood_provider(),
                DataProduct::Earnings,
                robinhood(&[("AAPL", "2026-01-29")]),
            )
            .serve(
                taji_massive::provider(),
                DataProduct::Earnings,
                massive(&[("2025-10-30", "FY", Some(3), Some(4))]),
            );
        let got = read(&plane, &ask("AAPL", None), &Policy::default());
        let rows = rows(&got);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[&day("2025-10-30")].provider.as_deref(),
            Some("massive")
        );
        assert_eq!(estimate(&rows, "2025-10-30"), by("3", "massive"));
        assert_eq!(actual(&rows, "2025-10-30"), by("4", "massive"));
        assert_eq!(estimate(&rows, "2026-01-29"), NONE);
    }

    /// `provider`'s offerings `(symbol, listing date)`; `""` names none.
    fn offerings(rows: &[(&str, &str)]) -> Serve {
        let rows: Vec<ipos::Row> = (rows.iter())
            .map(|(symbol, date)| ipos::Row {
                symbol: (*symbol).into(),
                knowable_utc: 1,
                status: Some("expected".into()),
                listing_date: Some(day(date)),
                ..Default::default()
            })
            .collect();
        Serve::Rows(ipos::to_batch(&rows).unwrap())
    }

    /// The first part's `(symbol, listing date, provider)` rows.
    fn listed(answer: &Answer) -> Vec<(String, String, String)> {
        use arrow::array::AsArray;
        use arrow::datatypes::Date32Type;
        let batch = answer.parts[0].rows.batch().unwrap();
        let text = |name: &str| batch.column_by_name(name).unwrap().as_string::<i32>();
        let days = batch
            .column_by_name("listing_date")
            .unwrap()
            .as_primitive::<Date32Type>();
        let mut got: Vec<_> = (0..batch.num_rows())
            .map(|i| {
                (
                    text("symbol").value(i).to_string(),
                    days.value_as_date(i).unwrap().to_string(),
                    text("provider").value(i).to_string(),
                )
            })
            .collect();
        got.sort();
        got
    }

    /// IPOs union on the symbol alone: Yahoo's MSGR, postponed two days, is
    /// Massive's; its THCR is added whole and named.
    #[test]
    fn an_ipo_unions_on_its_symbol_across_a_moved_date() {
        let plane = walking(&[taji_massive::provider(), taji_yahoo::provider()])
            .serve(
                taji_massive::provider(),
                DataProduct::Ipos,
                offerings(&[("MSGR", "2026-10-27")]),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Ipos,
                offerings(&[("MSGR", "2026-10-29"), ("THCR", "2026-10-28")]),
            );
        let got = read(&plane, &week(DataProduct::Ipos), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        let row = |s: &str, d: &str, p: &str| (s.to_string(), d.to_string(), p.to_string());
        assert_eq!(
            listed(&got),
            [
                row("MSGR", "2026-10-27", "massive"),
                row("THCR", "2026-10-28", "yahoo")
            ]
        );
    }

    /// An `ipos` read of no class is read as its spine part's: its candidate
    /// is read behind at now, whole, a `pending` part of its schema meanwhile.
    #[test]
    fn an_unclassed_candidate_is_read_behind_at_now() {
        let plane = walking(&[taji_massive::provider(), taji_yahoo::provider()])
            .serve(
                taji_massive::provider(),
                DataProduct::Ipos,
                offerings(&[("MSGR", "2026-10-27")]),
            )
            .serve(
                taji_yahoo::provider(),
                DataProduct::Ipos,
                offerings(&[("THCR", "2026-10-28")]),
            )
            .cold(taji_yahoo::provider(), Behind::Running);
        let ask = Get {
            class: None,
            ..week(DataProduct::Ipos)
        };
        let got = read(&plane, &ask, &Policy::default());
        assert_eq!(got.parts.len(), 2, "{got:?}");
        assert!(matches!(
            got.parts[1].error,
            Some(ReadError::Pending { provider: p, .. }) if p == taji_yahoo::provider()
        ));
        assert_eq!(
            got.parts[1].rows.batch().map(RecordBatch::schema),
            Some(ipos::schema())
        );
        let behind = plane.behind.lock().unwrap().clone();
        assert_eq!(behind.len(), 1);
        assert!(behind[0].0 == taji_yahoo::provider() && behind[0].1.symbols.is_empty());
    }

    /// A symbol the spine left pending is still asked of each candidate: the
    /// first answering it is its part, and it leaves `missing`.
    #[test]
    fn a_symbol_the_spine_left_pending_is_filled_by_a_candidate() {
        use Caev::Dvca;
        let plane = walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
            .serve(
                taji_alpaca::provider(),
                ACTIONS,
                Serve::Missing(ReadError::Pending {
                    provider: taji_alpaca::provider(),
                    reason: "read behind".into(),
                }),
            )
            .serve(
                taji_yahoo::provider(),
                ACTIONS,
                actions(taji_yahoo::provider(), &[(Dvca, "2012-08-09", "2.65")]),
            );
        let got = read(
            &plane,
            &actions_ask("2010-01-01", 2_000_000_000),
            &Policy::default(),
        );
        assert!(got.missing.is_empty(), "{got:?}");
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(got.parts[0].provider, Some(taji_yahoo::provider()));
        assert_eq!(told(&got), [row("2012-08-09", "2.65", "yahoo")]);
    }

    /// The same for `earnings`, whose groups then join over the filled part.
    #[test]
    fn an_earnings_symbol_the_spine_left_pending_is_filled_by_a_candidate() {
        let plane = walking(&[robinhood_provider(), taji_massive::provider()])
            .serve(
                robinhood_provider(),
                DataProduct::Earnings,
                Serve::Missing(ReadError::Pending {
                    provider: robinhood_provider(),
                    reason: "read behind".into(),
                }),
            )
            .serve(
                taji_massive::provider(),
                DataProduct::Earnings,
                massive(&[("2025-05-01", "Q2", Some(3), Some(4))]),
            );
        let got = read(&plane, &ask("AAPL", None), &Policy::default());
        assert!(got.missing.is_empty(), "{got:?}");
        assert_eq!(
            got.parts[0].provider,
            Some(taji_massive::provider()),
            "{got:?}"
        );
        let rows = rows(&got);
        assert_eq!(rows.len(), 1);
        assert_eq!(actual(&rows, "2025-05-01"), by("4", "massive"));
    }

    const STATS: DataProduct = DataProduct::Statistics;

    /// SPY's `(day, stat, figure)` statistics rows, each stated at that UTC
    /// midnight and knowable at 21:00.
    fn stats(rows: &[(&str, Stat, &str)]) -> Serve {
        let rows: Vec<statistics::Row> = (rows.iter())
            .map(|(on, stat, price)| {
                let at = day(on).and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
                statistics::Row {
                    symbol: "SPY".into(),
                    ts_event: at * 1_000_000_000,
                    ts_init: (at + 21 * 3_600) * 1_000_000_000,
                    stat: Some(*stat),
                    price: Some(d(price)),
                    ..Default::default()
                }
            })
            .collect();
        Serve::Rows(statistics::to_batch(&rows).unwrap())
    }

    /// An unpinned SPY `statistics` read over November 2026 walking
    /// `served`'s providers in order, as `(stat, day, figure, provider)` rows.
    fn stats_read(served: &[(ProviderId, Serve)]) -> Vec<(String, String, String, String)> {
        use arrow::array::{Array, AsArray, Decimal128Array};
        let order: Vec<ProviderId> = served.iter().map(|(p, _)| *p).collect();
        let plane = (served.iter()).fold(walking(&order), |plane, (p, serve)| {
            plane.serve(*p, STATS, serve.clone())
        });
        let g = Get {
            from: Some(utc("2026-11-01")),
            class: Some(InstrumentClass::Equity),
            ..Get::new(STATS, vec!["equity:SPY".parse().unwrap()], now())
        };
        let got = read(&plane, &g, &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        let batch = got.parts[0].rows.batch().unwrap();
        let text = |name: &str| batch.column_by_name(name).unwrap().as_string::<i32>();
        let (stats, providers) = (text("stat"), text("provider"));
        let events = batch
            .column_by_name("ts_event")
            .unwrap()
            .as_primitive::<arrow::datatypes::Int64Type>();
        let prices = batch
            .column_by_name("price")
            .unwrap()
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .unwrap();
        let mut rows: Vec<_> = (0..batch.num_rows())
            .map(|i| {
                let on = chrono::DateTime::from_timestamp_nanos(events.value(i)).date_naive();
                (
                    stats.value(i).to_string(),
                    on.to_string(),
                    (taji_brokerage::read::dec_at(prices, i).unwrap())
                        .normalize()
                        .to_string(),
                    providers.value(i).to_string(),
                )
            })
            .collect();
        rows.sort();
        rows
    }

    fn stat(stat: &str, on: &str, price: &str, provider: &str) -> (String, String, String, String) {
        (stat.into(), on.into(), price.into(), provider.into())
    }

    /// A candidate refused behind a `statistics` read rides an error part of
    /// the statistics schema, so the answer's parts concatenate.
    #[test]
    fn a_refused_statistics_candidate_is_a_statistics_error_part() {
        let order = [taji_ibkr::provider(), taji_alpaca::provider()];
        let plane = walking(&order)
            .serve(order[0], STATS, stats(&[("2026-11-30", Stat::Iv, "0.2")]))
            .serve(
                order[1],
                STATS,
                Serve::Refuse(ReadError::RateLimited {
                    tried: Vec::new(),
                    provider: order[1],
                    rest_after: None,
                    reason: "rate limited".into(),
                }),
            );
        let g = Get {
            from: Some(utc("2026-11-01")),
            class: Some(InstrumentClass::Equity),
            ..Get::new(STATS, vec!["equity:SPY".parse().unwrap()], now())
        };
        let got = read(&plane, &g, &Policy::default());
        let error = (got.parts.iter())
            .find(|part| part.error.is_some())
            .expect("an error part");
        assert_eq!(error.provider, Some(order[1]));
        assert_eq!(error.rows.batch().unwrap().schema(), statistics::schema());
        assert_eq!(super::super::get::batch(STATS, &got).num_rows(), 1);
    }

    /// A union no candidate answers rows: the empty part names each candidate
    /// and why it added nothing.
    #[test]
    fn an_empty_union_names_each_candidate_tried() {
        let order = [taji_ibkr::provider(), taji_alpaca::provider()];
        let plane = walking(&order).serve(order[0], STATS, stats(&[])).serve(
            order[1],
            STATS,
            Serve::Refuse(ReadError::RateLimited {
                tried: Vec::new(),
                provider: order[1],
                rest_after: None,
                reason: "rate limited".into(),
            }),
        );
        let g = Get {
            from: Some(utc("2026-11-01")),
            class: Some(InstrumentClass::Equity),
            ..Get::new(STATS, vec!["equity:SPY".parse().unwrap()], now())
        };
        let got = read(&plane, &g, &Policy::default());
        let spine = (got.parts.iter())
            .find(|part| part.error.is_none())
            .expect("the spine part");
        assert_eq!(spine.count, 0);
        assert_eq!(
            spine.tried,
            [taji_brokerage::Tried {
                provider: order[1],
                why: "rate limited".into(),
            }]
        );
    }

    /// Alpaca states the volumes, IBKR the IV, the open interest and volumes
    /// of its own: each stat comes from the better-ranked provider holding
    /// it, every row named, each ratio off one provider's pair, so IBKR's
    /// put/call volume goes with its volumes.
    #[test]
    fn statistics_take_each_stat_from_the_best_ranked_holder() {
        use Stat::{CallOi, CallVolume, Iv, PutOi, PutVolume};
        let day = "2026-11-30";
        let got = stats_read(&[
            (
                taji_alpaca::provider(),
                stats(&[(day, CallVolume, "400"), (day, PutVolume, "500")]),
            ),
            (
                taji_ibkr::provider(),
                stats(&[
                    (day, Iv, "0.2"),
                    (day, CallOi, "1000"),
                    (day, PutOi, "800"),
                    (day, CallVolume, "999"),
                    (day, PutVolume, "1"),
                ]),
            ),
        ]);
        assert_eq!(
            got,
            [
                stat("call_oi", day, "1000", "ibkr"),
                stat("call_volume", day, "400", "alpaca"),
                stat("iv", day, "0.2", "ibkr"),
                stat("put_call_oi", day, "0.8", "ibkr"),
                stat("put_call_volume", day, "1.25", "alpaca"),
                stat("put_oi", day, "800", "ibkr"),
                stat("put_volume", day, "500", "alpaca"),
            ]
        );
    }

    /// Both state `iv`: the better-ranked one's rows alone, over its whole
    /// span. Its stated `iv_rank` beats the one IBKR derives off its 52-week
    /// range: rank decides, not stated or derived.
    #[test]
    fn a_stat_two_providers_hold_is_the_better_ranked_ones_whole() {
        use Stat::{Iv, IvHigh52w, IvLow52w, IvRank};
        let (before, last) = ("2026-11-27", "2026-11-30");
        let got = stats_read(&[
            (
                taji_alpaca::provider(),
                stats(&[(last, Iv, "0.2"), (last, IvRank, "12")]),
            ),
            (
                taji_ibkr::provider(),
                stats(&[
                    (before, Iv, "0.18"),
                    (last, Iv, "0.21"),
                    (last, IvLow52w, "0.1"),
                    (last, IvHigh52w, "0.3"),
                ]),
            ),
        ]);
        assert_eq!(
            got,
            [
                stat("iv", last, "0.2", "alpaca"),
                stat("iv_high_52w", last, "0.3", "ibkr"),
                stat("iv_low_52w", last, "0.1", "ibkr"),
                stat("iv_rank", last, "12", "alpaca"),
            ]
        );
    }

    const NEWS: DataProduct = DataProduct::News;

    /// AAPL stories `(id, url, headline, published)`; `""` states no url.
    fn stories(rows: &[(&str, &str, &str, i64)]) -> Serve {
        let rows: Vec<news::Row> = (rows.iter())
            .map(|(id, url, headline, at)| news::Row {
                id: (*id).into(),
                symbols: vec!["AAPL".into()],
                knowable_utc: *at,
                published_utc: *at,
                headline: (*headline).into(),
                url: (!url.is_empty()).then(|| (*url).into()),
                ..Default::default()
            })
            .collect();
        Serve::Rows(news::to_batch(&rows).unwrap())
    }

    /// An unpinned AAPL `news` read of `limit`, or a market one.
    fn news_ask(market: bool, limit: Option<usize>) -> Get {
        let symbols = if market {
            Vec::new()
        } else {
            vec!["equity:AAPL".parse().unwrap()]
        };
        Get {
            from: Some(utc("2025-01-01")),
            class: Some(InstrumentClass::Equity),
            limit,
            ..Get::new(NEWS, symbols, 2_000_000_000)
        }
    }

    /// The first part's `(id, provider)` rows in its order.
    fn headlines(answer: &Answer) -> Vec<(String, String)> {
        use arrow::array::AsArray;
        let batch = answer.parts[0].rows.batch().unwrap();
        let text = |name: &str| batch.column_by_name(name).unwrap().as_string::<i32>();
        (0..batch.num_rows())
            .map(|i| {
                (
                    text("id").value(i).to_string(),
                    text("provider").value(i).to_string(),
                )
            })
            .collect()
    }

    fn story(id: &str, provider: &str) -> (String, String) {
        (id.into(), provider.into())
    }

    /// One story per canonical URL across ids, or per folded headline on one
    /// UTC date; the same headline a day on is a story of its own; the spine
    /// keeps its copy whole; newest first, a tie in walk order.
    #[test]
    fn a_story_is_one_row_by_its_url_or_its_headline_on_its_day() {
        let (d1, d2, d3) = (utc("2025-03-03"), utc("2025-03-04"), utc("2025-03-05"));
        let plane = walking(&[
            taji_alpaca::provider(),
            taji_massive::provider(),
            taji_yahoo::provider(),
        ])
        .serve(
            taji_alpaca::provider(),
            NEWS,
            stories(&[
                (
                    "a1",
                    "https://www.benzinga.com/news/1",
                    "Apple Beats Estimates",
                    d1,
                ),
                ("a2", "", "Apple: iPhone Sales Up!", d2),
            ]),
        )
        .serve(
            taji_massive::provider(),
            NEWS,
            stories(&[
                (
                    "m1",
                    "http://WWW.Benzinga.com/news/1/?utm=x#top",
                    "Apple beats estimates, Benzinga says",
                    d1,
                ),
                ("m2", "https://other.com/2", "Something New", d2),
            ]),
        )
        .serve(
            taji_yahoo::provider(),
            NEWS,
            stories(&[
                (
                    "y1",
                    "https://finance.yahoo.com/a",
                    "apple iphone sales up",
                    d2 + 3_600,
                ),
                (
                    "y2",
                    "https://finance.yahoo.com/b",
                    "Apple Beats Estimates",
                    d3,
                ),
                ("y3", "https://finance.yahoo.com/c", "Something new.", d2),
            ]),
        );
        let got = read(&plane, &news_ask(false, None), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(
            headlines(&got),
            [
                story("y2", "yahoo"),
                story("a2", "alpaca"),
                story("m2", "massive"),
                story("a1", "alpaca"),
            ]
        );
    }

    /// The limit cuts the union, newest first, so a lower-ranked provider's
    /// newer stories stand over the spine's older ones.
    #[test]
    fn the_limit_cuts_the_union_newest_first() {
        let day = |d: &str| utc(&format!("2025-03-0{d}"));
        let plane = walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
            .serve(
                taji_alpaca::provider(),
                NEWS,
                stories(&[("a1", "", "One", day("1")), ("a2", "", "Two", day("2"))]),
            )
            .serve(
                taji_yahoo::provider(),
                NEWS,
                stories(&[("y3", "", "Three", day("3")), ("y4", "", "Four", day("4"))]),
            );
        let got = read(&plane, &news_ask(false, Some(3)), &Policy::default());
        assert_eq!(
            headlines(&got),
            [
                story("y4", "yahoo"),
                story("y3", "yahoo"),
                story("a2", "alpaca")
            ]
        );
        assert_eq!(got.parts[0].count, 3);
    }

    /// A clamped spine page takes only candidates inside the span it covers;
    /// cut to its limit it keeps its oldest, as it pages, and pages on from
    /// the first it drops.
    #[test]
    fn a_clamped_page_takes_only_its_span_and_pages_on() {
        let (t1, t2) = (utc("2025-03-03"), utc("2025-03-05"));
        let alpaca = |id: &str, at: i64| {
            json!({ "id": id, "headline": id, "symbols": ["AAPL"],
                "created_at": jiff::Timestamp::from_second(at).unwrap().to_string() })
        };
        let plane = walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
            .serve(
                taji_alpaca::provider(),
                NEWS,
                Serve::Body(json!({
                    "rows": [alpaca("a1", t1), alpaca("a2", t2)],
                    "clamped": true, "last_utc": t2,
                })),
            )
            .serve(
                taji_yahoo::provider(),
                NEWS,
                stories(&[
                    ("y1", "", "Inside", t1 + 10),
                    ("y2", "", "Past the page", t2 + 100),
                ]),
            );
        let got = read(&plane, &news_ask(false, Some(2)), &Policy::default());
        assert_eq!(
            headlines(&got),
            [story("y1", "yahoo"), story("a1", "alpaca")]
        );
        assert!(got.parts[0].clamped);
        assert_eq!(got.parts[0].through_utc, Some(t2));
    }

    /// A news candidate is read behind again each five minutes; while its
    /// re-read runs, the stories it holds answer, never `pending`.
    #[test]
    fn a_held_story_list_answers_while_its_five_minute_reread_runs() {
        let start = utc("2025-03-03") - utc("2025-03-03").rem_euclid(300);
        let (first, later) = (
            super::super::products::behind_epoch(NEWS, start),
            super::super::products::behind_epoch(NEWS, start + 300),
        );
        assert_eq!(
            first,
            super::super::products::behind_epoch(NEWS, start + 299)
        );
        let ledger = super::Ledger::default();
        let key = super::key(taji_yahoo::provider(), &news_ask(false, None));
        assert_eq!(ledger.ask(&key, &first), None);
        ledger.land(key.clone(), &first, Behind::Done);
        assert_eq!(ledger.ask(&key, &first), Some(Behind::Done));
        assert_eq!(ledger.ask(&key, &later), None, "read again");

        let plane = Plane {
            rereading: vec![taji_yahoo::provider()],
            ..walking(&[taji_alpaca::provider(), taji_yahoo::provider()])
        }
        .serve(
            taji_alpaca::provider(),
            NEWS,
            stories(&[("a1", "", "One", utc("2025-03-03"))]),
        )
        .serve(
            taji_yahoo::provider(),
            NEWS,
            stories(&[("y1", "", "Two", utc("2025-03-04"))]),
        );
        let got = read(&plane, &news_ask(false, None), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(
            headlines(&got),
            [story("y1", "yahoo"), story("a1", "alpaca")]
        );
        assert_eq!(plane.behind.lock().unwrap()[0].0, taji_yahoo::provider());
        assert!(!plane.fetched(taji_yahoo::provider()));
    }

    /// The market feed unions Alpaca's and Massive's stories, one per URL.
    #[test]
    fn the_market_feed_unions_alpaca_and_massive() {
        let plane = walking(&[taji_alpaca::provider(), taji_massive::provider()])
            .serve(
                taji_alpaca::provider(),
                NEWS,
                stories(&[("a1", "https://x.com/1", "One", utc("2025-03-03"))]),
            )
            .serve(
                taji_massive::provider(),
                NEWS,
                stories(&[
                    ("m1", "https://x.com/1", "One, again", utc("2025-03-03")),
                    ("m2", "https://x.com/2", "Two", utc("2025-03-04")),
                ]),
            );
        let got = read(&plane, &news_ask(true, None), &Policy::default());
        assert_eq!(got.parts.len(), 1, "{got:?}");
        assert_eq!(got.parts[0].symbol, None);
        assert_eq!(
            headlines(&got),
            [story("m2", "massive"), story("a1", "alpaca")]
        );
    }

    /// A URL two of one provider's stories share (Benzinga's quote page over
    /// its briefs) is no story's: another provider's brief under it stands.
    #[test]
    fn a_url_two_stories_share_names_neither() {
        let quote = "https://www.benzinga.com/quote/AAPL";
        let at = utc("2025-03-03");
        let plane = walking(&[taji_alpaca::provider(), taji_massive::provider()])
            .serve(
                taji_alpaca::provider(),
                NEWS,
                stories(&[("a1", quote, "One", at), ("a2", quote, "Two", at + 60)]),
            )
            .serve(
                taji_massive::provider(),
                NEWS,
                stories(&[("m1", quote, "Three", at + 120)]),
            );
        let got = read(&plane, &news_ask(false, None), &Policy::default());
        assert_eq!(
            headlines(&got),
            [
                story("m1", "massive"),
                story("a2", "alpaca"),
                story("a1", "alpaca")
            ]
        );
    }

    /// `provider`'s search rows, an equity each.
    fn found(provider: ProviderId, symbols: &[&str], served_by: &[&str]) -> Serve {
        let rows: Vec<search::Row> = (symbols.iter())
            .map(|symbol| search::Row {
                symbol: (*symbol).into(),
                knowable_utc: 1,
                provider: Some(provider.wire().into()),
                class: Some("equity".into()),
                served_by: served_by.iter().map(ToString::to_string).collect(),
                ..Default::default()
            })
            .collect();
        Serve::Rows(search::to_batch(&rows).unwrap())
    }

    /// `limit` and the words of a search for `AAP` read over Alpaca then
    /// Massive: `(symbol, provider, served_by)` per row.
    fn searched(limit: Option<usize>, massive: &[&str]) -> Vec<(String, String, usize)> {
        use arrow::array::{AsArray, ListArray};
        let plane = walking(&[taji_alpaca::provider(), taji_massive::provider()])
            .serve(
                taji_alpaca::provider(),
                DataProduct::Search,
                found(
                    taji_alpaca::provider(),
                    &["AAPL", "AAPU"],
                    &["alpaca", "massive"],
                ),
            )
            .serve(
                taji_massive::provider(),
                DataProduct::Search,
                found(taji_massive::provider(), massive, &[]),
            );
        let mut g = Get {
            class: Some(InstrumentClass::Equity),
            limit,
            ..Get::new(DataProduct::Search, Vec::new(), now())
        };
        g.words.insert("search".into(), "AAP".into());
        let got = read(&plane, &g, &Policy::default());
        let batch = got.parts[0].rows.batch().expect("rows");
        assert_eq!(got.parts[0].count, batch.num_rows());
        let text = |name: &str| batch.column_by_name(name).unwrap().as_string::<i32>();
        let served = batch.column_by_name("served_by").unwrap();
        let served: &ListArray = served.as_list();
        (0..batch.num_rows())
            .map(|i| {
                (
                    text("symbol").value(i).to_string(),
                    text("provider").value(i).to_string(),
                    served.value(i).len(),
                )
            })
            .collect()
    }

    fn hit(symbol: &str, provider: &str) -> (String, String, usize) {
        (symbol.to_string(), provider.to_string(), 2)
    }

    /// A search unions on the row's class and bare symbol: Alpaca's rows lead
    /// in their order, Massive's AAPB follows, its `$aapl` a duplicate; an
    /// added row says who charts its class as the spine's do.
    #[tokio::test]
    async fn a_search_unions_on_the_rows_class_and_symbol() {
        assert_eq!(
            searched(None, &["$aapl", "AAPB"]),
            [
                hit("AAPL", "alpaca"),
                hit("AAPU", "alpaca"),
                hit("AAPB", "massive")
            ]
        );
    }

    /// A search's `limit`, else its 25, holds across the union.
    #[tokio::test]
    async fn a_unioned_search_holds_its_limit() {
        assert_eq!(
            searched(Some(2), &["AAPB"]),
            [hit("AAPL", "alpaca"), hit("AAPU", "alpaca")]
        );
        let many: Vec<String> = (0..30).map(|i| format!("A{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(searched(None, &many).len(), 25);
    }

    fn search_for(limit: Option<usize>) -> Get {
        let mut g = Get {
            class: Some(InstrumentClass::Equity),
            limit,
            ..Get::new(DataProduct::Search, Vec::new(), now())
        };
        g.words.insert("search".into(), "AAP".into());
        g
    }

    fn spine_of_two() -> Serve {
        found(taji_alpaca::provider(), &["AAPL", "AAPU"], &["alpaca"])
    }

    fn symbols_of(answer: &Answer) -> Vec<String> {
        use arrow::array::AsArray;
        let batch = answer.parts[0].rows.batch().expect("rows");
        let column = batch.column_by_name("symbol").unwrap().as_string::<i32>();
        (0..batch.num_rows())
            .map(|i| column.value(i).to_string())
            .collect()
    }

    /// A stalled candidate holds a search for its deadline and no longer,
    /// while one that answered in time keeps its rows, and the late one
    /// leaves no error.
    #[tokio::test(start_paused = true)]
    async fn a_stalled_search_candidate_leaves_the_answer_at_the_deadline() {
        for policy in [
            Policy::default(),
            Policy {
                wait: true,
                ..Policy::default()
            },
        ] {
            let plane = walking(&[
                taji_alpaca::provider(),
                taji_massive::provider(),
                taji_databento::provider(),
            ])
            .serve(taji_alpaca::provider(), DataProduct::Search, spine_of_two())
            .serve(taji_massive::provider(), DataProduct::Search, Serve::Stall)
            .serve(
                taji_databento::provider(),
                DataProduct::Search,
                found(taji_databento::provider(), &["AAPB"], &[]),
            );
            let start = tokio::time::Instant::now();
            let got = tokio::time::timeout(
                std::time::Duration::from_secs(60),
                super::reference::answer(&plane, &search_for(None), &policy, now()),
            )
            .await
            .expect("the deadline answers")
            .expect("an answer");
            assert_eq!(start.elapsed(), std::time::Duration::from_secs(1));
            assert_eq!(symbols_of(&got), ["AAPL", "AAPU", "AAPB"]);
            assert_eq!(got.parts.len(), 1);
        }
    }

    /// A `first` read answers the spine at once, a stalled candidate unasked.
    #[tokio::test(start_paused = true)]
    async fn a_first_search_answers_the_spine_at_once_and_asks_no_candidate() {
        let plane = walking(&[taji_alpaca::provider(), taji_massive::provider()])
            .serve(taji_alpaca::provider(), DataProduct::Search, spine_of_two())
            .serve(taji_massive::provider(), DataProduct::Search, Serve::Stall);
        let policy = Policy {
            first: true,
            ..Policy::default()
        };
        let start = tokio::time::Instant::now();
        let got = super::reference::answer(&plane, &search_for(None), &policy, now())
            .await
            .expect("an answer");
        assert_eq!(start.elapsed(), std::time::Duration::ZERO);
        assert_eq!(symbols_of(&got), ["AAPL", "AAPU"]);
        assert!(
            (plane.asked.lock().unwrap().iter())
                .all(|(p, ..)| *p != Some(taji_massive::provider())),
            "Massive was asked"
        );
    }

    /// A spine already at the limit asks no candidate.
    #[tokio::test]
    async fn a_full_search_spine_asks_no_candidate() {
        let plane = walking(&[taji_alpaca::provider(), taji_massive::provider()])
            .serve(taji_alpaca::provider(), DataProduct::Search, spine_of_two())
            .serve(taji_massive::provider(), DataProduct::Search, Serve::Stall);
        let got = read(&plane, &search_for(Some(2)), &Policy::default());
        assert_eq!(symbols_of(&got), ["AAPL", "AAPU"]);
        assert!(plane.behind.lock().unwrap().is_empty());
        assert!(
            (plane.asked.lock().unwrap().iter())
                .all(|(p, ..)| *p != Some(taji_massive::provider())),
            "Massive was asked"
        );
    }

    /// A candidate's refusal adds no error to a search answer.
    #[tokio::test]
    async fn a_refused_search_candidate_adds_no_error() {
        let refused = ReadError::RateLimited {
            tried: Vec::new(),
            provider: taji_massive::provider(),
            rest_after: None,
            reason: "busy".into(),
        };
        let plane = walking(&[taji_alpaca::provider(), taji_massive::provider()])
            .serve(taji_alpaca::provider(), DataProduct::Search, spine_of_two())
            .serve(
                taji_massive::provider(),
                DataProduct::Search,
                Serve::Refuse(refused),
            );
        let got = read(&plane, &search_for(None), &Policy::default());
        assert_eq!(symbols_of(&got), ["AAPL", "AAPU"]);
        assert_eq!(got.parts.len(), 1);
    }
}
