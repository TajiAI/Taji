//! The option statistics the kernel derives on a `statistics` read (its rows
//! of [`taji_brokerage::derived::DERIVED`]), each off one provider's own
//! rows and never another's ([`figured`]): `put_call_volume` and
//! `put_call_oi` where it states both sides; `iv_rank` over its stated
//! `iv_high_52w` and `iv_low_52w`, else, as `iv_percentile`, over its daily
//! `iv` of the past [`SESSIONS`] sessions, today's among them, null short of
//! them. A figure the provider states is never derived; a derived row names
//! `price` in `computed`.

use std::collections::BTreeMap;

use arrow::array::{Array, AsArray, Decimal128Array, RecordBatch};
use arrow::datatypes::Int64Type;
use rust_decimal::Decimal;
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::{Stat, statistics, statistics::Row};
use taji_brokerage::{DataProduct, Get, Part, Policy, ReadError, Rows};

use super::super::HistoryPlane;

/// The sessions a rank or percentile without a stated range reads: 52 weeks.
pub(crate) const SESSIONS: usize = 252;

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// How far before a day its [`SESSIONS`] sessions reach, holidays among them.
const LOOKBACK_SECS: i64 = 400 * 86_400;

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
    let (symbol, stat, action, provider) = (
        text("symbol"),
        text("stat"),
        text("update_action"),
        text("provider"),
    );
    let (event, init, reference) = (int("ts_event"), int("ts_init"), int("ts_ref"));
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
}
