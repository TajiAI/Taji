//! A future's RTH view, `regular`, cut from its one Globex tape, held to
//! the bars its calendar gives.
use super::*;
use crate::hub::fake::{et, price};

/// Sat 2026-10-03: every fixture session closed.
fn now() -> i64 {
    et("2026-10-03", 12, 0)
}

/// A vendor serving every item's whole session, a minute at volume 1: a
/// future's Globex tape ([`trade_session`]), an equity's asked session
/// intraday; folded to the asked timeframe from each session's open, a day
/// stamped at its trade date.
/// It logs each ask's timeframe and session, and refuses `refused`.
#[derive(Default)]
struct Week {
    asks: Mutex<Vec<(Timeframe, EquitySession)>>,
    refused: Mutex<Option<Subject>>,
}

impl Week {
    fn asks(&self) -> Vec<(Timeframe, EquitySession)> {
        lock(&self.asks).clone()
    }
}

/// `item`'s `timeframe` bars in `session` starting in `[start, end)`.
fn week_bars(
    item: &Subject,
    timeframe: Timeframe,
    (start, end): (i64, i64),
    session: EquitySession,
) -> Vec<OHLCV> {
    let (key, class) = (item.key(), item.class().expect("an instrument"));
    // An unbounded ask reads its last 40 days alone.
    let end = end.min(now());
    let mut buckets: BTreeMap<i64, OHLCV> = BTreeMap::new();
    for t in ((start - 3 * DAY).max(end - 40 * DAY)..end).step_by(60) {
        let Some(day) = trade_session(&key, class, t) else {
            continue;
        };
        let open = if class == InstrumentClass::Equity && timeframe.is_intraday() {
            match chart_session(&key, class, session, t) {
                Some((open, _)) => open,
                None => continue,
            }
        } else {
            day.open
        };
        let stamp = if timeframe.is_intraday() {
            let width = timeframe.seconds();
            open + (t - open) / width * width
        } else {
            day.date
        };
        if !(start..end).contains(&stamp) {
            continue;
        }
        let px = price(t);
        let bar = buckets.entry(stamp).or_insert(OHLCV {
            time: stamp,
            open: px,
            high: px,
            low: px,
            close: px,
            volume: d(0.0),
            vwap: None,
            ..OHLCV::default()
        });
        bar.high = bar.high.max(px);
        bar.low = bar.low.min(px);
        bar.close = px;
        bar.volume += d(1.0);
    }
    buckets.into_values().collect()
}

impl HistoricalData for Week {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        let bars = week_bars(item, timeframe, (start, end), EquitySession::Regular);
        Box::pin(async move { Ok(bars) })
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
        session: EquitySession,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        lock(&self.asks).push((timeframe, session));
        if lock(&self.refused).as_ref() == Some(item) {
            return Box::pin(async { Err(BrokerageError::Provider("refused".into())) });
        }
        let bars = week_bars(item, timeframe, (start, end), session);
        Box::pin(async move { Ok(bars) })
    }
}

/// A hub over a fresh store reading off [`Week`] as TradeStation.
fn week_hub(runtime: &tokio::runtime::Runtime) -> (tempfile::TempDir, Arc<Hub>, Arc<Week>) {
    let (tmp, store) = store();
    let hub = stored_hub(runtime, &store);
    let vendor = Arc::new(Week::default());
    hub.seat(taji_tradestation::provider(), vendor.clone());
    *lock(&hub.wanted) = vec![taji_tradestation::provider()];
    at(&hub, now());
    (tmp, hub, vendor)
}

/// Holds `hub`'s clock at `now`, read a year ahead so it never moves.
fn at(hub: &Hub, now: i64) {
    let read = tokio::time::Instant::now() + Duration::from_secs(365 * 86_400);
    *lock(&hub.clock) = Some((now, read));
}

/// `symbols`' `timeframe` bars over `[from, to)` in `session`.
fn span(
    symbols: &str,
    timeframe: Timeframe,
    session: Option<EquitySession>,
    (from, to): (i64, i64),
) -> Get {
    Get {
        timeframe: Some(timeframe),
        session,
        from: Some(from),
        ..Get::new(DataProduct::Bars, symbols.split(',').map(it).collect(), to)
    }
}

/// `g` through [`Hub::get`] at [`now`], every part answered.
fn read(hub: &Hub, g: &Get) -> Vec<Part> {
    let answer = hub
        .get(g, &Policy::default(), now())
        .block()
        .expect("read")
        .expect("no miss");
    hub.store.settled().expect("landed");
    assert!(answer.missing.is_empty(), "{:?}", answer.missing);
    answer.parts
}

/// The bars of [`read`]'s sole part.
fn bars(hub: &Hub, g: &Get) -> Vec<OHLCV> {
    bars_of(&read(hub, g)[0])
}

fn stamps(bars: &[OHLCV]) -> Vec<i64> {
    bars.iter().map(|bar| bar.time).collect()
}

/// `date`'s stamps from `hour:minute` every `step` minutes, `count` of them.
fn every(date: &str, (hour, minute): (i8, i8), step: i64, count: i64) -> Vec<i64> {
    let first = et(date, hour, minute);
    (0..count).map(|k| first + k * step * 60).collect()
}

/// Tue 2026-09-15's Globex session, Mon 18:00 to Tue 17:00 ET.
fn tuesday() -> (i64, i64) {
    (et("2026-09-14", 18, 0), et("2026-09-15", 17, 0))
}

/// ES and CL front-month RTH (`us_regular`): 30m from 09:30 to a 16:00
/// bar holding 16:00 to 16:15 (its volume the 16:00, 16:05 and 16:10 5m
/// bars'), 1h to a 15:30 bar holding 15:30 to 16:15, 4h 09:30 and 13:30, the
/// last 5m bar 16:10. Read through a 5m tape asked `regular` of the vendor
/// and held `extended`.
#[test]
fn a_futures_rth_view_folds_to_its_calendar_bars() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let day = "2026-09-15";
    for symbol in ["future:ESZ26", "future:CLZ26"] {
        let (_tmp, hub, vendor) = week_hub(&runtime);
        let regular = |tf| {
            bars(
                &hub,
                &span(symbol, tf, Some(EquitySession::Regular), tuesday()),
            )
        };
        let thirty = regular(Timeframe::ThirtyMinute);
        let mut want = every(day, (9, 30), 30, 13);
        want.push(et(day, 16, 0));
        assert_eq!(stamps(&thirty), want, "{symbol} 30m");
        assert_eq!(
            thirty.last().map(|bar| bar.volume),
            Some(d(15.0)),
            "{symbol}"
        );
        let mut want = every(day, (9, 30), 60, 6);
        want.push(et(day, 15, 30));
        assert_eq!(stamps(&regular(Timeframe::OneHour)), want, "{symbol} 1h");
        assert_eq!(
            stamps(&regular(Timeframe::FourHour)),
            [et(day, 9, 30), et(day, 13, 30)],
            "{symbol} 4h"
        );
        let five = regular(Timeframe::FiveMinute);
        assert_eq!(five.first().map(|bar| bar.time), Some(et(day, 9, 30)));
        assert_eq!(five.last().map(|bar| bar.time), Some(et(day, 16, 10)));
        let asks = vendor.asks();
        assert!(!asks.is_empty(), "{symbol}");
        assert!(
            asks.iter()
                .all(|ask| *ask == (Timeframe::FiveMinute, EquitySession::Regular)),
            "{symbol}: {asks:?}"
        );
        let held: Vec<_> = hub
            .held_spans(Some(DataProduct::Bars), &[it(symbol)])
            .into_iter()
            .flat_map(|held| {
                held.spans
                    .into_iter()
                    .map(move |s| (held.timeframe, s.session))
            })
            .collect();
        assert!(!held.is_empty(), "{symbol}");
        assert!(
            held.iter()
                .all(|h| *h == (Some(Timeframe::FiveMinute), Some(EquitySession::Extended))),
            "{symbol}: {held:?}"
        );
    }
}

/// ES front-month ETH: 30m runs to 16:00 and 16:30, then 18:00; 1h on
/// whole hours from 18:00, a 16:00 bar holding 16:00 to 17:00; 4h 18:00,
/// 22:00, 02:00, 06:00, 10:00, 14:00; the last 5m bar 16:55.
#[test]
fn a_futures_eth_view_folds_to_its_calendar_bars() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, hub, _vendor) = week_hub(&runtime);
    let two = (tuesday().0, et("2026-09-16", 17, 0));
    let extended = |tf, over| {
        stamps(&bars(
            &hub,
            &span("future:ESZ26", tf, Some(EquitySession::Extended), over),
        ))
    };
    let thirty = extended(Timeframe::ThirtyMinute, two);
    let at = |t: i64| thirty.iter().position(|&s| s == t).expect("the bar");
    let four = at(et("2026-09-15", 16, 0));
    assert_eq!(
        thirty[four..four + 3],
        [
            et("2026-09-15", 16, 0),
            et("2026-09-15", 16, 30),
            et("2026-09-15", 18, 0)
        ]
    );
    let hours = extended(Timeframe::OneHour, tuesday());
    assert_eq!(hours.first(), Some(&tuesday().0));
    assert!(hours.iter().all(|t| t.rem_euclid(3_600) == 0), "{hours:?}");
    assert_eq!(hours.last(), Some(&et("2026-09-15", 16, 0)));
    assert_eq!(
        extended(Timeframe::FourHour, tuesday()),
        [
            et("2026-09-14", 18, 0),
            et("2026-09-14", 22, 0),
            et("2026-09-15", 2, 0),
            et("2026-09-15", 6, 0),
            et("2026-09-15", 10, 0),
            et("2026-09-15", 14, 0)
        ]
    );
    let five = extended(Timeframe::FiveMinute, tuesday());
    assert_eq!(five.last(), Some(&et("2026-09-15", 16, 55)));
}

/// A bar inside RTH reads the same in both views (ES 10:00 30m, a 10:05 5m),
/// and a daily bar the same with no session and `regular`.
#[test]
fn a_bar_inside_rth_is_one_bar_in_both_views() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, hub, _vendor) = week_hub(&runtime);
    let es = "future:ESZ26";
    for (tf, t) in [
        (Timeframe::ThirtyMinute, et("2026-09-15", 10, 0)),
        (Timeframe::FiveMinute, et("2026-09-15", 10, 5)),
    ] {
        let bar = |session| {
            bars(&hub, &span(es, tf, Some(session), tuesday()))
                .into_iter()
                .find(|bar| bar.time == t)
                .expect("the bar")
        };
        assert_eq!(
            bar(EquitySession::Regular),
            bar(EquitySession::Extended),
            "{tf}"
        );
    }
    let days = (et("2026-09-14", 0, 0), et("2026-09-19", 0, 0));
    assert_eq!(
        bars(&hub, &span(es, Timeframe::Daily, None, days)),
        bars(
            &hub,
            &span(es, Timeframe::Daily, Some(EquitySession::Regular), days)
        )
    );
}

/// The calendar beyond the sampled sessions: no RTH bar falls outside
/// 09:30-16:15 over a week; a half day's last 30m bar is 13:00 (13:00-13:15);
/// ZC's 30m ends 14:00 (14:00-14:20); CME BTC's RTH reads 1m.
#[test]
fn a_futures_rth_view_follows_its_calendar() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let week = (et("2026-09-13", 18, 0), et("2026-09-18", 17, 0));
    for tf in [Timeframe::FiveMinute, Timeframe::ThirtyMinute] {
        let (_tmp, hub, _vendor) = week_hub(&runtime);
        let held = bars(
            &hub,
            &span("future:ESZ26", tf, Some(EquitySession::Regular), week),
        );
        assert_eq!(
            held.len(),
            5 * if tf == Timeframe::FiveMinute { 81 } else { 14 }
        );
        for bar in &held {
            let et = jiff::Timestamp::from_second(bar.time)
                .expect("a time")
                .in_tz("America/New_York")
                .expect("NY")
                .time();
            let end = jiff::civil::time(16, 15, 0, 0);
            assert!(
                et >= jiff::civil::time(9, 30, 0, 0) && et < end,
                "{tf} {}",
                bar.time
            );
        }
    }
    let last = |symbol: &str, (from, to): (i64, i64)| {
        let (_tmp, hub, vendor) = week_hub(&runtime);
        let thirty = bars(
            &hub,
            &span(
                symbol,
                Timeframe::ThirtyMinute,
                Some(EquitySession::Regular),
                (from, to),
            ),
        );
        (thirty, vendor.asks())
    };
    let (half, _) = last(
        "future:ESZ25",
        (et("2025-11-27", 18, 0), et("2025-11-28", 13, 15)),
    );
    let tail = half.last().expect("a half day's bars");
    assert_eq!((tail.time, tail.volume), (et("2025-11-28", 13, 0), d(15.0)));
    let (corn, _) = last("future:ZCZ26", tuesday());
    let tail = corn.last().expect("ZC's bars");
    assert_eq!((tail.time, tail.volume), (et("2026-09-15", 14, 0), d(20.0)));
    let (btc, asks) = last("future:BTCZ26", (et("2026-09-14", 17, 2), tuesday().1));
    let mut want = every("2026-09-15", (9, 30), 30, 13);
    want.push(et("2026-09-15", 16, 0));
    assert_eq!(stamps(&btc), want);
    assert!(
        !asks.is_empty() && asks.iter().all(|(tf, _)| *tf == Timeframe::OneMinute),
        "{asks:?}"
    );
}

/// An RTH 30m tail of 14 ending after a full day is that day's 14 bars,
/// through [`Hub::get`] and [`Hub::fetch`], off a tape asked `regular` at 5m.
#[test]
fn an_rth_tail_is_its_days_bars() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let tail = Get {
        timeframe: Some(Timeframe::ThirtyMinute),
        session: Some(EquitySession::Regular),
        limit: Some(14),
        ..Get::new(
            DataProduct::Bars,
            vec![it("future:ESZ26")],
            et("2026-09-15", 20, 0),
        )
    };
    let mut want = every("2026-09-15", (9, 30), 30, 13);
    want.push(et("2026-09-15", 16, 0));
    let (_tmp, hub, vendor) = week_hub(&runtime);
    assert_eq!(stamps(&bars(&hub, &tail)), want, "get");
    let (_tmp, fetched, _) = week_hub(&runtime);
    let answer = fetched
        .fetch_at(&tail, &Policy::default(), &Paid::default(), now())
        .block()
        .expect("fetched");
    assert_eq!(stamps(&bars_of(&answer.parts[0])), want, "fetch");
    assert!(
        vendor
            .asks()
            .iter()
            .all(|ask| *ask == (Timeframe::FiveMinute, EquitySession::Regular)),
        "{:?}",
        vendor.asks()
    );
}

/// Off the store alone ([`held_bars`]) and on a chart's first paint, ES's
/// RTH 30m ends on its 16:00 bar.
#[test]
fn every_entry_reads_the_rth_view() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, hub, _vendor) = week_hub(&runtime);
    let g = span(
        "future:ESZ26",
        Timeframe::ThirtyMinute,
        Some(EquitySession::Regular),
        tuesday(),
    );
    let fetched = bars(&hub, &g);
    let held = super::read::held_bars_at(&hub.store, &g, &store_only(), true, &hub.grants(), now())
        .expect("held");
    assert_eq!(bars_of(&held.parts[0]), fetched);
    assert_eq!(
        fetched.last().map(|bar| bar.time),
        Some(et("2026-09-15", 16, 0))
    );
    at(&hub, et("2026-09-15", 20, 0));
    let ask = series::SeriesAsk {
        symbol: it("future:ESZ26"),
        timeframe: Timeframe::ThirtyMinute,
        adjustment: None,
        session: EquitySession::Regular,
        from: et("2026-09-14", 9, 0),
    };
    let painted = runtime.block_on(async {
        let mut series = hub.series(&ask, &Policy::default());
        loop {
            if let series::SeriesEvent::History { bars, .. } = series.recv().await {
                return bars;
            }
        }
    });
    assert_eq!(
        painted.last().map(|bar| bar.time),
        Some(et("2026-09-15", 16, 0))
    );
    assert!(painted.contains(&fetched[0]), "{painted:?}");
}

/// `ES,AAPL` read `regular`, through [`Hub::get`] and [`Hub::fetch`]: parts in
/// the asked order, ES its RTH fold, AAPL as read alone.
#[test]
fn a_mixed_rth_read_folds_its_future_alone() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let regular = Some(EquitySession::Regular);
    let tf = Timeframe::ThirtyMinute;
    let (_tmp, alone, _) = week_hub(&runtime);
    let es = bars(&alone, &span("future:ESZ26", tf, regular, tuesday()));
    let aapl = bars(&alone, &span("equity:AAPL", tf, regular, tuesday()));
    let mixed = span("future:ESZ26,equity:AAPL", tf, regular, tuesday());
    let (_tmp, hub, _) = week_hub(&runtime);
    let got = read(&hub, &mixed);
    let (_tmp, fetcher, _) = week_hub(&runtime);
    let fetched = fetcher
        .fetch_at(&mixed, &Policy::default(), &Paid::default(), now())
        .block()
        .expect("fetched");
    assert!(fetched.missing.is_empty(), "{:?}", fetched.missing);
    for parts in [got, fetched.parts] {
        let symbols: Vec<_> = parts.iter().map(|p| p.symbol.clone()).collect();
        assert_eq!(symbols, [Some(it("future:ESZ26")), Some(it("equity:AAPL"))]);
        assert_eq!(bars_of(&parts[0]), es);
        assert_eq!(bars_of(&parts[1]), aapl);
    }
    assert_eq!(es.last().map(|bar| bar.time), Some(et("2026-09-15", 16, 0)));
}

/// `symbol`'s RTH 30m tail of `limit` at `to`.
fn tail(symbol: &str, to: i64, limit: usize) -> Get {
    Get {
        timeframe: Some(Timeframe::ThirtyMinute),
        session: Some(EquitySession::Regular),
        limit: Some(limit),
        ..Get::new(DataProduct::Bars, vec![it(symbol)], to)
    }
}

/// A cut RTH tail past the close holds the short last bar once it closed:
/// ES 30m at 16:20 ends on 16:00 (16:00-16:15), at 16:10 on 15:30, a half
/// day at 13:20 on 13:00 (13:00-13:15); through [`Hub::get`] and the store.
#[test]
fn a_cut_rth_tail_keeps_its_short_last_bar() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let mut day = every("2026-09-15", (9, 30), 30, 13);
    day.push(et("2026-09-15", 16, 0));
    let cases = [
        (tail("future:ESZ26", et("2026-09-15", 16, 20), 14), day),
        (
            tail("future:ESZ26", et("2026-09-15", 16, 10), 13),
            every("2026-09-15", (9, 30), 30, 13),
        ),
        (
            tail("future:ESZ25", et("2025-11-28", 13, 20), 8),
            every("2025-11-28", (9, 30), 30, 8),
        ),
    ];
    for (g, want) in cases {
        let (_tmp, hub, _) = week_hub(&runtime);
        assert_eq!(stamps(&bars(&hub, &g)), want, "get to {}", g.to);
        let held =
            super::read::held_bars_at(&hub.store, &g, &store_only(), true, &hub.grants(), now())
                .expect("held");
        assert_eq!(stamps(&bars_of(&held.parts[0])), want, "held to {}", g.to);
    }
}

/// ES beside an item its vendor refuses keeps its RTH bars, AAPL `missing`
/// as on the `extended` view, through [`Hub::get`], [`Hub::fetch`] and
/// [`held_bars`] off what the get landed; a malformed ask (GDP takes no bars)
/// is a `BadAsk` at every entry in both views, worded alike where they share
/// a path.
#[test]
fn a_refused_side_keeps_the_rth_fold() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let tf = Timeframe::ThirtyMinute;
    let (regular, extended) = (Some(EquitySession::Regular), Some(EquitySession::Extended));
    let (_tmp, hub, _) = week_hub(&runtime);
    let es = bars(&hub, &span("future:ESZ26", tf, regular, tuesday()));
    let answers = |symbols: &str, session| {
        let g = span(symbols, tf, session, tuesday());
        let (_tmp, fresh, vendor) = week_hub(&runtime);
        *lock(&vendor.refused) = Some(it("equity:AAPL"));
        let got =
            (fresh.get(&g, &Policy::default(), now()).block()).map(|got| got.expect("no miss"));
        fresh.store.settled().expect("landed");
        let held = super::read::held_bars_at(
            &fresh.store,
            &g,
            &store_only(),
            true,
            &fresh.grants(),
            now(),
        );
        let (_tmp, fresh, vendor) = week_hub(&runtime);
        *lock(&vendor.refused) = Some(it("equity:AAPL"));
        let fetched = (fresh.fetch_at(&g, &Policy::default(), &Paid::default(), now())).block();
        [got, fetched, held]
    };
    for session in [regular, extended] {
        for answer in answers("future:ESZ26,equity:AAPL", session) {
            let answer = answer.expect("answered");
            let missing: Vec<_> = answer.missing.iter().map(|m| m.symbol.clone()).collect();
            assert_eq!(missing, [it("equity:AAPL")], "{session:?}");
            if session == regular {
                assert_eq!(answer.parts.len(), 1, "{:?}", answer.parts);
                assert_eq!(bars_of(&answer.parts[0]), es);
            }
        }
    }
    let refused = |session| {
        answers("future:ESZ26,series:GDP", session).map(|answer| match answer {
            Err(ReadError::BadAsk { reason }) => reason,
            other => panic!("{session:?}: {other:?}"),
        })
    };
    let ([_, rth @ ..], [_, eth @ ..]) = (refused(regular), refused(extended));
    // `Hub::get` alone differs: `get::bars` words it through `read::classed`.
    assert_eq!(rth, eth);
}

/// At 10:12 ET Tuesday ES's 10:00 30m RTH bar runs: a span to now keeps it
/// forming, its `through_utc` now; one cut at `at` or off the store cut drops
/// it. A span's `limit` clamps.
#[test]
fn a_running_rth_bar_is_kept_uncut_alone() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (es, tf, regular) = (
        "future:ESZ26",
        Timeframe::ThirtyMinute,
        Some(EquitySession::Regular),
    );
    let t = et("2026-09-15", 10, 12);
    let g = span(es, tf, regular, (et("2026-09-15", 9, 30), t));
    let (_tmp, hub, _) = week_hub(&runtime);
    at(&hub, t);
    let answer = hub
        .get(&g, &Policy::default(), t)
        .block()
        .expect("read")
        .expect("no miss");
    hub.store.settled().expect("landed");
    let part = &answer.parts[0];
    let (open, running) = (et("2026-09-15", 9, 30), et("2026-09-15", 10, 0));
    assert_eq!(stamps(&bars_of(part)), [open, running]);
    assert_eq!(part.through_utc, Some(t));
    let held = super::read::held_bars_at(&hub.store, &g, &store_only(), true, &hub.grants(), t)
        .expect("held");
    assert_eq!(stamps(&bars_of(&held.parts[0])), [open]);
    let (_tmp, fetcher, _) = week_hub(&runtime);
    at(&fetcher, t);
    let cut = Get {
        at: Some(t),
        ..g.clone()
    };
    let fetched = fetcher
        .fetch_at(&cut, &Policy::default(), &Paid::default(), t)
        .block()
        .expect("fetched");
    assert_eq!(stamps(&bars_of(&fetched.parts[0])), [open]);
    let (_tmp, paged, _) = week_hub(&runtime);
    let page = Get {
        limit: Some(3),
        ..span(es, tf, regular, tuesday())
    };
    let part = &read(&paged, &page)[0];
    assert_eq!(stamps(&bars_of(part)), every("2026-09-15", (9, 30), 30, 3));
    assert!(part.clamped);
}

/// A chart off the store alone ([`Series::stored`], its offline fallback)
/// folds the held Globex tape into RTH bars, ending on 16:00; a 20:30 minute
/// is no RTH bar's ([`Series::kept`]), a 10:05 one is.
#[test]
fn a_series_reads_its_rth_view_off_the_store() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, hub, _) = week_hub(&runtime);
    let es = "future:ESZ26";
    let regular = Some(EquitySession::Regular);
    let fetched = bars(&hub, &span(es, Timeframe::ThirtyMinute, regular, tuesday()));
    let ask = series::SeriesAsk {
        symbol: it(es),
        timeframe: Timeframe::ThirtyMinute,
        adjustment: None,
        session: EquitySession::Regular,
        from: tuesday().0,
    };
    let minute = |time| OHLCV { time, ..fetched[0] };
    runtime.block_on(async {
        let series = hub.series(&ask, &Policy::default());
        let stored = (series.stored(tuesday().0, tuesday().1).await).expect("held");
        assert_eq!(stored, fetched);
        assert!(!series.kept(&minute(et("2026-09-15", 20, 30))));
        assert!(series.kept(&minute(et("2026-09-15", 10, 5))));
    });
}

/// ETH, RTH, ETH, RTH over a week at 30m, 1h, 4h and D: each view asks the
/// vendor on its first read alone. AAPL's RTH 30m is its ETH 30m cut, its
/// 1h and 4h the vendor's RTH tier (09:30 is off ETH's 04:00 grid); ESZ26's
/// RTH at every size its 5m tape (its 16:00 bar holds 16:00-16:15, its 1h
/// and 4h start 09:30 off Globex's 18:00 grid); a day one series. Each RTH
/// read is the RTH view read alone.
#[test]
fn a_session_switch_asks_each_view_once() {
    use EquitySession::{Extended, Regular};
    use Timeframe::{Daily, FiveMinute, FourHour, OneHour, ThirtyMinute};
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let week = (et("2026-09-14", 4, 0), et("2026-09-18", 20, 0));
    let cases = [
        (
            "equity:AAPL",
            ThirtyMinute,
            [(ThirtyMinute, Extended)],
            None,
        ),
        (
            "equity:AAPL",
            OneHour,
            [(OneHour, Extended)],
            Some((OneHour, Regular)),
        ),
        (
            "equity:AAPL",
            FourHour,
            [(FourHour, Extended)],
            Some((FourHour, Regular)),
        ),
        ("equity:AAPL", Daily, [(Daily, Regular)], None),
        (
            "future:ESZ26",
            ThirtyMinute,
            [(ThirtyMinute, Regular)],
            Some((FiveMinute, Regular)),
        ),
        (
            "future:ESZ26",
            OneHour,
            [(OneHour, Regular)],
            Some((FiveMinute, Regular)),
        ),
        (
            "future:ESZ26",
            FourHour,
            [(FourHour, Regular)],
            Some((FiveMinute, Regular)),
        ),
        ("future:ESZ26", Daily, [(Daily, Regular)], None),
    ];
    for (symbol, tf, eth, rth) in cases {
        let view = |session| span(symbol, tf, tf.is_intraday().then_some(session), week);
        let (_tmp, alone, _) = week_hub(&runtime);
        let alone = bars(&alone, &view(Regular));
        let (_tmp, hub, vendor) = week_hub(&runtime);
        let mut seen = 0;
        let mut asked = Vec::new();
        for session in [Extended, Regular, Extended, Regular] {
            let got = bars(&hub, &view(session));
            if session == Regular {
                assert_eq!(got, alone, "{symbol} {tf}");
            }
            asked.push(vendor.asks()[seen..].to_vec());
            seen = vendor.asks().len();
        }
        let want = [
            eth.to_vec(),
            rth.into_iter().collect(),
            Vec::new(),
            Vec::new(),
        ];
        assert_eq!(asked, want, "{symbol} {tf}");
    }
}
