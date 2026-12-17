//! The option statistics the kernel derives on a `statistics` read (its rows
//! of [`taji_brokerage::derived::DERIVED`]), each off one provider's own
//! rows and never another's ([`figured`]): `put_call_volume` and
//! `put_call_oi` where it states both sides; `iv_rank` over its stated
//! `iv_high_52w` and `iv_low_52w`, else, as `iv_percentile`, over its daily
//! `iv` of the past [`SESSIONS`] sessions, today's among them, null short of
//! them. A figure the provider states is never derived; a derived row names
//! `price` in `computed`. A read naming `after` also has each symbol's
//! `implied_move` ([`implied_move`]), off one provider's chain alone, `delayed`
//! with its `delay_s` where that chain's feed is.

use std::collections::BTreeMap;

use arrow::array::{Array, AsArray, Decimal128Array, RecordBatch};
use arrow::datatypes::{Int64Type, TimestampMicrosecondType};
use jiff::civil::Date;
use rust_decimal::Decimal;
use taji_brokerage::chain::{ChainRow, Expiry};
use taji_brokerage::read::{dec_at, meta};
use taji_brokerage::reference::{Stat, statistics, statistics::Row};
use taji_brokerage::{
    Answer, DataProduct, Get, OptionRight, Part, Policy, ReadError, Rows, Subject,
};

use super::super::{HistoryPlane, get, series};

/// The sessions a rank or percentile without a stated range reads: 52 weeks.
pub(crate) const SESSIONS: usize = 252;

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// How far before a day its [`SESSIONS`] sessions reach, holidays among them.
const LOOKBACK_SECS: i64 = 400 * 86_400;

/// How far past `after` [`implied_move`] asks for expiries: a listed
/// equity's monthly expiries are at most 35 days apart.
const STRADDLE_DAYS: i64 = 35;

/// `symbol`'s `implied_move` row off one chain snapshot of one provider, the
/// policy's where it pins one, else the walk's first: the latest snapshot by
/// the read's cut (a past read sees only held ones), its first expiry after
/// `after`, the `atm_strike` call's and put's `mid` over the snapshot's spot.
/// The row is knowable at the snapshot's time, so a past read's cut holds.
///
/// # Errors
/// The chain read's refusal, or the snapshot's lack of a spot or of a
/// two-sided quote at the money: a named gap, never a zero.
pub(super) async fn implied_move<P: HistoryPlane + ?Sized>(
    plane: &P,
    symbol: &Subject,
    after: Date,
    policy: &Policy,
    (cut, past_cut, now): (i64, Option<i64>, i64),
) -> Result<Part, ReadError> {
    let gap = |why: String| ReadError::NotServed {
        tried: Vec::new(),
        product: DataProduct::Statistics,
        class: symbol.class(),
        skipped: Vec::new(),
        reason: format!("implied_move of {symbol}: {why}"),
    };
    let day = |n: i64| {
        after
            .checked_add(jiff::Span::new().days(n))
            .map(|d| d.to_string())
            .map_err(|e| gap(e.to_string()))
    };
    let words = BTreeMap::from([
        ("expiry_from".to_string(), day(1)?),
        ("expiry_to".to_string(), day(STRADDLE_DAYS)?),
    ]);
    let chain = Get::new(
        DataProduct::Chains,
        vec![symbol.clone()],
        past_cut.unwrap_or(now),
    );
    let read = match past_cut {
        Some(at) => Get {
            words,
            from: get::et_days(at, at).first().map(|(_, (start, _))| *start),
            at: Some(at),
            ..chain
        },
        None => Get {
            words,
            from: Some(now),
            ..chain
        },
    };
    let answer = match plane.get(&read, policy, now).await? {
        Ok(answer) => answer,
        Err(miss) => return Err(series::refusal(&miss, DataProduct::Chains, symbol)),
    };
    let Some(part) = (answer.parts.into_iter().rev()).find(|part| part.rows.batch().is_some())
    else {
        return Err(answer.missing.into_iter().next().map_or_else(
            || gap("no chain snapshot held by the read's instant".into()),
            |m| m.error,
        ));
    };
    let batch = part.rows.batch().expect("a part with rows");
    let spot = meta::of(batch, meta::SPOT).and_then(|s| s.parse().ok());
    let expiries: Vec<Expiry> = meta::of(batch, meta::EXPIRIES)
        .and_then(|e| serde_json::from_str(e).ok())
        .unwrap_or_default();
    let rows = taji_brokerage::read::chain_rows(batch).map_err(&gap)?;
    let (expiry, price) = straddle(spot, &expiries, &rows, after).map_err(&gap)?;
    let snapshot = batch
        .column_by_name("snapshot_dt")
        .map(|c| c.as_primitive::<TimestampMicrosecondType>().value(0))
        .expect("a chain batch with rows has its snapshot");
    // At now, a snapshot landing during the read is known at it.
    let known = snapshot
        .saturating_mul(1_000)
        .min(cut.saturating_mul(1_000_000_000));
    let midnight = expiry
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .map_err(|e| gap(e.to_string()))?
        .timestamp()
        .as_nanosecond();
    let delayed = meta::of(batch, meta::FEED).is_some_and(super::super::delayed_feed);
    let delay_s = (part.provider.filter(|_| delayed))
        .and_then(|p| super::super::chain_delay_s(p, symbol.class(), &plane.grants()));
    let row = Row {
        symbol: symbol.key(),
        ts_event: known,
        ts_init: known,
        ts_ref: i64::try_from(midnight).ok(),
        stat: Some(Stat::ImpliedMove),
        price: Some(price),
        computed: vec!["price".into()],
        provider: part.provider.map(|p| p.wire().to_string()),
        delayed: delayed.then_some(true),
        delay_s,
        ..Row::default()
    };
    let batch = statistics::to_batch(&[row]).expect("a row the schema takes");
    Ok(Part {
        class: symbol.class(),
        count: 1,
        through_utc: None,
        clamped: false,
        rows: Rows::Batch(batch),
        ..part
    })
}

/// The at-the-money straddle at the first of `expiries` after `after`: that
/// expiry, and its call's and put's `mid` over `spot`; why not where a figure
/// is missing.
fn straddle(
    spot: Option<Decimal>,
    expiries: &[Expiry],
    rows: &[ChainRow],
    after: Date,
) -> Result<(Date, Decimal), String> {
    let spot = spot
        .filter(|s| *s > Decimal::ZERO)
        .ok_or("the chain states no spot")?;
    let e = (expiries.iter().filter(|e| e.expiry > after))
        .min_by_key(|e| e.expiry)
        .ok_or_else(|| format!("the chain lists no expiry after {after}"))?;
    let strike = e
        .atm_strike
        .ok_or_else(|| format!("the chain has no strike on {}", e.expiry))?;
    let mid = |right: OptionRight| {
        rows.iter()
            .find(|r| (r.expiry, &r.root, r.strike, r.right) == (e.expiry, &e.root, strike, right))
            .and_then(|r| r.mid)
    };
    match (mid(OptionRight::Call), mid(OptionRight::Put)) {
        (Some(call), Some(put)) => Ok((e.expiry, (call + put) / spot)),
        _ => Err(format!(
            "no two-sided call and put quote at the {strike} strike on {}",
            e.expiry
        )),
    }
}

/// `part`, one symbol's [`implied_move`], in `answer`: its rows added to that
/// symbol's `statistics` part where one holds rows, else a part of its own.
pub(super) fn join(answer: &mut Answer, part: Part) {
    let home = (answer.parts.iter_mut())
        .find(|home| home.symbol == part.symbol && home.rows.batch().is_some());
    match (home, part.rows.batch()) {
        (Some(home), Some(row)) => {
            let held = home.rows.batch().expect("a part with rows");
            let joined = arrow::compute::concat_batches(&held.schema(), [held, row])
                .expect("two statistics batches");
            home.count = joined.num_rows();
            home.rows = Rows::Batch(joined);
        }
        _ => answer.parts.push(part),
    }
}

/// `batch`, `part`'s `statistics` rows, with what [`derived`] derives off
/// them and off `part`'s provider's own daily `iv` read pinned to it at the
/// same `cut` (a history it refuses leaves a rank null).
pub(super) async fn figured<P: HistoryPlane + ?Sized>(
    plane: &P,
    batch: RecordBatch,
    part: &Part,
    (cut, past_cut, now): (i64, Option<i64>, i64),
    policy: &Policy,
) -> RecordBatch {
    let mut rows = rows_of(&batch);
    let mut history = Vec::new();
    if let (Some(provider), Some(symbol), Some(from)) =
        (part.provider, part.symbol.clone(), reaches_back(&rows))
    {
        let read = Get {
            class: part.class,
            from: Some(from.div_euclid(1_000_000_000) - LOOKBACK_SECS),
            at: past_cut,
            ..Get::new(DataProduct::Statistics, vec![symbol], cut)
        };
        let pinned = Policy {
            provider: Some(provider),
            ..*policy
        };
        let read = pinned_read(plane, &read, &pinned, now).await;
        for part in read.map(|a| a.parts).unwrap_or_default() {
            if let (Some(p), Rows::Batch(batch)) = (part.provider, &part.rows)
                && p == provider
            {
                history.extend(rows_of(batch));
            }
        }
    }
    let new = derived(&rows, &history);
    if new.is_empty() {
        return batch;
    }
    rows.extend(new);
    rows.sort_by_key(|r| r.ts_event);
    statistics::to_batch(&rows).expect("rows the schema took")
}

type Read<'a> =
    std::pin::Pin<Box<dyn Future<Output = Result<taji_brokerage::Answer, ReadError>> + Send + 'a>>;

/// [`super::stated`] boxed behind a signature: the read [`figured`] runs
/// inside one, so its future cannot name its own type.
fn pinned_read<'a, P: HistoryPlane + ?Sized>(
    plane: &'a P,
    g: &'a Get,
    policy: &'a Policy,
    now: i64,
) -> Read<'a> {
    Box::pin(super::stated(plane, g, policy, now))
}

/// A `statistics` batch as its rows.
pub(super) fn rows_of(batch: &RecordBatch) -> Vec<Row> {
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
    let (symbol, stat, action, provider) = (
        text("symbol"),
        text("stat"),
        text("update_action"),
        text("provider"),
    );
    let (event, init, reference, late) = (
        int("ts_event"),
        int("ts_init"),
        int("ts_ref"),
        int("delay_s"),
    );
    let delayed = batch.column_by_name("delayed").map(|c| c.as_boolean());
    let (price, quantity) = (dec("price"), dec("quantity"));
    let computed = batch.column_by_name("computed").map(|c| c.as_list::<i32>());
    let word = |c: Option<&arrow::array::StringArray>, i| {
        c.filter(|c| c.is_valid(i)).map(|c| c.value(i).to_string())
    };
    let int = |c: Option<&arrow::array::PrimitiveArray<Int64Type>>, i| {
        c.filter(|c| c.is_valid(i)).map(|c| c.value(i))
    };
    let dec = |c: Option<&Decimal128Array>, i| c.and_then(|c| dec_at(c, i));
    (0..batch.num_rows())
        .map(|i| Row {
            symbol: word(symbol, i).unwrap_or_default(),
            ts_event: int(event, i).unwrap_or_default(),
            ts_init: int(init, i).unwrap_or_default(),
            ts_ref: int(reference, i),
            stat: word(stat, i).and_then(|w| Stat::of_word(&w)),
            price: dec(price, i),
            quantity: dec(quantity, i),
            update_action: word(action, i),
            computed: computed.map_or_else(Vec::new, |c| {
                let names = c.value(i);
                let names = names.as_string::<i32>();
                names.iter().flatten().map(str::to_string).collect()
            }),
            provider: word(provider, i),
            delayed: delayed.filter(|c| c.is_valid(i)).map(|c| c.value(i)),
            delay_s: int(late, i),
        })
        .collect()
}

/// The earliest `ts_event` whose `iv` ranks off the daily series: no rank,
/// or no percentile, or 52-week IV range stated beside it.
fn reaches_back(rows: &[Row]) -> Option<i64> {
    by_day(rows)
        .into_iter()
        .filter(|(_, day)| {
            let states = |s: Stat| stated(day, s).is_some();
            states(Stat::Iv)
                && ((!states(Stat::IvRank) && !(states(Stat::IvHigh52w) && states(Stat::IvLow52w)))
                    || !states(Stat::IvPercentile))
        })
        .map(|((_, at), _)| at)
        .min()
}

/// `rows` by symbol and `ts_event`: one statement each.
fn by_day(rows: &[Row]) -> BTreeMap<(&str, i64), Vec<&Row>> {
    let mut days: BTreeMap<(&str, i64), Vec<&Row>> = BTreeMap::new();
    for row in rows {
        days.entry((&row.symbol, row.ts_event))
            .or_default()
            .push(row);
    }
    days
}

/// The row of `day` stating `stat`'s figure.
fn stated<'a>(day: &[&'a Row], stat: Stat) -> Option<&'a Row> {
    day.iter()
        .copied()
        .find(|r| r.stat == Some(stat) && r.price.is_some())
}

/// The rows Taji derives off `rows` and `history`, one provider's: each
/// day's ratios, and its `iv`'s rank and percentile, where
/// that day states the inputs and not the figure.
pub(super) fn derived(rows: &[Row], history: &[Row]) -> Vec<Row> {
    let daily: BTreeMap<i64, Decimal> = history
        .iter()
        .chain(rows)
        .filter(|r| r.stat == Some(Stat::Iv) && r.ts_event.rem_euclid(DAY_NS) == 0)
        .filter_map(|r| Some((r.ts_event, r.price?)))
        .collect();
    let mut out = Vec::new();
    for ((symbol, at), day) in by_day(rows) {
        let mut derive = |figure: Stat, price: Option<Decimal>, inputs: &[&Row]| {
            if let Some(price) = price
                && stated(&day, figure).is_none()
            {
                out.push(Row {
                    symbol: symbol.to_string(),
                    ts_event: at,
                    ts_init: inputs.iter().map(|r| r.ts_init).max().unwrap_or(at),
                    stat: Some(figure),
                    price: Some(price),
                    computed: vec!["price".into()],
                    ..Row::default()
                });
            }
        };
        let figure = |s: Stat| stated(&day, s).and_then(|r| Some((r, r.price?)));
        for (ratio, put, call) in [
            (Stat::PutCallVolume, Stat::PutVolume, Stat::CallVolume),
            (Stat::PutCallOi, Stat::PutOi, Stat::CallOi),
        ] {
            if let (Some((p, put)), Some((c, call))) = (figure(put), figure(call)) {
                derive(ratio, put.checked_div(call), &[p, c]);
            }
        }
        let Some((row, iv)) = figure(Stat::Iv) else {
            continue;
        };
        let window = window(&daily, at, iv);
        match (figure(Stat::IvLow52w), figure(Stat::IvHigh52w)) {
            (Some((l, low)), Some((h, high))) => {
                derive(Stat::IvRank, position(iv, low, high), &[row, l, h]);
            }
            _ => {
                let rank = window
                    .as_ref()
                    .and_then(|w| position(iv, *w.iter().min()?, *w.iter().max()?));
                derive(Stat::IvRank, rank, &[row]);
            }
        }
        let percentile = window.map(|w| {
            let below = w.iter().filter(|v| **v < iv).count();
            Decimal::from(below) * Decimal::ONE_HUNDRED / Decimal::from(SESSIONS)
        });
        derive(Stat::IvPercentile, percentile, &[row]);
    }
    out
}

/// The daily `iv` of the [`SESSIONS`] sessions ending on `at`'s, whose own
/// is `iv`; `None` short of them.
fn window(daily: &BTreeMap<i64, Decimal>, at: i64, iv: Decimal) -> Option<Vec<Decimal>> {
    let day = at - at.rem_euclid(DAY_NS);
    let mut sessions: Vec<Decimal> = daily
        .range(..day)
        .rev()
        .take(SESSIONS - 1)
        .map(|(_, v)| *v)
        .collect();
    sessions.push(iv);
    (sessions.len() == SESSIONS).then_some(sessions)
}

/// Where `iv` sits from `low` to `high`, 0 to 100; `None` for no range.
fn position(iv: Decimal, low: Decimal, high: Decimal) -> Option<Decimal> {
    (high > low).then(|| (iv - low) * Decimal::ONE_HUNDRED / (high - low))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use rust_decimal::Decimal;
    use taji_brokerage::reference::{Stat, statistics::Row};
    use taji_brokerage::{
        Answer, DataProduct, Get, InstrumentClass, Part, Policy, ProviderId, ReadError, Rows,
        Source, Subject,
    };

    use taji_brokerage::OptionRight;
    use taji_brokerage::chain::ChainRow;

    use super::super::super::HistoryPlane;
    use super::super::super::store::Paid;
    use super::{SESSIONS, derived, rows_of};

    const DAY_NS: i64 = super::DAY_NS;
    /// 2026-11-02, a Monday, UTC midnight.
    const START: i64 = 1_793_577_600 * 1_000_000_000;

    fn spy() -> Subject {
        "equity:SPY".parse().expect("an item")
    }

    fn d(v: &str) -> Decimal {
        v.parse().expect("a decimal")
    }

    fn row(at: i64, stat: Stat, price: &str) -> Row {
        Row {
            symbol: "SPY".into(),
            ts_event: at,
            ts_init: at + 21 * 3_600 * 1_000_000_000,
            stat: Some(stat),
            price: Some(d(price)),
            ..Row::default()
        }
    }

    /// `n` daily `iv` rows ending the day before `end`: 0.10 up by 0.001 a day.
    fn ivs(n: usize, end: i64) -> Vec<Row> {
        (0..n)
            .map(|k| {
                let at = end - i64::try_from(n - k).unwrap() * DAY_NS;
                row(
                    at,
                    Stat::Iv,
                    &format!("{}", d("0.10") + d("0.001") * Decimal::from(k)),
                )
            })
            .collect()
    }

    fn figure(rows: &[Row], stat: Stat) -> Option<Decimal> {
        rows.iter()
            .find(|r| r.stat == Some(stat))
            .and_then(|r| r.price)
    }

    /// One provider's day: both sides give the ratios, its `iv` over the 251
    /// days before it ranks and places; each derived row names `price`, and
    /// is knowable at the latest of its inputs.
    #[test]
    fn one_providers_rows_give_its_ranks_and_ratios() {
        let today = vec![
            row(START, Stat::CallVolume, "400"),
            row(START, Stat::PutVolume, "500"),
            row(START, Stat::CallOi, "1000"),
            Row {
                ts_init: START + 30 * 3_600 * 1_000_000_000,
                ..row(START, Stat::PutOi, "800")
            },
            row(START, Stat::Iv, "0.20"),
        ];
        let history = ivs(SESSIONS - 1, START);
        let out = derived(&today, &history);
        assert_eq!(figure(&out, Stat::PutCallVolume), Some(d("1.25")));
        assert_eq!(figure(&out, Stat::PutCallOi), Some(d("0.8")));
        // History runs 0.100 to 0.350; 0.20 sits 40% up it, above 100 of the 252.
        assert_eq!(figure(&out, Stat::IvRank), Some(d("40")));
        let pct = Decimal::from(100) * Decimal::ONE_HUNDRED / Decimal::from(SESSIONS);
        assert_eq!(figure(&out, Stat::IvPercentile), Some(pct));
        assert!(
            out.iter()
                .all(|r| r.computed == ["price"] && r.ts_event == START)
        );
        let oi = out
            .iter()
            .find(|r| r.stat == Some(Stat::PutCallOi))
            .unwrap();
        assert_eq!(oi.ts_init, START + 30 * 3_600 * 1_000_000_000);
        // A day short of the 252 has no rank or percentile.
        let short = derived(&today, &history[1..]);
        assert_eq!(
            (
                figure(&short, Stat::IvRank),
                figure(&short, Stat::IvPercentile)
            ),
            (None, None)
        );
    }

    /// A stated figure is never derived over: a stated ratio and rank stand,
    /// and a stated 52-week IV range ranks without the daily series.
    #[test]
    fn a_stated_figure_beats_a_derived_one() {
        let today = vec![
            row(START, Stat::CallVolume, "400"),
            row(START, Stat::PutVolume, "500"),
            row(START, Stat::PutCallVolume, "1.3"),
            row(START, Stat::Iv, "0.20"),
            row(START, Stat::IvRank, "12"),
            row(START, Stat::IvPercentile, "34"),
        ];
        let out = derived(&today, &ivs(SESSIONS - 1, START));
        assert!(out.is_empty(), "{out:?}");
        let ranged = vec![
            row(START, Stat::Iv, "0.20"),
            row(START, Stat::IvLow52w, "0.10"),
            row(START, Stat::IvHigh52w, "0.30"),
        ];
        let out = derived(&ranged, &[]);
        assert_eq!(figure(&out, Stat::IvRank), Some(d("50")));
        assert_eq!(figure(&out, Stat::IvPercentile), None);
    }

    /// A plane holding IBKR's and Robinhood's own `iv` history of SPY, each
    /// short of 252 days but over them together; an unpinned read answers a
    /// part of each, a pinned one only that provider's rows. Every ask noted.
    struct TwoProviders {
        rows: Vec<(ProviderId, Row)>,
        asked: Mutex<Vec<Option<ProviderId>>>,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for TwoProviders {
        async fn fetch(&self, g: &Get, policy: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            self.asked.lock().unwrap().push(policy.provider);
            let from = g.from.unwrap_or(i64::MIN).saturating_mul(1_000_000_000);
            let to = g.to.saturating_mul(1_000_000_000);
            let mut providers: Vec<ProviderId> = self.rows.iter().map(|(p, _)| *p).collect();
            providers.dedup();
            let parts = providers
                .into_iter()
                .filter(|p| policy.provider.is_none_or(|pinned| pinned == *p))
                .map(|p| {
                    let rows: Vec<Row> = (self.rows.iter())
                        .filter(|(q, r)| *q == p && (from..to).contains(&r.ts_event))
                        .map(|(_, r)| r.clone())
                        .collect();
                    Part {
                        tried: Vec::new(),
                        symbol: Some(spy()),
                        class: Some(InstrumentClass::Equity),
                        provider: Some(p),
                        source: Source::Vendor,
                        fetched_at_utc: None,
                        through_utc: None,
                        count: rows.len(),
                        clamped: false,
                        rows: Rows::Batch(
                            taji_brokerage::reference::statistics::to_batch(&rows).unwrap(),
                        ),
                        error: None,
                        cost_usd: None,
                        segments: Vec::new(),
                    }
                })
                .collect();
            Ok(Answer {
                product: g.product,
                parts,
                missing: Vec::new(),
            })
        }
    }

    /// IBKR's 200 days and Robinhood's 52 make 252 together, but neither
    /// ranks off the other's: each history read is pinned to its part's
    /// provider, so neither part has a rank or percentile; Robinhood's own
    /// 252 give both.
    #[tokio::test]
    async fn a_rank_never_reads_another_providers_rows() {
        let (ibkr, robinhood) = (taji_ibkr::provider(), taji_robinhood_web::provider());
        let today = START + 300 * DAY_NS;
        let now = today / 1_000_000_000 + 2 * 86_400;
        let history = ivs(SESSIONS - 1, today);
        let (old, recent) = history.split_at(199);
        let mut rows: Vec<(ProviderId, Row)> = old.iter().map(|r| (ibkr, r.clone())).collect();
        rows.push((ibkr, row(today, Stat::Iv, "0.20")));
        rows.extend(recent.iter().map(|r| (robinhood, r.clone())));
        rows.push((robinhood, row(today, Stat::Iv, "0.20")));
        let plane = TwoProviders {
            rows,
            asked: Mutex::new(Vec::new()),
        };
        let g = Get {
            class: Some(InstrumentClass::Equity),
            from: Some(today / 1_000_000_000),
            ..Get::new(DataProduct::Statistics, vec![spy()], now)
        };
        let answer = super::super::answer(&plane, &g, &Policy::default(), now)
            .await
            .expect("an answer");
        // A part's ranks and percentiles, each `(price, computed)`.
        let ranks = |answer: &Answer| -> Vec<Vec<(Option<Decimal>, Vec<String>)>> {
            (answer.parts.iter())
                .map(|part| {
                    let Rows::Batch(batch) = &part.rows else {
                        panic!("a batch");
                    };
                    (rows_of(batch).into_iter())
                        .filter(|r| matches!(r.stat, Some(Stat::IvRank | Stat::IvPercentile)))
                        .map(|r| (r.price, r.computed))
                        .collect()
                })
                .collect()
        };
        assert_eq!(answer.parts.len(), 2);
        assert_eq!(ranks(&answer), [vec![], vec![]], "neither part ranked");
        assert_eq!(
            plane.asked.lock().unwrap()[1..],
            [Some(ibkr), Some(robinhood)],
            "each history pinned to its own part's provider"
        );
        let mut whole = plane.rows.clone();
        whole.extend(old.iter().map(|r| (robinhood, r.clone())));
        let plane = TwoProviders {
            rows: whole,
            asked: Mutex::new(Vec::new()),
        };
        let answer = super::super::answer(&plane, &g, &Policy::default(), now)
            .await
            .expect("an answer");
        let providers: Vec<_> = answer.parts.iter().map(|p| p.provider).collect();
        assert_eq!(providers, [Some(ibkr), Some(robinhood)]);
        // A batch holds 10 places.
        let pct = d("39.6825396825");
        let computed = vec!["price".to_string()];
        assert_eq!(
            ranks(&answer),
            [
                vec![],
                vec![(Some(d("40")), computed.clone()), (Some(pct), computed)]
            ]
        );
    }

    /// 2024-01-02 15:00 UTC, 10:00 in New York: when the held chain was read.
    const SNAPSHOT: i64 = 1_704_207_600;

    fn fake() -> Subject {
        "equity:FAKE".parse().expect("an item")
    }

    /// The headless `fake` source's chain (`taji-open/examples/headless/chains.rs`)
    /// as Schwab's, read at [`SNAPSHOT`]: a call and a put at each strike 90 to
    /// 112 on 2024-02-01 and 2024-02-15, each mid its intrinsic at 101.15 plus
    /// 3.00 less 0.20 a dollar from 101, 0.05 either side; `edit` each row.
    fn fake_chain(
        spot: Option<Decimal>,
        edit: impl Fn(&mut ChainRow),
    ) -> taji_brokerage::chain::Chain {
        let mut rows = Vec::new();
        for expiry in ["240201", "240215"] {
            for strike in 90..=112_i64 {
                for right in ['C', 'P'] {
                    let contract = format!("FAKE{expiry}{right}{:08}", strike * 1000);
                    let mut row = ChainRow::listing("FAKE", &contract).expect("an OSI spelling");
                    row.facts.expiry = Some(row.expiry);
                    let intrinsic = match right {
                        'C' => 10_115 - strike * 100,
                        _ => strike * 100 - 10_115,
                    };
                    let mid = intrinsic.max(0) + 300 - 20 * (strike - 101).abs();
                    row.bid = Some(Decimal::new(mid - 5, 2));
                    row.ask = Some(Decimal::new(mid + 5, 2));
                    edit(&mut row);
                    rows.push(row.with_mid());
                }
            }
        }
        taji_brokerage::chain::Chain {
            underlying: "FAKE".into(),
            provider: taji_schwab::provider(),
            spot,
            ts: jiff::Timestamp::from_second(SNAPSHOT).expect("an instant"),
            expiries: Vec::new(),
            rows,
            warnings: Vec::new(),
            feed: None,
        }
    }

    /// FAKE's `statistics` at `at` with `after` 2024-01-10, off a hub that
    /// holds `chain` and links no provider, pinned to `policy`'s.
    fn implied_at(chain: &taji_brokerage::chain::Chain, at: i64, policy: &Policy) -> Answer {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = crate::hub::fake::store();
        store.put_chain(chain, &fake()).expect("held");
        store.settled().expect("landed");
        let hub = crate::hub::fake::stored_hub(&rt, &store);
        let g = Get {
            words: [("after".to_string(), "2024-01-10".to_string())].into(),
            at: Some(at),
            ..Get::new(DataProduct::Statistics, vec![fake()], at)
        };
        let now = taji_types::clock::now().as_second();
        rt.block_on(hub.get(&g, policy, now))
            .expect("an answer")
            .expect("no miss")
    }

    /// The `implied_move` row of `answer`, and why each symbol's figure is missing.
    fn implied(answer: &Answer) -> (Option<Row>, Vec<String>) {
        let row = (answer.parts.iter())
            .filter_map(|part| part.rows.batch())
            .flat_map(rows_of)
            .find(|r| r.stat == Some(Stat::ImpliedMove));
        let why = (answer.missing.iter())
            .map(|m| crate::hub::read::reason(&m.error).to_string())
            .collect();
        (row, why)
    }

    /// The fake chain's straddle at 101 on 2024-02-01, the first expiry after
    /// 2024-01-10, is 3.15 + 3.00 over a spot of 101.15: about 6.08%, Schwab's
    /// alone though Schwab serves no `statistics`, knowable at the snapshot,
    /// pinned or not. Read before the snapshot, there is none: a named gap.
    #[test]
    fn the_implied_move_is_the_straddle_over_the_spot_at_the_snapshot() {
        let chain = fake_chain(Some(d("101.15")), |_| {});
        for policy in [
            Policy::default(),
            Policy {
                provider: Some(taji_schwab::provider()),
                ..Policy::default()
            },
        ] {
            let (row, why) = implied(&implied_at(&chain, SNAPSHOT + 60, &policy));
            let row = row.expect("an implied_move row");
            assert_eq!(row.price, Some((d("6.15") / d("101.15")).round_dp(10)));
            assert_eq!(row.price.map(|p| p.round_dp(4)), Some(d("0.0608")));
            assert_eq!(
                (row.ts_init, row.ts_event),
                (SNAPSHOT * 1_000_000_000, SNAPSHOT * 1_000_000_000)
            );
            // 2024-02-01's UTC midnight.
            assert_eq!(row.ts_ref, Some(1_706_745_600 * 1_000_000_000));
            assert_eq!(
                (row.provider.as_deref(), row.computed),
                (Some("schwab"), vec!["price".to_string()])
            );
            assert_eq!(
                why.len(),
                1,
                "the stated statistics' refusal alone: {why:?}"
            );
        }
        let (row, why) = implied(&implied_at(&chain, SNAPSHOT - 60, &Policy::default()));
        assert_eq!(row, None);
        assert!(
            why.iter()
                .any(|w| w.contains("implied_move of equity:FAKE")),
            "{why:?}"
        );
    }

    /// A plane answering every read with [`fake_chain`] as `.0` serves it now off feed `.1`.
    struct Fed(ProviderId, Option<&'static str>);

    #[async_trait::async_trait]
    impl HistoryPlane for Fed {
        async fn get(
            &self,
            g: &Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, crate::hub::Miss>, ReadError> {
            let chain = fake_chain(Some(d("101.15")), |_| {});
            let expiries = taji_brokerage::chain::with_atm(
                taji_brokerage::chain::Chain::expiries_of(
                    &chain.rows,
                    jiff::civil::date(2024, 1, 2),
                ),
                &chain.rows,
                chain.spot,
            );
            let meta = taji_brokerage::read::ChainMeta {
                underlying: "FAKE".into(),
                provider: Some(self.0),
                snapshot_dt: SNAPSHOT * 1_000_000,
                spot: chain.spot,
                expiries,
                feed: self.1.map(str::to_string),
            };
            let batch = taji_brokerage::read::chain_batch(meta, &chain.rows).expect("a chain");
            Ok(Ok(Answer {
                product: g.product,
                parts: vec![Part {
                    tried: Vec::new(),
                    symbol: Some(fake()),
                    class: Some(taji_brokerage::InstrumentClass::Equity),
                    provider: Some(self.0),
                    source: taji_brokerage::Source::Vendor,
                    fetched_at_utc: Some(SNAPSHOT),
                    through_utc: None,
                    count: batch.num_rows(),
                    clamped: false,
                    rows: Rows::Batch(batch),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            }))
        }
    }

    /// An implied move off keyless Yahoo's delayed chain read now is marked with how late it
    /// runs, as a quote row is; off Schwab's live chain it is not.
    #[test]
    fn an_implied_move_off_a_delayed_chain_is_marked() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let marks = |plane: Fed| {
            let after = jiff::civil::date(2024, 1, 10);
            let at = (SNAPSHOT + 60, None, SNAPSHOT + 60);
            let part = rt
                .block_on(super::implied_move(
                    &plane,
                    &fake(),
                    after,
                    &Policy::default(),
                    at,
                ))
                .expect("an implied_move part");
            let row = rows_of(part.rows.batch().expect("a batch")).remove(0);
            (row.provider, row.delayed, row.delay_s)
        };
        let live = marks(Fed(taji_schwab::provider(), None));
        assert_eq!(live, (Some("schwab".into()), None, None));
        let late = marks(Fed(taji_yahoo::provider(), Some("delayed")));
        assert_eq!(late, (Some("yahoo".into()), Some(true), Some(900)));
    }

    /// A snapshot with no spot, or with one side of the money's call unquoted,
    /// is a gap naming why, never a zero.
    #[test]
    fn a_spotless_or_one_sided_snapshot_is_a_named_gap() {
        let spotless = fake_chain(None, |_| {});
        let one_sided = fake_chain(Some(d("101.15")), |row| {
            if row.strike == Decimal::from(101) && row.right == OptionRight::Call {
                row.bid = None;
            }
        });
        for (chain, said) in [
            (spotless, "no spot"),
            (
                one_sided,
                "no two-sided call and put quote at the 101 strike on 2024-02-01",
            ),
        ] {
            let (row, why) = implied(&implied_at(&chain, SNAPSHOT + 60, &Policy::default()));
            assert_eq!(row, None);
            assert!(why.iter().any(|w| w.contains(said)), "{said}: {why:?}");
        }
    }

    /// 2024-01-02's close, 16:00 in New York.
    const CLOSE: i64 = 1_704_229_200;

    /// [`super::super::held_implied_move`] of FAKE with its report on
    /// 2024-01-10, read off `plane` between [`CLOSE`] and five minutes past it.
    fn held_on<P: HistoryPlane + ?Sized>(
        rt: &tokio::runtime::Runtime,
        plane: &P,
    ) -> Option<Decimal> {
        let report = jiff::civil::date(2024, 1, 10);
        rt.block_on(super::super::held_implied_move(
            plane,
            &fake(),
            report,
            CLOSE,
            CLOSE + 300,
        ))
    }

    /// FAKE's held implied move off a hub holding `chain` alone, snapped `at`.
    fn held_at(mut chain: taji_brokerage::chain::Chain, at: i64) -> Option<Decimal> {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = crate::hub::fake::store();
        chain.ts = jiff::Timestamp::from_second(at).expect("an instant");
        store.put_chain(&chain, &fake()).expect("held");
        store.settled().expect("landed");
        let hub = crate::hub::fake::stored_hub(&rt, &store);
        held_on(&rt, &*hub)
    }

    /// A chain held a minute after the close is priced: the fake chain's
    /// straddle, 6.15 over 101.15; one snapped a minute before the close, or
    /// after the five minutes, or with the money's call one-sided, is none.
    #[test]
    fn a_chain_held_at_the_close_alone_prices_the_held_implied_move() {
        let chain = || fake_chain(Some(d("101.15")), |_| {});
        assert_eq!(
            held_at(chain(), CLOSE + 60),
            Some((d("6.15") / d("101.15")).round_dp(10))
        );
        assert_eq!(
            held_at(chain(), CLOSE),
            Some((d("6.15") / d("101.15")).round_dp(10))
        );
        assert_eq!(held_at(chain(), CLOSE - 60), None, "before the close");
        assert_eq!(
            held_at(chain(), CLOSE + 301),
            None,
            "after the five minutes"
        );
        let one_sided = fake_chain(Some(d("101.15")), |row| {
            if row.strike == Decimal::from(101) && row.right == OptionRight::Call {
                row.bid = None;
            }
        });
        assert_eq!(held_at(one_sided, CLOSE + 60), None, "one-sided");
        assert_eq!(
            held_at(fake_chain(None, |_| {}), CLOSE + 60),
            None,
            "spotless"
        );
    }

    /// A hub whose one source serves chains, metered: the held chain is
    /// priced and a session day held nowhere is none, neither asking it a
    /// read or a quote; the same day's implied move read unguarded quotes its
    /// gap, so the count is live.
    #[test]
    fn the_held_implied_move_asks_no_vendor() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = crate::hub::fake::store();
        let (hub, source, p) = {
            let _in = rt.enter();
            crate::hub::fake::metered_chains_hub(&store)
        };
        let mut chain = fake_chain(Some(d("101.15")), |_| {});
        chain.provider = p;
        chain.ts = jiff::Timestamp::from_second(CLOSE + 60).expect("an instant");
        store.put_chain(&chain, &fake()).expect("held");
        store.settled().expect("landed");
        assert_eq!(
            held_on(&rt, &*hub),
            Some((d("6.15") / d("101.15")).round_dp(10))
        );
        let unheld = rt.block_on(super::super::held_implied_move(
            &*hub,
            &fake(),
            jiff::civil::date(2024, 3, 10),
            CLOSE + 63 * 86_400,
            CLOSE + 63 * 86_400 + 300,
        ));
        assert_eq!(unheld, None);
        assert_eq!(
            (source.reads(), source.costs()),
            (0, 0),
            "a vendor was asked"
        );
        let now = taji_types::clock::now().as_second();
        let bought = Policy {
            buy: true,
            ..Policy::default()
        };
        let until = CLOSE + 63 * 86_400 + 300;
        let report = jiff::civil::date(2024, 3, 10);
        let times = (until, Some(until), now);
        let read = rt.block_on(super::implied_move(&*hub, &fake(), report, &bought, times));
        assert!(
            source.costs() > 0,
            "the control read asked no quote: {read:?}"
        );
    }
}
