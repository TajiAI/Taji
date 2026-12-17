//! A future's whole Globex tape on the paths that must not lose a bar: its
//! [`GLOBEX_GUARDS`] bars, outside RTH, in every read that names no view.
use super::*;
use crate::hub::fake::{GLOBEX_DAY, GLOBEX_GUARDS, GLOBEX_HOURS, Globex};

/// A week past the session: every bar closed.
const NOW: i64 = GLOBEX_DAY + 7 * DAY;

/// A hub over a fresh store reading ESZ26 off [`Globex`] as TradeStation.
fn globex_hub(runtime: &tokio::runtime::Runtime) -> (tempfile::TempDir, Arc<Hub>, Arc<Globex>) {
    let (tmp, store) = store();
    let hub = stored_hub(runtime, &store);
    let vendor = Arc::new(Globex::default());
    hub.seat(taji_tradestation::provider(), vendor.clone());
    *lock(&hub.wanted) = vec![taji_tradestation::provider()];
    (tmp, hub, vendor)
}

/// TradeStation's `barcharts` over [`GLOBEX_HOURS`] as its raw answer: a bar a
/// timeframe from the open, stamped at its close, the last cut at the session's.
struct StampedGlobex;

impl HistoricalData for StampedGlobex {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        panic!("a TradeStation pull is raw")
    }

    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
        _session: EquitySession,
    ) -> Option<taji_brokerage::traits::RawBars<'_>> {
        let (open, close) = GLOBEX_HOURS;
        let width = timeframe.seconds();
        let bars: Vec<String> = (open..close)
            .step_by(usize::try_from(width).expect("a width"))
            .filter(|t| (start..end).contains(t))
            .map(|t| {
                let stamp = jiff::Timestamp::from_second((t + width).min(close)).expect("a time");
                format!(
                    r#"{{"High":"101","Low":"99","Open":"100","Close":"100","TimeStamp":"{stamp}","TotalVolume":"100","TotalTicks":5,"UpVolume":60,"DownVolume":40,"IsRealtime":false,"IsEndOfHistory":false,"BarStatus":"Closed"}}"#
                )
            })
            .collect();
        let url = format!(
            "https://api.tradestation.com/v3/marketdata/barcharts/{}",
            item.key()
        );
        Some(Box::pin(async move {
            Ok(taji_brokerage::traits::Raw {
                format: taji_tradestation::hist::BARS_FORMAT,
                request: vec![serde_json::json!({"method": "GET", "url": url, "params": {}})],
                pages: vec![bytes::Bytes::from(format!(
                    r#"{{"Bars":[{}]}}"#,
                    bars.join(",")
                ))],
            })
        }))
    }
}

/// ESZ26's `timeframe` bars over the session, in `session`.
fn es(timeframe: Timeframe, session: Option<EquitySession>) -> Get {
    Get {
        timeframe: Some(timeframe),
        session,
        from: Some(GLOBEX_HOURS.0),
        ..Get::new(DataProduct::Bars, vec![it("future:ESZ26")], GLOBEX_HOURS.1)
    }
}

/// `g` through [`Hub::get`] at [`NOW`]: its bars' stamps, else the refusal.
fn got(hub: &Hub, g: &Get) -> Result<Vec<i64>, ReadError> {
    got_on(hub, g, &Policy::default())
}

/// [`got`] under `policy`; a symbol refused is the read's refusal.
fn got_on(hub: &Hub, g: &Get, policy: &Policy) -> Result<Vec<i64>, ReadError> {
    let answer = hub.get(g, policy, NOW).block()?.expect("no miss");
    hub.store.settled().expect("landed");
    if let Some(missing) = answer.missing.first() {
        return Err(missing.error.clone());
    }
    Ok(bars_of(&answer.parts[0])
        .iter()
        .map(|bar| bar.time)
        .collect())
}

/// Named or not, a future's view reads one tape: the vendor is asked
/// `regular`, ESZ26's spans are held `extended`, and a read naming no view or
/// `extended` holds the bars outside RTH.
#[test]
fn a_futures_read_holds_its_globex_tape_in_every_view() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    for session in [
        None,
        Some(EquitySession::Regular),
        Some(EquitySession::Extended),
    ] {
        let (_tmp, hub, vendor) = globex_hub(&runtime);
        let times = got(&hub, &es(Timeframe::FiveMinute, session)).expect("the bars");
        if session != Some(EquitySession::Regular) {
            for guard in GLOBEX_GUARDS {
                assert!(times.contains(&guard), "{session:?}: {guard} in {times:?}");
            }
        }
        let asked = vendor.sessions();
        assert!(!asked.is_empty(), "{session:?}");
        assert!(
            asked.iter().all(|s| *s == EquitySession::Regular),
            "{session:?}: {asked:?}"
        );
        let spans: Vec<Option<EquitySession>> = hub
            .held_spans(Some(DataProduct::Bars), &[it("future:ESZ26")])
            .iter()
            .flat_map(|held| held.spans.iter().map(|span| span.session))
            .collect();
        assert!(!spans.is_empty(), "{session:?}");
        assert!(
            spans.iter().all(|s| *s == Some(EquitySession::Extended)),
            "{session:?}: {spans:?}"
        );
    }
}

/// ESZ26's TradeStation 1h and 4h tiers with the bars holding each guard
/// minute, counted from the Globex open.
fn hour_tiers() -> [(Timeframe, [i64; 2]); 2] {
    let open = GLOBEX_HOURS.0;
    [
        (Timeframe::OneHour, GLOBEX_GUARDS.map(|guard| guard - 1_800)),
        (Timeframe::FourHour, [open, open + 20 * 3_600]),
    ]
}

/// TradeStation's raw 1h and 4h answers for a future parse as its vendor was
/// asked, not as the tape is stored: read live, and again from the pull log
/// alone once the catalog and rows are gone.
#[test]
fn a_futures_raw_hour_tiers_parse_and_hold_the_globex_tape() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::futures_tape::raw_hour_tiers_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .output()
        .expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = stored_hub(&runtime, &Store::new(root));
    for (tf, held) in hour_tiers() {
        let times = got_on(&hub, &es(tf, None), &store_only())
            .unwrap_or_else(|e| panic!("rebuilt {tf:?}: {e:?}"));
        for bar in held {
            assert!(times.contains(&bar), "rebuilt {tf:?}: {bar} in {times:?}");
        }
    }
}

/// The first life of [`a_futures_raw_hour_tiers_parse_and_hold_the_globex_tape`]:
/// each tier read through [`Hub::get`] off [`StampedGlobex`], then the store
/// checkpointed for the rebuild.
#[test]
#[ignore = "a rebuild test's child"]
fn raw_hour_tiers_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let store = Store::new(root.into());
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_tradestation::provider(), Arc::new(StampedGlobex));
    *lock(&hub.wanted) = vec![taji_tradestation::provider()];
    for (tf, held) in hour_tiers() {
        let times = got(&hub, &es(tf, None)).unwrap_or_else(|e| panic!("{tf:?}: {e:?}"));
        for bar in held {
            assert!(times.contains(&bar), "{tf:?}: {bar} in {times:?}");
        }
    }
    store.checkpoint().expect("checkpointed");
}

/// A future's daily read naming no session is served; daily `extended` is
/// refused, and an intraday `24h` names the two a future takes.
#[test]
fn a_futures_session_word_is_its_views_alone() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, hub, _vendor) = globex_hub(&runtime);
    let days = got(&hub, &es(Timeframe::Daily, None)).expect("the daily bars");
    assert!(days.contains(&GLOBEX_DAY), "{days:?}");
    let refused = |g: &Get| match got(&hub, g) {
        Err(ReadError::BadAsk { reason }) => reason,
        other => panic!("not refused: {other:?}"),
    };
    assert_eq!(
        refused(&es(Timeframe::Daily, Some(EquitySession::Extended))),
        "session applies to intraday bars"
    );
    assert_eq!(
        refused(&es(Timeframe::FiveMinute, Some(EquitySession::H24))),
        format!("future:ESZ26: {}", products::FUTURE_SESSIONS)
    );
}

/// Every provider of a future's intraday bars offers `regular` and
/// `extended`, never `24h`; its daily bars `regular` alone.
#[test]
fn a_futures_bars_coverage_offers_both_views() {
    use EquitySession::{Extended, H24, Regular};
    let _table = crate::hub::plugin::TABLE.blocking_read();
    let views = |provider, interval| -> Vec<EquitySession> {
        [Regular, Extended, H24]
            .into_iter()
            .filter(|s| {
                products::serves(
                    provider,
                    InstrumentClass::Future,
                    DataProduct::Bars,
                    Some(interval),
                    *s,
                )
            })
            .collect()
    };
    let mut seen = 0;
    for (provider, cap) in crate::hub::capped() {
        for &interval in cap.intervals_of(InstrumentClass::Future) {
            let offered = views(provider, interval);
            if offered.is_empty() {
                continue;
            }
            seen += 1;
            let want: &[EquitySession] = if interval.is_intraday() {
                &[Regular, Extended]
            } else {
                &[Regular]
            };
            assert_eq!(offered, want, "{provider:?} {interval:?}");
        }
    }
    assert!(seen > 0, "no provider serves a future's bars");
}
