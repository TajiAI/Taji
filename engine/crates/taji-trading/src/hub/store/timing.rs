//! The store's timing figures, printed, never asserted: a read, a chart's first
//! paint and 45-day reach off a store that holds them, and one write.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use taji_brokerage::traits::{HistoricalData, LiveStream};
use taji_brokerage::{BrokerageError, InstrumentClass, Interval, Subject};
use taji_types::{Adjustment, OHLCV, Timeframe};

use super::{EquitySession, Piece, Series, Store, db, series_id};
use crate::hub::fake::FakeStream;
use crate::hub::series::{SeriesAsk, SeriesEvent};
use crate::hub::{Hub, Policy, chart_session, tail_start};

const ROUNDS: usize = 5;
/// 2026-09-15 10:31 ET.
const NOW: i64 = 1_789_482_660;
const DAY: i64 = 86_400;

type Fut<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// A vendor holding `bars` that counts its asks.
struct Tape {
    bars: Vec<OHLCV>,
    asked: AtomicUsize,
}

impl HistoricalData for Tape {
    fn get_bars(&self, _: &Subject, _: Timeframe, start: i64, end: i64) -> Fut<'_, Vec<OHLCV>> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let first = self.bars.partition_point(|bar| bar.time < start);
        let last = self.bars.partition_point(|bar| bar.time < end);
        let rows = self.bars[first..last].to_vec();
        Box::pin(async move { Ok(rows) })
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _: Adjustment,
    ) -> Fut<'_, Vec<OHLCV>> {
        self.get_bars(item, timeframe, start, end)
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _: Adjustment,
        _: EquitySession,
    ) -> Fut<'_, Vec<OHLCV>> {
        self.get_bars(item, timeframe, start, end)
    }
}

fn bar(time: i64) -> OHLCV {
    let px = Decimal::from(100);
    OHLCV {
        time,
        open: px,
        high: px,
        low: px,
        close: px,
        volume: Decimal::from(1_000),
        vwap: None,
        ..OHLCV::default()
    }
}

/// The minutes of `session` from `from` before `to`, at most `n`.
fn minutes(session: EquitySession, from: i64, to: i64, n: usize) -> Vec<i64> {
    (from..to)
        .step_by(60)
        .filter(|&t| chart_session("AAPL", InstrumentClass::Equity, session, t).is_some())
        .take(n)
        .collect()
}

fn aapl() -> Series {
    Series {
        symbol: "AAPL".into(),
        class: InstrumentClass::Equity,
        interval: Interval::OneMinute,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: EquitySession::Regular,
    }
}

/// `rows` written whole through [`Store::extend`].
fn seeded(store: &Store, rows: &[OHLCV]) {
    let piece = (rows[0].time, rows[rows.len() - 1].time + 60);
    let write = Piece::new(aapl(), rows, piece, NOW, None, None).expect("a piece");
    store.extend(write).expect("the seed");
    store.settled().expect("the seed landed");
    store.checkpoint().expect("the files hold it");
}

/// A copy of the files `from` holds, opened as a store nothing has read.
fn cold(from: &Store, into: &Path) -> Store {
    fn copy(from: &Path, into: &Path) {
        std::fs::create_dir_all(into).expect("a directory");
        for entry in std::fs::read_dir(from).expect("a store root") {
            let entry = entry.expect("an entry");
            let to = into.join(entry.file_name());
            if entry.file_type().expect("a type").is_dir() {
                copy(&entry.path(), &to);
            } else {
                std::fs::copy(entry.path(), to).expect("a file");
            }
        }
    }
    copy(&from.root, into);
    let store = Store::new(into.to_path_buf());
    store.connect().expect("the copy opens");
    store
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1_000.0
}

fn report(name: &str, mut took: Vec<f64>, target: &str) {
    took.sort_by(f64::total_cmp);
    println!(
        "{name:<30} median {:>8.2} ms  min {:>8.2}  max {:>8.2}  target {target}",
        took[took.len() / 2],
        took[0],
        took[took.len() - 1],
    );
}

/// Run: `cargo test --release -p taji-trading --lib hub::store::timing -- --ignored --nocapture`
#[ignore = "prints timings: run by hand in release"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stores_timing_figures() {
    let tmp = tempfile::tempdir().expect("a temp store");

    // 1. Store::read of 17.5k 1m bars of one series.
    let rows: Vec<OHLCV> = minutes(EquitySession::Regular, NOW - 90 * DAY, NOW, 17_500)
        .into_iter()
        .map(bar)
        .collect();
    assert_eq!(rows.len(), 17_500);
    let source = Store::new(tmp.path().join("read"));
    seeded(&source, &rows);
    let (from, to) = (rows[0].time, rows[rows.len() - 1].time + 60);
    let mut took = Vec::new();
    for round in 0..ROUNDS {
        let store = cold(&source, &tmp.path().join(format!("read-{round}")));
        let held = store
            .find(
                "AAPL",
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                None,
                EquitySession::Regular,
            )
            .expect("the series is held");
        let since = Instant::now();
        let got = store
            .read(&held, Timeframe::OneMinute, from, to)
            .expect("a read");
        took.push(ms(since));
        assert_eq!(got.len(), rows.len());
    }
    report("Store::read 17.5k 1m bars", took, "<= 10 ms");

    // 2 and 3. A chart's first paint and its 45-day reach, on the window's
    // default session, off a store a vendor filled once and is not asked again.
    let session = EquitySession::Extended;
    let tape = Arc::new(Tape {
        bars: minutes(session, NOW - 50 * DAY, NOW, usize::MAX)
            .into_iter()
            .map(bar)
            .collect(),
        asked: AtomicUsize::new(0),
    });
    let item: Subject = "equity:AAPL".parse().expect("an item");
    let ask = SeriesAsk {
        symbol: item.clone(),
        timeframe: Timeframe::OneMinute,
        adjustment: None,
        session,
        // The first paint's span: its newest 1,000 bars, no further back than 3 days.
        from: tail_start(
            "AAPL",
            InstrumentClass::Equity,
            Timeframe::OneMinute,
            session,
            1_000,
            NOW,
        )
        .max(NOW - 3 * DAY),
    };
    let hub_on = |store: Store| {
        let stream = FakeStream::new() as Arc<dyn LiveStream>;
        let hub = Hub::stored(
            vec![(taji_alpaca::provider(), stream)],
            tokio::runtime::Handle::current(),
            store,
        );
        hub.seat(taji_alpaca::provider(), tape.clone());
        // Held at NOW: a read a year ahead saturates `elapsed` at zero.
        let read = tokio::time::Instant::now() + Duration::from_secs(365 * DAY.unsigned_abs());
        *crate::hub::lock(&hub.clock) = Some((NOW, read));
        hub
    };
    let filled = Store::new(tmp.path().join("paint"));
    let hub = hub_on(filled.clone());
    let mut series = hub.series(&ask, &Policy::default());
    let SeriesEvent::History { bars, .. } = series.recv().await else {
        panic!("the filling paint is not a history");
    };
    assert!(!bars.is_empty());
    series
        .reach(NOW - 45 * DAY, |_, _, _| {})
        .await
        .expect("the filling reach");
    filled.settled().expect("the fill landed");
    filled.checkpoint().expect("the files hold it");
    tape.asked.store(0, Ordering::Relaxed);
    let (mut paint, mut reach) = (Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        let hub = hub_on(cold(&filled, &tmp.path().join(format!("paint-{round}"))));
        let since = Instant::now();
        let mut series = hub.series(&ask, &Policy::default());
        let event = series.recv().await;
        paint.push(ms(since));
        let SeriesEvent::History { bars, .. } = event else {
            panic!("the first paint is not a history: {event:?}");
        };
        assert!(!bars.is_empty());
        let since = Instant::now();
        let (older, _) = series
            .reach(NOW - 45 * DAY, |_, _, _| {})
            .await
            .expect("the reach");
        reach.push(ms(since));
        assert!(!older.is_empty());
    }
    assert_eq!(
        tape.asked.load(Ordering::Relaxed),
        0,
        "the vendor was asked"
    );
    report("first paint", paint, "<= 193 ms");
    report("45-day reach after paint", reach, "<= 412 ms");

    // 4. One pull of 10k bars applied, per file, as `Store::extend` applies it.
    let pull: Vec<OHLCV> = rows[..10_000].to_vec();
    let piece = (pull[0].time, pull[pull.len() - 1].time + 60);
    let (mut pulls, mut duck, mut catalog) = (Vec::new(), Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        let store = Store::new(tmp.path().join(format!("write-{round}")));
        store.connect().expect("an empty store opens");
        let write = Piece::new(aapl(), &pull, piece, NOW, None, None).expect("a piece");
        let id = series_id(&aapl());
        let since = Instant::now();
        let applying = store
            .behind(&write.pull(&id), Some(piece), pull.len())
            .expect("the pull logged");
        store.log_added(&id, write.added).expect("the span logged");
        pulls.push(ms(since));
        let (rows_at, catalog_at) = (
            Arc::new(Mutex::new(None::<Instant>)),
            Arc::new(Mutex::new(None::<Instant>)),
        );
        let write = Arc::new(write);
        let (stamp_rows, stamp_catalog) = (rows_at.clone(), catalog_at.clone());
        let (for_rows, for_catalog) = (write.clone(), write);
        db::write_sync(
            &store.root,
            applying,
            move |c| {
                *stamp_rows.lock().expect("a stamp") = Some(Instant::now());
                super::piece_rows(c, &for_rows)
            },
            move |c, rows| {
                *stamp_catalog.lock().expect("a stamp") = Some(Instant::now());
                super::piece_catalog(c, &for_catalog, *rows)
            },
        )
        .expect("the pull applied");
        let end = Instant::now();
        let (rows_at, catalog_at) = (
            rows_at.lock().expect("a stamp").expect("rows ran"),
            catalog_at.lock().expect("a stamp").expect("catalog ran"),
        );
        duck.push((catalog_at - rows_at).as_secs_f64() * 1_000.0);
        catalog.push((end - catalog_at).as_secs_f64() * 1_000.0);
    }
    report("write 10k bars: pulls.db", pulls, "-");
    report("write 10k bars: taji.duckdb", duck, "-");
    report("write 10k bars: catalog.db", catalog, "-");
}
