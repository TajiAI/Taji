//! The typed reference and tick reads: `instrument`, `search`,
//! `fundamentals`, `news`, `corporate_actions`, `earnings`, `filings`,
//! `filing_sections`, `insider_trades`, `holdings`, `ownership_stakes`,
//! `executive_comp`, `political_trades`, `estimates`, `ratings`, `transcripts`,
//! `ipos`, `screener`, `statistics`,
//! `imbalance`, `status` and `depth` off a source's body through that
//! source's mapper into its Arrow rows (`details` is composed typed,
//! [`super::details`]; a `trades` or `quotes` span is typed by
//! [`super::Hub::fetch`]), and every row cut at the read's instant on
//! `knowable_utc`, a tick row on `ts_init`. [`super::Hub::fetch`]
//! keeps the bodies, which the kernel's own readers (an instrument's facts,
//! the details composition) take; only [`super::Hub::get`] answers rows. A
//! `fundamentals` answer adds the figures its cut rows do not state, computed
//! by the kernel and naming it ([`super::derived`]), `ratios` off daily closes
//! at the cut too, and keeps only the asked kind's rows; `target_upside` is a
//! now figure, so a read at a past instant has none. A `statistics` answer
//! adds the ratios and ranks the kernel derives off its own provider's rows
//! ([`option_stats`]). An `earnings` row names its provider and carries its
//! surprise, its source's own where it states one, else computed off its own
//! estimate and actual; an unpinned read unions every linked provider's rows
//! ([`super::join::union`]), then joins their revenue ([`super::join`]). A
//! `corporate_actions`, `ipos` or `news` row names its provider, unioned the
//! same. A `holdings` body's `summary` figures ride its batch's schema
//! metadata ([`summarized`]). A `constituents` part, its member source's
//! rows, is joined on listings and quotes ([`super::constituents`]). A row
//! naming a symbol names it as an item of the part's class ([`itemed`]); one
//! the class's grammar refuses is dropped and named in the part's `summary`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use arrow::array::{Array, AsArray, BooleanArray, RecordBatch};
use arrow::datatypes::{Date32Type, Int64Type};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::{Caev, FundamentalKind};
use taji_brokerage::reference::{
    constituents, corporate_actions, depth, earnings, estimates, executive_comp, filing_sections,
    filings, fundamentals, holdings, imbalance, index_daily, insider_trades, instrument, ipos,
    news, option_flow, ownership_stakes, political_trades, ratings, screener, search, statistics,
    status, transcripts,
};
use taji_brokerage::{
    Answer, DataProduct, Get, InstrumentClass, Policy, ProviderId, ReadError, Rows, Subject,
};
use taji_types::{Adjustment, Timeframe};

use super::store::Paid;
use super::{HistoryPlane, derived, plugin, products};
pub(crate) use taji_plugin::vendor::read::stated_item;

mod insiders;
mod option_stats;
pub use taji_plugin::vendor::read::{VENUES, exchange_name};

/// The products answered as reference rows.
pub const PRODUCTS: [DataProduct; 21] = [
    DataProduct::Instrument,
    DataProduct::Search,
    DataProduct::Details,
    DataProduct::Fundamentals,
    DataProduct::News,
    DataProduct::CorporateActions,
    DataProduct::Earnings,
    DataProduct::Filings,
    DataProduct::FilingSections,
    DataProduct::InsiderTrades,
    DataProduct::Holdings,
    DataProduct::OwnershipStakes,
    DataProduct::ExecutiveComp,
    DataProduct::PoliticalTrades,
    DataProduct::Estimates,
    DataProduct::Ratings,
    DataProduct::Transcripts,
    DataProduct::Screener,
    DataProduct::Ipos,
    DataProduct::IndexDaily,
    DataProduct::Constituents,
];

/// The tick products answered as rows, cut on `ts_init`: these four, and a
/// `trades` or `quotes` span ([`answers`]).
pub const TICKS: [DataProduct; 4] = [
    DataProduct::Statistics,
    DataProduct::Imbalance,
    DataProduct::Status,
    DataProduct::Depth,
];

/// The products whose rows [`answer`] keeps by the ask's own words, so cuts at
/// its `limit` after them: their body comes uncut.
pub(super) const WORDED: [DataProduct; 2] =
    [DataProduct::InsiderTrades, DataProduct::PoliticalTrades];

/// Whether [`answer`] answers `g`: a reference or tick product, a `trades` or
/// `option_flow` span, a `quotes` span, or a plugin's own product.
#[must_use]
pub fn answers(g: &Get) -> bool {
    PRODUCTS.contains(&g.product)
        || TICKS.contains(&g.product)
        || matches!(g.product, DataProduct::Trades | DataProduct::OptionFlow)
        || (g.product == DataProduct::Quotes && g.from.is_some())
        || matches!(g.product, DataProduct::Registered(_))
}

/// `g` as reference rows at `now`: [`HistoryPlane::fetch`]'s parts, each
/// typed and cut where its rows become knowable. A read at an instant more
/// than [`products::NOW_SLACK`] past asks the walk at it, so a now-only
/// provider refuses it; any other is a read at now, cut at `now` (a cursor's
/// page at its first page's), a vendor answer landing during it known at `now`. A span's instant is its `at`: its `to` bounds
/// the events, not when they became known.
///
/// # Errors
/// The read's refusal of the whole ask.
pub(crate) async fn answer<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
    now: i64,
) -> Result<Answer, ReadError> {
    answered(plane, g, policy, now, true).await
}

/// [`answer`] as its provider states it: `fundamentals` rows without the
/// kernel's figures, and nothing joined. A join's candidate reads it.
///
/// # Errors
/// As [`answer`].
pub(crate) async fn stated<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
    now: i64,
) -> Result<Answer, ReadError> {
    answered(plane, g, policy, now, false).await
}

async fn answered<P: HistoryPlane + ?Sized>(
    plane: &P,
    g: &Get,
    policy: &Policy,
    now: i64,
    figured: bool,
) -> Result<Answer, ReadError> {
    if g.product == DataProduct::Constituents {
        super::constituents::asked(g)?;
    }
    // `after` is the kernel's word: no provider reads it.
    let after = match g
        .words
        .get("after")
        .filter(|_| g.product == DataProduct::Statistics)
    {
        Some(word) => Some(
            word.parse::<jiff::civil::Date>()
                .map_err(|_| ReadError::BadAsk {
                    reason: format!("after {word}: YYYY-MM-DD"),
                })?,
        ),
        None => None,
    };
    let unworded;
    let g = if after.is_some() {
        let mut words = g.words.clone();
        words.remove("after");
        unworded = Get { words, ..g.clone() };
        &unworded
    } else {
        g
    };
    let instant = g.at.unwrap_or(g.to);
    let past = (instant < now - products::NOW_SLACK).then_some(instant);
    let mut words = g.words.clone();
    if let (None, Some(at)) = (g.from, past) {
        words.insert("to".into(), at.to_string());
    }
    let read = Get {
        class: g.class,
        adjustment: g.adjustment,
        session: g.session,
        words,
        // A fund's file is in no stated order: its cut is by weight, in the join.
        limit: g.limit.filter(|_| g.product != DataProduct::Constituents),
        from: g.from,
        at: Some(taji_types::clock::now().as_second()),
        ..Get::new(g.product, g.symbols.clone(), g.to)
    };
    if figured && !g.symbols.is_empty() {
        super::join::ahead(plane, g, policy, now);
    }
    let mut answer = match plane.fetch(&read, policy, &Paid::default()).await {
        Ok(answer) => answer,
        // A provider with chains but no `statistics` still answers `implied_move`:
        // the refusal is each symbol's stated rows', not the read's.
        Err(error) if after.is_some() && figured && !matches!(error, ReadError::BadAsk { .. }) => {
            Answer {
                product: g.product,
                parts: Vec::new(),
                missing: (g.symbols.iter())
                    .map(|symbol| taji_brokerage::Missing {
                        product: g.product,
                        symbol: symbol.clone(),
                        timeframe: None,
                        error: error.clone(),
                    })
                    .collect(),
            }
        }
        Err(error) => return Err(error),
    };
    let past_cut = past_cut(g, now);
    let cut = past_cut.unwrap_or(now);
    let mut parts = Vec::new();
    let mut told = std::collections::HashSet::new();
    for mut part in std::mem::take(&mut answer.parts) {
        let mut insiders = None;
        let typed = match std::mem::replace(&mut part.rows, Rows::Native(Vec::new())) {
            Rows::Batch(batch) => Ok(batch),
            Rows::Native(mut bodies) if !bodies.is_empty() => {
                let mut body = bodies.swap_remove(0);
                // At now, a vendor answer landing during the read is known at
                // it; a stored answer or a past read keeps its stamp, so its cut holds.
                if past_cut.is_none()
                    && part.source == taji_brokerage::Source::Vendor
                    && let Some(fetched) = body["fetched_at_utc"].as_i64()
                {
                    body["fetched_at_utc"] = fetched.min(cut).into();
                }
                if past_cut.is_none()
                    && matches!(g.product, DataProduct::Registered(_))
                    && let Some(rows) = body["rows"].as_array_mut()
                {
                    for row in rows {
                        if let Some(known) = row["knowable_utc"].as_i64() {
                            row["knowable_utc"] = known.min(cut).into();
                        }
                    }
                }
                if g.product == DataProduct::InsiderTrades {
                    insiders = Some(body.clone());
                }
                // A clamped range page pages on from its last row's next second.
                if body["clamped"] == true {
                    part.clamped = true;
                    part.through_utc = body["last_utc"].as_i64().map(|last| last + 1);
                }
                if TICKS.contains(&g.product) {
                    named(&mut body, part.symbol.as_ref());
                }
                if g.product == DataProduct::Holdings {
                    holdings_figures(plane, &mut body, part.provider, cut, policy).await;
                }
                match part.class {
                    Some(class) => typed(g.product, class, part.provider, &body),
                    None => Err("a reference part of no class".to_string()),
                }
            }
            Rows::Native(_) => Err("no body".to_string()),
            _ => Err("not a reference body".to_string()),
        };
        let typed = match (typed, plane.hub()) {
            (Ok(members), Some(hub)) if g.product == DataProduct::Constituents && figured => {
                hub.constituents(&members, part.provider, g.limit, cut, policy)
                    .await
            }
            (typed, _) => typed,
        };
        match typed {
            Ok(batch) => {
                let mut batch = known(g.product, &batch, cut)?;
                if matches!(g.product, DataProduct::News | DataProduct::CorporateActions) {
                    batch = untold(&batch, &mut told);
                }
                if matches!(
                    g.product,
                    DataProduct::CorporateActions
                        | DataProduct::Ipos
                        | DataProduct::News
                        | DataProduct::Estimates
                        | DataProduct::Ratings
                        | DataProduct::Transcripts
                ) {
                    batch = provided(&batch, part.provider);
                }
                if g.product == DataProduct::Fundamentals
                    && let Some(class) = part.class
                {
                    let kind = g
                        .words
                        .get("kind")
                        .and_then(|k| FundamentalKind::of_word(k));
                    batch = derive(
                        plane,
                        &batch,
                        (class, part.provider),
                        (cut, past_cut.is_none(), figured),
                        kind,
                        policy,
                    )
                    .await;
                }
                if g.product == DataProduct::Statistics {
                    if figured {
                        batch = option_stats::figured(
                            plane,
                            batch,
                            &part,
                            (cut, past_cut, now),
                            policy,
                        )
                        .await;
                    }
                    batch = provided(&batch, part.provider);
                }
                if let Some(body) = &insiders {
                    batch = insider_figures(plane, body, part.provider, cut, g, policy).await;
                    if let (Some(rest), Some(provider)) =
                        (body["rest_after"].as_i64(), part.provider)
                    {
                        part.error = Some(ReadError::RateLimited {
                            tried: Vec::new(),
                            provider,
                            rest_after: Some(rest),
                            reason: "the rest of the filings wait for the next read".into(),
                        });
                    }
                }
                if g.product == DataProduct::PoliticalTrades {
                    batch = asked_trades(&batch, &g.words);
                }
                if let Some(limit) = g.limit.filter(|_| WORDED.contains(&g.product)) {
                    batch = batch.slice(0, batch.num_rows().min(limit));
                }
                part.count = batch.num_rows();
                part.rows = Rows::Batch(batch);
                parts.push(part);
            }
            Err(reason) => {
                let error = match part.provider {
                    Some(provider) => ReadError::Vendor {
                        tried: Vec::new(),
                        provider,
                        reason,
                    },
                    None => super::source::unlinked(g.product, part.class),
                };
                // A part of no symbol is the whole read, as `native` refuses it.
                let Some(symbol) = part.symbol else {
                    return Err(error);
                };
                answer.missing.push(taji_brokerage::Missing {
                    product: g.product,
                    symbol,
                    timeframe: None,
                    error,
                });
            }
        }
    }
    answer.parts = parts;
    if figured
        && policy.provider.is_none()
        && (!g.symbols.is_empty() || products::UNIONS.contains(&g.product))
    {
        match g.product {
            DataProduct::Earnings => {
                let reads = super::join::union(plane, g, policy, now, &mut answer).await;
                super::join::join(plane, g, policy, now, &mut answer, &reads).await;
            }
            DataProduct::CorporateActions
            | DataProduct::Ipos
            | DataProduct::News
            | DataProduct::Statistics => {
                super::join::union(plane, g, policy, now, &mut answer).await;
            }
            // A search no vendor answered (an exact listed symbol) asks none, nor does a `first`.
            DataProduct::Search
                if !policy.first && answer.parts.iter().any(|part| part.provider.is_some()) =>
            {
                super::join::union(plane, g, policy, now, &mut answer).await;
            }
            DataProduct::Fundamentals => {
                super::join::lines(plane, g, policy, now, &mut answer).await;
            }
            _ => {}
        }
    }
    if let Some(after) = after.filter(|_| figured) {
        for symbol in &g.symbols {
            let times = (cut, past_cut, now);
            match option_stats::implied_move(plane, symbol, after, policy, times).await {
                Ok(part) => option_stats::join(&mut answer, part),
                Err(error) => answer.missing.push(taji_brokerage::Missing {
                    product: g.product,
                    symbol: symbol.clone(),
                    timeframe: None,
                    error,
                }),
            }
        }
    }
    if ITEMED.contains(&g.product) {
        answer.parts.iter_mut().for_each(named_items);
    }
    Ok(answer)
}

/// The products whose rows each carry their `symbol` as an `item`.
const ITEMED: [DataProduct; 15] = [
    DataProduct::Instrument,
    DataProduct::Details,
    DataProduct::Fundamentals,
    DataProduct::CorporateActions,
    DataProduct::Earnings,
    DataProduct::InsiderTrades,
    DataProduct::Holdings,
    DataProduct::OwnershipStakes,
    DataProduct::ExecutiveComp,
    DataProduct::PoliticalTrades,
    DataProduct::Estimates,
    DataProduct::Ratings,
    DataProduct::Transcripts,
    DataProduct::Ipos,
    DataProduct::Screener,
];

/// `part`'s rows each with its item ([`itemed`]) in the part's class; the
/// symbols of the rows none fits are dropped and named in the batch's
/// `summary` as `unnamed`.
fn named_items(part: &mut taji_brokerage::Part) {
    let (Some(class), Rows::Batch(batch)) = (part.class, &part.rows) else {
        return;
    };
    let (mut batch, unnamed) = itemed(batch, class);
    if !unnamed.is_empty() {
        let mut figures =
            taji_brokerage::read::meta::of(&batch, taji_brokerage::read::meta::SUMMARY)
                .and_then(|said| serde_json::from_str::<Value>(said).ok())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
        figures["unnamed"] = json!(unnamed);
        batch = summarized(batch, &figures);
    }
    part.count = batch.num_rows();
    part.rows = Rows::Batch(batch);
}

/// `batch` with each row's `item`: the one its mapper names off the type its
/// vendor states ([`stated_item`]), else its `symbol` as an item of `class`,
/// the read's; never of the symbol's spelling; null where `symbol` is. A row
/// whose item does not parse, or whose symbol `class`'s grammar refuses, is
/// dropped, its symbol returned.
fn itemed(batch: &RecordBatch, class: InstrumentClass) -> (RecordBatch, Vec<String>) {
    let (Ok(at), Some(symbols)) = (
        batch.schema().index_of("item"),
        batch.column_by_name("symbol"),
    ) else {
        return (batch.clone(), Vec::new());
    };
    let (symbols, held) = (
        symbols.as_string::<i32>(),
        batch.column(at).as_string::<i32>(),
    );
    let mut unnamed = Vec::new();
    let (items, keep): (Vec<Option<String>>, Vec<Option<bool>>) = (0..batch.num_rows())
        .map(|i| {
            if symbols.is_null(i) {
                return (None, Some(true));
            }
            let item = if held.is_valid(i) && !held.value(i).is_empty() {
                held.value(i).parse::<Subject>()
            } else {
                Subject::of_row(class, symbols.value(i))
            };
            match item {
                Ok(item) => (Some(item.to_string()), Some(true)),
                Err(_) => {
                    unnamed.push(symbols.value(i).to_string());
                    (Some(String::new()), Some(false))
                }
            }
        })
        .unzip();
    let mut columns = batch.columns().to_vec();
    columns[at] = Arc::new(arrow::array::StringArray::from(items));
    let named = RecordBatch::try_new(batch.schema(), columns).expect("the batch's own schema");
    let keep = BooleanArray::from(keep);
    let named =
        arrow::compute::filter_record_batch(&named, &keep).expect("a mask of the batch's length");
    (named, unnamed)
}

/// The past instant [`answer`] cuts `g`'s rows at, `None` for a read at now:
/// a span's `at`, any other read's instant.
pub(crate) fn past_cut(g: &Get, now: i64) -> Option<i64> {
    let instant = match g.from {
        Some(_) => g.at,
        None => Some(g.at.unwrap_or(g.to)),
    };
    instant.filter(|at| *at < now - products::NOW_SLACK)
}

/// The instant [`answer`] cuts `g`'s rows at.
pub(crate) fn cut(g: &Get, now: i64) -> i64 {
    past_cut(g, now).unwrap_or(now)
}

/// `symbol`'s implied move for its report on `report_day` off the chain
/// held as of `until` (epoch seconds), a read of the store alone that calls
/// no vendor: the [`option_stats::implied_move`] straddle of its latest
/// snapshot by `until`, kept only when that snapshot is at or after `close`,
/// the base session's close. A snapshot before it, none by `until`, or one
/// without a spot or a two-sided quote at the money is `None`; so is a plane
/// with no store.
pub async fn held_implied_move<P: HistoryPlane + ?Sized>(
    plane: &P,
    symbol: &Subject,
    report_day: jiff::civil::Date,
    close: i64,
    until: i64,
) -> Option<Decimal> {
    // A store-only read still prices its gap, asking a metered vendor's cost.
    let (day, _) = *super::get::et_days(until, until).first()?;
    super::store::chain_day(&plane.hub()?.store.root, symbol, &day.to_string())?;
    let policy = Policy {
        store_only: true,
        ..Policy::default()
    };
    let now = taji_types::clock::now().as_second();
    let times = (until, Some(until), now);
    let part = option_stats::implied_move(plane, symbol, report_day, &policy, times)
        .await
        .ok()?;
    let row = option_stats::rows_of(part.rows.batch()?)
        .into_iter()
        .next()?;
    (row.ts_init >= close.saturating_mul(1_000_000_000))
        .then_some(row.price)
        .flatten()
}

/// The comma list `words` states under `word`, each entry trimmed.
fn listed<'a>(words: &'a BTreeMap<String, String>, word: &str) -> Option<Vec<&'a str>> {
    (words.get(word)).map(|list| list.split(',').map(str::trim).collect())
}

/// `batch`, a `political_trades` part, kept by the ask's words: `kinds` a comma
/// list, a row kept by any; `politician` the words a member's name holds, in
/// any order, case and punctuation (`Hagerty, IV`).
fn asked_trades(batch: &RecordBatch, words: &BTreeMap<String, String>) -> RecordBatch {
    let column = |name: &str| {
        let column = batch.column_by_name(name).expect("a column of the schema");
        column.as_string::<i32>()
    };
    let (names, stated) = (column("politician"), column("kind"));
    let kinds = listed(words, "kinds");
    let spelled = |name: &str| -> Vec<String> {
        (name.to_lowercase().split_whitespace())
            .map(|word| {
                word.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_string()
            })
            .filter(|word| !word.is_empty())
            .collect()
    };
    let asked = words.get("politician").map(|name| spelled(name));
    let named = |name: &str| {
        let name = spelled(name);
        (asked.as_ref()).is_none_or(|asked| asked.iter().all(|word| name.contains(word)))
    };
    let keep: BooleanArray = (names.iter().zip(stated.iter()))
        .map(|(name, kind)| {
            let kind =
                (kinds.as_ref()).is_none_or(|kinds| kind.is_some_and(|k| kinds.contains(&k)));
            Some(kind && name.is_some_and(named))
        })
        .collect();
    arrow::compute::filter_record_batch(batch, &keep).expect("a mask of the batch's length")
}

/// `batch`, a `news` or `corporate_actions` part less the rows an earlier part
/// of the page already told (a story on several of the asked symbols, or a
/// rename found on its old and new symbol, is in each one's part), the ids of
/// those it keeps added to `told`.
fn untold(batch: &RecordBatch, told: &mut std::collections::HashSet<String>) -> RecordBatch {
    let ids = batch
        .column_by_name("id")
        .expect("a row's id")
        .as_string::<i32>();
    let keep: BooleanArray = ids
        .iter()
        .map(|id| Some(id.is_some_and(|id| !told.contains(id))))
        .collect();
    told.extend(ids.iter().flatten().map(str::to_string));
    arrow::compute::filter_record_batch(batch, &keep).expect("a mask of the batch's length")
}

/// `batch` with each row's `provider` its part's.
fn provided(batch: &RecordBatch, provider: Option<ProviderId>) -> RecordBatch {
    let Ok(at) = batch.schema().index_of("provider") else {
        return batch.clone();
    };
    let word = provider.map(ProviderId::wire);
    let mut columns = batch.columns().to_vec();
    columns[at] = Arc::new(arrow::array::StringArray::from(vec![
        word;
        batch.num_rows()
    ]));
    RecordBatch::try_new(batch.schema(), columns).expect("the batch's own schema")
}

/// `batch`, a `fundamentals` part cut at the read's instant `cut`, each row
/// naming its `provider`, with its derived figures, naming the kernel, where
/// `figured`, keeping only the asked `kind`'s rows. `target_upside` reads the
/// latest quote for each symbol holding a target, the pinned provider's on a
/// pinned read, only on a read at now; a refused or empty quote read leaves
/// it out. A `ratios` valuation reads each symbol's daily closes
/// ([`closes_at`]) of any provider: a filings source has none.
async fn derive<P: HistoryPlane + ?Sized>(
    plane: &P,
    batch: &RecordBatch,
    (class, provider): (InstrumentClass, Option<ProviderId>),
    (cut, now_read, figured): (i64, bool, bool),
    kind: Option<FundamentalKind>,
    policy: &Policy,
) -> RecordBatch {
    let rows = derived::rows_of(&provided(batch, provider));
    let rows = if figured {
        figures(plane, rows, class, (cut, now_read), kind, policy).await
    } else {
        rows
    };
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|r| kind.is_none() || r.kind == kind)
        .collect();
    fundamentals::to_batch(&rows).expect("rows the schema took, and lines it names")
}

/// `rows` with [`derived::fundamentals`]' figures, off the quotes and closes
/// [`derive`] names.
async fn figures<P: HistoryPlane + ?Sized>(
    plane: &P,
    rows: Vec<fundamentals::Row>,
    class: InstrumentClass,
    (cut, now_read): (i64, bool),
    kind: Option<FundamentalKind>,
    policy: &Policy,
) -> Vec<fundamentals::Row> {
    let held = derived::target_symbols(&rows);
    let mut lasts = HashMap::new();
    if now_read && !held.is_empty() {
        let clock = taji_types::clock::now().as_second();
        let quotes = Get {
            at: Some(clock),
            ..Get::new(
                DataProduct::Quotes,
                held.iter()
                    .filter_map(|s| Subject::of_row(class, s).ok())
                    .collect(),
                clock,
            )
        };
        for part in plane
            .fetch(&quotes, policy, &Paid::default())
            .await
            .into_iter()
            .flat_map(|a| a.parts)
        {
            if let Rows::Batch(quotes) = &part.rows {
                lasts.extend(lasts_of(quotes));
            }
        }
    }
    let mut closes = HashMap::new();
    if kind == Some(FundamentalKind::Ratios) {
        let policy = Policy {
            provider: None,
            ..*policy
        };
        for (symbol, (cover, ..)) in derived::shares(&rows) {
            let read = closes_at(plane, symbol, class, cover, cut, &policy).await;
            closes.insert(symbol.to_string(), read);
        }
    }
    derived::fundamentals(rows, &lasts, &closes)
}

/// A symbol's `holdings` body with the figures off its share count:
/// `pct_of_shares_out` on each share line (not principal, not an option) and
/// each summary quarter's `institutional_pct` over its `shares`, which it
/// replaces. The count is the symbol's `shares_outstanding` off `provider`,
/// the holdings', newest knowable at `cut` (one `fundamentals` read); none
/// leaves both null.
async fn holdings_figures<P: HistoryPlane + ?Sized>(
    plane: &P,
    body: &mut Value,
    provider: Option<ProviderId>,
    cut: i64,
    policy: &Policy,
) {
    let Some(symbol) = body["symbol"].as_str().map(str::to_string) else {
        return;
    };
    let clock = taji_types::clock::now().as_second();
    let mut words = std::collections::BTreeMap::from([("kind".to_string(), "ratios".to_string())]);
    if cut < clock - products::NOW_SLACK {
        words.insert("to".into(), cut.to_string());
    }
    let read = Get {
        words,
        at: Some(clock),
        ..Get::new(
            DataProduct::Fundamentals,
            Subject::of_row(InstrumentClass::Equity, &symbol)
                .into_iter()
                .collect(),
            cut,
        )
    };
    let policy = Policy {
        provider,
        ..*policy
    };
    let count = match plane.fetch(&read, &policy, &Paid::default()).await {
        Ok(answer) => answer
            .parts
            .first()
            .and_then(|part| match &part.rows {
                Rows::Native(bodies) => bodies.first(),
                _ => None,
            })
            .and_then(|fundamentals| {
                picked::<fundamentals::Row>(
                    policy.provider,
                    DataProduct::Fundamentals,
                    std::slice::from_ref(fundamentals),
                    clock,
                )
                .into_iter()
                .filter(|r| {
                    r.line == Some(taji_brokerage::reference::Line::SharesOutstanding)
                        && r.knowable_utc <= cut
                })
                .max_by_key(|r| (r.period_end_date, r.knowable_utc))
                .and_then(|r| r.value)
            })
            .filter(|count| count.is_sign_positive() && !count.is_zero()),
        Err(e) => {
            log::warn!("holdings: no share count for {}: {e:?}", body["symbol"]);
            None
        }
    };
    let pct = |shares: Option<Decimal>| {
        Some(
            (shares? / count? * Decimal::ONE_HUNDRED)
                .round_dp(10)
                .normalize()
                .to_string(),
        )
    };
    let number = |v: &Value| v.as_str().and_then(|s| s.parse::<Decimal>().ok());
    for row in body["rows"].as_array_mut().into_iter().flatten() {
        if row["principal"] == false && row["put_call"].is_null() {
            row["pct_of_shares_out"] = pct(number(&row["shares"])).into();
        }
    }
    for quarter in body["summary"]["quarters"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let shares = quarter
            .as_object_mut()
            .and_then(|q| q.remove("shares"))
            .and_then(|s| number(&s));
        quarter["institutional_pct"] = pct(shares).into();
    }
}

/// An `insider_trades` part's rows off its `body` from `provider`, cut at
/// `cut`, with their `cluster`, `return_since` off each priced symbol's daily
/// close knowable at `cut` (one bars read each), kept by `g`'s words, and a
/// symbol's `summary` as the batch's metadata ([`insiders::answered`]).
async fn insider_figures<P: HistoryPlane + ?Sized>(
    plane: &P,
    body: &Value,
    provider: Option<ProviderId>,
    cut: i64,
    g: &Get,
    policy: &Policy,
) -> RecordBatch {
    let policy = Policy {
        provider: None,
        ..*policy
    };
    let mut closes = HashMap::new();
    for symbol in insiders::priced_symbols(body, provider) {
        let close = close_at(
            plane,
            &symbol,
            InstrumentClass::Equity,
            Adjustment::Split,
            cut,
            &policy,
        )
        .await;
        if let Some(close) = close {
            closes.insert(symbol, close.value);
        }
    }
    let (rows, summary) = insiders::answered(body, provider, cut, &closes, &g.words);
    let batch = insider_trades::to_batch(&rows).expect("rows the schema took");
    match summary {
        Some(summary) => summarized(batch, &summary),
        None => batch,
    }
}

/// `symbol`'s daily closes for a valuation at `cut` off its share count at
/// the `cover` date: split-adjusted at the cut, split-adjusted and raw at the
/// cover date's end in New York; each none where its read refuses or answers
/// none.
async fn closes_at<P: HistoryPlane + ?Sized>(
    plane: &P,
    symbol: &str,
    class: InstrumentClass,
    cover: chrono::NaiveDate,
    cut: i64,
    policy: &Policy,
) -> derived::Closes {
    let covered = taji_brokerage::reference::knowable(None, Some(cover), cut).min(cut);
    let close = |adjustment, at| close_at(plane, symbol, class, adjustment, at, policy);
    derived::Closes {
        cut: close(Adjustment::Split, cut).await,
        cover_split: close(Adjustment::Split, covered).await,
        cover_raw: close(Adjustment::Raw, covered).await,
    }
}

/// `symbol`'s newest daily close on `adjustment` knowable by `at`. A fetch
/// reads at now, so `at` is the tail's end; the knowable check keeps a bar
/// still forming at a past `at` out.
async fn close_at<P: HistoryPlane + ?Sized>(
    plane: &P,
    symbol: &str,
    class: InstrumentClass,
    adjustment: Adjustment,
    at: i64,
    policy: &Policy,
) -> Option<derived::Close> {
    let clock = taji_types::clock::now().as_second();
    let bars = Get {
        timeframe: Some(Timeframe::Daily),
        adjustment: Some(adjustment),
        limit: Some(2),
        at: Some(clock),
        ..Get::new(
            DataProduct::Bars,
            Subject::of_row(class, symbol).into_iter().collect(),
            at,
        )
    };
    let answer = plane.fetch(&bars, policy, &Paid::default()).await.ok()?;
    let Rows::Batch(batch) = &answer.parts.first()?.rows else {
        return None;
    };
    closes_of(batch)
        .into_iter()
        .filter(|c| c.at <= at)
        .max_by_key(|c| c.day)
}

/// Each daily bar of a bars batch as a close: its session date (a daily
/// bar's `start_dt` is that date's UTC midnight), `close` and `knowable`.
fn closes_of(batch: &RecordBatch) -> Vec<derived::Close> {
    use arrow::array::{Array, TimestampMicrosecondArray};
    let micros = |name: &str| {
        batch
            .column_by_name(name)
            .and_then(|c| c.as_any().downcast_ref::<TimestampMicrosecondArray>())
    };
    let (Some(start), Some(known), Some(close)) = (
        micros("start_dt"),
        micros("knowable"),
        batch
            .column_by_name("close")
            .and_then(|c| c.as_any().downcast_ref::<arrow::array::Decimal128Array>()),
    ) else {
        return Vec::new();
    };
    (0..batch.num_rows())
        .filter_map(|i| {
            let day = chrono::DateTime::from_timestamp_micros(start.value(i))?.date_naive();
            let at = (!known.is_null(i)).then(|| known.value(i).div_euclid(1_000_000))?;
            Some(derived::Close {
                day,
                value: dec_at(close, i)?,
                at,
            })
        })
        .collect()
}

/// Each symbol's `last` in a quotes batch.
fn lasts_of(quotes: &RecordBatch) -> Vec<(String, Decimal)> {
    let (Some(symbol), Some(last)) = (
        quotes.column_by_name("symbol"),
        quotes
            .column_by_name("last")
            .and_then(|c| c.as_any().downcast_ref::<arrow::array::Decimal128Array>()),
    ) else {
        return Vec::new();
    };
    let symbol = symbol.as_string::<i32>();
    (0..quotes.num_rows())
        .filter_map(|i| Some((symbol.value(i).to_string(), dec_at(last, i)?)))
        .collect()
}

/// A tick body's symbol and `stype_in` where it states neither: the part's
/// item's key and the symbology it is read by
/// ([`taji_plugin::vendor::read::symbology`], else `raw_symbol`), so a mapper
/// names a one-instrument body's rows.
fn named(body: &mut Value, asked: Option<&Subject>) {
    if body["symbol"].is_null()
        && let Some(asked) = asked
    {
        body["symbol"] = asked.key().into();
    }
    if body["stype_in"].is_null() {
        body["stype_in"] = asked
            .and_then(taji_plugin::vendor::read::symbology)
            .unwrap_or("raw_symbol")
            .into();
    }
}

/// The rows of `batch` known by `at`, UTC seconds: a reference row's
/// `knowable_utc` at most `at`, a tick row's `ts_init` (ns) at most `at`'s
/// nanosecond.
///
/// # Errors
/// `Unknowable` for a batch carrying neither.
pub fn cut_known(batch: &RecordBatch, at: i64) -> Result<RecordBatch, ReadError> {
    if batch.column_by_name("knowable_utc").is_some() {
        cut_at(batch, "knowable_utc", at)
    } else {
        cut_at(batch, "ts_init", at.saturating_mul(1_000_000_000))
    }
}

/// The rows of `batch`, `product`'s, known by `at`: a plugin's own
/// product's at the `knowable_utc` its host stamps; any other's
/// [`cut_known`].
///
/// # Errors
/// As [`cut_at`].
fn known(product: DataProduct, batch: &RecordBatch, at: i64) -> Result<RecordBatch, ReadError> {
    match product {
        DataProduct::Registered(_) => cut_at(batch, "knowable_utc", at),
        _ => cut_known(batch, at),
    }
}

/// The rows of `batch` whose Int64 `column` is at most `at`.
///
/// # Errors
/// `Unknowable` for a batch without `column`: its rows would leak past `at`.
pub fn cut_at(batch: &RecordBatch, column: &str, at: i64) -> Result<RecordBatch, ReadError> {
    let Some(knowable) = batch.column_by_name(column) else {
        return Err(ReadError::Unknowable {
            reason: format!("rows without {column} cannot be cut at {at}"),
        });
    };
    let keep: BooleanArray = knowable
        .as_primitive::<Int64Type>()
        .iter()
        .map(|k| Some(k.is_some_and(|k| k <= at)))
        .collect();
    Ok(arrow::compute::filter_record_batch(batch, &keep).expect("a mask of the batch's length"))
}

/// The schema `product`'s rows answer on.
#[must_use]
pub fn schema(product: DataProduct) -> Option<arrow::datatypes::SchemaRef> {
    Some(match product {
        DataProduct::Instrument => instrument::schema(),
        DataProduct::Search => search::schema(),
        DataProduct::Details => taji_brokerage::reference::details::schema(),
        DataProduct::Fundamentals => fundamentals::schema(),
        DataProduct::News => news::schema(),
        DataProduct::CorporateActions => corporate_actions::schema(),
        DataProduct::Earnings => earnings::schema(),
        DataProduct::Filings => filings::schema(),
        DataProduct::FilingSections => filing_sections::schema(),
        DataProduct::InsiderTrades => insider_trades::schema(),
        DataProduct::Holdings => holdings::schema(),
        DataProduct::OwnershipStakes => ownership_stakes::schema(),
        DataProduct::ExecutiveComp => executive_comp::schema(),
        DataProduct::PoliticalTrades => political_trades::schema(),
        DataProduct::Estimates => estimates::schema(),
        DataProduct::Ratings => ratings::schema(),
        DataProduct::Transcripts => transcripts::schema(),
        DataProduct::Economic => taji_brokerage::reference::economic::schema(),
        DataProduct::Ipos => ipos::schema(),
        DataProduct::Screener => screener::schema(),
        DataProduct::Statistics => statistics::schema(),
        DataProduct::Imbalance => imbalance::schema(),
        DataProduct::Status => status::schema(),
        DataProduct::Depth => depth::schema(),
        DataProduct::Trades => taji_brokerage::read::trades_schema(),
        DataProduct::OptionFlow => option_flow::schema(),
        DataProduct::IndexDaily => index_daily::schema(),
        DataProduct::Constituents => constituents::schema(),
        DataProduct::Registered(_) => product.own()?.schema.clone(),
        _ => return None,
    })
}

/// What `provider`'s mapper reads for `product`: its facts'
/// [`plugin::Facts::inputs`], the body itself for a provider with none.
pub(crate) fn inputs(provider: ProviderId, product: DataProduct, body: &Value) -> Vec<Value> {
    let inputs = super::plugin::facts(provider).map_or(plugin::Facts::NONE.inputs, |f| f.inputs);
    inputs(product, body)
}

/// `body`, `provider`'s answer of `product` for `class`, as its rows: each
/// mapper input ([`inputs`]) through the mapper, knowable from the body's
/// fetch. A search leads with the listings and what the store holds
/// ([`searched`]), each symbol once, and keeps the class asked.
///
/// # Errors
/// A row the schema refuses, in words.
pub(super) fn typed(
    product: DataProduct,
    class: InstrumentClass,
    provider: Option<ProviderId>,
    body: &Value,
) -> Result<RecordBatch, String> {
    let seen = body["fetched_at_utc"]
        .as_i64()
        .unwrap_or_else(|| taji_types::clock::now().as_second());
    let inputs = provider.map_or_else(Vec::new, |p| inputs(p, product, body));
    let refused = |e: arrow::error::ArrowError| e.to_string();
    match product {
        DataProduct::Instrument => instrument::to_batch(&traded(
            vendor_named(picked(provider, product, &inputs, seen)),
            body,
        ))
        .map_err(refused),
        DataProduct::Search => {
            let found = picked(provider, product, &inputs, seen);
            search::to_batch(&searched(class, body, found, seen)).map_err(refused)
        }
        DataProduct::Fundamentals => {
            fundamentals::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::News => {
            news::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::CorporateActions => {
            corporate_actions::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        // The body, not `inputs`' frames: a range body, fresh or held, keeps only `rows`.
        DataProduct::Earnings => {
            let mut rows: Vec<earnings::Row> =
                picked(provider, product, std::slice::from_ref(body), seen);
            let word = provider.map(|p| p.wire().to_string());
            for row in &mut rows {
                row.provider.clone_from(&word);
                let named = |figure: Option<Decimal>| figure.and(word.clone());
                row.revenue_estimate_provider = named(row.revenue_estimate);
                row.revenue_actual_provider = named(row.revenue_actual);
            }
            derived::surprise(&mut rows);
            earnings::to_batch(&rows).map_err(refused)
        }
        DataProduct::Ipos => {
            ipos::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        // A full-text search's `summary` is EFTS's count of every hit.
        DataProduct::Filings => filings::to_batch(&picked(provider, product, &inputs, seen))
            .map(|batch| match body["total"].as_u64() {
                Some(total) => summarized(batch, &json!({ "total": total })),
                None => batch,
            })
            .map_err(refused),
        DataProduct::FilingSections => {
            filing_sections::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::InsiderTrades => {
            insider_trades::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Holdings => holdings::to_batch(&picked(provider, product, &inputs, seen))
            .map_err(refused)
            .map(
                |batch| match body.get("summary").filter(|s| s.is_object()) {
                    Some(figures) => summarized(batch, figures),
                    None => batch,
                },
            ),
        DataProduct::OwnershipStakes => {
            ownership_stakes::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::ExecutiveComp => {
            executive_comp::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::PoliticalTrades => {
            political_trades::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Estimates => {
            let mut rows: Vec<estimates::Row> = picked(provider, product, &inputs, seen);
            rows.sort_by_key(|r| {
                let (period, line) = (r.period.map(|p| p as u8), r.line.map(|l| l as u8));
                (period, r.period_end_date, line)
            });
            estimates::to_batch(&rows).map_err(refused)
        }
        DataProduct::Ratings => {
            let mut rows: Vec<ratings::Row> = picked(provider, product, &inputs, seen);
            rows.sort_by_key(|r| std::cmp::Reverse(r.knowable_utc));
            ratings::to_batch(&rows).map_err(refused)
        }
        // A list of calls newest first; a call's turns, all of one instant, in order.
        DataProduct::Transcripts => {
            let mut rows: Vec<transcripts::Row> = picked(provider, product, &inputs, seen);
            rows.sort_by_key(|r| (std::cmp::Reverse(r.knowable_utc), r.turn));
            transcripts::to_batch(&rows).map_err(refused)
        }
        DataProduct::Screener => {
            screener::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Statistics => {
            statistics::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Imbalance => {
            imbalance::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Status => {
            status::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Depth => {
            depth::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::IndexDaily => {
            index_daily::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        // The members as their source states them: the rest is the kernel's join.
        DataProduct::Constituents => {
            constituents::to_batch(&picked(provider, product, &inputs, seen)).map_err(refused)
        }
        DataProduct::Registered(_) => product.batch(&body["rows"]),
        other => Err(format!("{} is no reference product", other.wire())),
    }
}

/// Instrument rows each named off the `class` its vendor states, where its
/// mapper did not name it ([`stated_item`]).
fn vendor_named(mut rows: Vec<instrument::Row>) -> Vec<instrument::Row> {
    for row in &mut rows {
        if let (true, Some(word)) = (row.item.is_empty(), row.class.as_deref()) {
            row.item = stated_item(InstrumentClass::of_wire(word), word, &row.symbol);
        }
    }
    rows
}

/// Instrument rows each stating the `trades_as` and `until` of its native row
/// in `body` (by symbol, else the sole row of a one-row answer), where it has
/// none its own item and expiry.
fn traded(mut rows: Vec<instrument::Row>, body: &Value) -> Vec<instrument::Row> {
    let native = body["rows"].as_array().map_or(&[][..], Vec::as_slice);
    let sole = rows.len() == 1 && native.len() == 1;
    for row in &mut rows {
        let stated = (native.iter())
            .find(|n| n["symbol"].as_str() == Some(row.symbol.as_str()))
            .or(native.first().filter(|_| sole))
            .filter(|n| n.get("trades_as").is_some());
        (row.trades_as, row.until) = match stated {
            Some(n) => (
                n["trades_as"].as_str().map(str::to_string),
                n["until"].as_str().and_then(|d| d.parse().ok()),
            ),
            None => match row.item.parse::<Subject>() {
                Ok(Subject::Instrument(_)) => (Some(row.item.clone()), row.expiry_date),
                _ => (None, None),
            },
        };
    }
    rows
}

/// `batch` stating `figures` as its [`taji_brokerage::read::meta::SUMMARY`].
pub(super) fn summarized(batch: RecordBatch, figures: &Value) -> RecordBatch {
    use taji_brokerage::read::meta::SUMMARY;
    let mut metadata = batch.schema().metadata().clone();
    metadata.insert(SUMMARY.to_string(), figures.to_string());
    let schema = batch.schema().as_ref().clone().with_metadata(metadata);
    batch
        .with_schema(Arc::new(schema))
        .expect("the batch's own schema, with metadata")
}

/// Each input through `provider`'s [`plugin::Facts::rows`] of `product`,
/// known from `seen`; none where no source declares `provider`.
fn picked<R: plugin::Row>(
    provider: Option<ProviderId>,
    product: DataProduct,
    inputs: &[Value],
    seen: i64,
) -> Vec<R> {
    let Some(facts) = provider.and_then(super::plugin::facts) else {
        return Vec::new();
    };
    (inputs.iter())
        .flat_map(|raw| R::of((facts.rows)(product, raw, seen)))
        .collect()
}

/// The MIC a vendor's exchange `spelling` (or the MIC itself) names,
/// case-blind; `None` for any other.
#[must_use]
pub fn mic(spelling: &str) -> Option<&'static str> {
    let spelling = spelling.trim();
    VENUES
        .iter()
        .find(|(mic, words)| {
            mic.eq_ignore_ascii_case(spelling)
                || words.iter().any(|w| w.eq_ignore_ascii_case(spelling))
        })
        .map(|(mic, _)| *mic)
}

/// A search's rows: the listings first (`body["listed"]`, named
/// `listings`), then the stored contracts (`body["contracts"]`, each named
/// its vendor), then what the store holds (`body["held"]`, named `store`),
/// then the provider's, each symbol once (case-blind, an index's `$` aside),
/// each in the class asked (a row naming none takes it, one naming another
/// goes), an index spelled `$`; every row naming `body["served_by"]` and its
/// exchange's [`mic`] and its item.
fn searched(
    class: InstrumentClass,
    body: &Value,
    found: Vec<search::Row>,
    seen: i64,
) -> Vec<search::Row> {
    let bare = super::listings::bare;
    let text = |row: &Value, key: &str| row[key].as_str().map(str::to_string);
    let served_by: Vec<String> = body["served_by"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_string))
        .collect();
    let listed = body["listed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(search::Row {
                symbol: text(row, "symbol")?,
                knowable_utc: seen,
                provider: Some("listings".into()),
                name: text(row, "name"),
                kind: text(row, "kind"),
                exchange: text(row, "exchange"),
                active: row["delisted"].as_bool().map(|delisted| !delisted),
                delisted: row["delisted"].as_bool(),
                underlying: text(row, "underlying"),
                ..Default::default()
            })
        });
    let contracts = body["contracts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(search::Row {
                symbol: text(row, "symbol")?,
                knowable_utc: seen,
                provider: text(row, "provider"),
                underlying: text(row, "underlying"),
                expiry_date: text(row, "expiry")
                    .and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()),
                ..Default::default()
            })
        });
    let held = body["held"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|symbol| search::Row {
            symbol: symbol.to_string(),
            knowable_utc: seen,
            provider: Some("store".into()),
            ..Default::default()
        });
    let mut rows: Vec<search::Row> = Vec::new();
    for mut row in listed.chain(contracts).chain(held).chain(found) {
        if class == InstrumentClass::Index && !row.symbol.starts_with('$') {
            row.symbol = format!("${}", row.symbol);
        }
        match row.class.as_deref() {
            None => row.class = Some(class.wire().into()),
            Some(word) if word != class.wire() => continue,
            Some(_) => {}
        }
        if !rows
            .iter()
            .any(|kept| bare(&kept.symbol) == bare(&row.symbol))
        {
            row.served_by.clone_from(&served_by);
            row.mic = row.exchange.as_deref().and_then(mic).map(str::to_string);
            row.item = Subject::of_row(class, &row.symbol)
                .ok()
                .map(|item| item.to_string());
            rows.push(row);
        }
    }
    rows
}

/// `symbol`'s `corporate_actions` from `from`'s New York midnight through
/// `now`'s second.
#[must_use]
pub fn actions_ask(symbol: &Subject, from: i64, now: i64) -> Get {
    let midnight = jiff::Timestamp::from_second(from)
        .ok()
        .and_then(|at| at.in_tz("America/New_York").ok())
        .and_then(|at| at.start_of_day().ok())
        .map_or(from, |at| at.timestamp().as_second());
    Get {
        class: Some(InstrumentClass::Equity),
        from: Some(midnight),
        ..Get::new(
            DataProduct::CorporateActions,
            vec![symbol.clone()],
            taji_brokerage::read::open_end(now),
        )
    }
}

/// Whether `provider`'s held corporate-actions span or its tail covers `unit`
/// through `now` and was fetched within [`products::tail_fresh`].
fn fresh_actions(
    unit: &products::Unit,
    provider: ProviderId,
    store: &super::store::Store,
    now: i64,
) -> bool {
    let (Some(from), Some(fresh)) = (
        unit.from,
        products::tail_fresh(DataProduct::CorporateActions),
    ) else {
        return false;
    };
    let key = products::key(unit, provider);
    let Some(held) = store
        .range(&key)
        .filter(|held| held.from_utc <= from && held.from_utc < held.to_utc)
    else {
        return false;
    };
    if held.to_utc >= now && now - held.fetched_at_utc < fresh {
        return true;
    }
    let tail = super::store::ProductKey {
        asked: Some("tail=1".into()),
        ..key
    };
    store.newest(&tail, now).is_some_and(|(at, body)| {
        now - at < fresh
            && body["from_utc"]
                .as_i64()
                .is_some_and(|start| start <= held.to_utc)
            && body["to_utc"]
                .as_i64()
                .is_some_and(|end| end >= now.min(at - products::NOW_SLACK))
    })
}

/// The actions of [`actions_ask`] the store holds fresh through `now`, every
/// provider's held answer's rows together, never a vendor's; `None` where none
/// holds a span or tail fetched within [`products::tail_fresh`] reaching `now`.
#[must_use]
pub(crate) fn held_actions(
    store: &super::store::Store,
    symbol: &Subject,
    from: i64,
    now: i64,
) -> Option<Vec<super::source::Action>> {
    let g = actions_ask(symbol, from, now);
    let unit = super::read::unit(&g, Some(symbol), &Policy::default()).ok()?;
    let mut held: Option<Vec<super::source::Action>> = None;
    let readers = (super::capped().into_iter()).map(|(p, _)| p).filter(|p| {
        (products::reads(*p).iter())
            .any(|&(class, product, _)| (class, product) == (unit.class, g.product))
    });
    for p in readers {
        if !fresh_actions(&unit, p, store, now) {
            continue;
        }
        let Some(part) = super::read::stored(&unit, Some(p), store) else {
            continue;
        };
        let Rows::Native(bodies) = &part.rows else {
            continue;
        };
        let Some(batch) = (bodies.first())
            .and_then(|body| typed(g.product, InstrumentClass::Equity, Some(p), body).ok())
        else {
            continue;
        };
        held.get_or_insert_with(Vec::new).extend(actions_in(&batch));
    }
    held
}

/// The actions of [`actions_ask`] as `hub` answers them now, every
/// provider's rows together; the refusal's words where none answered.
pub(crate) async fn actions_since(
    hub: &super::Hub,
    symbol: &Subject,
    from: i64,
    now: i64,
) -> Result<Vec<super::source::Action>, String> {
    Ok((actions_answered(hub, symbol, from, now).await?.iter())
        .flat_map(actions_in)
        .collect())
}

/// The split `symbol` took ex after `since`'s New York date through `now`'s,
/// `(ratio_from, ratio_to)`: each ex-date's taken once however many providers
/// state it, the ex-dates composed; `None` where none is stated.
///
/// # Errors
/// [`actions_since`]'s, where none answered.
pub(crate) async fn split_since(
    hub: &super::Hub,
    symbol: &Subject,
    since: i64,
    now: i64,
) -> Result<Option<(Decimal, Decimal)>, String> {
    let day = |secs: i64| {
        jiff::Timestamp::from_second(secs)
            .ok()
            .and_then(|ts| ts.in_tz("America/New_York").ok())
            .and_then(|z| {
                let d = z.date();
                chrono::NaiveDate::from_ymd_opt(
                    i32::from(d.year()),
                    u32::from(d.month().unsigned_abs()),
                    u32::from(d.day().unsigned_abs()),
                )
            })
            .unwrap_or_default()
    };
    let (after, through) = (day(since), day(now));
    let mut by_day = std::collections::BTreeMap::new();
    for batch in actions_answered(hub, symbol, since, now).await? {
        let caevs = batch.column_by_name("caev").map(|c| c.as_string::<i32>());
        let ex = (batch.column_by_name("ex_date")).map(|c| c.as_primitive::<Date32Type>());
        let ratio = |name: &str, i: usize| {
            (batch.column_by_name(name))
                .and_then(|c| dec_at(c.as_primitive::<arrow::datatypes::Decimal128Type>(), i))
                .filter(|r| *r > Decimal::ZERO)
        };
        for i in 0..batch.num_rows() {
            let split = caevs
                .filter(|c| c.is_valid(i))
                .and_then(|c| Caev::of_word(c.value(i)))
                .is_some_and(|caev| matches!(caev, Caev::Splf | Caev::Splr));
            let on = (ex.filter(|c| c.is_valid(i)))
                .and_then(|c| chrono::DateTime::from_timestamp(i64::from(c.value(i)) * 86_400, 0))
                .map(|at| at.date_naive())
                .filter(|on| (after < *on) && (*on <= through));
            if let (true, Some(on), Some(from), Some(to)) =
                (split, on, ratio("ratio_from", i), ratio("ratio_to", i))
            {
                by_day.entry(on).or_insert((from, to));
            }
        }
    }
    Ok(by_day
        .into_values()
        .reduce(|(f, t), (from, to)| (f * from, t * to)))
}

/// [`actions_ask`]'s answer from `hub` now, every provider's part.
async fn actions_answered(
    hub: &super::Hub,
    symbol: &Subject,
    from: i64,
    now: i64,
) -> Result<Vec<RecordBatch>, String> {
    let answer = match hub
        .get(&actions_ask(symbol, from, now), &Policy::default(), now)
        .await
    {
        Ok(Ok(answer)) => answer,
        Ok(Err(miss)) => return Err(miss.reason.unwrap_or_else(|| "none holds them".into())),
        Err(refused) => return Err(super::read::reason(&refused).to_string()),
    };
    if answer.parts.is_empty() {
        return Err(answer.missing.first().map_or_else(
            || "no provider answered".into(),
            |missing| super::read::reason(&missing.error).to_string(),
        ));
    }
    Ok((answer.parts.iter())
        .filter_map(|part| part.rows.batch().cloned())
        .collect())
}

/// Each `corporate_actions` row of `batch` as a basis tells it.
fn actions_in(batch: &RecordBatch) -> Vec<super::source::Action> {
    let caevs = batch.column_by_name("caev").map(|c| c.as_string::<i32>());
    let ex = (batch.column_by_name("ex_date")).map(|c| c.as_primitive::<Date32Type>());
    (0..batch.num_rows())
        .map(|i| {
            let caev = caevs
                .filter(|c| c.is_valid(i))
                .and_then(|c| Caev::of_word(c.value(i)));
            let ex_date = (ex.filter(|c| c.is_valid(i)))
                .and_then(|c| chrono::DateTime::from_timestamp(i64::from(c.value(i)) * 86_400, 0))
                .map(|at| at.date_naive());
            (caev, ex_date)
        })
        .collect()
}

/// `actions` of `symbol`, each Alpaca's `type`, `kind`, ex-date and
/// `(old_rate, new_rate)`, held as Alpaca's `corporate_actions` answer over
/// every span.
#[cfg(test)]
pub(crate) fn hold_actions(
    hub: &super::Hub,
    symbol: &Subject,
    actions: &[(&str, &str, &str, (i64, i64))],
) {
    let now = taji_types::clock::now().as_second();
    let ask = actions_ask(symbol, 0, now);
    let unit = super::read::unit(&ask, Some(symbol), &Policy::default()).expect("a unit");
    let rows: Vec<(i64, String)> = (actions.iter())
        .map(|&(kind, how, ex, (old_rate, new_rate))| {
            let at: jiff::civil::Date = ex.parse().expect("a date");
            let ts = (at.in_tz("America/New_York").expect("a New York day"))
                .timestamp()
                .as_second();
            let row = json!({
                "ts_utc": ts, "type": kind, "kind": how, "symbol": symbol.key(),
                "old_symbol": symbol.key(), "new_symbol": "NEW", "ex_date": ex,
                "old_rate": old_rate, "new_rate": new_rate,
            });
            (ts, row.to_string())
        })
        .collect();
    let key = products::key(&unit, taji_alpaca::provider());
    (hub.store.write(&key, &rows, (0, now + 86_400), now)).expect("held");
    hub.store.settled().expect("landed");
}

/// One part's rows as a zero-row batch where it has none: a typed part
/// always holds its product's schema.
#[must_use]
pub fn empty(product: DataProduct) -> Option<RecordBatch> {
    schema(product).map(|s| RecordBatch::new_empty(Arc::clone(&s)))
}

#[cfg(test)]
mod tests {
    use arrow::array::AsArray;
    use serde_json::{Value, json};
    use taji_brokerage::{
        Answer, DataProduct, EquitySession, Get, InstrumentClass, Policy, ProviderId, ReadError,
    };

    use super::super::{HistoryPlane, products};

    /// 2024-01-02 15:00 UTC.
    const AT: i64 = 1_704_207_600;
    const NS: i64 = 1_000_000_000;

    /// A plane answering every read with `.1`, served by `.0` and fetched
    /// two days past `AT`.
    struct Served(ProviderId, Value);

    #[async_trait::async_trait]
    impl HistoryPlane for Served {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let mut body = self.1.clone();
            body["provider"] = self.0.wire().into();
            body["fetched_at_utc"] = (AT + 2 * 86_400).into();
            Ok(super::super::native_answer(ask, &body))
        }
    }

    fn get(product: DataProduct, class: InstrumentClass, symbol: &str, at: Option<i64>) -> Get {
        Get {
            product,
            provider: None,
            class: None,
            symbols: taji_brokerage::Subject::of_row(class, symbol)
                .ok()
                .into_iter()
                .collect(),
            timeframe: None,
            adjustment: None,
            session: Some(EquitySession::Regular),
            words: std::collections::BTreeMap::new(),
            limit: None,
            from: at.map(|at| at - 86_400),
            to: at.unwrap_or_else(|| taji_types::clock::now().as_second()),
            at,
        }
    }

    /// `body` off `provider` as `product`'s rows at `at`, read now.
    fn rows(
        provider: ProviderId,
        product: DataProduct,
        class: InstrumentClass,
        body: Value,
        at: Option<i64>,
    ) -> arrow::array::RecordBatch {
        let plane = Served(provider, body);
        // A future's item is a dated contract; its rows name it.
        let symbol = if class == InstrumentClass::Future {
            "ESZ26"
        } else {
            "X"
        };
        let g = get(product, class, symbol, at);
        let answer = futures_util::FutureExt::now_or_never(super::answer(
            &plane,
            &g,
            &Policy::default(),
            taji_types::clock::now().as_second(),
        ))
        .expect("a sync plane")
        .expect("an answer");
        assert!(answer.missing.is_empty(), "{:?}", answer.missing);
        let batch = answer.parts[0].rows.batch().expect("rows").clone();
        // A `holdings` body's summary rides the schema's metadata.
        assert_eq!(
            batch.schema().fields(),
            super::schema(product).unwrap().fields()
        );
        batch
    }

    fn inits(batch: &arrow::array::RecordBatch) -> Vec<i64> {
        batch
            .column_by_name("ts_init")
            .unwrap()
            .as_primitive::<arrow::datatypes::Int64Type>()
            .values()
            .to_vec()
    }

    /// The values of `batch`'s text column `name`, none null.
    fn texts(batch: &arrow::array::RecordBatch, name: &str) -> Vec<String> {
        let column = batch.column_by_name(name).unwrap().as_string::<i32>();
        column.iter().map(|v| v.unwrap().to_string()).collect()
    }

    /// Every spelling each source emits names its venue's MIC, the MIC
    /// itself included; anything else is no MIC, never a guess.
    #[test]
    fn each_sources_exchange_spelling_names_its_mic() {
        let by_source: [(&str, &[(&str, &str)]); 8] = [
            (
                "alpaca",
                &[
                    ("AMEX", "XASE"),
                    ("ARCA", "ARCX"),
                    ("BATS", "BATS"),
                    ("NYSE", "XNYS"),
                    ("NASDAQ", "XNAS"),
                    ("NYSEARCA", "ARCX"),
                    ("OTC", "OTCM"),
                ],
            ),
            (
                "ibkr",
                &[
                    ("NASDAQ", "XNAS"),
                    ("NYSE", "XNYS"),
                    ("ARCA", "ARCX"),
                    ("AMEX", "XASE"),
                    ("BATS", "BATS"),
                    ("IEX", "IEXG"),
                    ("PINK", "OTCM"),
                    ("CME", "XCME"),
                    ("CBOT", "XCBT"),
                    ("NYMEX", "XNYM"),
                    ("COMEX", "XCEC"),
                    ("CFE", "XCBF"),
                    ("NYBOT", "IFUS"),
                    ("CBOE", "XCBO"),
                ],
            ),
            (
                "tradestation",
                &[
                    ("NASDAQ", "XNAS"),
                    ("NYSE", "XNYS"),
                    ("ARCX", "ARCX"),
                    ("AMEX", "XASE"),
                    ("BATS", "BATS"),
                    ("OTC", "OTCM"),
                    ("CME", "XCME"),
                    ("CBOT", "XCBT"),
                    ("NYMEX", "XNYM"),
                    ("COMEX", "XCEC"),
                    ("CBOE", "XCBO"),
                    ("NYBOT", "IFUS"),
                ],
            ),
            (
                "schwab",
                &[("NASDAQ", "XNAS"), ("NYSE", "XNYS"), ("NYSE Arca", "ARCX")],
            ),
            (
                "tradovate",
                &[
                    ("CME", "XCME"),
                    ("CBOT", "XCBT"),
                    ("NYMEX", "XNYM"),
                    ("COMEX", "XCEC"),
                ],
            ),
            (
                "massive",
                &[
                    ("XNAS", "XNAS"),
                    ("xnys", "XNYS"),
                    ("ARCX", "ARCX"),
                    ("XASE", "XASE"),
                    ("BATS", "BATS"),
                    ("IEXG", "IEXG"),
                    ("XCME", "XCME"),
                    ("XCBT", "XCBT"),
                    ("XNYM", "XNYM"),
                    ("XCEC", "XCEC"),
                ],
            ),
            (
                "databento",
                &[
                    ("XCME", "XCME"),
                    ("XCBT", "XCBT"),
                    ("XNYM", "XNYM"),
                    ("XCEC", "XCEC"),
                ],
            ),
            (
                "listings",
                &[
                    ("NASDAQ", "XNAS"),
                    ("NYSE", "XNYS"),
                    ("AMEX", "XASE"),
                    ("ARCA", "ARCX"),
                    ("BATS", "BATS"),
                    ("CME", "XCME"),
                    ("CBOT", "XCBT"),
                    ("CFE", "XCBF"),
                    ("COMEX", "XCEC"),
                    ("NYMEX", "XNYM"),
                ],
            ),
        ];
        for (source, spellings) in by_source {
            for (spelling, mic) in spellings {
                assert_eq!(super::mic(spelling), Some(*mic), "{source} {spelling}");
            }
        }
        for unknown in ["", "CRYPTO", "PAXOS", "Q", "V", "listings", "BATO", "ICE"] {
            assert_eq!(super::mic(unknown), None, "{unknown}");
        }
        for (mic, _) in super::VENUES {
            assert_eq!(super::mic(super::exchange_name(mic).unwrap()), Some(*mic));
        }
        assert_eq!(super::exchange_name("XNAS"), Some("NASDAQ"));
        assert_eq!(super::exchange_name("BATO"), None);
    }

    /// Yahoo's price target of X, and quotes: `.0`'s alone, X last at 200.
    struct Targeted(ProviderId);

    #[async_trait::async_trait]
    impl HistoryPlane for Targeted {
        async fn fetch(
            &self,
            ask: &Get,
            policy: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            use taji_brokerage::reference::{FundamentalKind, Line, Period, Unit, fundamentals};
            let asked = policy.provider;
            let (provider, rows) = if ask.product == DataProduct::Quotes {
                if asked.is_some_and(|p| p != self.0) {
                    return Err(super::super::source::not_linked(self.0, &[]));
                }
                let schema = arrow::datatypes::Schema::new(vec![
                    arrow::datatypes::Field::new("symbol", arrow::datatypes::DataType::Utf8, false),
                    arrow::datatypes::Field::new("last", taji_brokerage::read::DEC, true),
                ]);
                let last = taji_brokerage::read::dec_array([Some(200.into())]);
                let columns: Vec<arrow::array::ArrayRef> = vec![
                    std::sync::Arc::new(arrow::array::StringArray::from(vec!["X"])),
                    std::sync::Arc::new(last),
                ];
                let quotes =
                    arrow::array::RecordBatch::try_new(std::sync::Arc::new(schema), columns);
                (self.0, quotes.unwrap())
            } else {
                let target = fundamentals::Row {
                    symbol: "X".into(),
                    knowable_utc: AT,
                    kind: Some(FundamentalKind::Analyst),
                    period: Some(Period::Snapshot),
                    line: Some(Line::TargetPrice),
                    value: Some(250.into()),
                    unit: Some(Unit::USD),
                    ..Default::default()
                };
                (
                    taji_yahoo::provider(),
                    fundamentals::to_batch(&[target]).unwrap(),
                )
            };
            let mut answer =
                super::super::native_answer(ask, &json!({"provider": provider.wire(), "rows": []}));
            answer.parts[0].rows = super::Rows::Batch(rows);
            Ok(answer)
        }
    }

    /// An upside's last price is the pinned provider's: with none of its own
    /// the row is left out, never taken of another. Unpinned it is any's. The
    /// target names Yahoo, the upside Taji.
    #[test]
    fn a_pinned_target_upside_reads_the_pins_last_price() {
        let read = |quotes: ProviderId, pin: Option<ProviderId>| -> Vec<(String, String)> {
            let mut g = get(
                DataProduct::Fundamentals,
                InstrumentClass::Equity,
                "X",
                None,
            );
            g.words.insert("kind".into(), "analyst".into());
            let policy = Policy {
                provider: pin,
                ..Policy::default()
            };
            let plane = Targeted(quotes);
            let now = taji_types::clock::now().as_second();
            let answer =
                futures_util::FutureExt::now_or_never(super::answer(&plane, &g, &policy, now))
                    .expect("a sync plane")
                    .expect("an answer");
            super::derived::rows_of(answer.parts[0].rows.batch().expect("rows"))
                .into_iter()
                .map(|r| (r.line.unwrap().word().to_string(), r.provider.unwrap()))
                .collect()
        };
        let (yahoo, alpaca) = (taji_yahoo::provider(), taji_alpaca::provider());
        let named = |line: &str, whose: &str| (line.to_string(), whose.to_string());
        let target = named("target_price", "yahoo");
        let both = [target.clone(), named("target_upside", "taji")];
        assert_eq!(read(alpaca, None), both);
        assert_eq!(read(yahoo, Some(yahoo)), both);
        assert_eq!(read(alpaca, Some(yahoo)), [target]);
    }

    /// A plane whose vendor lands its answer two seconds into the read.
    struct Late(i64);

    #[async_trait::async_trait]
    impl HistoryPlane for Late {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let body = json!({"provider": "alpaca", "fetched_at_utc": self.0 + 2,
                "rows": [{"symbol": "X", "exchange": "NASDAQ", "class": "us_equity"}]});
            Ok(super::super::native_answer(ask, &body))
        }
    }

    /// A read at now keeps a row landing during the read.
    #[test]
    fn a_read_at_now_keeps_a_row_landing_during_it() {
        let now = taji_types::clock::now().as_second();
        let g = get(DataProduct::Instrument, InstrumentClass::Equity, "X", None);
        let answer = futures_util::FutureExt::now_or_never(super::answer(
            &Late(now),
            &g,
            &Policy::default(),
            now,
        ))
        .expect("a sync plane")
        .expect("an answer");
        assert_eq!(answer.parts[0].rows.batch().expect("rows").num_rows(), 1);
    }

    /// A search row carries its exchange's MIC, none where the kernel cannot
    /// name one, and its item: TradeStation's crypto pair list names `BTCUSD`,
    /// its row the pair as the item grammar spells it, `crypto:BTC/USD`.
    #[test]
    fn a_search_row_carries_its_exchanges_mic_and_its_pairs_slashed_item() {
        let body = json!({"listed": [
            {"symbol": "AAPL", "exchange": "NASDAQ"},
            {"symbol": "SPY", "exchange": "NYSE Arca"},
            {"symbol": "BTC/USD", "exchange": "CRYPTO"},
            {"symbol": "ZZZQ"},
        ]});
        let rows = super::searched(InstrumentClass::Equity, &body, Vec::new(), AT);
        let mics: Vec<Option<&str>> = rows.iter().map(|r| r.mic.as_deref()).collect();
        assert_eq!(mics, [Some("XNAS"), Some("ARCX"), None, None]);

        let body = json!({"rows": [{"symbol": "BTCUSD", "tradable": false}], "class": "crypto"});
        let pairs = super::typed(
            DataProduct::Search,
            InstrumentClass::Crypto,
            Some(taji_tradestation::provider()),
            &body,
        )
        .expect("rows");
        assert_eq!(texts(&pairs, "symbol"), ["BTC/USD"]);
        assert_eq!(items(&pairs), [Some("crypto:BTC/USD".to_string())]);
    }

    /// A tick row is cut until it is known: Databento's at its receipt, an
    /// Alpaca auction print at its own instant, an IBKR daily volatility bar
    /// once its date has ended in New York, a Massive settlement at the end of
    /// its session's date. Read now both rows are there, named as the
    /// one-instrument body or, where it names none, the ask names them.
    #[test]
    fn a_tick_row_is_cut_until_it_is_known() {
        use DataProduct::{Depth, Imbalance, Statistics, Status};
        use InstrumentClass::{Equity, Future};
        /// One body of two records, `per` rows each, known at `known`.
        struct Case {
            of: &'static str,
            on: (ProviderId, DataProduct, InstrumentClass),
            body: Value,
            symbol: &'static str,
            per: usize,
            known: [i64; 2],
            stats: Option<[&'static str; 2]>,
        }
        let (databento, day) = (taji_databento::provider(), AT - AT.rem_euclid(86_400));
        let ticks = |of, product, per, row: Value| {
            let stamped = |recv: i64| {
                let mut row = row.clone();
                row["ts_recv_ns"] = recv.into();
                row["ts_event_ns"] = (recv - 5).into();
                row["ts_utc"] = recv.div_euclid(NS).into();
                row
            };
            let known = [(AT - 1) * NS, (AT + 1) * NS];
            Case {
                of,
                on: (databento, product, Future),
                body: json!({"rows": known.map(stamped)}),
                symbol: "ESZ26",
                per,
                known,
                stats: None,
            }
        };
        let print = |at: i64, auction| json!({"timestamp_ns": at * NS, "auction": auction, "price": "185.1", "size": 100});
        let bar = |ts: i64| json!({"symbol": "X", "kind": "hv", "ts_utc": ts, "close": 0.21});
        let settle = |date| json!({"session_end_date": date, "settlement_price": "4800.5"});
        // 2024-01-01 and 2024-01-02 end in New York five hours past their UTC midnight.
        let ended = [(day + 5 * 3_600) * NS, (day + 29 * 3_600) * NS];
        for case in [
            ticks(
                "databento statistics",
                Statistics,
                1,
                json!({"dataset": "GLBX.MDP3", "stat_type": 3, "price": "5000.25"}),
            ),
            ticks(
                "databento imbalance",
                Imbalance,
                1,
                json!({"ref_price": "10.5", "side": "B", "auction_type": "C"}),
            ),
            ticks(
                "databento status",
                Status,
                1,
                json!({"action": 7, "is_trading": "Y"}),
            ),
            ticks(
                "databento depth, a bid and an ask",
                Depth,
                2,
                json!({"levels": [{"bid_px": "10.1", "ask_px": "10.2", "bid_sz": 3,
                    "ask_sz": 4, "bid_ct": 1, "ask_ct": 2}]}),
            ),
            Case {
                of: "alpaca auctions",
                on: (taji_alpaca::provider(), Statistics, Equity),
                body: json!({"rows": [print(AT - 60, "open"), print(AT + 60, "close")]}),
                symbol: "X",
                per: 1,
                known: [(AT - 60) * NS, (AT + 60) * NS],
                stats: Some(["auction_open", "auction_close"]),
            },
            Case {
                of: "ibkr volatility bars",
                on: (taji_ibkr::provider(), Statistics, Equity),
                body: json!({"rows": [bar(day - 86_400), bar(day)]}),
                symbol: "X",
                per: 1,
                known: ended,
                stats: None,
            },
            Case {
                of: "massive settlements",
                on: (taji_massive::provider(), Statistics, Future),
                body: json!({"symbol": "X", "rows": [settle("2024-01-01"), settle("2024-01-02")]}),
                symbol: "X",
                per: 1,
                known: ended,
                stats: None,
            },
        ] {
            let (of, (provider, product, class)) = (case.of, case.on);
            let read = |at| rows(provider, product, class, case.body.clone(), at);
            let [first, second] = case.known.map(|known| vec![known; case.per]);
            let cut = read(Some(AT));
            assert_eq!(inits(&cut), first, "{of} at AT");
            let now = read(None);
            assert_eq!(inits(&now), [first, second].concat(), "{of} now");
            assert_eq!(texts(&now, "symbol")[0], case.symbol, "{of}");
            if let Some(stats) = case.stats {
                assert_eq!(texts(&cut, "stat"), stats[..1], "{of}");
                assert_eq!(texts(&now, "stat"), stats, "{of}");
            }
        }
    }

    /// A status now is a row: an IBKR stock's, whose body names no symbol, of
    /// the asked one, and a Massive future's market status.
    #[test]
    fn a_status_now_is_a_row_naming_its_symbol() {
        for (provider, class, body) in [
            (
                taji_ibkr::provider(),
                InstrumentClass::Equity,
                json!({"rows": [{"ts_utc": AT, "status": "trading", "status_code": 0}]}),
            ),
            (
                taji_massive::provider(),
                InstrumentClass::Future,
                json!({"symbol": "X", "rows": [{"market_event": "open",
                    "timestamp": "2024-01-02T14:30:00Z"}]}),
            ),
        ] {
            let status = rows(provider, DataProduct::Status, class, body, None);
            assert_eq!(texts(&status, "symbol"), ["X"], "{}", provider.wire());
        }
    }

    /// Every product answered as rows carries the column its `at` cut reads,
    /// and a batch without it is refused.
    #[test]
    fn every_typed_schema_carries_its_cut_column() {
        let schemas = DataProduct::ALL
            .into_iter()
            .filter_map(|product| Some((product, super::schema(product)?)))
            .chain([(DataProduct::Quotes, taji_brokerage::read::quotes_schema())]);
        for (product, schema) in schemas {
            assert!(
                schema.column_with_name("knowable_utc").is_some()
                    || schema.column_with_name("ts_init").is_some(),
                "{product:?}"
            );
        }
        let bare = arrow::array::RecordBatch::new_empty(std::sync::Arc::new(
            arrow::datatypes::Schema::empty(),
        ));
        assert!(matches!(
            super::cut_known(&bare, AT),
            Err(ReadError::Unknowable { .. })
        ));
    }

    /// A plugin's own product is cut at the `knowable_utc` its host stamps,
    /// whatever its `ts_utc`.
    #[test]
    fn a_registered_batch_is_cut_at_its_knowable() {
        use arrow::datatypes::{DataType, Field, Int64Type, Schema};
        let column = |name: &str| Field::new(name, DataType::Int64, false);
        // A level computed ahead of its instant, a revision behind it.
        let known = DataProduct::register(
            "cut-toy.known",
            "",
            &[],
            std::sync::Arc::new(Schema::new(vec![column("ts_utc"), column("knowable_utc")])),
        )
        .unwrap();
        let rows = json!([
            { "ts_utc": AT + 86_400, "knowable_utc": AT - 1 },
            { "ts_utc": AT - 86_400, "knowable_utc": AT + 1 },
        ]);
        let batch = known.batch(&rows).unwrap();
        let kept = super::known(known, &batch, AT).unwrap();
        let ts = kept.column(0).as_primitive::<Int64Type>().values().to_vec();
        assert_eq!(ts, [AT + 86_400]);
    }

    /// A plane answering every read with one part of `.0`.
    struct Batched(arrow::array::RecordBatch);

    #[async_trait::async_trait]
    impl HistoryPlane for Batched {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let mut answer = super::super::native_answer(ask, &json!({"provider": "alpaca"}));
            answer.parts[0].rows = taji_brokerage::Rows::Batch(self.0.clone());
            Ok(answer)
        }
    }

    /// A `trades` or `quotes` span at `AT` off a source serving a print or a
    /// quote received past it: the cut, on `ts_init`, not the span's `to`,
    /// drops it.
    #[test]
    fn a_tick_span_at_a_past_instant_cuts_a_tick_received_after_it() {
        let print = |recv: i64| taji_brokerage::TradeTick {
            symbol: "X".into(),
            class: InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            price: "1.5".parse().unwrap(),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(recv - 5),
            ts_init: recv,
            delayed: None,
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        };
        let quote = |recv: i64| taji_brokerage::QuoteTick {
            volume: None,
            day: None,
            symbol: "X".into(),
            class: InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            bid_price: Some("1.4".parse().unwrap()),
            ask_price: None,
            bid_size: None,
            ask_size: None,
            ts_event: Some(recv - 5),
            ts_init: recv,
            delayed: None,
            halted: None,
            session: None,
        };
        let received = [AT * NS, (AT + 1) * NS];
        let quotes = received.map(|recv| {
            taji_brokerage::read::QuoteRow::of_ticks("X", None, Some(&quote(recv)), None)
        });
        for (product, batch) in [
            (
                DataProduct::Trades,
                taji_brokerage::read::trades_batch(&received.map(print)),
            ),
            (
                DataProduct::Quotes,
                taji_brokerage::read::quotes_batch(&quotes),
            ),
        ] {
            let g = get(product, InstrumentClass::Equity, "X", Some(AT));
            let answer = futures_util::FutureExt::now_or_never(super::answer(
                &Batched(batch),
                &g,
                &Policy::default(),
                AT + 3_600,
            ))
            .expect("a sync plane")
            .expect("an answer");
            let cut = answer.parts[0].rows.batch().expect("rows");
            assert_eq!(inits(cut), [AT * NS], "{}", product.wire());
        }
    }

    /// A plane answering a news read symbol by symbol: A's stories are 1 and
    /// 2, every other symbol's 2 and 3.
    struct Stories;

    #[async_trait::async_trait]
    impl HistoryPlane for Stories {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let story = |id: i64| {
                json!({"id": id, "headline": "h", "summary": "", "author": "a", "content": "",
                    "source": "benzinga", "url": "u", "symbols": ["A", "B"],
                    "created_at": "2024-01-02T14:00:00Z", "updated_at": "2024-01-02T14:00:00Z"})
            };
            let mut answer = Answer {
                product: ask.product,
                parts: Vec::new(),
                missing: Vec::new(),
            };
            for symbol in &ask.symbols {
                let ids = if symbol.key() == "A" { [1, 2] } else { [2, 3] };
                let alone = Get {
                    symbols: vec![symbol.clone()],
                    ..ask.clone()
                };
                let body = json!({"provider": "alpaca", "fetched_at_utc": AT,
                    "rows": ids.map(story)});
                answer
                    .parts
                    .extend(super::super::native_answer(&alone, &body).parts);
            }
            Ok(answer)
        }
    }

    /// A plane answering a corporate-actions read symbol by symbol, each part
    /// the same FB→META rename, as Alpaca serves it on either symbol.
    struct Renames;

    #[async_trait::async_trait]
    impl HistoryPlane for Renames {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let mut answer = Answer {
                product: ask.product,
                parts: Vec::new(),
                missing: Vec::new(),
            };
            for symbol in &ask.symbols {
                let alone = Get {
                    symbols: vec![symbol.clone()],
                    ..ask.clone()
                };
                let body = json!({"provider": "alpaca", "fetched_at_utc": AT,
                    "rows": [{"type": "name_change", "old_symbol": "FB", "new_symbol": "META",
                        "process_date": "2022-06-09"}]});
                answer
                    .parts
                    .extend(super::super::native_answer(&alone, &body).parts);
            }
            Ok(answer)
        }
    }

    /// A story or a rename several asked symbols tell is in the first part
    /// that told it and dropped from the later ones, their counts recomputed.
    #[test]
    fn a_row_several_symbols_tell_is_told_once_per_page() {
        let page = |plane: &dyn HistoryPlane, product, symbols: [&str; 2]| {
            let mut g = get(product, InstrumentClass::Equity, "X", None);
            g.symbols = (symbols.iter())
                .map(|symbol| symbol.parse().unwrap())
                .collect();
            let answer = futures_util::FutureExt::now_or_never(super::answer(
                plane,
                &g,
                &Policy::default(),
                AT + 3_600,
            ))
            .expect("a sync plane")
            .expect("an answer");
            for part in &answer.parts {
                let batch = part.rows.batch().expect("rows");
                assert_eq!(part.count, batch.num_rows(), "{}", product.wire());
            }
            answer.parts
        };
        let stories = page(&Stories, DataProduct::News, ["equity:A", "equity:B"]);
        let ids: Vec<Vec<String>> = (stories.iter())
            .map(|part| texts(part.rows.batch().expect("rows"), "id"))
            .collect();
        assert_eq!(ids, [vec!["1", "2"], vec!["3"]]);
        let renames = page(
            &Renames,
            DataProduct::CorporateActions,
            ["equity:FB", "equity:META"],
        );
        let counts: Vec<usize> = renames.iter().map(|part| part.count).collect();
        assert_eq!(counts, [1, 0]);
    }

    /// A filings text search states EFTS's count as its `summary`; an index
    /// read states none.
    #[test]
    fn a_filings_search_states_its_total() {
        use taji_brokerage::read::meta;
        let typed = |body: Value| {
            super::typed(
                DataProduct::Filings,
                InstrumentClass::Equity,
                Some(taji_edgar::provider()),
                &body,
            )
            .expect("rows")
        };
        let hit = json!({ "accession": "a", "cik": "1", "form": "10-K", "filed": "2025-01-02",
            "items": [], "symbols": ["X"] });
        let found =
            typed(json!({ "symbol": null, "text": "tariff", "total": 3854, "rows": [hit] }));
        assert_eq!(found.num_rows(), 1);
        assert_eq!(meta::of(&found, meta::SUMMARY), Some(r#"{"total":3854}"#));
        let index = typed(json!({ "symbol": "X", "rows": [] }));
        assert_eq!(meta::of(&index, meta::SUMMARY), None);
    }

    /// A plane serving AAPL's daily close of 110 on 2024-10-18 and EDGAR's
    /// two Form 4s: a buy at 100 and an unpriced award; `.0` a capped body.
    struct Insiders(bool);

    #[async_trait::async_trait]
    impl HistoryPlane for Insiders {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            if ask.product == DataProduct::Bars {
                let open = 1_729_209_600; // 2024-10-18 00:00 UTC.
                let px = "110".parse().unwrap();
                let bar = taji_types::OHLCV {
                    time: open,
                    open: px,
                    high: px,
                    low: px,
                    close: px,
                    volume: rust_decimal::Decimal::ONE,
                    ..taji_types::OHLCV::default()
                };
                let meta = taji_brokerage::read::BarsMeta {
                    symbol: "AAPL".into(),
                    provider: Some(taji_yahoo::provider()),
                    timeframe: taji_types::Timeframe::Daily,
                    adjustment: None,
                    dataset_id: None,
                };
                let batch =
                    taji_brokerage::read::bars_part_batch(&meta, &[bar], &[open + 20 * 3_600])
                        .unwrap();
                let mut answer = super::super::native_answer(ask, &json!({"provider": "yahoo"}));
                answer.parts[0].rows = taji_brokerage::Rows::Batch(batch);
                return Ok(answer);
            }
            let filing = |accession: &str, code: &str, price: Value| {
                json!({ "accession": accession, "form": "4", "filed": "2024-10-01",
                    "accepted": "2024-10-01 18:00:00", "issuer_cik": "100000", "symbol": "AAPL",
                    "owner": { "cik": "1", "name": "One", "officer": true },
                    "lines": [{ "derivative": false, "date": "2024-09-30", "code": code, "shares": "10",
                                "acquired_disposed": "A", "price": price, "owned_after": "20" }] })
            };
            let body = json!({ "symbol": "AAPL", "provider": "edgar", "fetched_at_utc": AT,
                "rest_after": if self.0 { json!(AT + 300) } else { Value::Null },
                "filings": [filing("p", "P", json!("100")), filing("a", "A", Value::Null)] });
            Ok(super::super::native_answer(ask, &body))
        }
    }

    /// An `insider_trades` answer's `return_since` is off the symbol's daily
    /// close at the cut, its `kinds` kept in Rust, its summary the part's
    /// metadata, off every row whatever the `limit`; a capped body answers its
    /// rows with a `rate_limited` error.
    #[test]
    fn an_insider_answer_carries_the_kernels_figures_and_summary() {
        crate::hub::plugin::seeded();
        let answer = |words: &[(&str, &str)], limit, capped| {
            let mut g = Get {
                limit,
                ..get(
                    DataProduct::InsiderTrades,
                    InstrumentClass::Equity,
                    "AAPL",
                    None,
                )
            };
            for (k, v) in words {
                g.words.insert((*k).into(), (*v).into());
            }
            futures_util::FutureExt::now_or_never(super::answer(
                &Insiders(capped),
                &g,
                &Policy::default(),
                taji_types::clock::now().as_second(),
            ))
            .expect("a sync plane")
            .expect("an answer")
        };
        let all = answer(&[], None, false);
        let part = &all.parts[0];
        let batch = part.rows.batch().expect("rows");
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(items(batch), vec![Some("equity:AAPL".to_string()); 2]);
        let since = batch
            .column_by_name("return_since")
            .unwrap()
            .as_primitive::<arrow::datatypes::Decimal128Type>();
        assert_eq!(
            taji_brokerage::read::dec_at(since, 0),
            Some("10".parse().unwrap())
        );
        assert_eq!(taji_brokerage::read::dec_at(since, 1), None);
        let summary: Value = serde_json::from_str(
            taji_brokerage::read::meta::of(batch, taji_brokerage::read::meta::SUMMARY)
                .expect("a summary"),
        )
        .unwrap();
        assert_eq!(summary["quarters"].as_array().map(Vec::len), Some(8));
        assert!(part.error.is_none());
        for (case, words, kind) in [
            ("the newest one", &[][..], "buy"),
            (
                "the newest award, a buy before it",
                &[("kinds", "award")],
                "award",
            ),
        ] {
            let one = answer(words, Some(1), false);
            let cut = one.parts[0].rows.batch().expect("rows");
            let kinds = cut.column_by_name("kind").expect("a kind");
            let kinds: Vec<_> = kinds.as_string::<i32>().iter().flatten().collect();
            assert_eq!((one.parts[0].count, kinds), (1, vec![kind]), "{case}");
            assert_eq!(
                cut.schema().metadata(),
                batch.schema().metadata(),
                "{case}: the summary is off every row"
            );
        }
        let buys = answer(&[("kinds", "buy")], None, true);
        assert_eq!(buys.parts[0].rows.batch().unwrap().num_rows(), 1);
        assert!(matches!(
            buys.parts[0].error,
            Some(ReadError::RateLimited {
                rest_after: Some(_),
                ..
            })
        ));
    }

    /// A source whose body's `rows` are the product's own, in its order.
    static TOY_ANALYSTS: super::plugin::Facts = super::plugin::Facts {
        id: "toy-analysts",
        rows: |product, raw, _| {
            use taji_plugin::vendor::Rows;
            fn rows<R: serde::de::DeserializeOwned>(raw: &Value) -> Vec<R> {
                serde_json::from_value(raw["rows"].clone()).expect("the product's rows")
            }
            match product {
                DataProduct::Estimates => Rows::Estimates(rows(raw)),
                DataProduct::Ratings => Rows::Ratings(rows(raw)),
                DataProduct::Transcripts => Rows::Transcripts(rows(raw)),
                _ => Rows::None,
            }
        },
        ..super::plugin::Facts::NONE
    };

    struct Analysts(Value);

    #[async_trait::async_trait]
    impl HistoryPlane for Analysts {
        async fn fetch(
            &self,
            ask: &Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let body = json!({ "provider": "toy-analysts", "fetched_at_utc": AT, "rows": self.0 });
            Ok(super::super::native_answer(ask, &body))
        }
    }

    /// `rows` as `toy-analysts` answers them, read as `product`: each row's
    /// `columns`, joined, after its item and provider are checked.
    fn analysts(product: DataProduct, rows: Value, columns: &[&str]) -> Vec<String> {
        ProviderId::register("toy-analysts").expect("a provider id");
        super::plugin::admit(&[&TOY_ANALYSTS]).expect("admitted");
        let g = get(product, InstrumentClass::Equity, "SYNA", None);
        let now = taji_types::clock::now().as_second();
        let (plane, policy) = (Analysts(rows), Policy::default());
        let answer = super::answer(&plane, &g, &policy, now);
        let answer = futures_util::FutureExt::now_or_never(answer).expect("a sync plane");
        let answer = answer.expect("an answer");
        let batch = answer.parts[0].rows.batch().expect("rows");
        let text = |name: &str, i: usize| {
            let column = batch.column_by_name(name).expect("a column of the schema");
            arrow::util::display::array_value_to_string(column, i).expect("a value")
        };
        (0..batch.num_rows())
            .map(|i| {
                assert_eq!(text("item", i), "equity:SYNA");
                assert_eq!(text("provider", i), "toy-analysts");
                let row: Vec<String> = columns.iter().map(|name| text(name, i)).collect();
                row.join(" ")
            })
            .collect()
    }

    /// Whatever order its source states: estimates by period, its end and the
    /// line, ratings and a list of calls newest first, a call's turns in order.
    #[test]
    fn analysts_rows_are_ordered_and_name_their_item_and_provider() {
        let estimate = |period: &str, end: &str, line: &str| {
            json!({ "symbol": "SYNA", "item": "", "knowable_utc": AT, "period": period,
                    "period_end_date": end, "line": line })
        };
        let rows = json!([
            estimate("quarterly", "2027-03-31", "eps"),
            estimate("annual", "2028-12-31", "revenue"),
            estimate("annual", "2027-12-31", "net_income"),
            estimate("annual", "2027-12-31", "eps"),
            estimate("annual", "2027-12-31", "revenue"),
        ]);
        assert_eq!(
            analysts(
                DataProduct::Estimates,
                rows,
                &["period", "period_end_date", "line"]
            ),
            [
                "annual 2027-12-31 revenue",
                "annual 2027-12-31 eps",
                "annual 2027-12-31 net_income",
                "annual 2028-12-31 revenue",
                "quarterly 2027-03-31 eps",
            ]
        );
        let rating = |firm: &str, at: i64| json!({ "symbol": "SYNA", "item": "", "knowable_utc": at, "firm": firm });
        let rows = json!([
            rating("Older", AT - 9),
            rating("Newest", AT),
            rating("Newer", AT - 1)
        ]);
        assert_eq!(
            analysts(DataProduct::Ratings, rows, &["firm"]),
            ["Newest", "Newer", "Older"]
        );
        let turn = |quarter: i64, at: i64, turn: Option<i64>| {
            json!({ "symbol": "SYNA", "item": "", "knowable_utc": at, "fiscal_year": 2025,
                    "fiscal_quarter": quarter, "turn": turn })
        };
        let list = json!([
            turn(1, AT - 9, None),
            turn(3, AT, None),
            turn(2, AT - 1, None)
        ]);
        assert_eq!(
            analysts(DataProduct::Transcripts, list, &["fiscal_quarter"]),
            ["3", "2", "1"]
        );
        let call = json!([
            turn(3, AT, Some(2)),
            turn(3, AT, Some(10)),
            turn(3, AT, Some(1))
        ]);
        assert_eq!(
            analysts(DataProduct::Transcripts, call, &["turn"]),
            ["1", "2", "10"]
        );
    }

    /// FMP's answer to a symbol's `political_trades`, whatever the ask's words,
    /// as the hub serves it off `.0` ([`products::serve_read`]).
    struct Congress(crate::hub::store::Store);

    #[async_trait::async_trait]
    impl HistoryPlane for Congress {
        async fn fetch(
            &self,
            ask: &Get,
            policy: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let trade = |first: &str, last: &str, kind: &str| {
                json!({ "firstName": first, "lastName": last, "symbol": "AAPL", "type": kind,
                        "disclosureDate": "2024-01-01" })
            };
            let trades = json!([
                trade("Ada B.", "Member", "Purchase"),
                trade("Bo", "Member", "Sale"),
                trade("Cy", "Other", "Sale"),
                trade("Di", "Comma, IV", "Sale"),
            ]);
            let unit = crate::hub::read::unit(ask, ask.symbols.first(), policy)?;
            let provider = taji_fmp::provider();
            let read = |_| async { Ok(json!({ "symbol": "AAPL", "rows": trades })) };
            let served = products::serve_read(&unit, provider, &self.0, AT, read).await;
            let mut body = served.expect("the trades");
            body["provider"] = provider.wire().into();
            Ok(super::super::native_answer(ask, &body))
        }
    }

    /// A `political_trades` answer is kept by the ask's words, then cut at its
    /// `limit`: a member whose trades stand past it never reads as having none.
    #[test]
    fn a_political_answer_is_kept_by_the_asks_words_then_cut_at_its_limit() {
        crate::hub::plugin::seeded();
        let (_tmp, store) = crate::hub::tests::store();
        let plane = Congress(store);
        let all = ["Ada B. Member", "Bo Member", "Cy Other", "Di Comma, IV"];
        for (case, words, limit, want) in [
            ("no word", &[][..], None, &all[..]),
            ("no word, cut", &[], Some(2), &all[..2]),
            ("a kind", &[("kinds", "buy")], None, &all[..1]),
            (
                "the first of a kind",
                &[("kinds", "sell")],
                Some(1),
                &all[1..2],
            ),
            (
                "either kind of a member",
                &[("kinds", "buy,sell"), ("politician", "bo")],
                None,
                &all[1..2],
            ),
            (
                "a member less a middle name",
                &[("politician", "ada member")],
                None,
                &all[..1],
            ),
            (
                "a member less a suffix",
                &[("politician", "Di Comma")],
                None,
                &all[3..],
            ),
            (
                "a member, surname first",
                &[("politician", "Comma, Di")],
                None,
                &all[3..],
            ),
            (
                "a kind of a surname",
                &[("politician", "member"), ("kinds", "sell")],
                None,
                &all[1..2],
            ),
            (
                "a member whose trade is past the limit",
                &[("politician", "Di Comma")],
                Some(2),
                &all[3..],
            ),
        ] {
            let mut g = Get {
                limit,
                ..get(
                    DataProduct::PoliticalTrades,
                    InstrumentClass::Equity,
                    "AAPL",
                    None,
                )
            };
            for (k, v) in words {
                g.words.insert((*k).into(), (*v).into());
            }
            let now = taji_types::clock::now().as_second();
            let policy = Policy::default();
            let answer = super::answer(&plane, &g, &policy, now);
            let answer = futures_util::FutureExt::now_or_never(answer).expect("a sync plane");
            let answer = answer.expect("an answer");
            let part = &answer.parts[0];
            let batch = part.rows.batch().expect("rows");
            let names = batch.column_by_name("politician").expect("a politician");
            let names: Vec<_> = names.as_string::<i32>().iter().flatten().collect();
            assert_eq!(names, want, "{case}");
            assert_eq!((part.count, part.clamped), (want.len(), false), "{case}");
        }
    }

    fn items(batch: &arrow::array::RecordBatch) -> Vec<Option<String>> {
        let column = batch.column_by_name("item").expect("an item column");
        column
            .as_string::<i32>()
            .iter()
            .map(|item| item.map(str::to_string))
            .collect()
    }

    /// Each read whose rows name a symbol names it as an item of the read's
    /// class, never of its spelling: an IBKR index scan's rows are indices, a
    /// 13F line naming no symbol has no item. A Yahoo hotlist row names the
    /// type Yahoo states instead, a coin and a future in an equity ask
    /// `crypto:` and `future:`, and one of a type Taji has no class for is
    /// left out as `unnamed`.
    #[test]
    fn every_row_naming_a_symbol_carries_its_item() {
        use DataProduct::{
            CorporateActions, Earnings, ExecutiveComp, Fundamentals, Holdings, Instrument, Ipos,
            OwnershipStakes, Screener,
        };
        use InstrumentClass::{Equity, Index};
        let x = || Some("equity:X".to_string());
        type Read = (
            ProviderId,
            DataProduct,
            InstrumentClass,
            Value,
            Vec<Option<String>>,
        );
        let reads: [Read; 10] = [
            (
                taji_ibkr::provider(),
                Screener,
                Index,
                json!({"rows": [{"rank": 1, "symbol": "SPX", "name": "S&P 500", "class": "index",
                    "security_type": "Index"}]}),
                vec![Some("index:$SPX".into())],
            ),
            (
                taji_alpaca::provider(),
                Screener,
                Equity,
                json!({"gainers": [{"symbol": "X", "price": 4.12}]}),
                vec![x()],
            ),
            (
                taji_yahoo::provider(),
                Instrument,
                Equity,
                json!({"rows": [{"symbol": "X"}]}),
                vec![x()],
            ),
            (
                taji_yahoo::provider(),
                Ipos,
                Equity,
                json!({"rows": [{"symbol": "X", "company": "X Corp"}]}),
                vec![x()],
            ),
            (
                taji_yahoo::provider(),
                CorporateActions,
                Equity,
                json!({"rows": [{"kind": "dividend", "symbol": "X", "day": "2023-12-01", "amount": 0.5}]}),
                vec![x()],
            ),
            (
                taji_yahoo::provider(),
                Fundamentals,
                Equity,
                json!({"symbol": "X", "kind": "float", "float": "1000"}),
                vec![x()],
            ),
            (
                taji_massive::provider(),
                Earnings,
                Equity,
                json!({"rows": [{"ticker": "X", "date": "2023-11-01", "time": "16:30:00",
                    "estimated_eps": 2.1, "actual_eps": 2.18}]}),
                vec![x()],
            ),
            (
                taji_edgar::provider(),
                Holdings,
                Equity,
                json!({"symbol": "X", "rows": [
                    {"accession": "a", "filer_cik": "1", "knowable_utc": AT, "symbol": "X", "cusip": "1"},
                    {"accession": "a", "filer_cik": "1", "knowable_utc": AT, "cusip": "2"}]}),
                vec![x(), None],
            ),
            (
                taji_edgar::provider(),
                OwnershipStakes,
                Equity,
                json!({"rows": [{"accession": "a", "issuer_cik": "1", "symbol": "X",
                    "form": "SC 13D", "filer_name": "F", "filed": "2023-12-01"}]}),
                vec![x()],
            ),
            (
                taji_edgar::provider(),
                ExecutiveComp,
                Equity,
                json!({"symbol": "X", "rows": [{"accession": "a", "name": "Jane A. Doe",
                    "filed": "2023-12-01", "year": 2023}]}),
                vec![x()],
            ),
        ];
        for (provider, product, class, body, want) in reads {
            let batch = rows(provider, product, class, body, None);
            assert_eq!(items(&batch), want, "{}", product.wire());
        }
        let screen = rows(
            taji_yahoo::provider(),
            Screener,
            Equity,
            json!({"rows": [
                {"symbol": "AAPL", "quote_type": "EQUITY", "last": 250.0},
                {"symbol": "BTC/USD", "quote_type": "CRYPTOCURRENCY", "last": 110_000.0},
                {"symbol": "ESZ26", "quote_type": "FUTURE", "last": 6_700.0},
                {"symbol": "EURUSD=X", "quote_type": "CURRENCY", "last": 1.16},
            ]}),
            None,
        );
        assert_eq!(
            items(&screen),
            [
                Some("equity:AAPL".to_string()),
                Some("crypto:BTC/USD".into()),
                Some("future:ESZ26".into())
            ],
            "a Yahoo hotlist"
        );
        assert_eq!(
            taji_brokerage::read::meta::of(&screen, taji_brokerage::read::meta::SUMMARY),
            Some(r#"{"unnamed":["EURUSD=X"]}"#)
        );
    }

    /// A composed `details` row is named in its part's class, a future's a
    /// dated contract; a row whose symbol the class refuses is dropped and
    /// named in the part's summary, not served bare.
    #[test]
    fn a_row_its_class_cannot_name_is_dropped_and_told() {
        use taji_brokerage::reference::{details, screener};
        let part = |class, batch| taji_brokerage::Part {
            tried: Vec::new(),
            symbol: None,
            class: Some(class),
            provider: Some(taji_ibkr::provider()),
            source: taji_brokerage::Source::Vendor,
            fetched_at_utc: None,
            through_utc: None,
            count: 0,
            clamped: false,
            rows: taji_brokerage::Rows::Batch(batch),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        };
        let mut future = part(
            InstrumentClass::Future,
            details::to_batch(&[details::Row {
                symbol: "ESZ26".into(),
                knowable_utc: 1,
                ..Default::default()
            }])
            .unwrap(),
        );
        super::named_items(&mut future);
        assert_eq!(
            items(future.rows.batch().unwrap()),
            [Some("future:ESZ26".into())]
        );
        assert!(future.error.is_none());

        let row = |symbol: &str| screener::Row {
            rank: 1,
            symbol: symbol.into(),
            knowable_utc: 1,
            ..Default::default()
        };
        let mut scan = part(
            InstrumentClass::Equity,
            screener::to_batch(&[row("BRK/B"), row("AAPL")]).unwrap(),
        );
        super::named_items(&mut scan);
        assert_eq!(
            items(scan.rows.batch().unwrap()),
            [Some("equity:AAPL".into())]
        );
        assert_eq!(scan.count, 1);
        let said = taji_brokerage::read::meta::of(
            scan.rows.batch().unwrap(),
            taji_brokerage::read::meta::SUMMARY,
        );
        assert_eq!(said, Some(r#"{"unnamed":["BRK/B"]}"#));
    }
}
