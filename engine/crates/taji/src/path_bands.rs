//! `taji.paths`: a path study's bands and paths, which the `taji.path_bands`
//! layer draws stepped and `taji.path_fan` as lines. From today's entry, one
//! row per bar offset of the study's span: the entry price times one plus
//! each of the five percentiles of the past paths there, and each past
//! period's path, the nearest days' first, dated a bar apart on the symbol's
//! session calendar, so the rows run past now. Every row is knowable when the study ran (C4). The
//! compiled-in source `taji` ([`crate::sessions`]) serves them, finding the
//! study on whichever desk stored it: study ids are minted globally.

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};
use taji_brokerage::Subject;
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_plugin::vendor::{Unit, VendorError};
use taji_types::Timeframe;

use crate::desks_dir::STUDIES;
use crate::study::card::Card;
use crate::study::path::PathLine;

/// The product's wire word.
pub const PRODUCT: &str = "taji.paths";

/// What a layer may draw, served to clients as `consts.maxLayerInstances` of `packages/wire`.
pub const MAX_LAYER_INSTANCES: usize = 500_000;

/// The cap less room for the fan's own labels.
const DRAWN: usize = MAX_LAYER_INSTANCES - 1_000;

/// One row: a bar's start, the five percentile prices there and each
/// period's price.
#[derive(Debug, Clone, PartialEq)]
pub struct Band {
    pub ts_utc: i64,
    /// p10, p25, median, p75, p90.
    pub prices: [f64; 5],
    /// The periods behind them.
    pub n: usize,
    /// Periods whose end lies within the 25th–75th percentile at the end.
    pub inside: usize,
    /// Each period's price here, the nearest days' first.
    pub lines: Vec<f64>,
    /// How many of `lines`, from the first, are nearest days.
    pub near: usize,
}

/// A study as stored at `<desk>/studies/<id>.json`, as this product reads it.
#[derive(Debug, Deserialize)]
pub struct Stored {
    /// When it ran: every row's `knowable_utc`.
    pub at_utc: i64,
    /// `null` for a run that failed.
    pub card: Option<Card>,
}

/// Study `id` stored on any of `desks`; `None` for an id that is no study id,
/// or none stored by that id.
#[must_use]
pub fn stored(desks: &[PathBuf], id: &str) -> Option<Stored> {
    // Parsed, so the id joins a path only as a uuid.
    let id = uuid::Uuid::parse_str(id).ok()?;
    let file = format!("{id}.json");
    desks.iter().find_map(|dir| {
        let body = std::fs::read(dir.join(STUDIES).join(&file)).ok()?;
        serde_json::from_slice(&body)
            .map_err(|e| log::warn!("{PRODUCT}: study {id} unread ({e})"))
            .ok()
    })
}

/// `item`'s bands off `card`: one per offset 0 to the span's `after` from its
/// forming entry. None for a card with no single path row, under the floor,
/// with no entry forming, or of another symbol.
#[must_use]
pub fn bands(card: &Card, item: &Subject) -> Vec<Band> {
    let [row] = &card.rows[..] else {
        return Vec::new();
    };
    let Some(paths) = &row.paths else {
        return Vec::new();
    };
    let (Some(quantiles), Some(today), Some([inside, _])) =
        (&paths.quantiles, &paths.today, paths.inside)
    else {
        return Vec::new();
    };
    let Some(tf) = Timeframe::from_word(&card.timeframe) else {
        return Vec::new();
    };
    if today.symbol != item.to_string() {
        return Vec::new();
    }
    let nearest: Vec<&PathLine> = (card.near.iter().flat_map(|near| &near.days))
        .filter_map(|day| paths.lines.iter().find(|line| line.at == day.at))
        .collect();
    let rest = (paths.lines.iter()).filter(|line| !nearest.iter().any(|n| n.at == line.at));
    let lines: Vec<&PathLine> = nearest.iter().copied().chain(rest).collect();
    let cal = SessionCalendar::of_item(item);
    let [before, after] = paths.span;
    // The fan draws a segment per line and offset; the layer refuses more than it may draw.
    let fits = DRAWN / (after + 1);
    let mut ts = today.at;
    (0..=after)
        .map(|k| {
            if k > 0 {
                ts = next(cal, tf, ts);
            }
            Band {
                ts_utc: ts,
                prices: quantiles[before + k].map(|q| today.price * (1.0 + q)),
                n: paths.n,
                inside,
                lines: (lines.iter().take(fits))
                    .map(|line| today.price * (1.0 + line.returns[before + k]))
                    .collect(),
                near: nearest.len(),
            }
        })
        .collect()
}

/// The start of the bar after the one starting at `t`: on `cal`, an
/// intraday bar's next inside the regular session, else the next session's
/// open, and a daily bar's the next session's UTC midnight (a daily bar's
/// stamp); with no calendar, or coarser than daily, `tf` on.
fn next(cal: Option<SessionCalendar>, tf: Timeframe, t: i64) -> i64 {
    let plain = t + tf.seconds();
    let (Some(cal), Ok(at)) = (cal, jiff::Timestamp::from_second(t)) else {
        return plain;
    };
    let after = |date: jiff::civil::Date| {
        (date.series(jiff::ToSpan::day(1)).skip(1).take(14)).find_map(|d| cal.session(d))
    };
    if tf.is_intraday() {
        let Some(session) = calendar::session_at(cal, at) else {
            return plain;
        };
        if plain < session.close.as_second() {
            return plain;
        }
        return after(session.date).map_or(plain, |s| s.open.as_second());
    }
    if tf != Timeframe::Daily {
        return plain;
    }
    let date = at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
    after(date)
        .and_then(|s| s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
        .map_or(plain, |midnight| midnight.timestamp().as_second())
}

/// The rows of `unit` (one symbol, its `study` word) opening in
/// `[from, to)`, `to` defaulting to `now`, off the studies stored on `desks`.
///
/// # Errors
/// A read naming no symbol, no study, or a study stored on no desk.
pub fn served(
    desks: &[PathBuf],
    unit: &Unit,
    now: i64,
    version: &str,
) -> Result<Value, VendorError> {
    let item = (unit.asked.as_ref())
        .ok_or_else(|| VendorError::Config(format!("{PRODUCT} reads one symbol")))?;
    let id = (unit.words.get("study"))
        .filter(|id| !id.is_empty())
        .ok_or_else(|| VendorError::Config(format!("{PRODUCT}: name a study")))?;
    let study = stored(desks, id)
        .ok_or_else(|| VendorError::Config(format!("study {id}: stored on no desk")))?;
    let to = unit.to.unwrap_or(now);
    let rows: Vec<Value> = (study.card.iter())
        .flat_map(|card| bands(card, item))
        .filter(|b| unit.from.is_none_or(|from| from <= b.ts_utc) && b.ts_utc < to)
        .map(|b| {
            let [p10, p25, median, p75, p90] = b.prices;
            json!({
                "ts_utc": b.ts_utc,
                "p10": p10,
                "p25": p25,
                "median": median,
                "p75": p75,
                "p90": p90,
                "n": b.n,
                "inside": b.inside,
                "lines": b.lines,
                "near": b.near,
                "knowable_utc": study.at_utc,
                "recorded": false,
                "version": version,
                "stated": false,
            })
        })
        .collect();
    Ok(json!({ "rows": rows }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow::array::AsArray;
    use arrow::datatypes::{Float64Type, Int64Type};
    use serde_json::json;
    use taji_brokerage::{
        Answer, DataProduct, Get, InstrumentClass, Part, Policy, ReadError, Rows, Source,
    };
    use taji_chart_objects::DeskId;
    use taji_indicators::defs;
    use taji_indicators_host::IndicatorHost;
    use taji_script::Lane;
    use taji_trading::hub::HistoryPlane;
    use taji_trading::hub::store::{Paid, Store};
    use taji_types::{OHLCV, px};

    use super::*;
    use crate::study::run::{self, Context};

    /// A Monday, midnight UTC.
    const MONDAY: i64 = 1_704_067_200;

    /// The start of weekday bar `i` from [`MONDAY`].
    fn day(i: usize) -> i64 {
        MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400
    }

    /// `n` events 30 daily bars apart, event `i` rising evenly to
    /// `0.001 * i + 0.0005` ten bars past entry, flat at 100 otherwise, then
    /// one entry three bars from the end, forming: as `study::path`'s tests.
    fn planted(n: usize) -> (Vec<OHLCV>, Vec<usize>) {
        let len = 10 + 30 * n + 4;
        let mut closes = vec![100.0; len];
        let mut entries: Vec<usize> = (0..n).map(|i| 10 + 30 * i).collect();
        entries.push(len - 4);
        for (i, &e) in entries.iter().enumerate().take(n) {
            for k in 1..=10 {
                closes[e + k] = 100.0 * (1.0 + (0.001 * i as f64 + 0.0005) * k as f64 / 10.0);
            }
        }
        let d = |v: f64| px::from_f64(v).unwrap();
        let bars = (closes.iter().enumerate())
            .map(|(i, &c)| OHLCV {
                time: day(i),
                open: d(c),
                high: d(c),
                low: d(c),
                close: d(c),
                volume: d(1_000.0),
                ..OHLCV::default()
            })
            .collect();
        (bars, entries)
    }

    static NO_WORLD: crate::plugin::readiness::World = crate::plugin::readiness::World {
        shipped: Vec::new(),
        servers: Vec::new(),
        plugins: Vec::new(),
        written: Vec::new(),
    };

    fn no_rows(_: &Get) -> Result<Vec<crate::study::events::Served>, crate::watches::Unread> {
        Ok(Vec::new())
    }

    /// A path study `[5, 10]` of `planted(n)` on AAPL, run and stored under
    /// `dir` at the day after the last bar; its id and that instant.
    fn studied(dir: &std::path::Path, n: usize) -> (String, i64) {
        let (bars, entries) = planted(n);
        let listed: Vec<Value> = (entries.iter())
            .map(|&e| json!({"symbol": "equity:AAPL", "at_utc": bars[e].time}))
            .collect();
        let spec = serde_json::from_value(
            json!({"events": {"list": listed}, "measure": {"path": {"span": [5, 10]}}}),
        )
        .unwrap();
        let now = bars.last().unwrap().time + 86_400;
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(bars.clone().into());
        let cx = Context {
            desk: DeskId::new(),
            dir,
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            rows: &no_rows,
            hold: &run::alone,
            progress: &|_, _, _| true,
            assumed: &[],
            world: &NO_WORLD,
            store: None,
            implied: None,
            now,
        };
        (run::run(spec, &cx).expect("runs").id, now)
    }

    /// UTC midnight of 2028-`month`-`day`, a daily bar's stamp.
    fn midnight(month: i8, day: i8) -> i64 {
        jiff::civil::date(2028, month, day)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
    }

    /// The forming entry of `planted(40)`: Monday 2028-08-21, three bars held.
    /// Its ten bars on: the week's, the next week's, and past Labor Day.
    fn dated() -> Vec<i64> {
        [
            (8, 21),
            (8, 22),
            (8, 23),
            (8, 24),
            (8, 25),
            (8, 28),
            (8, 29),
            (8, 30),
            (8, 31),
            (9, 1),
            (9, 5),
        ]
        .map(|(m, d)| midnight(m, d))
        .to_vec()
    }

    /// Type 7 percentiles of `0.0005, 0.0015 .. 0.0395` ten bars out.
    const END: [f64; 5] = [0.0044, 0.01025, 0.02, 0.02975, 0.0356];

    #[test]
    fn a_planted_paths_bands_are_priced_off_the_entry_and_dated_on_the_session_calendar() {
        let dir = tempfile::tempdir().unwrap();
        let (id, now) = studied(dir.path(), 40);
        let study = stored(&[dir.path().to_owned()], &id).expect("stored");
        assert_eq!(study.at_utc, now);
        let bands = bands(study.card.as_ref().unwrap(), &crate::it("equity:AAPL"));
        assert_eq!(bands.iter().map(|b| b.ts_utc).collect::<Vec<_>>(), dated());
        for (k, band) in bands.iter().enumerate() {
            assert_eq!(band.n, 40);
            assert_eq!((band.inside, band.lines.len(), band.near), (20, 40, 0));
            for (i, got) in band.lines.iter().enumerate() {
                let want = 100.0 * (1.0 + (0.001 * i as f64 + 0.0005) * k as f64 / 10.0);
                assert!(
                    (got - want).abs() < 1e-9,
                    "line {i} at {k}: {got} for {want}"
                );
            }
            for (got, end) in band.prices.iter().zip(END) {
                let want = 100.0 * (1.0 + end * k as f64 / 10.0);
                assert!((got - want).abs() < 1e-9, "offset {k}: {got} for {want}");
            }
        }
    }

    /// The `desk-study` fixture's card, forming at its last line: the nearest
    /// days' lines lead each row, in the card's order.
    #[test]
    fn the_nearest_days_lines_come_first() {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/wire/desk-study.json")).unwrap();
        let mut card: Card = serde_json::from_value(fixture["card"].clone()).unwrap();
        let paths = card.rows[0].paths.as_mut().unwrap();
        let at = paths.lines.last().unwrap().at;
        paths.today = Some(crate::study::path::Today {
            symbol: "equity:AAPL".into(),
            at,
            offset: 0,
            price: 100.0,
            ret: 0.0,
            through_utc: at,
            percentile: None,
        });
        let paths = card.rows[0].paths.clone().unwrap();
        let days = &card.near.as_ref().unwrap().days;
        let bands = bands(&card, &crate::it("equity:AAPL"));
        assert_eq!(bands.len(), 7);
        for (k, band) in bands.iter().enumerate() {
            assert_eq!((band.near, band.inside), (5, 23));
            assert_eq!(band.lines.len(), paths.lines.len());
            for (day, got) in days.iter().zip(&band.lines) {
                let line = paths.lines.iter().find(|l| l.at == day.at).unwrap();
                assert!((got - 100.0 * (1.0 + line.returns[k])).abs() < 1e-9);
            }
        }
    }

    /// A study whose lines times offsets pass the layer's instance cap keeps
    /// the nearest days' lines that fit; `n` and `inside` still count every one.
    #[test]
    fn lines_past_the_layer_cap_are_cut_from_the_far_end() {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/wire/desk-study.json")).unwrap();
        let mut card: Card = serde_json::from_value(fixture["card"].clone()).unwrap();
        let paths = card.rows[0].paths.as_mut().unwrap();
        let at = paths.lines.last().unwrap().at;
        paths.today = Some(crate::study::path::Today {
            symbol: "equity:AAPL".into(),
            at,
            offset: 0,
            price: 100.0,
            ret: 0.0,
            through_utc: at,
            percentile: None,
        });
        let first = paths.lines.clone();
        while paths.lines.len() < 150_000 {
            paths.lines.extend(first.iter().cloned());
        }
        let (n, whole) = (paths.n, paths.lines.len());
        let days = card.near.as_ref().unwrap().days.clone();
        let bands = bands(&card, &crate::it("equity:AAPL"));
        assert_eq!(bands.len(), 7);
        for (k, band) in bands.iter().enumerate() {
            assert!(band.lines.len() < whole);
            assert!(band.lines.len() * bands.len() <= 500_000);
            assert_eq!((band.n, band.near), (n, 5));
            for (day, got) in days.iter().zip(&band.lines) {
                let line = first.iter().find(|l| l.at == day.at).unwrap();
                assert!((got - 100.0 * (1.0 + line.returns[k])).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn under_the_floor_for_another_symbol_or_no_such_study_there_are_no_bands() {
        let dir = tempfile::tempdir().unwrap();
        let desks = [dir.path().to_owned()];
        let (id, _) = studied(dir.path(), 29);
        let card = stored(&desks, &id).unwrap().card.unwrap();
        assert_eq!(bands(&card, &crate::it("equity:AAPL")), []);
        let (id, _) = studied(dir.path(), 40);
        let card = stored(&desks, &id).unwrap().card.unwrap();
        assert_eq!(bands(&card, &crate::it("equity:MSFT")), []);
        assert!(stored(&desks, &uuid::Uuid::nil().to_string()).is_none());
        assert!(stored(&desks, "../studies/x").is_none());
    }

    #[test]
    fn an_intraday_bar_steps_inside_the_session_then_to_the_next_open() {
        let et = |month: i8, day: i8, h: i8, m: i8| {
            calendar::et_wall_instant(jiff::civil::date(2028, month, day), h, m)
                .unwrap()
                .as_second()
        };
        let cal = SessionCalendar::of_item(&crate::it("equity:AAPL"));
        let tf = Timeframe::from_word("1h").unwrap();
        assert_eq!(next(cal, tf, et(8, 25, 14, 30)), et(8, 25, 15, 30));
        // Friday's last bar: Monday's open.
        assert_eq!(next(cal, tf, et(8, 25, 15, 30)), et(8, 28, 9, 30));
        // No calendar: around the clock.
        assert_eq!(next(None, tf, et(8, 25, 15, 30)), et(8, 25, 15, 30) + 3_600);
    }

    /// A plane whose `taji.paths` reads are the source's, over `desks`.
    struct Served(Vec<PathBuf>, i64);

    #[async_trait::async_trait]
    impl HistoryPlane for Served {
        async fn get(
            &self,
            g: &Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            taji_trading::hub::answer(self, &Store::temp(), g, policy, now).await
        }

        async fn fetch(&self, g: &Get, _: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            let unit = Unit {
                product: g.product,
                class: InstrumentClass::Equity,
                asked: g.symbols.first().cloned(),
                from: g.from,
                to: Some(g.to),
                limit: g.limit,
                words: g.words.clone(),
                refresh: false,
            };
            let body = served(&self.0, &unit, self.1, "0.1.0").expect("served");
            let batch = g.product.batch(&body["rows"]).expect("the product's rows");
            Ok(Answer {
                product: g.product,
                parts: vec![Part {
                    tried: Vec::new(),
                    symbol: unit.asked,
                    class: Some(InstrumentClass::Equity),
                    provider: Some(crate::sessions::provider()),
                    source: Source::Vendor,
                    fetched_at_utc: Some(self.1),
                    through_utc: None,
                    count: batch.num_rows(),
                    clamped: false,
                    rows: Rows::Batch(batch),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            })
        }
    }

    /// C4 through `get`: every band is knowable when the study ran, so a read
    /// to a future `to` serves the rows past now.
    #[test]
    fn get_with_a_future_to_serves_the_bands_past_now() {
        let (wake, _) = crate::data::wake_lanes();
        let native = Arc::new(crate::native::Native::new(None));
        crate::plugin::Registry::default().add(
            Arc::new(crate::sessions::Sessions),
            &wake,
            Some(&native),
        );
        assert!(DataProduct::of_wire(PRODUCT).is_some(), "registered");
        let dir = tempfile::tempdir().unwrap();
        let (id, now) = studied(dir.path(), 40);
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let hub: Arc<dyn HistoryPlane> = Arc::new(Served(vec![dir.path().to_owned()], now));
        let dated = dated();
        let read = |to: i64| {
            let request = crate::wire::Request {
                method: "GET".into(),
                path: format!(
                    "/get/{PRODUCT}?symbols=equity:AAPL&study={id}&from={}&to={to}",
                    dated[0]
                ),
                body: Vec::new(),
                token: None,
                scope: taji_plugin::Scope::Local,
                hand: false,
                nonce: None,
                origin: None,
                upgrade: None,
                ws_key: None,
                accept_encoding: None,
                chat: None,
                client: None,
                by: None,
                asked: None,
                pane: None,
            };
            let reply = crate::wire::data::intercept(&request, &store, &hub, now, &|_| None)
                .expect("a read");
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            taji_brokerage::read::decode_ipc(&reply.body).expect("arrow")
        };
        let batch = read(dated[10] + 86_400);
        let column = |name| batch.column_by_name(name).expect(name).clone();
        assert_eq!(
            column("ts_utc").as_primitive::<Int64Type>().values(),
            &dated[..]
        );
        assert_eq!(
            column("knowable_utc").as_primitive::<Int64Type>().values(),
            &[now; 11]
        );
        let median = column("median");
        let median = median.as_primitive::<Float64Type>().values();
        assert!((median[10] - 102.0).abs() < 1e-9, "{median:?}");
        assert_eq!(column("n").as_primitive::<Int64Type>().values(), &[40; 11]);
        assert_eq!(
            column("inside").as_primitive::<Int64Type>().values(),
            &[20; 11]
        );
        assert_eq!(
            column("near").as_primitive::<Int64Type>().values(),
            &[0; 11]
        );
        let lines = column("lines");
        let lines = lines.as_list::<i32>();
        assert!((0..11).all(|i| lines.value_length(i) == 40), "{lines:?}");
        // `to` defaulting to now: the bars held alone.
        assert_eq!(read(now).num_rows(), 4);
    }
}
