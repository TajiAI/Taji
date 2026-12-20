//! The fan-out, with the vendor faked: one upstream per wire however many
//! consumers ask, and a dead upstream announced to all of them.

use std::time::Duration;

use taji_brokerage::Interval;
use taji_brokerage::{BarEvent, BrokerageError, Got, Part, Rows, SessionSpan, Source};
use taji_types::testing::until;
use taji_types::{Adjustment, BarSnapshot, OHLCV};

use super::grants::Grants;
use super::products::Unit;
use super::store::{Fetch, Paid, Store};
use taji_brokerage::data_request::Depth;

use super::*;
use crate::accounts::Brokerage;
use crate::config::Env;
use serde_json::json;
use taji_secrets::{SecretBytes, VaultHandle};

mod alpaca;
mod continuous;
mod futures_rth;
mod futures_tape;
mod ibkr;
mod raw_ibkr;
mod raw_tradestation_products;
mod raw_tradovate;
pub(super) mod reached;
mod schwab;
mod session_starts;
mod tradestation;

/// The SPY put the quoter tests ask.
fn put() -> taji_brokerage::Instrument {
    match it("option:SPY261016P00500000") {
        Subject::Instrument(put) => put,
        other => panic!("{other} is no instrument"),
    }
}

/// [`serve_behind`], its write landed.
#[allow(clippy::too_many_arguments)]
fn serve(
    ask: &HistoryAsk,
    provider: ProviderId,
    store: &Store,
    paid: &Paid,
    now: i64,
    vendor: (Option<String>, Option<String>),
    refresh: bool,
    fetch: &(dyn Fn(Timeframe, i64, i64) -> Result<Vec<OHLCV>, TradingError> + Sync),
) -> Result<History, TradingError> {
    let answer = serve_behind(ask, provider, store, paid, now, vendor, refresh, fetch);
    store.settled().map_err(TradingError::Config)?;
    answer
}

/// [`super::serve`] over a sync fake, each call a pull as [`Hub::many_on`]
/// makes it, run to its end; shadows it here.
#[allow(clippy::too_many_arguments)]
fn serve_behind(
    ask: &HistoryAsk,
    provider: ProviderId,
    store: &Store,
    paid: &Paid,
    now: i64,
    vendor: (Option<String>, Option<String>),
    refresh: bool,
    fetch: &(dyn Fn(Timeframe, i64, i64) -> Result<Vec<OHLCV>, TradingError> + Sync),
) -> Result<History, TradingError> {
    let pulls = super::SeriesPulls::new(ask, provider, store, paid, now, vendor.clone())?;
    let pulls = &pulls;
    super::serve(
        ask,
        provider,
        store,
        paid,
        now,
        vendor,
        refresh,
        |tf, from, to| pulls.called(tf, from, to, std::future::ready(fetch(tf, from, to))),
    )
    .block()
}

/// A quote part's row.
fn quoted(part: &Part) -> taji_brokerage::read::QuoteRow {
    part.rows
        .batch()
        .and_then(|batch| taji_brokerage::read::QuoteRow::of(batch, 0))
        .unwrap_or_else(|| panic!("no quote: {part:?}"))
}

pub(crate) use super::fake::{
    AFTER_CLOSE, Block, D0, DAY, FAKE_COST, FakeHistory, FakeStream, MINUTE, PAGE, SHOWN, SYMBOL,
    T1, T2, T3, alpaca, alpaca_store_hub, asset, bars_of, chain_ask, chain_json, chain_seen, d,
    daily, daily_get, edge_seconds, edge_series, got_rows, hold_daily, hold_daily_rows,
    hold_product, hub_over, hub_over_many, instrument_at, instrument_key, it, item, micros,
    minute_at, reference_get, seed_aapl, seed_aapl_on, seed_symbol, seed_tiers, settle, span_get,
    store, stored_hub, stored_minutes, stored_minutes_on, stories, text_column,
};

/// A hub over `store` whose one chain source is Schwab off wiremock, declaring
/// `chains` for class `option` alone: an SPXW call and put a week out,
/// its first answer bid `bids[0]`, every later one `bids[1]`.
pub(crate) fn schwab_chain_hub(
    runtime: &tokio::runtime::Runtime,
    store: &Store,
    bids: [f64; 2],
) -> (Arc<Hub>, taji_schwab::fake::MockServer) {
    let server = runtime.block_on(taji_schwab::fake::chain_vendor(bids));
    let client = taji_schwab::fake::loopback(&server.uri());
    let hub = Hub::sourced(
        vec![(
            taji_schwab::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        taji_schwab::fake::over(Vendors::builtin().seat().0, client),
        runtime.handle().clone(),
        store.clone(),
    );
    (hub, server)
}

/// The slot [`hub_serving_ticks`] hands a tick stream's sender to.
pub(crate) type TickSender = Arc<Mutex<Option<stream::TickTx>>>;

/// The hub over a faked `provider` whose every tick upstream hands its sender
/// to the returned slot and holds it until aborted.
pub(crate) fn hub_serving_ticks(provider: ProviderId) -> (Arc<Hub>, TickSender) {
    let hub = hub_over_many(vec![(provider, FakeStream::new())]);
    let slot = hub.serve_ticks();
    (hub, slot)
}

/// `symbol`'s 1m bars on `policy`.
fn attach(hub: &Arc<Hub>, symbol: &str, policy: Policy) -> Result<Feed, ReadError> {
    hub.stream(&minutes(&item(symbol), EquitySession::Extended), &policy)
}

/// IBKR's probe as it answered each class; a class not named is unknown.
fn ibkr_plan(hub: &Hub, classes: &[(InstrumentClass, Option<Access>)]) {
    hub.forget_grants(taji_ibkr::provider());
    hub.seat_grants(
        taji_ibkr::provider(),
        taji_ibkr::source::grants_of(&classes.iter().copied().collect()),
    );
}

/// A seat's lift.
fn prefer(provider: ProviderId) -> Policy {
    Policy {
        prefer: Some(provider),
        ..Policy::default()
    }
}

/// A paper seat's pick: a delayed streamer admitted behind every real-time one.
fn lagged() -> Policy {
    Policy {
        lagged: true,
        ..Policy::default()
    }
}

/// A dry run's pick: which provider would open, opening nothing.
fn probe(policy: Policy) -> Policy {
    Policy {
        dry_run: true,
        ..policy
    }
}

/// `symbol`'s quotes, its class `class`.
fn quote_ask(class: InstrumentClass, symbol: &str) -> StreamAsk {
    StreamAsk {
        product: DataProduct::Quotes,
        symbols: vec![Subject::of_row(class, symbol).expect(symbol)],
        timeframe: None,
        since_utc: None,
        session: Some(EquitySession::H24),
        words: BTreeMap::new(),
    }
}

/// A dated contract's 1m bars, as a pinned seat asks them.
fn future(symbol: &str) -> StreamAsk {
    StreamAsk {
        symbols: vec![Subject::of_row(InstrumentClass::Future, symbol).expect(symbol)],
        ..minutes(&item(symbol), EquitySession::Extended)
    }
}

/// ONE vendor subscription however many consumers ask for the wire; the row
/// counts them; and the LAST to leave is what closes it.
#[tokio::test]
async fn two_consumers_on_one_wire_open_one_upstream() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());

    let first = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let second = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    assert_eq!(
        vendor.asked(),
        vec![(SYMBOL.to_string(), Timeframe::OneMinute)],
        "the second consumer opened a second vendor subscription",
    );
    let rows = hub.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].provider, "alpaca");
    assert_eq!(rows[0].symbol, SHOWN);
    assert_eq!(rows[0].timeframe, "1m");
    assert_eq!(rows[0].consumers, 2);
    assert_eq!(rows[0].status, UpstreamStatus::Live);
    assert!(
        rows[0].since.contains('T'),
        "the row says when the upstream opened: {rows:?}",
    );

    // One consumer leaves. The socket is still somebody's.
    drop(second);
    let rows = hub.rows();
    assert_eq!(
        rows.len(),
        1,
        "the last consumer's upstream closed: {rows:?}"
    );
    assert_eq!(rows[0].consumers, 1);

    // The last one leaves, and a subscription nobody reads is not held.
    drop(first);
    assert!(hub.rows().is_empty(), "{:?}", hub.rows());
}

/// The last holder to drop unsubscribes the vendor, once; one still holding
/// keeps it.
#[tokio::test(start_paused = true)]
async fn the_last_holder_dropping_unsubscribes_the_vendor() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let first = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let second = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    drop(second);
    // The clock is paused: the sleep ends once every task here is idle.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(vendor.left().is_empty(), "{:?}", vendor.left());

    drop(first);
    settle("the vendor was let go", || !vendor.left().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        vendor.left(),
        vec![(SYMBOL.to_string(), Timeframe::OneMinute)],
    );
}

/// A wire of another session on the same vendor subscription keeps it.
#[tokio::test(start_paused = true)]
async fn another_sessions_wire_keeps_the_vendor_subscribed() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let held = |session| {
        hub.stream(&minutes(&item(SYMBOL), session), &Policy::default())
            .expect("linked")
    };
    let night = held(EquitySession::H24);
    let day = held(EquitySession::Regular);
    settle("both relays subscribed", || vendor.asked().len() == 2).await;
    assert_eq!(hub.rows().len(), 2, "two wires, one vendor subscription");

    drop(night);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(vendor.left().is_empty(), "{:?}", vendor.left());

    drop(day);
    settle("the vendor was let go", || !vendor.left().is_empty()).await;
    assert_eq!(vendor.left().len(), 1);
}

/// A holder that arrives after the last one dropped subscribes afresh, and only
/// once the unsubscribe in flight has completed.
#[tokio::test(start_paused = true)]
async fn a_hold_after_the_last_drop_subscribes_after_the_unsubscribe() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let first = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    let stalled = vendor.stall_unsubscribes().await;
    drop(first);
    let _again = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(vendor.asked().len(), 1, "subscribed before the unsubscribe");
    assert!(vendor.left().is_empty());

    drop(stalled);
    settle("subscribed afresh", || vendor.asked().len() == 2).await;
    assert_eq!(
        vendor.left(),
        vec![(SYMBOL.to_string(), Timeframe::OneMinute)],
        "the second subscribe came before the unsubscribe completed",
    );
}

/// One feed over two symbols holds one upstream each and merges both
/// symbols' closed bars.
#[tokio::test]
async fn a_two_symbol_feed_merges_both_symbols_bars() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let ask = StreamAsk {
        symbols: vec![item(SYMBOL), "equity:MSFT".parse().unwrap()],
        ..minutes(&item(SYMBOL), EquitySession::Extended)
    };
    let mut feed = hub.stream(&ask, &Policy::default()).expect("linked");
    settle("both relays subscribed", || vendor.asked().len() == 2).await;
    assert_eq!(hub.rows().len(), 2);

    // The fake publishes to every relay it opened, one per symbol.
    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    let mut closed = Vec::new();
    for _ in 0..2 {
        let got = tokio::time::timeout(fake::HANG, feed.recv())
            .await
            .expect("a bar arrived in time");
        if let Some(Update::Closed { symbol, bar, .. }) = got {
            closed.push((symbol, bar.t));
        }
    }
    closed.sort_by_key(|(symbol, _)| symbol.to_string());
    assert_eq!(closed, [(item("AAPL"), MINUTE), (item("MSFT"), MINUTE)]);
    drop(feed);
    assert!(hub.rows().is_empty(), "{:?}", hub.rows());
}

/// A live bar with a fractional share volume is relayed rounded (10.5 to 10,
/// half to even); a coin's keeps its fraction.
#[tokio::test]
async fn a_fractional_live_volume_is_rounded_but_a_coins() {
    let sized = |time, volume| {
        let BarEvent::Live(mut snapshot) = FakeStream::closed_bar(time, 12.5) else {
            unreachable!("a live bar");
        };
        snapshot.bar.volume = volume;
        BarEvent::Live(snapshot)
    };
    for (symbol, relayed) in [(SYMBOL, d(10.0)), ("BTC/USD", d(10.5))] {
        let vendor = FakeStream::new();
        let hub = hub_over(vendor.clone());
        let mut feed = attach(&hub, symbol, Policy::default()).expect("linked");
        settle("the relay subscribed", || !vendor.asked().is_empty()).await;
        vendor.publish(sized(MINUTE, d(10.5)));
        let got = tokio::time::timeout(fake::HANG, feed.recv())
            .await
            .expect("a bar arrived in time");
        let Some(Update::Closed { bar, .. }) = got else {
            panic!("{symbol}: {got:?}");
        };
        assert_eq!((bar.t, bar.v), (MINUTE, relayed), "{symbol}");
    }
}

/// A dry run names the provider that would open and opens nothing.
#[tokio::test]
async fn a_dry_run_opens_no_upstream() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let mut feed = attach(&hub, SYMBOL, probe(Policy::default())).expect("linked");
    assert_eq!(feed.provider(), taji_alpaca::provider());
    assert!(hub.rows().is_empty(), "{:?}", hub.rows());
    assert!(feed.drain().is_empty());
    assert_eq!(feed.recv().await, None);
    tokio::task::yield_now().await;
    assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
}

/// A pin on a provider not linked here is the whole ask's `NotLinked`.
#[tokio::test]
async fn a_pin_not_linked_is_refused() {
    let hub = hub_over(FakeStream::new());
    let pinned = Policy {
        provider: Some(taji_tradestation::provider()),
        ..Policy::default()
    };
    assert!(matches!(
        attach(&hub, SYMBOL, pinned),
        Err(ReadError::NotLinked {
            provider: p,
            ..
        }) if p == taji_tradestation::provider()
    ));
    assert!(hub.rows().is_empty());
}

/// A `Hub` seen as a plane streams through its own `Arc`: the vendor is asked
/// as it is by `Hub::stream`.
#[tokio::test]
async fn a_hub_plane_streams_through_its_own_arc() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let plane: &dyn super::HistoryPlane = &*hub;
    let _feed = plane
        .stream(
            &minutes(&item(SYMBOL), EquitySession::Extended),
            &Policy::default(),
        )
        .expect("the plane streams");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
}

/// A closed bar the vendor publishes reaches every attached consumer, once
/// each — the fan-out's whole point.
#[tokio::test]
async fn one_vendor_bar_reaches_every_consumer() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let mut first = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let mut second = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    settle("the bar was relayed", || {
        !first.is_empty() && !second.is_empty()
    })
    .await;

    for (who, bars) in [("first", &mut first), ("second", &mut second)] {
        let drained = bars.drain();
        assert_eq!(drained.len(), 1, "{who} got {drained:?}");
        assert!(
            matches!(&drained[0], Update::Closed { bar, .. } if bar.t == MINUTE),
            "{who} got {drained:?}",
        );
    }
}

/// 2026-09-15 at `hh:mm` ET (EDT), in Unix seconds.
fn sep15(hh: i64, mm: i64) -> i64 {
    1_789_444_800 + hh * 3_600 + mm * 60
}

/// A tick classifies by its instant, the regular close inclusive; a bar by
/// its open, `[open, close)`: a bar opening 16:00 is post.
#[test]
fn in_equity_session_cuts_on_the_calendar() {
    use EquitySession::{Extended, H24, Post, Pre, Regular};
    let at =
        |t| [Regular, Extended, H24, Pre, Post].map(|session| super::in_equity_session(session, t));
    let bar = |session, open| {
        super::chart_session(SYMBOL, InstrumentClass::Equity, session, open).is_some()
    };
    //                         regular extended 24h   pre    post
    assert_eq!(at(sep15(9, 29)), [false, true, true, true, false]);
    assert_eq!(at(sep15(9, 30)), [true, true, true, false, false]);
    assert_eq!(at(sep15(15, 59)), [true, true, true, false, false]);
    assert_eq!(at(sep15(16, 0)), [true, true, true, false, true]);
    assert!(!bar(Regular, sep15(16, 0)));
    assert!(bar(Post, sep15(16, 0)));
    assert!(bar(Regular, sep15(15, 59)));
    // The day after Thanksgiving closes at 13:00 ET (EST).
    let nov27_13 = 1_795_802_400;
    assert_eq!(at(nov27_13 - 60), [true, true, true, false, false]);
    assert_eq!(at(nov27_13), [true, true, true, false, true]);
    assert!(!bar(Regular, nov27_13));
    // A Saturday has no day session: every instant is `24h` alone.
    let saturday_noon = sep15(12, 0) + 4 * 86_400;
    assert_eq!(at(saturday_noon), [false, false, true, false, false]);
}

/// A bar hold keeps only its session's bars, by open time, off the one
/// upstream every hold on the wire shares.
#[tokio::test]
async fn a_bar_hold_keeps_only_its_sessions_bars() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let held = |session| {
        hub.stream(&minutes(&item(SYMBOL), session), &Policy::default())
            .expect("linked")
    };
    let mut regular = held(EquitySession::Regular);
    let mut post = held(EquitySession::Post);
    let mut every = held(EquitySession::Extended);
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    assert_eq!(vendor.asked().len(), 1, "one upstream for every session");

    let times = [sep15(15, 59), sep15(16, 0), sep15(16, 1)];
    for time in times {
        vendor.publish(FakeStream::closed_bar(time, 12.5));
    }
    let closes = |feed: &mut Feed| -> Vec<i64> {
        feed.drain()
            .into_iter()
            .filter_map(|update| match update {
                Update::Closed { bar, .. } => Some(bar.t),
                _ => None,
            })
            .collect()
    };
    let mut seen = Vec::new();
    settle("every bar was relayed", || {
        seen.extend(closes(&mut every));
        seen.len() == times.len()
    })
    .await;
    assert_eq!(seen, times);
    assert_eq!(closes(&mut regular), [sep15(15, 59)]);
    assert_eq!(closes(&mut post), [sep15(16, 0), sep15(16, 1)]);
}

/// An option's intraday bars are read in the extended session only of a
/// provider declaring them (TradeStation's `USOptPreAndPost`, Massive's
/// minutes); no provider serves an option's `24h`, `pre` or `post` bars.
#[test]
fn an_options_extended_bars_are_its_declared_providers() {
    use EquitySession::{Extended, H24, Post, Pre};
    let _table = crate::hub::plugin::TABLE.blocking_read();
    let serves = |provider, session| {
        products::serves(
            provider,
            InstrumentClass::Option,
            DataProduct::Bars,
            Some(Interval::OneMinute),
            session,
        )
    };
    let declared = [taji_tradestation::provider(), taji_massive::provider()];
    for provider in declared {
        assert!(serves(provider, Extended), "{provider:?}");
    }
    for (provider, _) in crate::hub::capped() {
        assert_eq!(
            serves(provider, Extended),
            declared.contains(&provider),
            "{provider:?}"
        );
        for session in [H24, Pre, Post] {
            assert!(!serves(provider, session), "{provider:?} {session:?}");
        }
    }
}

/// An index's or option's live bar hold keeps its session's bars, by open:
/// $SPX's to 16:10 ET, an SPXW put's to 16:15, a single-stock put's and an
/// SPXW put's on its expiry day to 16:00; an ETF or single-stock option's
/// extended one from 07:30 to 16:15, an SPXW put's from 09:30 to the Curb's
/// 17:00.
#[tokio::test]
async fn a_one_session_bar_hold_ends_at_its_close() {
    use EquitySession::{Extended, Regular};
    let times = [
        7 * 60 + 29,
        7 * 60 + 30,
        9 * 60 + 29,
        15 * 60 + 59,
        16 * 60,
        16 * 60 + 9,
        16 * 60 + 10,
        16 * 60 + 14,
        16 * 60 + 15,
        16 * 60 + 37,
        16 * 60 + 59,
        17 * 60,
    ]
    .map(|m| sep15(0, m));
    // The next day's open, in every session: what proves the rest relayed.
    let next = sep15(9, 30) + 86_400;
    for (text, session, first, last) in [
        ("index:$SPX", Regular, sep15(9, 30), sep15(16, 9)),
        (
            "option:SPXW261016P05000000",
            Regular,
            sep15(9, 30),
            sep15(16, 14),
        ),
        (
            "option:SPXW260915P05000000",
            Regular,
            sep15(9, 30),
            sep15(15, 59),
        ),
        (
            "option:AAPL261016P00200000",
            Regular,
            sep15(9, 30),
            sep15(15, 59),
        ),
        (
            "option:SPY261016P00500000",
            Extended,
            sep15(7, 30),
            sep15(16, 14),
        ),
        (
            "option:AAPL261016P00200000",
            Extended,
            sep15(7, 30),
            sep15(16, 14),
        ),
        (
            "option:SPXW261016P05000000",
            Extended,
            sep15(9, 30),
            sep15(16, 59),
        ),
    ] {
        let vendor = FakeStream::new();
        let hub = hub_over_many(vec![(taji_tradestation::provider(), vendor.clone())]);
        let mut held = hub
            .stream(&minutes(&it(text), session), &Policy::default())
            .expect(text);
        settle("the relay subscribed", || !vendor.asked().is_empty()).await;
        for time in times.into_iter().chain([next]) {
            vendor.publish(FakeStream::closed_bar(time, 12.5));
        }
        let mut seen = Vec::new();
        settle("the next open was relayed", || {
            seen.extend(held.drain().into_iter().filter_map(|update| match update {
                Update::Closed { bar, .. } => Some(bar.t),
                _ => None,
            }));
            seen.last() == Some(&next)
        })
        .await;
        let kept: Vec<i64> = times
            .into_iter()
            .filter(|&t| (first..=last).contains(&t))
            .chain([next])
            .collect();
        assert_eq!(seen, kept, "{text} {session:?}");
    }
}

/// `FakeStream::closed_bar` still forming.
fn forming_bar(time: i64, close: f64) -> BarEvent {
    let BarEvent::Live(snapshot) = FakeStream::closed_bar(time, close) else {
        unreachable!("a live bar");
    };
    BarEvent::Live(BarSnapshot {
        is_closed: false,
        ..snapshot
    })
}

/// Each update `feed` hears until `quiet` paused seconds pass with none, with
/// the hub's clock at its arrival. The paused clock jumps to the relay's next
/// timer, so the instant is exact.
async fn heard(hub: &Hub, feed: &mut Feed, quiet: u64) -> Vec<(i64, Update)> {
    let mut got = Vec::new();
    while let Ok(Some(update)) = tokio::time::timeout(Duration::from_secs(quiet), feed.recv()).await
    {
        got.push((hub.wall(), update));
    }
    got
}

/// What `heard` closed, with when.
fn closed_at(heard: &[(i64, Update)]) -> Vec<(i64, i64)> {
    heard
        .iter()
        .filter_map(|(at, update)| match update {
            Update::Closed { bar, .. } => Some((*at, bar.t)),
            _ => None,
        })
        .collect()
}

/// A minute followed by a silent one is closed once by the clock, at its end
/// plus the grace, unconfirmed, so on the raw wire alone; the next window's
/// frame, however late, confirms it on the values it last formed at.
#[tokio::test(start_paused = true)]
async fn a_minute_followed_by_silence_clock_closes_unconfirmed_and_the_next_frame_confirms_it() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    hub.clock_at(MINUTE - 10);
    let mut feed = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let mut events = feed.events();
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    let mut got = raw_until(&hub, &mut events, MINUTE + 10).await;
    vendor.publish(forming_bar(MINUTE, 12.5));
    got.extend(raw_until(&hub, &mut events, MINUTE + 600).await);
    assert_eq!(
        raw_closes(&got),
        [(MINUTE + 60 + feed::CLOSE_GRACE_S, MINUTE, false)],
        "{got:?}"
    );
    let drained = feed.drain();
    assert!(
        !drained
            .iter()
            .any(|update| matches!(update, Update::Closed { .. })),
        "{drained:?}"
    );
    vendor.publish(forming_bar(MINUTE + 60, 13.0));
    let got = heard(&hub, &mut feed, 600).await;
    assert_eq!(closed_at(&got), [(MINUTE + 600, MINUTE)], "{got:?}");
    assert!(
        got.iter()
            .any(|(_, update)| matches!(update, Update::Closed { bar, .. } if bar.c == d(12.5))),
        "{got:?}"
    );
}

/// A vendor close inside the grace wins: it is the one `Closed`, and the
/// clock closes nothing after it.
#[tokio::test(start_paused = true)]
async fn a_vendor_close_inside_the_grace_wins() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    hub.clock_at(MINUTE + 63);
    let mut feed = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    vendor.publish(forming_bar(MINUTE, 12.5));
    vendor.publish(FakeStream::closed_bar(MINUTE, 13.0));
    let got = heard(&hub, &mut feed, 600).await;
    assert_eq!(closed_at(&got), [(MINUTE + 63, MINUTE)], "{got:?}");
    assert!(
        matches!(&got.last(), Some((_, Update::Closed { bar, .. })) if bar.c == d(13.0)),
        "{got:?}"
    );
}

/// Each update `feed` hears until the hub's clock reaches `until`.
async fn heard_until(hub: &Hub, feed: &mut Feed, until: i64) -> Vec<(i64, Update)> {
    let mut got = Vec::new();
    while let Ok(left) = u64::try_from(until - hub.wall())
        && left > 0
        && let Ok(Some(update)) = tokio::time::timeout(Duration::from_secs(left), feed.recv()).await
    {
        got.push((hub.wall(), update));
    }
    got
}

/// Each event `events` hears until the hub's clock reaches `until`, with the
/// clock at its arrival: [`heard_until`] off the raw wire, unconfirmed closes
/// included.
async fn raw_until(
    hub: &Hub,
    events: &mut broadcast::Receiver<FeedEvent>,
    until: i64,
) -> Vec<(i64, FeedEvent)> {
    let mut got = Vec::new();
    while let Ok(left) = u64::try_from(until - hub.wall())
        && left > 0
        && let Ok(Ok(event)) = tokio::time::timeout(Duration::from_secs(left), events.recv()).await
    {
        got.push((hub.wall(), event));
    }
    got
}

/// What `heard` closed: when, which window, and whether confirmed.
fn raw_closes(heard: &[(i64, FeedEvent)]) -> Vec<(i64, i64, bool)> {
    heard
        .iter()
        .filter_map(|(at, event)| match event {
            FeedEvent::Closed { bar, confirmed } => Some((*at, bar.time, *confirmed)),
            _ => None,
        })
        .collect()
}

/// A wire on a plan 15 minutes late (Alpaca Basic, a paper seat's `lagged`
/// pick): each window is held past its end plus the grace and the plan's
/// 900 s, so every frame of it still reaches; the clock's close is
/// unconfirmed, and the next window's frame confirms it on its last values.
#[tokio::test(start_paused = true)]
async fn a_wire_fifteen_minutes_late_closes_no_window_its_frames_still_reach() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    let vendor = FakeStream::new();
    *lock(&hub.clients) = vec![(
        taji_alpaca::provider(),
        vendor.clone() as Arc<dyn LiveStream>,
    )];
    let late = 900;
    hub.clock_at(MINUTE + late - 10);
    let mut feed = attach(&hub, SYMBOL, lagged()).expect("a delayed seat opens");
    assert_eq!(feed.delay_s(), Some(late));
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    let mut got = Vec::new();
    for (at, frame) in [
        (MINUTE + late + 10, forming_bar(MINUTE, 12.5)),
        (MINUTE + late + 40, forming_bar(MINUTE, 13.0)),
        (MINUTE + late + 59, forming_bar(MINUTE, 13.5)),
        (MINUTE + late + 70, forming_bar(MINUTE + 60, 14.0)),
    ] {
        got.extend(heard_until(&hub, &mut feed, at).await);
        vendor.publish(frame);
    }
    got.extend(heard(&hub, &mut feed, 3_600).await);
    assert_eq!(closed_at(&got), [(MINUTE + late + 70, MINUTE)], "{got:?}");
    let forming: Vec<i64> = (got.iter())
        .filter_map(|(at, update)| matches!(update, Update::Forming { .. }).then_some(*at))
        .collect();
    assert_eq!(
        forming.len(),
        4,
        "every frame of the window passed: {got:?}"
    );
    assert!(
        got.iter().any(|(_, update)| matches!(update, Update::Closed { bar, .. } if bar.t == MINUTE && bar.c == d(13.5))),
        "{got:?}"
    );
}

/// An upstream closing every window (Schwab) whose close for a minute never
/// comes after the next minute formed: the clock closes it once, at its end
/// plus the grace, on its last forming values, unconfirmed, so on the raw
/// wire alone.
#[tokio::test(start_paused = true)]
async fn a_minute_whose_vendor_close_never_comes_closes_on_the_clock() {
    let vendor = FakeStream::closing_every_bar();
    let hub = hub_over(vendor.clone());
    hub.clock_at(MINUTE - 10);
    let mut feed = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let mut events = feed.events();
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    let mut got = raw_until(&hub, &mut events, MINUTE + 30).await;
    vendor.publish(forming_bar(MINUTE, 12.5));
    got.extend(raw_until(&hub, &mut events, MINUTE + 61).await);
    vendor.publish(forming_bar(MINUTE + 60, 13.0));
    got.extend(raw_until(&hub, &mut events, MINUTE + 600).await);
    let grace = feed::CLOSE_GRACE_S;
    assert_eq!(
        raw_closes(&got),
        [
            (MINUTE + 60 + grace, MINUTE, false),
            (MINUTE + 120 + grace, MINUTE + 60, false)
        ],
        "{got:?}"
    );
    let drained = feed.drain();
    assert!(
        !drained
            .iter()
            .any(|update| matches!(update, Update::Closed { .. })),
        "{drained:?}"
    );
}

/// A seat on an upstream closing every window itself (Schwab, an Alpaca
/// stock) whose close for N lands after N+1 formed: the clock closes N
/// unconfirmed at its end plus the grace, on the raw wire alone, and the
/// vendor's close follows it there; the seat's drain (`runner.rs`'s) holds N
/// once, on the vendor's values.
#[tokio::test(start_paused = true)]
async fn a_seat_gets_the_vendors_late_close_and_never_the_partial() {
    let vendor = FakeStream::closing_every_bar();
    let hub = hub_over(vendor.clone());
    hub.clock_at(MINUTE - 10);
    let mut feed = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let mut events = feed.events();
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    let end = MINUTE + 60;
    let mut got = raw_until(&hub, &mut events, MINUTE + 10).await;
    vendor.publish(forming_bar(MINUTE, 12.5));
    got.extend(raw_until(&hub, &mut events, end + 10).await);
    vendor.publish(forming_bar(end, 13.0));
    got.extend(raw_until(&hub, &mut events, end + 30).await);
    vendor.publish(FakeStream::closed_bar(MINUTE, 13.5));
    got.extend(raw_until(&hub, &mut events, end + 40).await);
    let grace = feed::CLOSE_GRACE_S;
    assert_eq!(
        raw_closes(&got),
        [(end + grace, MINUTE, false), (end + 30, MINUTE, true)],
        "{got:?}"
    );
    let seat: Vec<FeedEvent> = bar_events(feed.drain())
        .into_iter()
        .filter(|event| matches!(event, FeedEvent::Closed { .. }))
        .collect();
    assert!(
        matches!(&seat[..], [FeedEvent::Closed { bar, confirmed: true }] if bar.time == MINUTE && bar.close == d(13.5)),
        "{seat:?}"
    );
}

/// Frames missed while a window is held, by a re-dial, the relay's channel
/// lagging, or a dial its status rail lagged past or ended in: that window's
/// clock close is unconfirmed, and nothing confirms it; the next, begun once
/// the socket was back, clock-closes unconfirmed and the window after's frame
/// confirms it.
#[tokio::test(start_paused = true)]
async fn a_dial_while_a_window_is_held_leaves_its_clock_close_unconfirmed() {
    use taji_brokerage::StreamStatus::{Connected, Reconnecting};
    type Miss = (&'static str, fn(&FakeStream));
    let missed: [Miss; 4] = [
        ("a re-dial", |vendor| {
            vendor.announce(Reconnecting);
            vendor.announce(Connected);
        }),
        ("a lagged channel", |vendor| {
            (0..20).for_each(|_| vendor.publish(forming_bar(MINUTE, 12.5)));
        }),
        ("a lagged rail", |vendor| {
            (0..5).for_each(|_| {
                vendor.announce(Reconnecting);
                vendor.announce(Connected);
            });
        }),
        ("a rail ended mid-dial", |vendor| {
            vendor.announce(Reconnecting);
            vendor.end_rail();
        }),
    ];
    for (what, miss) in missed {
        let vendor = FakeStream::new();
        let hub = hub_over(vendor.clone());
        hub.clock_at(MINUTE - 10);
        let mut feed = attach(&hub, SYMBOL, Policy::default()).expect("linked");
        let mut events = feed.events();
        settle("the relay subscribed", || !vendor.asked().is_empty()).await;
        let mut got = raw_until(&hub, &mut events, MINUTE + 10).await;
        vendor.publish(forming_bar(MINUTE, 12.5));
        got.extend(raw_until(&hub, &mut events, MINUTE + 20).await);
        miss(&vendor);
        got.extend(raw_until(&hub, &mut events, MINUTE + 70).await);
        vendor.publish(forming_bar(MINUTE + 60, 13.0));
        got.extend(raw_until(&hub, &mut events, MINUTE + 130).await);
        vendor.publish(forming_bar(MINUTE + 120, 14.0));
        got.extend(raw_until(&hub, &mut events, MINUTE + 300).await);
        let grace = feed::CLOSE_GRACE_S;
        assert_eq!(
            raw_closes(&got),
            [
                (MINUTE + 60 + grace, MINUTE, false),
                (MINUTE + 120 + grace, MINUTE + 60, false),
                (MINUTE + 130, MINUTE + 60, true),
                (MINUTE + 180 + grace, MINUTE + 120, false)
            ],
            "{what}: {got:?}"
        );
    }
}

/// `item`'s bars at `tf`, in its default view.
fn bars_at(item: Subject, tf: Timeframe) -> StreamAsk {
    let class = item.class().expect("an instrument");
    StreamAsk {
        symbols: vec![item.clone()],
        timeframe: Some(tf),
        ..minutes(&item, EquitySession::default_for(class, tf))
    }
}

/// A bucket folded off the 1m wire forms on each minute and closes once, at
/// its last minute's deadline: an equity's from the 09:30 ET open (the last one
/// cut at the 16:00 close), a future's from Globex's 18:00 ET open.
#[tokio::test(start_paused = true)]
async fn a_folded_bucket_closes_once_at_its_end() {
    use Timeframe::{FifteenMinute, FiveMinute, OneHour};
    let es = Subject::of_row(InstrumentClass::Future, "ESZ26").expect("ESZ26");
    let globex = sep15(18, 0);
    for (provider, symbol, open, tf, end) in [
        (
            taji_alpaca::provider(),
            item(SYMBOL),
            sep15(9, 30),
            FiveMinute,
            sep15(9, 35),
        ),
        (
            taji_alpaca::provider(),
            item(SYMBOL),
            sep15(9, 30),
            FifteenMinute,
            sep15(9, 45),
        ),
        (
            taji_alpaca::provider(),
            item(SYMBOL),
            sep15(9, 30),
            OneHour,
            sep15(10, 30),
        ),
        (
            taji_alpaca::provider(),
            item(SYMBOL),
            sep15(15, 30),
            OneHour,
            sep15(16, 0),
        ),
        (
            taji_tradestation::provider(),
            es.clone(),
            globex,
            FiveMinute,
            globex + 300,
        ),
        (
            taji_tradestation::provider(),
            es.clone(),
            globex,
            FifteenMinute,
            globex + 900,
        ),
        (
            taji_tradestation::provider(),
            es.clone(),
            globex,
            OneHour,
            globex + 3_600,
        ),
    ] {
        let vendor = FakeStream::new();
        let hub = hub_over_many(vec![(provider, vendor.clone())]);
        hub.clock_at(open - 10);
        let mut feed = hub
            .stream(&bars_at(symbol.clone(), tf), &Policy::default())
            .expect("linked");
        settle("the 1m wire subscribed", || !vendor.asked().is_empty()).await;
        assert_eq!(vendor.asked(), [(symbol.key(), Timeframe::OneMinute)]);
        let mut got = heard_until(&hub, &mut feed, open + 10).await;
        vendor.publish(forming_bar(open, 12.5));
        got.extend(heard_until(&hub, &mut feed, open + 70).await);
        vendor.publish(forming_bar(open + 60, 13.0));
        got.extend(heard_until(&hub, &mut feed, open + 100).await);
        vendor.publish(FakeStream::closed_bar(open + 60, 13.0));
        got.extend(heard(&hub, &mut feed, 7_200).await);
        let what = format!("{symbol} {tf}: {got:?}");
        assert_eq!(
            closed_at(&got),
            [(end + feed::CLOSE_GRACE_S, open)],
            "{what}"
        );
        assert!(
            got.iter().all(|(_, update)| matches!(
                update,
                Update::Forming { bar, timeframe, .. } | Update::Closed { bar, timeframe, .. }
                    if bar.t == open && *timeframe == tf
            )),
            "{what}"
        );
        assert!(
            matches!(&got.last(), Some((_, Update::Closed { bar, .. })) if bar.c == d(13.0) && bar.v == d(2_000.0)),
            "{what}"
        );
    }
}

/// A 5m bucket nothing traded in emits nothing; the buckets either side close
/// at their last minutes' deadlines.
#[tokio::test(start_paused = true)]
async fn a_bucket_with_no_trade_emits_nothing() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let open = sep15(9, 30);
    hub.clock_at(open - 10);
    let mut feed = hub
        .stream(
            &bars_at(item(SYMBOL), Timeframe::FiveMinute),
            &Policy::default(),
        )
        .expect("linked");
    settle("the 1m wire subscribed", || !vendor.asked().is_empty()).await;
    let mut got = heard_until(&hub, &mut feed, open + 10).await;
    vendor.publish(forming_bar(open, 12.5));
    got.extend(heard_until(&hub, &mut feed, open + 61).await);
    vendor.publish(FakeStream::closed_bar(open, 12.5));
    got.extend(heard_until(&hub, &mut feed, open + 610).await);
    vendor.publish(forming_bar(open + 600, 13.0));
    got.extend(heard_until(&hub, &mut feed, open + 661).await);
    vendor.publish(FakeStream::closed_bar(open + 600, 13.0));
    got.extend(heard(&hub, &mut feed, 400).await);
    let after = feed::CLOSE_GRACE_S;
    assert_eq!(
        closed_at(&got),
        [(open + 300 + after, open), (open + 900 + after, open + 600)],
        "{got:?}"
    );
}

/// An upstream that ends says so to EVERY consumer, affirmatively, and the row
/// says it too. Nothing restarts it: a fresh relay would re-deliver bars a consumer
/// has already folded.
#[tokio::test]
async fn a_dead_upstream_lapses_every_consumer() {
    let vendor = FakeStream::refusing("the key is not entitled to this feed");
    let hub = hub_over(vendor.clone());
    let mut first = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let mut second = attach(&hub, SYMBOL, Policy::default()).expect("linked");

    settle("the lapse was announced", || !first.is_empty()).await;
    for (who, bars) in [("first", &mut first), ("second", &mut second)] {
        let drained = bars.drain();
        assert!(
            matches!(&drained[..], [Update::Lapsed { reason, .. }] if reason.contains("not entitled")),
            "{who} got {drained:?}",
        );
    }
    let rows = hub.rows();
    assert_eq!(rows[0].status, UpstreamStatus::Lapsed, "{rows:?}");
}

/// A consumer that asks after its wire lapsed gets a fresh upstream, not the
/// dead one; the dead one's consumers detach from it alone.
#[tokio::test]
async fn a_lapsed_upstream_is_replaced_for_the_next_consumer() {
    let vendor = FakeStream::refusing("the key is not entitled to this feed");
    let hub = hub_over(vendor.clone());
    let mut first = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the lapse was announced", || !first.is_empty()).await;
    assert!(matches!(&first.drain()[..], [Update::Lapsed { .. }]));
    let second = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("a second relay subscribed", || vendor.asked().len() == 2).await;
    drop(first);
    let rows = hub.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].consumers, 1, "{rows:?}");
    drop(second);
    assert!(hub.rows().is_empty());
}

/// With no linked provider there is nothing to attach to, and the refusal says
/// so rather than handing back a channel nothing will ever publish on.
#[tokio::test]
async fn a_device_with_no_linked_provider_refuses_to_subscribe() {
    let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let Err(err) = attach(&hub, SYMBOL, Policy::default()) else {
        panic!("a hub with no client handed back bars nothing will publish on");
    };
    assert!(reason(&err).contains("no linked provider"), "{err:?}");
}

/// A future opens on TradeStation even when Alpaca leads, and an equity still
/// opens on the best provider.
#[tokio::test]
async fn a_future_opens_on_tradestation_alone() {
    let alpaca = FakeStream::new();
    let tradestation = FakeStream::new();
    let hub = hub_over_many(vec![
        (taji_alpaca::provider(), alpaca.clone()),
        (taji_tradestation::provider(), tradestation.clone()),
    ]);
    let alpaca_first = Policy {
        prefer: Some(taji_alpaca::provider()),
        ..Policy::default()
    };
    let _future = hub
        .stream(&future("NQZ26"), &alpaca_first)
        .expect("tradestation is linked");
    settle("the future subscribed", || !tradestation.asked().is_empty()).await;
    assert_eq!(
        tradestation.asked(),
        vec![("NQZ26".to_string(), Timeframe::OneMinute)]
    );
    assert!(alpaca.asked().is_empty(), "{:?}", alpaca.asked());

    let _equity = attach(&hub, SYMBOL, alpaca_first).expect("linked");
    settle("the equity subscribed", || !alpaca.asked().is_empty()).await;
    assert_eq!(
        alpaca.asked(),
        vec![(SYMBOL.to_string(), Timeframe::OneMinute)]
    );
    assert_eq!(tradestation.asked().len(), 1);
}

/// A live upstream opens in this order: Databento on a plan, Robinhood,
/// TradeStation, Alpaca on `atp`, and Alpaca on any other tier never; the
/// class's `link.prefer.data` beats all but Databento.
#[tokio::test]
async fn a_live_upstream_opens_in_the_ruled_order() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [
            taji_tradestation::provider(),
            taji_alpaca::provider(),
            taji_robinhood::provider(),
            taji_databento::provider(),
        ],
        Some(Access::Realtime),
    );
    let mut held = Vec::new();
    let mut opened = |symbol: &str| {
        let bars = attach(&hub, symbol, Policy::default());
        let provider = bars.as_ref().ok().map(Feed::provider);
        held.extend(bars);
        provider
    };
    let prefer = |provider: ProviderId| {
        std::fs::write(
            dir.path().join(PREFER_FILE),
            json!({"data": {"equity": [provider.wire()]}}).to_string(),
        )
        .expect("prefer");
    };

    prefer(taji_tradestation::provider());
    assert_eq!(opened("AAA"), Some(taji_databento::provider()));
    std::fs::remove_file(dir.path().join(PREFER_FILE)).expect("unpreferred");
    databento_plan(&hub, Access::History);
    assert_eq!(
        opened("BBB"),
        Some(taji_robinhood::provider()),
        "no tier marker"
    );
    alpaca_tier(&hub, "atp");
    assert_eq!(
        opened("CCC"),
        Some(taji_robinhood::provider()),
        "atp stands after"
    );
    alpaca_tier(&hub, "basic");
    assert_eq!(opened("DDD"), Some(taji_robinhood::provider()));
    prefer(taji_tradestation::provider());
    assert_eq!(opened("EEE"), Some(taji_tradestation::provider()));
    prefer(taji_alpaca::provider());
    assert_eq!(
        opened("FFF"),
        Some(taji_robinhood::provider()),
        "a preferred basic key"
    );
    std::fs::remove_file(dir.path().join(PREFER_FILE)).expect("unpreferred");
    lock(&hub.clients).retain(|(provider, _)| *provider != taji_robinhood::provider());
    tradestation_entitled(&hub);
    assert_eq!(
        opened("GGG"),
        Some(taji_tradestation::provider()),
        "basic Alpaca is never a live bars source"
    );
    alpaca_tier(&hub, "atp");
    assert_eq!(
        opened("HHH"),
        Some(taji_tradestation::provider()),
        "atp stands after it"
    );
    lock(&hub.clients).retain(|(provider, _)| *provider != taji_tradestation::provider());
    assert_eq!(opened("III"), Some(taji_alpaca::provider()));
}

/// `hub`'s Databento key granting equities `access`, as its probe seats it.
pub(crate) fn databento_plan(hub: &Hub, access: Access) {
    hub.seat_grants(
        taji_databento::provider(),
        taji_databento::source::plan(&[(InstrumentClass::Equity, access)]),
    );
}

/// A hub over `providers`, linked, whose state dir is `dir`, the Databento
/// equity plan set and Alpaca granted off the marker there (Basic till one is
/// written).
pub(crate) fn tiered(
    dir: &Path,
    providers: impl IntoIterator<Item = ProviderId>,
    databento: Option<Access>,
) -> Arc<Hub> {
    let providers: Vec<ProviderId> = providers.into_iter().collect();
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(
            providers
                .iter()
                .map(|provider| (*provider, FakeStream::new() as Arc<dyn LiveStream>))
                .collect(),
        ),
        runtime: tokio::runtime::Handle::current(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(super::Vendors::builtin().seat().0),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::default(),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(providers.clone()),
        seats: Mutex::new(providers),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });
    hub.seat_grants(
        taji_alpaca::provider(),
        taji_alpaca::source::tiered(hub.cx(taji_alpaca::provider()).tier().as_deref()),
    );
    if let Some(access) = databento {
        databento_plan(&hub, access);
    }
    hub
}

/// The Alpaca tier marker `link/venue/redetect` writes under `hub`'s state
/// dir, and the grants the hub seats off it.
pub(crate) fn alpaca_tier(hub: &Hub, word: &str) {
    std::fs::create_dir_all(hub.state_dir.join("sources")).expect("sources");
    std::fs::write(
        hub.state_dir.join("sources/alpaca.json"),
        json!({"linked": true, "tier": word}).to_string(),
    )
    .expect("the marker");
    hub.seat_grants(
        taji_alpaca::provider(),
        taji_alpaca::source::tiered(hub.cx(taji_alpaca::provider()).tier().as_deref()),
    );
}

/// The provider the seat read opens first when it streams the class, ahead
/// of Databento on a plan and of `link.prefer.data`.
#[tokio::test]
async fn a_first_provider_that_streams_opens_first() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [
            taji_databento::provider(),
            taji_robinhood::provider(),
            taji_tradestation::provider(),
        ],
        Some(Access::Realtime),
    );
    std::fs::write(
        dir.path().join(PREFER_FILE),
        json!({"data": {"equity": ["robinhood-agentic"]}}).to_string(),
    )
    .expect("prefer");
    let bars = attach(&hub, SYMBOL, prefer(taji_tradestation::provider())).expect("linked");
    assert_eq!(bars.provider(), taji_tradestation::provider());
}

/// A futures-only plan (`EQUS.MINI` usage, `GLBX.MDP3` plan) does not stream
/// equity bars, an unprobed key none, and an equity plan does.
#[tokio::test]
async fn databento_streams_equity_bars_on_an_equity_plan_alone() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [taji_databento::provider(), taji_tradestation::provider()],
        None,
    );
    let why = |hub: &Arc<Hub>| {
        let (order, skipped) = hub
            .judged(
                &live_bars(
                    &Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
                    Timeframe::OneMinute,
                    EquitySession::Extended,
                ),
                products::Span::Live,
                InstrumentClass::Equity,
                &Policy::default(),
            )
            .expect("TradeStation streams");
        assert_eq!(order, [taji_tradestation::provider()]);
        skipped
    };
    assert_eq!(
        why(&hub),
        [(
            taji_databento::provider(),
            "your plan for equity is unknown, so it does not stream".to_string()
        )]
    );
    hub.seat_grants(
        taji_databento::provider(),
        taji_databento::source::plan(&[
            (InstrumentClass::Equity, Access::History),
            (InstrumentClass::Future, Access::Realtime),
        ]),
    );
    assert_eq!(
        why(&hub),
        [(
            taji_databento::provider(),
            "your plan does not stream equity bars".to_string()
        )]
    );
    databento_plan(&hub, Access::Realtime);
    assert_eq!(
        attach(&hub, SYMBOL, Policy::default())
            .expect("streams")
            .provider(),
        taji_databento::provider()
    );
}

/// A first provider that is not linked, or cannot stream here, is passed over
/// for the rank's pick, which the answer names.
#[tokio::test]
async fn a_first_provider_that_cannot_stream_falls_to_the_rank() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [
            taji_alpaca::provider(),
            taji_databento::provider(),
            taji_tradestation::provider(),
            taji_robinhood::provider(),
        ],
        Some(Access::History),
    );
    alpaca_tier(&hub, "basic");
    for first in [taji_alpaca::provider(), taji_databento::provider()] {
        let bars = attach(&hub, SYMBOL, prefer(first)).expect("linked");
        assert_eq!(
            bars.provider(),
            taji_robinhood::provider(),
            "first {first:?}"
        );
    }
    lock(&hub.clients).retain(|(provider, _)| *provider != taji_alpaca::provider());
    let bars = attach(&hub, "BBB", prefer(taji_alpaca::provider())).expect("linked");
    assert_eq!(
        bars.provider(),
        taji_robinhood::provider(),
        "alpaca not linked"
    );
}

/// Robinhood full for bars and for quotes: a new symbol opens on the next
/// ranked provider, a held one joins Robinhood, and with none left a new one
/// is refused with why.
#[tokio::test]
async fn a_full_capped_stream_overflows_per_symbol() {
    use taji_robinhood::mcp::{MAX_QUOTE_HOLDS, MAX_SYMBOLS_PER_CALL};
    type Open = fn(&Arc<Hub>, &str) -> Result<Feed, ReadError>;
    let bars: Open = |hub, symbol| attach(hub, symbol, Policy::default());
    let quotes: Open = |hub, symbol| {
        hub.stream(
            &quote_ask(InstrumentClass::Equity, symbol),
            &Policy::default(),
        )
    };
    let letter = |n: usize| char::from(b'A' + u8::try_from(n % 26).expect("a letter"));
    let symbol = |i: usize| format!("X{}{}", letter(i / 26), letter(i));
    for (cap, open) in [(MAX_SYMBOLS_PER_CALL, bars), (MAX_QUOTE_HOLDS, quotes)] {
        let dir = tempfile::tempdir().expect("a state dir");
        let hub = tiered(
            dir.path(),
            [taji_robinhood::provider(), taji_tradestation::provider()],
            None,
        );
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(|_, _, tx| {
            Ok(tokio::spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            })
            .abort_handle())
        }));
        let held: Vec<Feed> = (0..cap)
            .map(|i| open(&hub, &symbol(i)).expect("streams"))
            .collect();
        assert!(
            held.iter()
                .all(|feed| feed.provider() == taji_robinhood::provider())
        );
        let over = open(&hub, &symbol(cap)).expect("overflows");
        assert_eq!(over.provider(), taji_tradestation::provider(), "cap {cap}");
        let joined = open(&hub, &symbol(0)).expect("joins");
        assert_eq!(joined.provider(), taji_robinhood::provider(), "cap {cap}");
        lock(&hub.wanted).retain(|p| *p != taji_tradestation::provider());
        let Err(refused) = open(&hub, &symbol(cap + 1)) else {
            panic!("a full Robinhood opened a new symbol, cap {cap}");
        };
        assert_eq!(
            skipped_words(&refused),
            [format!(
                "robinhood-agentic: streams {cap} symbols at once, {cap} in use"
            )]
        );
    }
}

/// A live ask of several symbols is judged one symbol at a time
/// ([`Hub::stream`]): with one Robinhood slot left, two new symbols split
/// across Robinhood and the next ranked provider.
#[tokio::test]
async fn a_batch_ask_past_a_cap_splits_per_symbol() {
    let cap = taji_robinhood::mcp::MAX_SYMBOLS_PER_CALL;
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [taji_robinhood::provider(), taji_tradestation::provider()],
        None,
    );
    let _held: Vec<Feed> = (0..cap - 1)
        .map(|i| attach(&hub, &format!("H{i}"), Policy::default()).expect("streams"))
        .collect();
    let feed = hub
        .stream(
            &StreamAsk {
                symbols: vec![
                    "equity:NEWA".parse().unwrap(),
                    "equity:NEWB".parse().unwrap(),
                ],
                ..minutes(&item(SYMBOL), EquitySession::Extended)
            },
            &Policy::default(),
        )
        .expect("streams");
    assert_eq!(
        feed.provider_of(&item("NEWA")),
        Some(taji_robinhood::provider())
    );
    assert_eq!(
        feed.provider_of(&item("NEWB")),
        Some(taji_tradestation::provider())
    );
}

/// Alpaca on Basic is delayed: alone, it streams nothing, and the
/// refusal says why and what to link.
#[tokio::test]
async fn a_basic_alpaca_alone_is_refused_as_delayed() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    let Err(err) = attach(&hub, SYMBOL, prefer(taji_alpaca::provider())) else {
        panic!("a basic Alpaca key opened live bars");
    };
    assert!(reason(&err).contains("pass lagged"), "{}", reason(&err));
    assert_eq!(
        skipped_words(&err),
        ["alpaca: your plan streams equity bars 15 min late; pass lagged"]
    );
}

/// Each provider a refused stream passed over, as `provider: why`.
fn skipped_words(e: &ReadError) -> Vec<String> {
    match e {
        ReadError::NotServed { skipped, .. } => skipped
            .iter()
            .map(|s| format!("{}: {}", s.provider.wire(), s.reason))
            .collect(),
        other => panic!("not a not_served: {other:?}"),
    }
}

/// Alpaca Basic alone streams the sim no live bars, only quotes 15 minutes
/// late: an equity limit rests on them, a quote that crosses it fills it, and
/// the fill names the quote and says delayed, as its tick does.
#[tokio::test(flavor = "multi_thread")]
async fn a_basic_alpaca_alone_rests_a_sim_limit_on_its_late_quotes() {
    use stadium::sim::Marks;
    use taji_brokerage::traits::ExecutionOps;

    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    let slot = hub.serve_ticks();
    let marks = Arc::new(HubMarks::new(hub));
    let Err(why) = marks.live_source(SYMBOL) else {
        panic!("a basic Alpaca key streams live bars");
    };
    assert!(why.contains("pass lagged"), "{why}");
    assert_eq!(marks.quote_source(SYMBOL), Ok(()));

    let mut wakes = marks.wakes();
    let open: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let clock = Arc::new(stadium::clock::VirtualClock::new(open));
    let sim = stadium::sim::SimBroker::with_marks(
        stadium::clock::Clock::Virtual(clock.clone()),
        marks.clone(),
    );
    let placed = sim
        .place_order("tok", &equity_limit(SYMBOL, open))
        .await
        .expect("the limit rests");
    let tx = opened(&slot).await;
    let mut quote = async |secs: i64, bid: i64, ask: i64| {
        let at = open + jiff::SignedDuration::from_secs(secs);
        tx.send(TickEvent::Quote(taji_brokerage::QuoteTick {
            volume: None,
            symbol: SYMBOL.into(),
            class: InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            bid_price: Some(Decimal::new(bid, 2)),
            ask_price: Some(Decimal::new(ask, 2)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(i64::try_from(at.as_nanosecond()).unwrap()),
            ts_init: 0,
            delayed: Some(true),
            halted: None,
            session: None,
        }))
        .expect("the upstream holds");
        tokio::time::timeout(fake::HANG, wakes.recv())
            .await
            .expect("the quote woke the marks")
            .expect("a wake");
        clock.set(at);
        sim.order_status("tok", &placed.order_id)
            .await
            .expect("status")
    };
    assert_eq!(quote(1, 10010, 10020).await.state, "confirmed");
    let snap = quote(2, 9990, 10000).await;
    assert_eq!(snap.state, "filled", "{snap:?}");
    assert_eq!(snap.legs[0].executions[0].price, Decimal::new(100, 0));
    assert_eq!(
        snap.why.as_deref(),
        Some("filled at alpaca's ask of 2026-07-06T14:30:02Z, delayed")
    );
}

/// A buy limit at 100 on `symbol`, Day, regular hours, for the sim.
fn equity_limit(symbol: &str, at: jiff::Timestamp) -> taji_brokerage::intent::OrderIntent {
    use taji_brokerage::intent::{
        Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
    };
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_types::ids::mint("intent"),
        account: "taji_sim".into(),
        source: OrderSource::Human,
        ref_price: Decimal::new(100, 0),
        ref_price_asof: at,
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::new(100, 0))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

/// The sender of the tick upstream `slot` serves, once one opened.
async fn opened(slot: &TickSender) -> TickTx {
    settle("placing opened the quote upstream", || {
        slot.lock().unwrap().is_some()
    })
    .await;
    slot.lock().unwrap().clone().expect("opened")
}

/// Alpaca's crypto bars are their own feed, real time on Basic: a pair
/// streams off a Basic key alone.
#[tokio::test]
async fn a_basic_alpaca_alone_streams_a_crypto_pair() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    assert_eq!(
        attach(&hub, "BTC/USD", probe(prefer(taji_alpaca::provider())))
            .map(|feed| feed.provider())
            .map_err(|e| reason(&e).to_string()),
        Ok(taji_alpaca::provider())
    );
}

/// A pair rests on the sim off live 1m bars: Yahoo streams it none, so the
/// marks say why; a Basic Alpaca key streams them.
#[tokio::test]
async fn the_marks_say_whether_a_pair_streams_live_bars() {
    use stadium::sim::Marks;

    let (hub, _slot) = hub_serving_ticks(taji_yahoo::provider());
    assert!(HubMarks::new(hub).live_source("BTC/USD").is_err());
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    assert_eq!(HubMarks::new(hub).live_source("BTC/USD"), Ok(()));
}

/// No marker, and a marker whose tier is null (`.env`-only paper keys, an
/// undetected probe), grant equities and options the Basic floor.
#[tokio::test]
async fn an_alpaca_key_with_no_tier_streams_quotes_as_basic() {
    for marker in [None, Some(json!({"linked": true, "tier": null}))] {
        let dir = tempfile::tempdir().expect("a state dir");
        let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
        if let Some(marker) = marker {
            std::fs::create_dir_all(dir.path().join("sources")).expect("sources");
            std::fs::write(dir.path().join("sources/alpaca.json"), marker.to_string())
                .expect("the marker");
        }
        hub.seat_grants(
            taji_alpaca::provider(),
            taji_alpaca::source::tiered(hub.cx(taji_alpaca::provider()).tier().as_deref()),
        );
        for class in [InstrumentClass::Equity, InstrumentClass::Option] {
            assert_eq!(
                delay_s(taji_alpaca::provider(), class, None, &hub.grants()),
                Some(900)
            );
        }
        let quotes = Get::new(DataProduct::Quotes, vec![item(SYMBOL)], 0);
        assert_eq!(
            hub.source(
                &quotes,
                products::Span::Live,
                InstrumentClass::Equity,
                &Policy::default()
            )
            .ok(),
            Some(vec![taji_alpaca::provider()])
        );
        assert_eq!(
            delay_s(
                taji_alpaca::provider(),
                InstrumentClass::Crypto,
                None,
                &hub.grants()
            ),
            None
        );
    }
}

/// A tick stream off a delayed plan states its delay, as its rows do: IBKR's
/// delayed equity quotes 900 s late.
#[tokio::test]
async fn a_delayed_tick_stream_states_its_delay() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_ibkr::provider()], None);
    ibkr_plan(
        &hub,
        &[(
            InstrumentClass::Equity,
            Some(Access::Delayed { late_s: 900 }),
        )],
    );
    let feed = hub
        .stream(
            &quote_ask(InstrumentClass::Equity, SYMBOL),
            &probe(lagged()),
        )
        .expect("ibkr streams quotes late");
    assert_eq!(
        (feed.provider(), feed.delay_s()),
        (taji_ibkr::provider(), Some(900))
    );
}

/// Alpaca on `atp` is real time and still opens.
#[tokio::test]
async fn an_atp_alpaca_still_opens() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "atp");
    let bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    assert_eq!(bars.provider(), taji_alpaca::provider());
}

/// TradeStation's grants as its bind probe seats an entitled sign-in.
fn tradestation_entitled(hub: &Hub) {
    hub.seat_grants(
        taji_tradestation::provider(),
        grants::tradestation_entitled(),
    );
}

/// `data.tradestation` off: TradeStation's open upstream lapses naming the fix, an
/// unpinned stream and history read route past it as if unlinked, the
/// class's `link.prefer` list too, a pin refuses in the same words, and on
/// again it routes to TradeStation.
#[tokio::test]
async fn an_off_provider_is_routed_past_and_a_pin_says_turn_it_on() {
    const OFF: &str = "tradestation data is off: turn it on in Connections";
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [taji_alpaca::provider(), taji_tradestation::provider()],
        None,
    );
    alpaca_tier(&hub, "atp");
    tradestation_entitled(&hub);
    let history = Get::new(DataProduct::Bars, vec![item(SYMBOL)], 0);
    let first = |policy: &Policy| {
        hub.source(
            &history,
            products::Span::History,
            InstrumentClass::Equity,
            policy,
        )
        .map(|order| order[0])
    };
    let mut open = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    assert_eq!(open.provider(), taji_tradestation::provider());
    assert_eq!(first(&Policy::default()), Ok(taji_tradestation::provider()));

    hub.data_off(vec![taji_tradestation::provider()]);
    settle("the lapse was announced", || !open.is_empty()).await;
    assert!(
        matches!(&open.drain()[..], [Update::Lapsed { reason, .. }] if reason == OFF),
        "the open upstream did not lapse"
    );
    assert_eq!(
        attach(&hub, SYMBOL, Policy::default())
            .expect("routed")
            .provider(),
        taji_alpaca::provider()
    );
    let past = first(&Policy::default());
    assert_eq!(past, Ok(taji_alpaca::provider()));
    let pinned = Policy {
        provider: Some(taji_tradestation::provider()),
        ..Policy::default()
    };
    for refused in [first(&pinned).err(), attach(&hub, SYMBOL, pinned).err()] {
        assert!(
            matches!(&refused, Some(ReadError::NotLinked { reason, .. }) if reason == OFF),
            "{refused:?}"
        );
    }
    // Listed, it is passed over too, not refused.
    std::fs::write(
        dir.path().join(PREFER_FILE),
        json!({"data": {"equity": ["tradestation"]}}).to_string(),
    )
    .expect("the prefer file");
    assert_eq!(first(&Policy::default()), past);
    std::fs::remove_file(dir.path().join(PREFER_FILE)).expect("no prefer");

    hub.data_off(Vec::new());
    assert_eq!(
        attach(&hub, SYMBOL, Policy::default())
            .expect("linked")
            .provider(),
        taji_tradestation::provider()
    );
    assert_eq!(first(&pinned), Ok(taji_tradestation::provider()));
}

/// Facts of a source streaming equity and future bars whose option `window` alone serves future bars.
static WINDOW_FED: plugin::Facts = plugin::Facts {
    reads: &[
        (
            InstrumentClass::Equity,
            DataProduct::Bars,
            products::Span::Live,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Quotes,
            products::Span::Live,
        ),
        (
            InstrumentClass::Future,
            DataProduct::Bars,
            products::Span::Live,
        ),
    ],
    options: &[plugin::SourceOption {
        key: "window",
        label: "Window",
        caption: "",
        products: &[(InstrumentClass::Future, DataProduct::Bars)],
    }],
    ..streamed("toy-window-fed")
};

/// An option switched off ends an upstream it fed saying so, not that the provider ran out of reconnects.
#[tokio::test(flavor = "multi_thread")]
async fn an_option_switched_off_ends_the_upstream_it_fed_saying_so() {
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, _make, p) = swapped_in(dir.path(), &WINDOW_FED);
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    hub.options_on(vec![(p, "window")]);
    let mut fed = attach(&hub, "ESZ26", policy).expect("streamed");
    hub.options_on(Vec::new());
    settle("the lapse was announced", || !fed.is_empty()).await;
    assert!(
        matches!(&fed.drain()[..], [Update::Lapsed { reason, .. }]
            if reason == "toy-window-fed window is switched off: turn it on in Connections"),
        "the upstream it fed did not end saying so"
    );
}

/// An option switched off leaves an upstream the plan still grants open, bars and quotes alike.
#[tokio::test(flavor = "multi_thread")]
async fn an_option_switched_off_leaves_what_the_plan_still_grants_open() {
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, _make, p) = swapped_in(dir.path(), &WINDOW_FED);
    let _ticks = hub.serve_ticks();
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    hub.options_on(vec![(p, "window")]);
    let mut bars = attach(&hub, SYMBOL, policy).expect("streamed");
    let _quotes =
        (hub.stream(&quote_ask(InstrumentClass::Equity, SYMBOL), &policy)).expect("streamed");
    hub.options_on(Vec::new());
    assert!(bars.drain().is_empty(), "the equity wire went on");
    assert!(
        lock(&hub.open)
            .iter()
            .all(|(_, upstream)| !upstream.lapsed.load(Ordering::Relaxed)),
        "no wire lapsed"
    );
    let ticking = hub
        .ticks
        .streaming(InstrumentClass::Equity, DataProduct::Quotes);
    assert!(ticking.iter().any(|(q, _)| *q == p), "the quotes went on");
}

/// A dated contract's wire classes as a future and opens on TradeStation, the
/// one provider that streams futures bars, never Databento's `EQUS.MINI`.
#[tokio::test]
async fn a_dated_contract_subscribes_on_tradestation() {
    let (databento, tradestation) = (FakeStream::new(), FakeStream::new());
    let hub = hub_over_many(vec![
        (taji_databento::provider(), databento.clone()),
        (taji_tradestation::provider(), tradestation.clone()),
    ]);
    let _future = attach(&hub, "ESZ26", Policy::default()).expect("tradestation streams futures");
    settle("the future subscribed", || !tradestation.asked().is_empty()).await;
    assert_eq!(
        tradestation.asked(),
        vec![("ESZ26".to_string(), Timeframe::OneMinute)]
    );
    assert!(databento.asked().is_empty(), "{:?}", databento.asked());
}

/// With no TradeStation client a future has nowhere to open.
#[tokio::test]
async fn a_future_without_tradestation_is_refused() {
    let alpaca = FakeStream::new();
    let hub = hub_over_many(vec![(taji_alpaca::provider(), alpaca.clone())]);
    let Err(err) = hub.stream(&future("NQZ26"), &Policy::default()) else {
        panic!("a future opened on a provider that does not stream one");
    };
    assert_eq!(reason(&err), "no linked provider streams future bars");
    assert!(alpaca.asked().is_empty());
}

/// A wire opens on the best linked provider that streams its class: with
/// Alpaca preferred, a pair and a stock on Alpaca, and an option on
/// TradeStation, the one that streams option bars.
#[tokio::test]
async fn a_wire_opens_on_a_provider_that_streams_its_class() {
    let (ts, alpaca) = (FakeStream::new(), FakeStream::new());
    let hub = Hub::new(
        vec![
            (taji_databento::provider(), FakeStream::new()),
            (taji_tradestation::provider(), ts.clone()),
            (taji_alpaca::provider(), alpaca.clone()),
        ],
        tokio::runtime::Handle::current(),
    );
    let alpaca_first = Policy {
        prefer: Some(taji_alpaca::provider()),
        ..Policy::default()
    };
    let _pair = attach(&hub, "BTC/USD", alpaca_first).expect("streamed");
    let _stock = attach(&hub, SYMBOL, alpaca_first).expect("streamed");
    settle("both relays subscribed", || alpaca.asked().len() == 2).await;
    let mut asked: Vec<String> = alpaca
        .asked()
        .into_iter()
        .map(|(symbol, _)| symbol)
        .collect();
    asked.sort();
    assert_eq!(asked, [SYMBOL, "BTC/USD"]);
    assert!(ts.asked().is_empty(), "{:?}", ts.asked());

    let _option =
        attach(&hub, "AAPL 261218C300", alpaca_first).expect("tradestation streams option bars");
    settle("the option subscribed", || !ts.asked().is_empty()).await;
    assert_eq!(
        ts.asked(),
        vec![("AAPL261218C00300000".to_string(), Timeframe::OneMinute)]
    );
}

/// An option wire with no TradeStation client is refused by name.
#[tokio::test]
async fn an_option_without_tradestation_is_refused() {
    let alpaca = FakeStream::new();
    let hub = hub_over_many(vec![(taji_alpaca::provider(), alpaca.clone())]);
    let Err(err) = attach(&hub, "SPY260925C00660000", Policy::default()) else {
        panic!("an option wire opened on a provider that streams no option bars");
    };
    assert_eq!(reason(&err), "no linked provider streams option bars");
    assert!(alpaca.asked().is_empty());
}

/// A sub-1e-4 coin price marks at full precision, never rounded to 0 (4 dp
/// read 0.0000).
#[test]
fn a_coin_price_under_a_ten_thousandth_marks_exactly() {
    let px = rust_decimal::Decimal::new(1_234, 8);
    let m = mark(&OHLCV {
        time: 1_760_000_000,
        open: px,
        high: px,
        low: px,
        close: px,
        volume: rust_decimal::Decimal::ONE,
        vwap: None,
        ..OHLCV::default()
    })
    .expect("a time");
    // round_dp(4): 0.0000
    assert_eq!(m.close.to_string(), "0.00001234");
    assert_eq!((m.open, m.high, m.low), (px, px, px));
}

// ── the store ────────────────────────────────────────────────────────────
//
// Two instants carry these: `AFTER_CLOSE` is past 2026-09-15's bell, so every
// bar below is complete and storable, and `MINUTE` is 09:31 of that same
// session, where today's bar is answerable and not.

/// Midnight UTC of the session [`MINUTE`] falls in.
const TODAY: i64 = MINUTE - MINUTE % DAY;

/// A vendor that records every WINDOW it was asked for and serves whatever rows
/// it currently holds inside one. The windows are the whole claim: a range the
/// device already holds must never appear among them.
struct Vendor {
    asked: Mutex<Vec<(i64, i64)>>,
    rows: Mutex<Vec<OHLCV>>,
}

impl Vendor {
    fn new(rows: Vec<OHLCV>) -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            rows: Mutex::new(rows),
        }
    }

    fn serve(&self, _timeframe: Timeframe, from: i64, to: i64) -> Result<Vec<OHLCV>, TradingError> {
        self.asked.lock().expect("the asked log").push((from, to));
        Ok(self
            .rows
            .lock()
            .expect("the rows")
            .iter()
            .copied()
            .filter(|bar| (from..to).contains(&bar.time))
            .collect())
    }

    fn asked(&self) -> Vec<(i64, i64)> {
        self.asked.lock().expect("the asked log").clone()
    }
}

/// `ask`, a unit, as the [`Get`] it is one of: a span from its `from`, a
/// bars tail with no `from` and a `limit`, else a read at now whose `to` rides
/// as the `to` word; its `session` and `adjustment` words its fields.
pub(crate) fn as_get(ask: &products::Unit) -> Get {
    let tail = ask.product == DataProduct::Bars && ask.from.is_none() && ask.limit.is_some();
    let mut words = ask.words.clone();
    if let (None, Some(to), false) = (ask.from, ask.to, tail) {
        words.insert("to".into(), to.to_string());
    }
    let session = words
        .remove("session")
        .and_then(|word| EquitySession::of_wire(&word));
    let adjustment = words
        .remove("adjustment")
        .and_then(|word| taji_brokerage::adjustment_of_word(&word));
    Get {
        class: Some(ask.class),
        timeframe: ask
            .words
            .get("timeframe")
            .and_then(|word| Timeframe::from_word(word)),
        adjustment,
        session,
        words,
        limit: ask.limit,
        from: ask.from,
        ..Get::new(
            ask.product,
            ask.asked.iter().cloned().collect(),
            ask.to
                .unwrap_or_else(|| taji_types::clock::now().as_second()),
        )
    }
}

/// `ask` as `get/bars` reads it, `named` pinned: one [`HistoryPlane::fetch`],
/// its part, else the refusal.
pub(crate) async fn wire_bars(
    plane: &dyn HistoryPlane,
    ask: &products::Unit,
    named: Option<ProviderId>,
) -> Result<Part, ReadError> {
    let mut asked = as_get(ask);
    asked
        .words
        .retain(|word, _| DataProduct::Bars.takes().contains(&word.as_str()));
    let policy = Policy {
        provider: named,
        refresh: ask.refresh,
        ..Policy::default()
    };
    sole_part(plane.fetch(&asked, &policy, &Paid::default()).await)
}

/// `ask` through [`Hub::fetch_cut`] as `get/<product>` reads it, `named`
/// pinned: its body, else the refusal.
pub(crate) async fn read_body(
    hub: &Hub,
    ask: &products::Unit,
    named: Option<ProviderId>,
) -> Result<Value, ReadError> {
    let policy = Policy {
        provider: named,
        refresh: ask.refresh,
        ..Policy::default()
    };
    let body = sole_body(hub.fetch_cut(&as_get(ask), &policy).await);
    // What the read wrote has landed: a read after it reuses it.
    hub.store.settled().expect("landed");
    body
}

/// `hub`'s clock held a second into `minute`, so the minute forms however
/// long the test runs (the exits' gap fill, read to now at a minute's :00,
/// missed that minute).
pub(crate) fn hold_in(hub: &Hub, minute: i64) {
    hub.clock_at(minute + 1);
}

/// A clock held at noon in New York on a Wednesday the market is open.
pub(crate) fn open_clock() -> Arc<stadium::clock::VirtualClock> {
    let noon = "2026-11-18T17:00:00Z".parse().expect("an instant");
    Arc::new(stadium::clock::VirtualClock::new(noon))
}

fn daily_ask(from: i64, to: i64) -> HistoryAsk {
    HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::Daily,
        from,
        to,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    }
}

/// `asks`' symbols over the first's span as [`Hub::fetch`] takes them, on its
/// basis and session, a symbology ask as its item.
fn bars_get(asks: &[HistoryAsk]) -> Get {
    let first = &asks[0];
    Get {
        timeframe: Some(first.timeframe),
        adjustment: Some(first.adjustment),
        session: Some(first.session),
        from: Some(first.from),
        ..Get::new(
            DataProduct::Bars,
            asks.iter().map(|ask| ask.item.clone()).collect(),
            first.to,
        )
    }
}

/// A read pinned to `provider`, else off the store alone.
fn pinned(provider: Option<ProviderId>) -> Policy {
    Policy {
        provider,
        store_only: provider.is_none(),
        ..Policy::default()
    }
}

/// `ask` read off `hub`, its one part or refusal.
fn read_one(hub: &Hub, ask: &HistoryAsk, provider: Option<ProviderId>) -> Result<Part, ReadError> {
    sole_part(
        hub.fetch_cut(&bars_get(std::slice::from_ref(ask)), &pinned(provider))
            .block(),
    )
}

/// A bars part's dataset id and stated basis.
fn stated(part: &Part) -> (Option<&str>, Option<&str>) {
    use taji_brokerage::read::meta;
    match part.rows.batch() {
        Some(batch) => (
            meta::of(batch, meta::DATASET_ID),
            meta::of(batch, meta::ADJUSTMENT),
        ),
        None => (None, None),
    }
}

fn serve_over(
    vendor: &Vendor,
    store: &Store,
    ask: &HistoryAsk,
    now: i64,
) -> Result<History, TradingError> {
    serve(
        ask,
        taji_alpaca::provider(),
        store,
        &Paid::default(),
        now,
        (None, None),
        false,
        &|timeframe, from, to| vendor.serve(timeframe, from, to),
    )
}

fn held_series(store: &Store) -> super::Provenance {
    store
        .find(
            SYMBOL,
            Interval::Daily,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
        .expect("a stored series")
}

/// The second ask buys the TAIL alone — the window the stored span does not
/// cover, plus the overlap that proves the vendor has not restated it — and
/// what it writes back is the union, under one id with no dates in it.
#[test]
fn history_fetches_only_the_uncovered_tail_and_writes_the_union() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );

    let first = serve_over(&vendor, &store, &daily_ask(D0, D0 + 10 * DAY), AFTER_CLOSE)
        .expect("the vendor answers");
    assert_eq!(first.rows.len(), 10, "{first:?}");
    assert_eq!(
        first.dataset_id.as_deref(),
        Some("bars:alpaca:AAPL:D:split-spinoff")
    );

    let whole = serve_over(&vendor, &store, &daily_ask(D0, D0 + 20 * DAY), AFTER_CLOSE)
        .expect("the vendor answers");
    assert_eq!(
        vendor.asked(),
        vec![(D0, D0 + 10 * DAY), (D0 + 3 * DAY, D0 + 20 * DAY)],
        "the covered head was bought twice",
    );
    assert_eq!(whole.rows.len(), 20, "{whole:?}");

    let held = held_series(&store);
    let span = held.request().expect("a provider series");
    assert_eq!((span.start, span.end), (D0, D0 + 20 * DAY));
    assert_eq!(held.rows, 20);
    assert_eq!(held.fetches().len(), 2);
}

/// Pre-market, a vendor that has not settled the last session answers
/// without it: the series is held only through the newest row it returned,
/// so the read after the settle buys that session.
#[test]
fn a_session_the_vendor_did_not_return_is_not_held() {
    let (_tmp, store) = store();
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let weekdays = [-7, -6, -5, -4, -1].map(|n| daily(tuesday + n * DAY, 10.0));
    let vendor = Vendor::new(weekdays.to_vec());
    let ask = daily_ask(tuesday - 7 * DAY, tuesday + DAY);
    let premarket = tuesday + DAY + 12 * 3_600; // Wednesday 08:00 ET

    let first = serve_over(&vendor, &store, &ask, premarket).expect("the vendor answers");
    assert_eq!(first.rows.len(), 5, "{first:?}");
    assert_eq!(
        held_series(&store).held().last().map(|span| span.1),
        Some(tuesday),
        "Tuesday is held though no row of it came"
    );

    vendor
        .rows
        .lock()
        .expect("the rows")
        .push(daily(tuesday, 11.0));
    let settled = serve_over(&vendor, &store, &ask, premarket + 3_600).expect("the vendor answers");
    assert_eq!(settled.rows.last().map(|bar| bar.time), Some(tuesday));
    assert_eq!(
        held_series(&store).held().last().map(|span| span.1),
        Some(tuesday + DAY)
    );
}

/// A session the vendor returned no row for is held once the next session
/// has opened: a symbol that printed nothing is not asked again on every read.
#[test]
fn a_session_with_no_row_is_held_once_the_next_opens() {
    let (_tmp, store) = store();
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let vendor = Vendor::new(
        [-7, -6, -5, -4, -1]
            .map(|n| daily(tuesday + n * DAY, 10.0))
            .to_vec(),
    );
    let ask = daily_ask(tuesday - 7 * DAY, tuesday + DAY);
    let opened = tuesday + DAY + 14 * 3_600; // Wednesday 10:00 ET
    for _ in 0..2 {
        serve_over(&vendor, &store, &ask, opened).expect("the vendor answers");
    }
    assert_eq!(vendor.asked().len(), 1, "{:?}", vendor.asked());
}

/// A metered provider's answer with no row for the last session is held as
/// before: an empty tail is never bought twice.
#[test]
fn a_metered_empty_tail_is_held() {
    let (_tmp, store) = store();
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let vendor = Vendor::new(
        [-7, -6, -5, -4, -1]
            .map(|n| daily(tuesday + n * DAY, 10.0))
            .to_vec(),
    );
    let ask = daily_ask(tuesday - 7 * DAY, tuesday + DAY);
    let premarket = tuesday + DAY + 12 * 3_600; // Wednesday 08:00 ET
    let paid = Paid {
        cost_usd: Decimal::ONE,
        ..Paid::default()
    };
    for _ in 0..2 {
        serve(
            &ask,
            taji_databento::provider(),
            &store,
            &paid,
            premarket,
            (None, None),
            false,
            &|timeframe, from, to| vendor.serve(timeframe, from, to),
        )
        .expect("the store answers");
    }
    assert_eq!(vendor.asked().len(), 1, "{:?}", vendor.asked());
}

/// A market with no calendar holds a day it returned no row for once that
/// day is over: a forex weekend is not asked again on every read.
#[test]
fn a_day_with_no_row_and_no_calendar_is_held() {
    let (_tmp, store) = store();
    let friday = 1_789_084_800; // 2026-09-11 00:00Z
    let vendor = Vendor::new((-4..=0).map(|n| daily(friday + n * DAY, 1.1)).collect());
    let ask = HistoryAsk {
        item: Subject::of_row(InstrumentClass::Forex, "EUR/USD").expect("a pair"),
        ..daily_ask(friday - 4 * DAY, friday + 2 * DAY)
    };
    let sunday = friday + 2 * DAY + 12 * 3_600; // Sunday 12:00Z
    for _ in 0..2 {
        serve_over(&vendor, &store, &ask, sunday).expect("the vendor answers");
    }
    assert_eq!(vendor.asked().len(), 1, "{:?}", vendor.asked());
}

/// An empty answer over a span starting mid-day holds no session: the steps
/// start at a midnight, where a daily bar is stamped.
#[test]
fn an_empty_answer_from_mid_day_holds_no_session() {
    let (_tmp, store) = store();
    let ask = daily_ask(D0 + 4 * DAY + 13 * 3_600, D0 + 7 * DAY); // Saturday 13:00Z to Tuesday
    let premarket = D0 + 7 * DAY + 13 * 3_600; // Tuesday 08:00 ET
    serve_over(&Vendor::new(Vec::new()), &store, &ask, premarket).expect("no bars is an answer");
    assert_eq!(
        held_series(&store).held().last().map(|span| span.1),
        Some(D0 + 6 * DAY),
        "Monday is held with no row"
    );
}

/// A serve answers from the bars it fetched while the store's writer is
/// still busy, and the next read sees them written.
#[test]
fn a_serve_answers_before_its_write_lands() {
    use std::sync::mpsc;
    let (_tmp, store) = store();
    let vendor = Vendor::new((0..10).map(|i| daily(D0 + i * DAY, 10.0)).collect());
    let (release, busy) = mpsc::channel::<()>();
    let busy = Mutex::new(Some(busy));
    let (entered, inside) = mpsc::channel::<()>();
    let inside = Mutex::new(inside);
    let fetch = |timeframe, from, to| {
        if let Some(busy) = busy.lock().expect("the blocker").take() {
            let entered = entered.clone();
            super::store::db::write(
                &store.root,
                super::store::db::Applying::default(),
                move |_| {
                    let _ = entered.send(());
                    let _ = busy.recv();
                    Ok(())
                },
                |_, ()| Ok(()),
                |_| {},
            )
            .expect("queued");
            inside
                .lock()
                .expect("the gate")
                .recv()
                .expect("the writer busy");
        }
        vendor.serve(timeframe, from, to)
    };
    let (served, answered) = mpsc::channel::<()>();
    let releaser = std::thread::spawn(move || {
        let early = answered.recv_timeout(fake::HANG).is_ok();
        let _ = release.send(());
        early
    });
    let answer = serve_behind(
        &daily_ask(D0, D0 + 10 * DAY),
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &fetch,
    )
    .expect("the vendor answers");
    let _ = served.send(());
    assert!(
        releaser.join().expect("the releaser"),
        "the serve waited on the writer"
    );
    assert_eq!(answer.rows.len(), 10, "{answer:?}");
    store.settled().expect("landed");
    assert_eq!(held_series(&store).rows, 10);
}

/// A second read of a range whose write is still queued never waits for it:
/// it asks the vendor again and answers off that fetch.
#[test]
fn a_second_read_of_a_range_whose_write_is_queued_fetches_again() {
    use std::sync::mpsc;
    let (_tmp, store) = store();
    let vendor = Vendor::new((0..10).map(|i| daily(D0 + i * DAY, 10.0)).collect());
    let ask = daily_ask(D0, D0 + 10 * DAY);
    let release = super::fake::hold_writer(&store);
    let read = || {
        serve_behind(
            &ask,
            taji_alpaca::provider(),
            &store,
            &Paid::default(),
            AFTER_CLOSE,
            (None, None),
            false,
            &|timeframe, from, to| vendor.serve(timeframe, from, to),
        )
    };
    let first = read().expect("answered before the write lands");
    assert_eq!(first.rows.len(), 10);
    assert_eq!(vendor.asked().len(), 1);
    std::thread::scope(|scope| {
        let (done, ended) = mpsc::channel();
        let read = &read;
        scope.spawn(move || {
            let _ = done.send(read());
        });
        let second = ended.recv_timeout(fake::HANG);
        release.send(()).expect("the writer waits");
        let second = second
            .expect("the second read waited on the writer")
            .expect("answered");
        assert_eq!(second.source, "alpaca");
        assert_eq!(second.rows.len(), 10);
    });
    assert_eq!(vendor.asked().len(), 2, "fetched again");
    store.settled().expect("landed");
    assert_eq!(held_series(&store).rows, 10);
}

/// A bars read never waits on the store's writer: it answers what the store
/// holds while another write is still held open.
#[test]
fn a_read_answers_while_a_write_is_held() {
    use std::sync::mpsc;
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let release = super::fake::hold_writer(&store);
    let (done, answered) = mpsc::channel();
    let reading = std::thread::spawn(move || {
        let _ = done.send(read_one(&hub, &daily_ask(D0, D0 + 10 * DAY), None));
    });
    let read = answered
        .recv_timeout(fake::HANG)
        .expect("the read waited on the writer");
    release.send(()).expect("the writer waits");
    reading.join().expect("the reader");
    let part = read.expect("the store answers");
    assert_eq!(part.count, 10, "{part:?}");
}

/// A serve looks its series up in the catalog once: a held span's answer
/// once, a tail's fetch once before the vendor is asked, its merge re-reading
/// the series under the merge lock.
#[test]
fn a_serve_looks_its_series_up_once() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(&vendor, &store, &daily_ask(D0, D0 + 10 * DAY), AFTER_CLOSE).expect("the seed");
    let finds = |ask: HistoryAsk| {
        let asked = vendor.asked().len();
        let before = store::FINDS.with(std::cell::Cell::get);
        serve(
            &ask,
            taji_alpaca::provider(),
            &store,
            &Paid::default(),
            AFTER_CLOSE,
            (None, None),
            false,
            &|timeframe, from, to| {
                assert_eq!(
                    store::FINDS.with(std::cell::Cell::get) - before,
                    1,
                    "lookups before the vendor"
                );
                vendor.serve(timeframe, from, to)
            },
        )
        .expect("answered");
        (
            store::FINDS.with(std::cell::Cell::get) - before,
            vendor.asked().len() - asked,
        )
    };
    assert_eq!(finds(daily_ask(D0, D0 + 10 * DAY)), (1, 0), "a held span");
    assert_eq!(finds(daily_ask(D0, D0 + 20 * DAY)).1, 1, "a tail");
}

/// A derived vwap past the store's places (Databento's fold of prints 1.25 x3
/// and 1.30 x4) is served fresh as the store holds it.
#[test]
fn a_fresh_vwap_is_the_held_one() {
    let (_tmp, store) = store();
    let vwap =
        rust_decimal::Decimal::from_str_exact("8.95").unwrap() / rust_decimal::Decimal::from(7);
    let vendor = Vendor::new(vec![OHLCV {
        vwap: Some(vwap),
        ..daily(D0, 1.3)
    }]);
    let ask = daily_ask(D0, D0 + DAY);
    let fresh = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the vendor answers");
    let held = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the store answers");
    assert_eq!(held.source, "cache");
    assert_eq!(
        fresh.rows[0].vwap,
        Some(rust_decimal::Decimal::new(1_278_571_429, 9))
    );
    assert_eq!(fresh.rows, held.rows);
}

/// A vendor's no bars over the ask is recorded: the span is held with zero
/// rows and the next ask is the cache's, asking nothing. A vendor's refusal
/// records nothing.
#[test]
fn no_bars_is_recorded_and_a_refusal_is_not() {
    let (_tmp, store) = store();
    let ask = daily_ask(D0, D0 + 10 * DAY);
    let refused = serve(
        &ask,
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|_, _, _| Err(TradingError::Vendor("provider: 503".into())),
    );
    assert!(refused.is_err(), "{refused:?}");
    let find = || {
        store.find(
            SYMBOL,
            Interval::Daily,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
    };
    assert!(find().is_none(), "a refusal stored {:?}", find());

    let vendor = Vendor::new(Vec::new());
    let none = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("no bars is an answer");
    assert!(none.rows.is_empty(), "{none:?}");
    let held = held_series(&store);
    assert_eq!(held.rows, 0);
    assert!(store::covered(&held, D0, D0 + 10 * DAY), "{held:?}");
    let cached = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the cache answers");
    assert_eq!((cached.source.as_str(), cached.rows.len()), ("cache", 0));
    assert_eq!(vendor.asked().len(), 1);
}

fn minute_ask(from: i64, to: i64) -> HistoryAsk {
    HistoryAsk {
        timeframe: Timeframe::OneMinute,
        ..daily_ask(from, to)
    }
}

/// The 1m series' held spans.
fn held_minutes(store: &Store) -> Vec<(i64, i64)> {
    store
        .find(
            SYMBOL,
            Interval::OneMinute,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
        .expect("a stored series")
        .held()
        .to_vec()
}

/// An empty 1m answer over trading sessions is held at once: a vendor's
/// answer is complete, a contract not yet trading.
#[test]
fn an_empty_minute_answer_is_held_at_once() {
    let (_tmp, store) = store();
    let (tue, sat) = (TODAY - 7 * DAY, TODAY - 3 * DAY);
    let vendor = Vendor::new(Vec::new());
    let ask = minute_ask(tue, sat);
    serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the vendor answers");
    assert_eq!(held_minutes(&store), vec![(tue, sat)]);
    serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the cache answers");
    assert_eq!(vendor.asked().len(), 1, "{:?}", vendor.asked());
}

/// Two callers that each wait, inside their vendor call, until both are in
/// one: `true` once both met, `false` after 5 s alone.
#[derive(Clone, Default)]
struct Meeting(Arc<(Mutex<u32>, std::sync::Condvar)>);

impl Meeting {
    fn arrive(&self) -> bool {
        let (count, met) = &*self.0;
        let mut count = count.lock().expect("the meeting");
        *count += 1;
        met.notify_all();
        let (count, _) = met
            .wait_timeout_while(count, Duration::from_secs(5), |count| *count < 2)
            .expect("the meeting");
        *count >= 2
    }
}

/// A bars client that waits at the [`Meeting`] before it answers.
struct Meets(Meeting);

impl HistoricalData for Meets {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        let met = self.0.arrive();
        Box::pin(async move {
            if met {
                Ok(vec![daily(start, 1.5)])
            } else {
                Err(BrokerageError::Provider("fetched alone".into()))
            }
        })
    }
}

/// Two series' vendor calls run at once: a fetch on one series holds only
/// its claim.
#[test]
fn asks_on_two_series_fetch_concurrently() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(Meets(Meeting::default())));
    let asks: Vec<_> = ["AAPL", "MSFT"]
        .into_iter()
        .map(|symbol| {
            let hub = hub.clone();
            std::thread::spawn(move || {
                let ask = HistoryAsk {
                    item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
                    ..daily_ask(D0, D0 + 10 * DAY)
                };
                read_one(&hub, &ask, Some(taji_alpaca::provider()))
            })
        })
        .collect();
    for ask in asks {
        let answer = ask.join().expect("the ask's thread");
        assert!(answer.is_ok(), "{answer:?}");
    }
}

/// Two overlapping asks on one series at once: the second fetches after the
/// first, re-reading what it wrote, so the store holds the union.
#[test]
fn the_same_series_merges_without_losing_bars() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    std::thread::scope(|scope| {
        for (from, to) in [(D0, D0 + 10 * DAY), (D0 + 5 * DAY, D0 + 20 * DAY)] {
            let (store, vendor) = (&store, &vendor);
            scope.spawn(move || {
                serve(
                    &daily_ask(from, to),
                    taji_alpaca::provider(),
                    store,
                    &Paid::default(),
                    AFTER_CLOSE,
                    (None, None),
                    false,
                    &|timeframe, from, to| vendor.serve(timeframe, from, to),
                )
                .expect("the vendor answers")
            });
        }
    });

    let held = held_series(&store);
    let span = held.request().expect("a provider series");
    assert_eq!((span.start, span.end), (D0, D0 + 20 * DAY));
    assert_eq!(held.rows, 20, "one ask's merge dropped the other's bars");
}

/// Two asks on one series whose pieces only touch are at the vendor at once,
/// a scroll-back's adjacent chunks among them.
#[test]
fn two_asks_of_one_series_fetch_their_pieces_at_once() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(
        &vendor,
        &store,
        &daily_ask(D0 + 15 * DAY, D0 + 20 * DAY),
        AFTER_CLOSE,
    )
    .expect("the vendor answers");
    let meeting = Meeting::default();
    std::thread::scope(|scope| {
        let asks: Vec<_> = [
            (D0 + 5 * DAY, D0 + 10 * DAY),
            (D0 + 10 * DAY, D0 + 15 * DAY),
        ]
        .into_iter()
        .map(|(from, to)| {
            let (store, vendor, meeting) = (&store, &vendor, &meeting);
            scope.spawn(move || {
                serve(
                    &daily_ask(from, to),
                    taji_alpaca::provider(),
                    store,
                    &Paid::default(),
                    AFTER_CLOSE,
                    (None, None),
                    false,
                    &|timeframe, from, to| {
                        if meeting.arrive() {
                            vendor.serve(timeframe, from, to)
                        } else {
                            Err(TradingError::Vendor("fetched alone".into()))
                        }
                    },
                )
            })
        })
        .collect();
        for ask in asks {
            let answer = ask.join().expect("the ask's thread");
            assert!(answer.is_ok(), "{answer:?}");
        }
    });
    // The newer piece reaches its week's overlap past the stored span's start.
    assert_eq!(held_series(&store).held(), [(D0 + 5 * DAY, D0 + 22 * DAY)]);
}

/// A serve dropped while its vendor call hangs gives up its claim: the same
/// ask after it is fetched and answered.
#[tokio::test]
async fn a_dropped_serve_frees_its_pieces() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..10)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    let (ask, paid) = (daily_ask(D0, D0 + 10 * DAY), Paid::default());
    let hung = tokio::time::timeout(
        Duration::from_millis(100),
        super::serve(
            &ask,
            taji_alpaca::provider(),
            &store,
            &paid,
            AFTER_CLOSE,
            (None, None),
            false,
            |_, _, _| std::future::pending(),
        ),
    )
    .await;
    assert!(hung.is_err(), "{hung:?}");
    let answer = tokio::time::timeout(
        fake::HANG,
        super::serve(
            &ask,
            taji_alpaca::provider(),
            &store,
            &paid,
            AFTER_CLOSE,
            (None, None),
            false,
            |timeframe, from, to| std::future::ready(vendor.serve(timeframe, from, to)),
        ),
    )
    .await
    .expect("the claim was given up")
    .expect("the vendor answers");
    assert_eq!(answer.rows.len(), 10, "{answer:?}");
}

/// Two disjoint asks on an empty series at once: each buys its own window, so
/// `held` is two intervals and the gap between them is a miss the vendor
/// fills, never an empty covered span.
#[test]
fn two_disjoint_asks_on_one_series_leave_no_hole() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    std::thread::scope(|scope| {
        for (from, to) in [(D0, D0 + 5 * DAY), (D0 + 10 * DAY, D0 + 15 * DAY)] {
            let (store, vendor) = (&store, &vendor);
            scope.spawn(move || {
                serve(
                    &daily_ask(from, to),
                    taji_alpaca::provider(),
                    store,
                    &Paid::default(),
                    AFTER_CLOSE,
                    (None, None),
                    false,
                    &|timeframe, from, to| vendor.serve(timeframe, from, to),
                )
                .expect("the vendor answers")
            });
        }
    });

    assert_eq!(
        held_series(&store).held(),
        [(D0, D0 + 5 * DAY), (D0 + 10 * DAY, D0 + 15 * DAY)]
    );
    let gap = serve_over(
        &vendor,
        &store,
        &daily_ask(D0 + 6 * DAY, D0 + 9 * DAY),
        AFTER_CLOSE,
    )
    .expect("the vendor answers");
    assert_eq!(gap.rows.len(), 3, "{gap:?}");
    assert_eq!(
        vendor.asked().last(),
        Some(&(D0 + 6 * DAY, D0 + 9 * DAY)),
        "the gap alone was asked"
    );
}

/// Two asks on one series at once beside a queued write: the second waits
/// for the first's serve, misses its queued write and fetches again; both
/// answer the bars.
#[test]
fn two_concurrent_asks_beside_a_queued_write_fetch_twice() {
    let (_tmp, store) = store();
    let release = super::fake::hold_writer(&store);
    let vendor = Vendor::new(
        (0..10)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    let start = std::sync::Barrier::new(2);
    let answers: Vec<History> = std::thread::scope(|scope| {
        let asks: Vec<_> = (0..2)
            .map(|_| {
                let (store, vendor, start) = (&store, &vendor, &start);
                scope.spawn(move || {
                    start.wait();
                    serve_behind(
                        &daily_ask(D0, D0 + 10 * DAY),
                        taji_alpaca::provider(),
                        store,
                        &Paid::default(),
                        AFTER_CLOSE,
                        (None, None),
                        false,
                        &|timeframe, from, to| {
                            // Long enough for the other ask to enter `serve`.
                            std::thread::sleep(Duration::from_millis(300));
                            vendor.serve(timeframe, from, to)
                        },
                    )
                    .expect("an answer")
                })
            })
            .collect();
        asks.into_iter()
            .map(|ask| ask.join().expect("the ask's thread"))
            .collect()
    });
    drop(release);
    assert_eq!(vendor.asked().len(), 2, "{:?}", vendor.asked());
    for answer in answers {
        assert_eq!(answer.rows.len(), 10, "{answer:?}");
    }
}

/// Two overlapping asks on one series at once beside a queued write: the
/// later waits for the earlier's serve, misses its queued write and asks its
/// whole span.
#[test]
fn two_overlapping_asks_beside_a_queued_write_ask_their_whole_spans() {
    let (_tmp, store) = store();
    let release = super::fake::hold_writer(&store);
    let vendor = Vendor::new(
        (0..15)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    let (fetching, first_fetching) = std::sync::mpsc::channel::<()>();
    let answers: Vec<History> = std::thread::scope(|scope| {
        let asks: Vec<_> = [
            (None, D0, D0 + 10 * DAY),
            (Some(first_fetching), D0 + 5 * DAY, D0 + 15 * DAY),
        ]
        .into_iter()
        .map(|(after, from, to)| {
            let (store, vendor, fetching) = (&store, &vendor, fetching.clone());
            scope.spawn(move || {
                // The second ask enters `serve` once the first is fetching.
                if let Some(first) = after {
                    first.recv().expect("the first fetches");
                }
                serve_behind(
                    &daily_ask(from, to),
                    taji_alpaca::provider(),
                    store,
                    &Paid::default(),
                    AFTER_CLOSE,
                    (None, None),
                    false,
                    &|timeframe, from, to| {
                        let _ = fetching.send(());
                        std::thread::sleep(Duration::from_millis(300));
                        vendor.serve(timeframe, from, to)
                    },
                )
                .expect("an answer")
            })
        })
        .collect();
        asks.into_iter()
            .map(|ask| ask.join().expect("the ask's thread"))
            .collect()
    });
    drop(release);
    assert_eq!(
        vendor.asked(),
        [(D0, D0 + 10 * DAY), (D0 + 5 * DAY, D0 + 15 * DAY)]
    );
    for answer in answers {
        assert_eq!(answer.rows.len(), 10, "{answer:?}");
    }
}

/// The first piece is rate limited while the store holds bars inside the
/// ask: those answer, with when the rest may be asked.
#[test]
fn a_refused_first_piece_answers_the_stored_part_with_rest_after() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(
        &vendor,
        &store,
        &daily_ask(D0 + 8 * DAY, D0 + 12 * DAY),
        AFTER_CLOSE,
    )
    .expect("the seed");

    let answer = serve(
        &daily_ask(D0, D0 + 20 * DAY),
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|_, _, _| {
            Err(TradingError::RateLimited {
                retry_after_ms: 30_000,
            })
        },
    )
    .expect("the stored part answers");

    assert_eq!(
        answer.rows.iter().map(|bar| bar.time).collect::<Vec<_>>(),
        (8..12).map(|i| D0 + i * DAY).collect::<Vec<_>>()
    );
    assert_eq!(answer.rest_after, Some(AFTER_CLOSE + 30));
}

/// A piece whose pages were refused part way stores the pages that landed,
/// claims only what they cover, and answers them with `rest_after`.
#[test]
fn a_refused_page_keeps_the_pages_before_it() {
    let (_tmp, store) = store();
    let answer = serve(
        &daily_ask(D0, D0 + 10 * DAY),
        taji_ibkr::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|_, _, _| {
            Err(TradingError::RateLimitedPart {
                retry_after_ms: 2_000,
                bars: (6..10).map(|i| daily(D0 + i * DAY, 1.0)).collect(),
                from: D0 + 6 * DAY,
            })
        },
    )
    .expect("the landed pages answer");

    assert_eq!(answer.rows.len(), 4, "{answer:?}");
    assert_eq!(answer.rest_after, Some(AFTER_CLOSE + 2));
    let held = store
        .find(
            "AAPL",
            Interval::Daily,
            Adjustment::SplitSpinoff,
            Some(taji_ibkr::provider()),
            EquitySession::Regular,
        )
        .expect("a stored series");
    let span = held.request().expect("a provider series");
    assert_eq!((span.start, span.end), (D0 + 6 * DAY, D0 + 10 * DAY));
}

/// A head piece lands and the tail is rate limited: the answer is what is
/// stored, the head included, with when the rest may be asked.
#[test]
fn a_rate_limited_piece_answers_the_stored_part_and_rest_after() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..40)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(
        &vendor,
        &store,
        &daily_ask(D0 + 8 * DAY, D0 + 24 * DAY),
        AFTER_CLOSE,
    )
    .expect("the seed");

    let calls = Mutex::new(0);
    let answer = serve(
        &daily_ask(D0, D0 + 40 * DAY),
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|timeframe, from, to| {
            let mut calls = calls.lock().expect("the calls");
            *calls += 1;
            if *calls == 1 {
                vendor.serve(timeframe, from, to)
            } else {
                Err(TradingError::RateLimited {
                    retry_after_ms: 30_000,
                })
            }
        },
    )
    .expect("the stored part answers");

    assert_eq!(
        answer.rows.first().map(|bar| bar.time),
        Some(D0),
        "the head landed"
    );
    assert_eq!(answer.rows.len(), 24, "{answer:?}");
    assert_eq!(answer.rest_after, Some(AFTER_CLOSE + 30));
    let held = held_series(&store);
    let span = held.request().expect("a provider series");
    assert_eq!((span.start, span.end), (D0, D0 + 24 * DAY));
}

/// An MNQZ26 seed at 2026-09-30 16:18 ET: a head piece reaches a day of
/// overlap past the stored start, which ran past `now`; no piece may ask the
/// vendor for a future instant (TradeStation 400s it).
#[test]
fn no_piece_asks_past_now() {
    let (_tmp, store) = store();
    let (start, end, now) = (1_790_740_800, 1_790_798_497, 1_790_799_516);
    let key = super::store::Series {
        symbol: "MNQZ26".into(),
        class: InstrumentClass::Future,
        interval: Interval::OneMinute,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_tradestation::provider(),
        session: EquitySession::Regular,
    };
    let held = daily(start, 25_000.0);
    store
        .seed(
            &key,
            &[held],
            (start, end),
            false,
            Fetch {
                at_utc: end,
                from: start,
                to: end,
                rows: 1,
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the held series");
    let vendor = Vendor::new(vec![held]);
    let ask = HistoryAsk {
        item: it("future:MNQZ26"),
        timeframe: Timeframe::OneMinute,
        from: 1_790_719_200,
        to: now,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    };
    serve(
        &ask,
        taji_tradestation::provider(),
        &store,
        &Paid::default(),
        now,
        (None, None),
        false,
        &|timeframe, from, to| vendor.serve(timeframe, from, to),
    )
    .expect("the vendor answers");
    let asked = vendor.asked();
    assert!(
        asked.iter().all(|&(_, to)| to <= now),
        "a piece asked past now: {asked:?}"
    );
}

/// An option or crypto bar states no basis — Alpaca's URL for either sends no
/// `adjustment` — so neither the vendor's answer nor the store's names one.
#[test]
fn option_and_crypto_bars_state_no_basis_fresh_or_stored() {
    let open = D0 + 14 * 3_600 + 1_800;
    for (symbol, class) in [
        ("SPY260925C00660000", InstrumentClass::Option),
        ("BTC/USD", InstrumentClass::Crypto),
    ] {
        let (_tmp, store) = store();
        let vendor = Vendor::new((0..60).map(|i| daily(open + i * 60, 1.0)).collect());
        let ask = HistoryAsk {
            item: Subject::of_row(class, symbol).unwrap(),
            timeframe: Timeframe::OneMinute,
            from: open,
            to: open + 3_600,
            adjustment: Adjustment::SplitSpinoff,
            session: EquitySession::Regular,
            limit: None,
        };
        let bought = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the vendor answers");
        assert_eq!((bought.source.as_str(), bought.rows.len()), ("alpaca", 60));
        assert_eq!(bought.adjustment, None, "{symbol}");
        let held = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the store answers");
        assert_eq!((held.source.as_str(), held.rows.len()), ("cache", 60));
        assert_eq!(held.adjustment, None, "{symbol}");
        assert_eq!(vendor.asked().len(), 1, "{symbol}");
    }
}

/// A vendor tape wider than the session is cut before it is stored: SIP's
/// pre-market minutes never enter a regular fetch. An extended read over
/// that regular-only coverage holds its regular minutes and asks the
/// pre-market and the regular window's first hour (`settle`, the split
/// check), upserted by `t` into the one series.
#[test]
fn an_extended_read_over_regular_coverage_asks_the_premarket_and_a_settle() {
    let premarket = MINUTE - 31 * 60;
    let vendor = Vendor::new((0..60).map(|i| daily(premarket + i * 60, 1.0)).collect());
    let ask = |session| HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::OneMinute,
        from: premarket,
        to: premarket + 3_600,
        adjustment: Adjustment::SplitSpinoff,
        session,
        limit: None,
    };
    let (_tmp, store) = store();
    let rth = serve_over(&vendor, &store, &ask(EquitySession::Regular), AFTER_CLOSE)
        .expect("the vendor answers");
    assert_eq!(
        rth.dataset_id.as_deref(),
        Some("bars:alpaca:AAPL:1m:split-spinoff")
    );
    assert_eq!(rth.rows.len(), 30);
    assert_eq!(rth.rows[0].time, MINUTE - 60);
    let find = |session| {
        store
            .find(
                SYMBOL,
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                Some(taji_alpaca::provider()),
                session,
            )
            .expect("the series")
    };
    assert_eq!(find(EquitySession::Regular).rows, 30);
    assert_eq!(
        find(EquitySession::Extended).held(),
        &[(MINUTE - 60, premarket + 3_600)],
        "regular coverage holds its minutes of the extended view"
    );

    let wide = serve_over(&vendor, &store, &ask(EquitySession::Extended), AFTER_CLOSE)
        .expect("the vendor answers");
    assert_eq!(wide.dataset_id, rth.dataset_id, "one series");
    assert_eq!(wide.rows.len(), 60);
    assert_eq!(vendor.asked()[1..], [(premarket, MINUTE - 60 + 3_600)]);
    let held = find(EquitySession::Extended);
    assert_eq!(
        (held.id.as_str(), held.rows),
        ("bars:alpaca:AAPL:1m:split-spinoff", 60)
    );
    assert_eq!(held.held(), &[(premarket, MINUTE - 60 + 3_600)]);
    let again = serve_over(&vendor, &store, &ask(EquitySession::Regular), AFTER_CLOSE)
        .expect("the store answers");
    assert_eq!(vendor.asked().len(), 2, "the store answered");
    assert_eq!(
        again.rows.iter().map(|bar| bar.time).collect::<Vec<_>>(),
        rth.rows.iter().map(|bar| bar.time).collect::<Vec<_>>(),
        "a regular read keeps the regular minutes alone"
    );
}

/// One 1m series serves every session its spans cover: a regular read over
/// extended-held minutes is the store's, the session's minutes alone, and no
/// vendor call.
#[test]
fn a_regular_read_is_served_from_extended_minutes() {
    let premarket = MINUTE - 31 * 60;
    let vendor = Vendor::new((0..60).map(|i| daily(premarket + i * 60, 1.0)).collect());
    let ask = |session| HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::OneMinute,
        from: premarket,
        to: premarket + 3_600,
        adjustment: Adjustment::SplitSpinoff,
        session,
        limit: None,
    };
    let (_tmp, store) = store();
    let wide = serve_over(&vendor, &store, &ask(EquitySession::Extended), AFTER_CLOSE)
        .expect("the vendor answers");
    assert_eq!(wide.rows.len(), 60);
    let rth = serve_over(&vendor, &store, &ask(EquitySession::Regular), AFTER_CLOSE)
        .expect("the store answers");
    assert_eq!(vendor.asked().len(), 1, "no vendor call");
    assert_eq!((rth.source.as_str(), rth.rows.len()), ("cache", 30));
    assert_eq!(rth.rows[0].time, MINUTE - 60);
    assert_eq!(rth.dataset_id, wide.dataset_id);
}

/// A pair trades fractions of a coin: a bar's volume below one survives the
/// vendor's answer and the store's round trip alike.
#[test]
fn a_fractional_volume_survives_fresh_and_stored() {
    let open = D0 + 14 * 3_600 + 1_800;
    let (_tmp, store) = store();
    let bars = (0..3)
        .map(|i| OHLCV {
            volume: d(0.000_057),
            ..daily(open + i * 60, 1.0)
        })
        .collect();
    let vendor = Vendor::new(bars);
    let ask = HistoryAsk {
        item: it("crypto:BTC/USD"),
        timeframe: Timeframe::OneMinute,
        from: open,
        to: open + 180,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    };
    let bought = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the vendor answers");
    assert_eq!(bought.rows[0].volume, d(0.000_057), "fresh");
    let held = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("the store answers");
    assert_eq!(held.source, "cache");
    assert_eq!(held.rows[0].volume, d(0.000_057), "stored");
}

/// One fetch per name per boot: an ask the next day buys ONE piece, and it
/// starts at the overlap behind the stored end rather than at the ask's own
/// from.
#[test]
fn boot_two_asks_one_session_per_name() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );

    serve_over(&vendor, &store, &daily_ask(D0, D0 + 10 * DAY), AFTER_CLOSE).expect("boot 1");
    serve_over(
        &vendor,
        &store,
        &daily_ask(D0, D0 + 11 * DAY),
        AFTER_CLOSE + DAY,
    )
    .expect("boot 2");

    let asked = vendor.asked();
    assert_eq!(asked.len(), 2, "boot 2 asked more than once: {asked:?}");
    assert_eq!(
        asked[1],
        (D0 + 10 * DAY - 7 * DAY, D0 + 11 * DAY),
        "the second piece starts at the overlap behind the stored end",
    );
}

/// The overlap is the restatement check: a vendor that halves the closes it
/// already served has split the symbol, so the ask's window alone is
/// refetched and REPLACES the series: the held rows outside it go, and the
/// stored series is the SECOND answer, never a splice of the two.
#[test]
fn a_restated_overlap_refetches_only_the_ask_window() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(&vendor, &store, &daily_ask(D0, D0 + 15 * DAY), AFTER_CLOSE).expect("the first ask");

    for bar in vendor.rows.lock().expect("the rows").iter_mut() {
        *bar = daily(bar.time, taji_types::px::to_f64(bar.close) / 2.0);
    }
    let window = (D0 + 10 * DAY, D0 + 20 * DAY);
    let after = serve_over(&vendor, &store, &daily_ask(window.0, window.1), AFTER_CLOSE)
        .expect("the second ask");

    let asked = vendor.asked();
    assert_eq!(
        &asked[1..],
        &[(D0 + 8 * DAY, window.1), window],
        "the restated overlap did not refetch the ask's window alone: {asked:?}",
    );
    assert_eq!(after.rows.len(), 10, "{after:?}");
    let held = held_series(&store);
    assert_eq!(held.held(), [window], "held is the ask's window");
    let stored = store
        .read(&held, Timeframe::Daily, D0, D0 + 20 * DAY)
        .expect("the stored rows");
    assert_eq!(
        stored,
        (10..20)
            .map(|i| daily(D0 + i * DAY, (10.0 + i as f64) / 2.0))
            .collect::<Vec<_>>(),
        "the store kept rows from before the restatement",
    );
}

/// One overlap row the vendor has since settled is not a split: its copy
/// replaces the held row and nothing past the tail piece is asked.
#[test]
fn a_settling_overlap_row_is_replaced_without_a_refetch() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(&vendor, &store, &daily_ask(D0, D0 + 10 * DAY), AFTER_CLOSE).expect("the first ask");

    let settled = daily(D0 + 9 * DAY, 19.5);
    for bar in vendor.rows.lock().expect("the rows").iter_mut() {
        if bar.time == settled.time {
            *bar = settled;
        }
    }
    let after = serve_over(&vendor, &store, &daily_ask(D0, D0 + 20 * DAY), AFTER_CLOSE)
        .expect("the second ask");

    let asked = vendor.asked();
    assert_eq!(
        &asked[1..],
        &[(D0 + 3 * DAY, D0 + 20 * DAY)],
        "one settled row forced a refetch: {asked:?}",
    );
    assert_eq!(after.rows.len(), 20, "{after:?}");
    let stored = store
        .read(&held_series(&store), Timeframe::Daily, D0, D0 + 20 * DAY)
        .expect("the stored rows");
    assert_eq!(
        stored.iter().find(|bar| bar.time == settled.time),
        Some(&settled),
        "the held row was not replaced by the vendor's copy",
    );
}

/// Four of the seven overlap rows differing is more than half: a restatement,
/// the ask's window refetched.
#[test]
fn a_half_restated_overlap_still_refetches() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    serve_over(&vendor, &store, &daily_ask(D0, D0 + 10 * DAY), AFTER_CLOSE).expect("the first ask");

    for bar in vendor.rows.lock().expect("the rows").iter_mut() {
        if (D0 + 3 * DAY..D0 + 7 * DAY).contains(&bar.time) {
            *bar = daily(bar.time, taji_types::px::to_f64(bar.close) / 2.0);
        }
    }
    serve_over(&vendor, &store, &daily_ask(D0, D0 + 20 * DAY), AFTER_CLOSE)
        .expect("the second ask");

    let asked = vendor.asked();
    assert!(
        asked[1..].contains(&(D0, D0 + 20 * DAY)),
        "four of seven restated rows did not refetch the ask's window: {asked:?}",
    );
}

/// A METERED provider's restated overlap is not refetched on the spot: the
/// held rows go (their ledger stays) and the ask is `fetch_first` naming its
/// window, which the next `fetch` prices and buys as uncovered.
#[test]
fn a_metered_restatement_is_fetch_first_rather_than_a_refetch() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(
        (0..20)
            .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
            .collect(),
    );
    let on_databento = |ask: &HistoryAsk, paid: &Paid| {
        serve(
            ask,
            taji_databento::provider(),
            &store,
            paid,
            AFTER_CLOSE,
            (None, None),
            false,
            &|timeframe, from, to| vendor.serve(timeframe, from, to),
        )
    };
    let paid = Paid {
        cost_usd: Decimal::ONE,
        ..Paid::default()
    };
    on_databento(&daily_ask(D0, D0 + 10 * DAY), &paid).expect("the first buy");
    for bar in vendor.rows.lock().expect("the rows").iter_mut() {
        *bar = daily(bar.time, taji_types::px::to_f64(bar.close) / 2.0);
    }

    let refused = on_databento(&daily_ask(D0, D0 + 20 * DAY), &paid);
    assert!(
        matches!(
            refused,
            Err(TradingError::FetchFirst {
                provider: p,
                from: D0,
                to,
            }) if p == taji_databento::provider() && to == D0 + 20 * DAY
        ),
        "{refused:?}"
    );
    assert_eq!(vendor.asked().len(), 2, "no refetch");
    assert_eq!(
        store.spend(),
        Decimal::new(20, 1),
        "what was paid stays paid"
    );

    let bought = on_databento(&daily_ask(D0, D0 + 20 * DAY), &paid).expect("the window's buy");
    assert_eq!(vendor.asked()[2], (D0, D0 + 20 * DAY));
    assert_eq!(bought.rows.len(), 20);
    assert_eq!(bought.rows[0].close, d(5.0), "the restated story alone");
}

/// A session still running is ANSWERED and never committed: the bar for a day
/// whose bell has not rung is half a bar, and a run that read it back off the
/// store would be reading a partial as final.
#[test]
fn an_incomplete_session_is_answered_but_never_stored() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(vec![
        daily(TODAY - 2 * DAY, 8.0),
        daily(TODAY - DAY, 9.0),
        daily(TODAY, 10.0),
    ]);

    let answered = serve_over(&vendor, &store, &daily_ask(TODAY - 5 * DAY, MINUTE), MINUTE)
        .expect("the vendor answers");
    assert_eq!(
        answered.rows.last().map(|bar| bar.time),
        Some(TODAY),
        "today's bar was not answered: {answered:?}",
    );

    let held = held_series(&store);
    assert_eq!(
        held.request().expect("a provider series").end,
        TODAY,
        "the catalog committed a session that has not closed",
    );
    assert_eq!(held.rows, 2);
    let stored = store
        .read(&held, Timeframe::Daily, TODAY - 5 * DAY, MINUTE)
        .expect("the stored rows");
    assert_eq!(
        stored.last().map(|bar| bar.time),
        Some(TODAY - DAY),
        "today's bar reached the store: {stored:?}",
    );
}

/// A future's daily bar is stored once knowable: at 21:00 EDT, Tuesday's,
/// past its 17:00 close. A minute, of any class, is stored once it closed.
#[test]
fn a_futures_daily_bar_is_stored_once_knowable() {
    // Tue 2026-09-15 21:00 EDT, Wed 01:00Z.
    let now = 1_789_520_400;
    let (day, minute) = (Timeframe::Daily, Timeframe::OneMinute);
    assert_eq!(
        complete_before(
            ("ESZ26", InstrumentClass::Future, EquitySession::Regular),
            day,
            now
        ),
        1_789_516_800
    );
    assert_eq!(
        complete_before(
            ("AAPL", InstrumentClass::Equity, EquitySession::Regular),
            day,
            now
        ),
        1_789_516_800
    );
    assert_eq!(
        complete_before(
            ("AAPL", InstrumentClass::Equity, EquitySession::Regular),
            day,
            MINUTE
        ),
        MINUTE - MINUTE.rem_euclid(DAY)
    );
    for (symbol, class) in [
        ("AAPL", InstrumentClass::Equity),
        ("ESZ26", InstrumentClass::Future),
        ("BTC/USD", InstrumentClass::Crypto),
    ] {
        assert_eq!(
            complete_before((symbol, class, EquitySession::Regular), minute, now + 59),
            now,
            "{symbol}"
        );
        assert_eq!(
            complete_before((symbol, class, EquitySession::Regular), minute, MINUTE + 30),
            MINUTE,
            "{symbol}"
        );
    }
}

/// Past 00:00Z on a weekday evening (20:30 ET) an equity's daily bars are
/// held through today's, not tomorrow's stamp, before that bar exists:
/// tomorrow's is asked after tomorrow's close.
#[test]
fn an_evening_does_not_hold_tomorrows_daily_stamp() {
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let held = |now| {
        complete_before(
            ("AAPL", InstrumentClass::Equity, EquitySession::Regular),
            Timeframe::Daily,
            now,
        )
    };
    assert_eq!(held(tuesday + DAY + 1_800), tuesday + DAY, "20:30 ET");
    assert_eq!(held(tuesday + DAY + 3 * 3_600), tuesday + DAY, "23:00 ET");
    assert_eq!(
        held(tuesday + 2 * DAY - 3 * 3_600),
        tuesday + 2 * DAY,
        "Wednesday 17:00 ET"
    );
}

/// An equity's daily bars are held through the newest one knowable, never
/// `now`: mid-session through yesterday's, after the close today's (asked
/// once, then held), and a weekend through Friday's.
#[test]
fn an_equitys_daily_bars_are_held_through_the_newest_knowable() {
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let held = |now| {
        complete_before(
            ("AAPL", InstrumentClass::Equity, EquitySession::Regular),
            Timeframe::Daily,
            now,
        )
    };
    assert_eq!(held(tuesday + 15 * 3_600), tuesday, "11:00 ET");
    assert_eq!(held(tuesday + 21 * 3_600), tuesday + DAY, "17:00 ET");
    assert_eq!(
        held(tuesday + 23 * 3_600),
        tuesday + DAY,
        "19:00 ET, no new bar"
    );
    let saturday = tuesday + 4 * DAY;
    for (now, when) in [
        (saturday - 2 * 3_600, "Friday 18:00 ET"),
        (saturday + 15 * 3_600, "Saturday"),
        (saturday + DAY + 15 * 3_600, "Sunday"),
        (saturday + 2 * DAY + 15 * 3_600, "Monday 11:00 ET"),
    ] {
        assert_eq!(held(now), saturday, "{when}");
    }
}

/// A future's daily bar is its Globex session, final at the 17:00 EDT close
/// for the window and every read alike: at 18:00, as Wednesday's session
/// opens, Tuesday's is committed and a cut read serves it, knowable by then.
#[test]
fn a_futures_daily_bar_is_final_at_its_globex_close() {
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let (close, at_1800_et) = (tuesday + 21 * 3_600, tuesday + 22 * 3_600);
    let es = ("ESZ26", InstrumentClass::Future);
    let known = store::knowable::bar(
        Timeframe::Daily,
        es.0,
        es.1,
        EquitySession::Regular,
        tuesday,
    );
    assert_eq!(known, close);
    let forming = |now| {
        super::shown_forming(
            es.0,
            es.1,
            Timeframe::Daily,
            EquitySession::Regular,
            tuesday,
            now,
        )
    };
    assert!(forming(close - 1));
    assert!(!forming(close));
    assert_eq!(
        complete_before(
            (es.0, es.1, EquitySession::Regular),
            Timeframe::Daily,
            at_1800_et
        ),
        tuesday + DAY
    );
    let newest = super::newest_end(
        es.0,
        es.1,
        Timeframe::Daily,
        EquitySession::Regular,
        at_1800_et,
        true,
    );
    assert!(newest > tuesday, "a cut read holds Tuesday's bar");
    let (_tmp, store) = store();
    let rows = [daily(tuesday - DAY, 1.0), daily(tuesday, 2.0)];
    seed_symbol(&store, es, Interval::Daily, &rows, tuesday + DAY);
    let ask = Get {
        timeframe: Some(Timeframe::Daily),
        limit: Some(2),
        at: Some(at_1800_et),
        ..Get::new(DataProduct::Bars, vec![item(es.0)], at_1800_et)
    };
    let answer = super::read::held_bars_at(&store, &ask, &store_only(), true, at_1800_et)
        .expect("an answer");
    let batch = answer.parts[0].rows.batch().expect("a batch");
    assert_eq!(
        (
            bars_of(&answer.parts[0]).last().map(|bar| bar.time),
            micros(batch, "knowable")
        ),
        (
            Some(tuesday),
            vec![(close - DAY) * 1_000_000, close * 1_000_000]
        ),
    );
}

/// A fetch reads its clock off the hub, as the series' `to` is: an uncut
/// span to the hub's noon keeps the forming day, not judged at another clock.
#[test]
fn a_fetch_reads_the_hubs_clock() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let tuesday = 1_789_430_400; // 2026-09-15 00:00Z
    let noon = tuesday + 16 * 3_600; // 12:00 EDT
    let rows = [daily(tuesday - DAY, 1.0), daily(tuesday, 2.0)];
    seed_symbol(
        &store,
        ("ESZ26", InstrumentClass::Future),
        Interval::Daily,
        &rows,
        tuesday + DAY,
    );
    let hub = stored_hub(&runtime, &store);
    hub.clock_at(noon);
    let ask = Get {
        timeframe: Some(Timeframe::Daily),
        from: Some(tuesday - DAY),
        ..Get::new(DataProduct::Bars, vec![item("ESZ26")], hub.wall())
    };
    let answer = hub
        .fetch(&ask, &store_only(), &Paid::default())
        .block()
        .expect("an answer");
    let times: Vec<i64> = bars_of(&answer.parts[0])
        .iter()
        .map(|bar| bar.time)
        .collect();
    assert_eq!(times, [tuesday - DAY, tuesday]);
}

/// 2025-03-03 00:00 UTC, a winter session (EST: Alpaca stamps it 05:00Z).
const MAR_3_2025: i64 = 1_740_960_000;
/// 2025-07-01 00:00 UTC, a summer session (EDT: Alpaca stamps it 04:00Z).
const JUL_1_2025: i64 = 1_751_328_000;
const HOUR: i64 = 3_600;

/// Alpaca stamps a daily bar at ET midnight; every reader of
/// the planes takes UTC midnight of the session date, so the hub moves it.
#[test]
fn a_vendors_et_midnight_daily_bar_is_stored_and_answered_at_utc_midnight() {
    let (_tmp, store) = store();
    let vendor = Vendor::new(vec![
        daily(MAR_3_2025 + 5 * HOUR, 10.0),
        daily(MAR_3_2025 + DAY + 5 * HOUR, 11.0),
        daily(JUL_1_2025 + 4 * HOUR, 12.0),
        daily(JUL_1_2025 + DAY + 4 * HOUR, 13.0),
    ]);
    let midnight = vec![
        daily(MAR_3_2025, 10.0),
        daily(MAR_3_2025 + DAY, 11.0),
        daily(JUL_1_2025, 12.0),
        daily(JUL_1_2025 + DAY, 13.0),
    ];

    let answered = serve_over(
        &vendor,
        &store,
        &daily_ask(MAR_3_2025, JUL_1_2025 + 2 * DAY),
        AFTER_CLOSE,
    )
    .expect("the vendor answers");
    assert_eq!(
        answered.rows, midnight,
        "the answer kept the vendor's stamp"
    );

    let held = held_series(&store);
    let stored = store
        .read(&held, Timeframe::Daily, MAR_3_2025, JUL_1_2025 + 2 * DAY)
        .expect("the stored rows");
    assert_eq!(stored, midnight, "the store kept the vendor's stamp");
}

/// A series stored at ET midnight reads back at UTC midnight with
/// no migration, and extends by its tail alone: the stored and fetched copies
/// of a day share one key, so the overlap is no restatement.
#[test]
fn a_series_stored_at_et_midnight_reads_back_at_utc_midnight_and_extends_by_its_tail() {
    let (_tmp, store) = store();
    let key = Series {
        symbol: SYMBOL.to_string(),
        class: InstrumentClass::Equity,
        interval: Interval::Daily,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: EquitySession::Regular,
    };
    let et = |i: i64| daily(D0 + i * DAY + 4 * HOUR, 10.0 + i as f64);
    let utc = |i: i64| daily(D0 + i * DAY, 10.0 + i as f64);
    store
        .seed(
            &key,
            &(0..10).map(et).collect::<Vec<_>>(),
            (D0, D0 + 10 * DAY),
            false,
            Fetch {
                at_utc: AFTER_CLOSE,
                from: D0,
                to: D0 + 10 * DAY,
                rows: 10,
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the old series");
    let vendor = Vendor::new((0..11).map(et).collect());

    let covered = serve_over(&vendor, &store, &daily_ask(D0, D0 + 10 * DAY), AFTER_CLOSE)
        .expect("the store answers");
    assert_eq!(covered.rows, (0..10).map(utc).collect::<Vec<_>>());
    assert!(
        vendor.asked().is_empty(),
        "a covered ask reached the vendor"
    );

    let extended = serve_over(&vendor, &store, &daily_ask(D0, D0 + 11 * DAY), AFTER_CLOSE)
        .expect("the vendor answers");
    assert_eq!(
        vendor.asked(),
        vec![(D0 + 3 * DAY, D0 + 11 * DAY)],
        "the tail was not the only piece bought",
    );
    let each_once = (0..11).map(utc).collect::<Vec<_>>();
    assert_eq!(extended.rows, each_once);
    let held = held_series(&store);
    let stored = store
        .read(&held, Timeframe::Daily, D0, D0 + 11 * DAY)
        .expect("the stored rows");
    assert_eq!(stored, each_once, "the union holds a date twice");
}

/// The order that makes the cache worth having: a range the device holds is
/// served off it and the provider is never asked, so nothing is paid twice.
#[test]
fn a_read_takes_the_local_store_before_a_provider() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let vendor = Arc::new(FakeHistory::new());
    let (_empty, fresh) = store();
    let (_bare, bare) = store();
    let (_tmp, store) = store();
    let hubs = [&store, &fresh, &bare].map(|store| {
        let hub = stored_hub(&runtime, store);
        hub.seat(taji_alpaca::provider(), vendor.clone());
        hub
    });

    seed_aapl(&store);

    let ask = daily_ask(D0, D0 + 10 * DAY);
    let held = read_one(&hubs[0], &ask, Some(taji_alpaca::provider())).expect("the store answers");
    assert_eq!(held.source, Source::Store);
    assert_eq!(bars_of(&held).len(), 10, "{held:?}");
    assert_eq!(stated(&held).1, Some("split-spinoff"));
    assert!(
        vendor.asked().is_empty(),
        "the provider was asked for a range the device already held: {:?}",
        vendor.asked(),
    );

    // The same ask with nothing held reaches the provider, once, and what it
    // answers is stored.
    let bought =
        read_one(&hubs[1], &ask, Some(taji_alpaca::provider())).expect("the provider answers");
    assert_eq!(
        (bought.source, bought.provider),
        (Source::Vendor, Some(taji_alpaca::provider()))
    );
    assert_eq!(
        stated(&bought),
        (
            Some("bars:alpaca:AAPL:D:split-spinoff"),
            Some("split-spinoff")
        )
    );
    assert_eq!(
        vendor.asked(),
        vec![(format!("equity:{SYMBOL}"), Timeframe::Daily)]
    );

    // And with no provider named at all it is a refusal, not an empty answer.
    let Err(ReadError::NotServed { reason, .. }) = read_one(&hubs[2], &ask, None) else {
        panic!("a miss with no provider answered rows");
    };
    assert_eq!(reason, format!("no source for {SYMBOL}"));
}

/// A span over two symbols, one held and one not: the vendor is asked for the
/// uncovered one alone, and both answer, the held one off the store.
#[test]
fn a_bars_read_asks_the_vendor_for_the_uncovered_symbol_alone() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    let ask = daily_ask(D0, D0 + 10 * DAY);
    let msft = HistoryAsk {
        item: it("equity:MSFT"),
        ..ask.clone()
    };
    let answer = hub
        .fetch_cut(
            &bars_get(&[ask, msft]),
            &pinned(Some(taji_alpaca::provider())),
        )
        .block()
        .expect("an answer");
    let served: Vec<_> = answer
        .parts
        .iter()
        .map(|p| (p.symbol.as_ref().unwrap().to_string(), p.source, p.provider))
        .collect();
    assert_eq!(
        served,
        [
            (
                "equity:AAPL".to_string(),
                Source::Store,
                Some(taji_alpaca::provider())
            ),
            (
                "equity:MSFT".to_string(),
                Source::Vendor,
                Some(taji_alpaca::provider())
            ),
        ]
    );
    assert_eq!(bars_of(&answer.parts[0]).len(), 10);
    assert_eq!(answer.parts[0].through_utc, Some(D0 + 10 * DAY));
    assert_eq!(
        vendor.asked(),
        [("equity:MSFT".to_string(), Timeframe::Daily)]
    );
}

/// A pinned bars read to a provider whose data is off refuses in the off
/// words and asks no vendor: a daily closer's buy is such a read.
#[test]
fn a_pinned_bars_read_to_an_off_provider_asks_no_vendor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    hub.data_off(vec![taji_alpaca::provider()]);
    let refused = hub
        .fetch_cut(
            &bars_get(&[daily_ask(D0, D0 + 10 * DAY)]),
            &pinned(Some(taji_alpaca::provider())),
        )
        .block();
    assert!(
        matches!(&refused, Err(ReadError::NotLinked { reason, .. })
            if reason == "alpaca data is off: turn it on in Connections"),
        "{refused:?}"
    );
    assert_eq!(vendor.asked(), []);
}

/// `store_only` over an uncovered symbol is its `missing` entry and asks no
/// vendor; `dry_run` prices the uncovered span, answers no rows, fetches
/// nothing, and names the store for the held symbol, the vendor for the gap.
#[test]
fn store_only_and_dry_run_fetch_nothing() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    let ask = daily_ask(D0, D0 + 10 * DAY);
    let msft = HistoryAsk {
        item: it("equity:MSFT"),
        ..ask.clone()
    };
    let asked = bars_get(&[ask, msft]);

    let held = hub
        .fetch_cut(&asked, &pinned(None))
        .block()
        .expect("AAPL is held");
    assert_eq!(held.parts.len(), 1);
    assert_eq!(held.parts[0].source, Source::Store);
    assert_eq!(held.missing.len(), 1);
    assert_eq!(held.missing[0].symbol.to_string(), "equity:MSFT");
    assert!(
        matches!(held.missing[0].error, ReadError::NotServed { .. }),
        "{:?}",
        held.missing
    );

    let dry = Policy {
        dry_run: true,
        ..pinned(Some(taji_alpaca::provider()))
    };
    let priced = hub.fetch_cut(&asked, &dry).block().expect("a price");
    assert_eq!(priced.parts.len(), 2, "{:?}", priced.missing);
    let quoted: Vec<_> = priced
        .parts
        .iter()
        .map(|part| (part.cost_usd, part.count, part.source))
        .collect();
    assert_eq!(
        quoted,
        [
            (Some(Decimal::ZERO), 0, Source::Store),
            (Some(FAKE_COST), 0, Source::Vendor)
        ]
    );
    assert!(priced.parts.iter().all(|part| bars_of(part).is_empty()));
    assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
    assert!(
        store
            .find(
                "MSFT",
                Interval::Daily,
                Adjustment::SplitSpinoff,
                None,
                EquitySession::Regular
            )
            .is_none(),
        "nothing was stored"
    );
}

/// A buy whose first piece is rate limited books nothing, so its part states
/// no cost; one that stores states what it booked.
#[test]
fn a_buy_states_only_the_cost_it_booked() {
    let (_tmp, store) = store();
    seed_aapl(&store);
    let ask = bars_get(&[daily_ask(D0 - 5 * DAY, D0 + 10 * DAY)]);
    let paid = Paid {
        cost_usd: Decimal::new(5, 1),
        ..Paid::default()
    };
    let alpaca = pinned(Some(taji_alpaca::provider()));
    type Fetched = Result<Vec<OHLCV>, TradingError>;
    let cost = |fetch: &(dyn Fn(Timeframe, i64, i64) -> Fetched + Sync)| {
        sole_part(
            read_over(
                &ask,
                &alpaca,
                &paid,
                &store,
                AFTER_CLOSE,
                (None, Decimal::ZERO),
                &|_| {},
                fetch,
            )
            .block(),
        )
        .map(|part| (part.source, part.cost_usd))
    };
    assert_eq!(
        cost(&|_, _, _| Err(TradingError::RateLimited {
            retry_after_ms: 1_000
        })),
        Ok((Source::Vendor, None))
    );
    assert_eq!(
        cost(&|_, from, _| Ok(vec![daily(from, 10.0)])),
        Ok((Source::Vendor, Some(Decimal::new(5, 1))))
    );
}

/// On the quotes path `store_only` is `NotServed` before any vendor (the
/// linked TradeStation, asked, is `NotLinked`), and a timeframe or a word
/// `quotes` does not take is `BadAsk`, for a list and a leg set alike.
#[test]
fn the_quotes_path_keeps_its_policy_and_words() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(
        vec![(
            taji_tradestation::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        runtime.handle().clone(),
    );
    let list = Get::new(
        DataProduct::Quotes,
        vec![item(SYMBOL)],
        taji_types::clock::now().as_second(),
    );
    let legs = Get {
        symbols: vec![
            "spread:buy:1:AAPL240119C00190000,sell:1:AAPL240119C00195000"
                .parse()
                .unwrap(),
        ],
        ..list.clone()
    };
    assert!(
        matches!(
            sole_part(hub.fetch_cut(&list, &Policy::default()).block()),
            Err(ReadError::NotLinked {
                provider: p,
                ..
            }) if p == taji_tradestation::provider()
        ),
        "the vendor is asked"
    );
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    for (ask, class) in [
        (&list, InstrumentClass::Equity),
        (&legs, InstrumentClass::Option),
    ] {
        assert_eq!(
            hub.fetch_cut(ask, &held).block(),
            Err(ReadError::NotServed {
                tried: Vec::new(),
                product: DataProduct::Quotes,
                class: Some(class),
                skipped: Vec::new(),
                reason: "the store holds no quote now".into()
            })
        );
        let timed = Get {
            timeframe: Some(Timeframe::Daily),
            ..ask.clone()
        };
        let mut worded = ask.clone();
        worded.words.insert("session".into(), "extended".into());
        for bad in [timed, worded] {
            let refused = hub.fetch_cut(&bad, &Policy::default()).block();
            assert!(
                matches!(refused, Err(ReadError::BadAsk { .. })),
                "{refused:?}"
            );
        }
    }
}

/// A population mixing equities with a dated contract, an equities provider
/// preferred, routes the contract to the linked provider that serves futures
/// bars history, in its own batch.
#[test]
fn a_mixed_population_routes_each_class_to_its_provider() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let (alpaca, tradestation) = (Arc::new(FakeHistory::new()), Arc::new(FakeHistory::new()));
    hub.seat(taji_alpaca::provider(), alpaca.clone());
    hub.seat(taji_tradestation::provider(), tradestation.clone());
    *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_tradestation::provider()];
    // 2018-03-01 00:00 UTC, an hour of a closed month.
    let from = 1_519_862_400;
    let ask = |symbol: &str, class| HistoryAsk {
        item: Subject::of_row(class, symbol).unwrap(),
        timeframe: Timeframe::OneMinute,
        from,
        to: from + 3_600,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    };
    let answer = hub
        .fetch_cut(
            &bars_get(&[
                ask("SPY", InstrumentClass::Equity),
                ask("NQH18", InstrumentClass::Future),
            ]),
            &Policy {
                prefer: Some(taji_alpaca::provider()),
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    assert!(
        answer.parts.len() == 2 && answer.missing.is_empty(),
        "{answer:?}"
    );
    assert_eq!(
        alpaca.asked(),
        vec![("equity:SPY".to_string(), Timeframe::OneMinute)]
    );
    // SPY's one bar falls outside its regular session: Alpaca's answer is
    // empty, so the walk asks TradeStation for it after the contract.
    assert_eq!(
        tradestation.asked(),
        vec![
            ("future:NQH18".to_string(), Timeframe::OneMinute),
            ("equity:SPY".to_string(), Timeframe::OneMinute)
        ]
    );
}

/// A bars vendor whose every bar has a negative volume: the hub's parse
/// error.
struct Negative;

impl HistoricalData for Negative {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        let bar = OHLCV {
            volume: d(-1.0),
            ..daily(start, 1.5)
        };
        Box::pin(async move { Ok(vec![bar]) })
    }
}

/// Unpinned, a provider whose bars are the vendor's parse error passes the
/// read to the next, which serves it and is named; pinned, the error is the
/// answer in the vendor's words.
#[test]
fn a_vendor_error_falls_to_the_next_provider_unless_pinned() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let next = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), Arc::new(Negative));
    hub.seat(taji_tradestation::provider(), next.clone());
    *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_tradestation::provider()];
    let ask = daily_ask(D0, D0 + 10 * DAY);
    let unpinned = Policy {
        prefer: Some(taji_alpaca::provider()),
        ..Policy::default()
    };
    let part = sole_part(
        hub.fetch_cut(&bars_get(std::slice::from_ref(&ask)), &unpinned)
            .block(),
    )
    .expect("the next provider serves");
    assert_eq!(
        part.provider,
        Some(taji_tradestation::provider()),
        "{part:?}"
    );
    assert_eq!(
        next.asked(),
        [(format!("equity:{SYMBOL}"), Timeframe::Daily)]
    );
    let refused = read_one(&hub, &ask, Some(taji_alpaca::provider())).expect_err("pinned refuses");
    assert!(
        matches!(&refused, ReadError::Vendor { provider: p, reason, .. }
            if *p == taji_alpaca::provider() && reason.contains("its volume is no volume")),
        "{refused:?}"
    );
}

/// Every provider failing on the vendor's own error answers the first one's
/// words, never a `not_served` that hides it.
#[test]
fn a_vendor_error_nothing_else_serves_is_the_answer() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(Negative));
    *lock(&hub.wanted) = vec![taji_alpaca::provider()];
    let ask = daily_ask(D0, D0 + 10 * DAY);
    let refused = sole_part(hub.fetch_cut(&bars_get(&[ask]), &Policy::default()).block())
        .expect_err("refused");
    assert!(
        matches!(
            &refused,
            ReadError::Vendor {
                provider: p,
                ..
            } if *p == taji_alpaca::provider()
        ),
        "{refused:?}"
    );
}

/// A sim symbol, one the store holds off `synthetic`, is never asked of a
/// vendor: its bars are the store's, and no provider quotes or streams it.
#[test]
fn a_sim_symbol_is_never_asked_of_a_vendor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let span = (D0, D0 + 2 * DAY);
    hold_daily_rows(
        &store,
        "SIMQ",
        ProviderId::SYNTHETIC,
        Adjustment::SplitSpinoff,
        span,
        vec![daily(D0, 10.0), daily(D0 + DAY, 11.0)],
    );
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    *lock(&hub.wanted) = vec![taji_alpaca::provider()];
    let ask = HistoryAsk {
        item: it("equity:SIMQ"),
        ..daily_ask(span.0, span.1)
    };
    let part = sole_part(hub.fetch_cut(&bars_get(&[ask]), &Policy::default()).block())
        .expect("the store answers");
    assert_eq!(part.provider, Some(ProviderId::SYNTHETIC), "{part:?}");
    assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
    let quotes = Get::new(
        DataProduct::Quotes,
        vec!["equity:SIMQ".parse().unwrap()],
        D0,
    );
    for span in [products::Span::Now, products::Span::Live] {
        let refused = hub
            .source(&quotes, span, InstrumentClass::Equity, &Policy::default())
            .expect_err("no vendor quotes a sim symbol");
        assert!(
            matches!(refused, ReadError::NotServed { .. }),
            "{refused:?}"
        );
    }
}

/// A sim symbol's read reaching past what the store holds is answered with
/// what it holds, from its first day: a span past its last day is a partial
/// answer naming the synthetic refusal, as a vendor's refused tail is.
#[test]
fn a_sim_symbols_read_past_the_store_is_its_held_part() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let held = (D0, D0 + 2 * DAY);
    hold_daily_rows(
        &store,
        "SIMQ",
        ProviderId::SYNTHETIC,
        Adjustment::SplitSpinoff,
        held,
        vec![daily(D0, 10.0), daily(D0 + DAY, 11.0)],
    );
    let hub = stored_hub(&runtime, &store);
    let read = |from: i64, to: i64| {
        let ask = HistoryAsk {
            item: it("equity:SIMQ"),
            ..daily_ask(from, to)
        };
        sole_part(hub.fetch_cut(&bars_get(&[ask]), &Policy::default()).block())
            .expect("the store answers what it holds")
    };
    let before = read(D0 - 6 * DAY, held.1);
    assert_eq!((before.count, &before.error), (2, &None), "{before:?}");
    let past = read(D0 - 6 * DAY, D0 + 6 * DAY);
    assert_eq!(past.count, 2, "{past:?}");
    assert_eq!(past.provider, Some(ProviderId::SYNTHETIC), "{past:?}");
    assert!(
        matches!(&past.error, Some(ReadError::NotServed { skipped, .. })
            if skipped.iter().any(|s| s.provider == ProviderId::SYNTHETIC)),
        "{past:?}"
    );
}

/// ADJ's read asks the provider for its dividend-adjusted basis and is stored
/// apart from the default basis: neither answers the other's read.
#[test]
fn a_dividend_adjusted_read_asks_its_basis_and_is_stored_apart() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let alpaca = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), alpaca.clone());
    let ask = |adjustment| HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::Daily,
        from: D0,
        to: D0 + DAY,
        adjustment,
        session: EquitySession::Regular,
        limit: None,
    };
    let (plain, adjusted) = (
        ask(Adjustment::SplitSpinoff),
        ask(Adjustment::SplitDividendSpinoff),
    );
    let first = read_one(&hub, &adjusted, Some(taji_alpaca::provider())).expect("alpaca answers");
    let other = read_one(&hub, &plain, Some(taji_alpaca::provider())).expect("alpaca answers");
    assert_eq!(
        alpaca.bases(),
        [Adjustment::SplitDividendSpinoff, Adjustment::SplitSpinoff]
    );
    assert_eq!(stated(&first).1, Some("split-dividend-spinoff"));
    assert_eq!(stated(&other).1, Some("split-spinoff"));
    assert_ne!(stated(&first).0, stated(&other).0);
    assert_eq!(bars_of(&first)[0].close, d(1.4));
    assert_eq!(bars_of(&other)[0].close, d(1.5));
    store.settled().expect("landed");
    let held = |ask| bars_of(&read_one(&hub, ask, None).expect("the store answers"))[0].close;
    assert_eq!((held(&adjusted), held(&plain)), (d(1.4), d(1.5)));
    assert_eq!(alpaca.bases().len(), 2, "the store answered both again");
}

/// Unasked and unpinned, a store-only equity tail is on the basis its source
/// serves, as a span is: Yahoo's split bars, held, answer it; asked on
/// split-spinoff, which nothing holds, it is refused.
#[test]
fn an_unasked_store_only_tail_is_on_the_basis_its_source_serves() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_yahoo::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_yahoo::provider()];
    let span = Get {
        adjustment: None,
        ..bars_get(&[daily_ask(D0, D0 + DAY)])
    };
    sole_part(hub.fetch_cut(&span, &Policy::default()).block()).expect("yahoo answers");
    hub.store.settled().expect("landed");
    let tail = Get {
        from: None,
        limit: Some(1),
        ..span.clone()
    };
    let part = sole_part(hub.fetch_cut(&tail, &store_only()).block()).expect("the store answers");
    assert_eq!(
        (part.source, stated(&part).1),
        (Source::Store, Some("split"))
    );
    let asked = Get {
        adjustment: Some(Adjustment::SplitSpinoff),
        ..tail
    };
    sole_part(hub.fetch_cut(&asked, &store_only()).block()).expect_err("nothing holds it");
}

/// Unasked and unpinned, an equity read is on split-spinoff where a ranked
/// provider states it, else the first's own: keyless (Yahoo alone) answers
/// split, a store-only read too, and an asked split-spinoff is still refused;
/// Alpaca linked beside Yahoo answers split-spinoff.
#[test]
fn an_unasked_basis_is_the_one_its_source_serves() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let ask = daily_ask(D0, D0 + DAY);
    let unasked = Get {
        adjustment: None,
        ..bars_get(std::slice::from_ref(&ask))
    };
    let linked = |providers: &[ProviderId]| {
        let (tmp, store) = store();
        let hub = stored_hub(&runtime, &store);
        let fakes: Vec<Arc<FakeHistory>> = providers
            .iter()
            .map(|&p| {
                let fake = Arc::new(FakeHistory::new());
                hub.seat(p, fake.clone());
                fake
            })
            .collect();
        *lock(&hub.wanted) = providers.to_vec();
        (tmp, hub, fakes)
    };

    let (_tmp, keyless, fakes) = linked(&[taji_yahoo::provider()]);
    let part =
        sole_part(keyless.fetch_cut(&unasked, &Policy::default()).block()).expect("yahoo answers");
    assert_eq!(part.provider, Some(taji_yahoo::provider()), "{part:?}");
    assert_eq!(stated(&part).1, Some("split"));
    assert_eq!(fakes[0].bases(), [Adjustment::Split]);
    keyless.store.settled().expect("landed");
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    let answer = keyless
        .get(&unasked, &held, D0 + 2 * DAY)
        .block()
        .expect("a read")
        .expect("the store answers");
    assert_eq!(answer.parts.len(), 1, "{answer:?}");
    let refused = sole_part(
        keyless
            .fetch_cut(&bars_get(&[ask]), &Policy::default())
            .block(),
    )
    .expect_err("an asked split-spinoff is refused");
    assert!(
        matches!(&refused, ReadError::NotServed { reason, .. }
            if reason.contains("yahoo: serves adjustment split only")),
        "{refused:?}"
    );

    let (_tmp, alpaca, fakes) = linked(&[taji_yahoo::provider(), taji_alpaca::provider()]);
    let part =
        sole_part(alpaca.fetch_cut(&unasked, &Policy::default()).block()).expect("alpaca answers");
    assert_eq!(part.provider, Some(taji_alpaca::provider()), "{part:?}");
    assert_eq!(stated(&part).1, Some("split-spinoff"));
    assert!(fakes[0].bases().is_empty(), "{:?}", fakes[0].bases());
}

/// `get/bars` of a `continuous:` item reaches the client as the item, and is
/// stored under its own id, never the dated
/// contract's.
#[test]
fn a_continuous_bars_ask_reaches_the_client_as_continuous() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let databento = Arc::new(FakeHistory::new());
    hub.seat(taji_databento::provider(), databento.clone());
    // 2018-03-01 00:00 UTC, an hour of a closed month.
    let from = 1_519_862_400;
    let ask = |asked: &str| Unit {
        product: DataProduct::Bars,
        class: InstrumentClass::Future,
        asked: Some(asked.parse().unwrap()),
        from: Some(from),
        to: Some(from + 3_600),
        limit: None,
        words: [("timeframe".to_string(), "1m".to_string())].into(),
        refresh: false,
    };
    let id = |part: &Part| stated(part).0.map(str::to_string);
    let buy = Policy {
        provider: Some(taji_databento::provider()),
        buy: true,
        ..Policy::default()
    };
    let read = |ask: &Unit| sole_part(hub.fetch_cut(&as_get(ask), &buy).block());

    // The roll rule reads lower case however it is typed.
    let continuous = read(&ask("continuous:ES.C.0")).expect("the continuous ask");
    let dated = read(&ask("future:ESZ26")).expect("the dated ask");
    assert_eq!(
        databento.asked(),
        [
            ("continuous:ES.c.0".to_string(), Timeframe::OneMinute),
            ("future:ESZ26".to_string(), Timeframe::OneMinute),
        ]
    );
    assert_eq!(
        id(&continuous).as_deref(),
        Some("bars:databento:ES.C.0:1m:raw"),
        "{continuous:?}"
    );
    assert_ne!(id(&continuous), id(&dated), "{dated:?}");
}

/// `fetch` by a continuous item is quoted and bought as the item,
/// stored under its own id, and a read afterwards answers from the cache.
#[test]
fn a_continuous_bars_buy_is_quoted_and_bought_as_continuous() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let databento = Arc::new(FakeHistory::new());
    hub.seat(taji_databento::provider(), databento.clone());
    let from = 1_519_862_400;
    let ask = HistoryAsk {
        item: "continuous:ES.c.0".parse().unwrap(),
        timeframe: Timeframe::OneMinute,
        from,
        to: from + 3_600,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    };

    let asked = bars_get(std::slice::from_ref(&ask));
    // `fetch`'s policies: a buy, priced first.
    let buying = Policy {
        buy: true,
        ..pinned(Some(taji_databento::provider()))
    };
    let quoted = Policy {
        dry_run: true,
        ..buying
    };
    let quote = sole_part(hub.fetch_cut(&asked, &quoted).block()).expect("the quote");
    assert_eq!((quote.cost_usd, quote.count), (Some(FAKE_COST), 0));
    let paid = Paid {
        cost_usd: FAKE_COST,
        ..Paid::default()
    };
    let bought = sole_part(hub.fetch(&asked, &buying, &paid).block()).expect("the buy");
    assert_eq!(stated(&bought).0, Some("bars:databento:ES.C.0:1m:raw"));
    assert_eq!(
        (bought.source, bought.cost_usd),
        (Source::Vendor, Some(FAKE_COST))
    );
    assert_eq!(
        databento.asked(),
        [("continuous:ES.c.0".to_string(), Timeframe::OneMinute)]
    );
    store.settled().expect("landed");

    let read = wire_bars(
        &*hub,
        &Unit {
            product: DataProduct::Bars,
            class: InstrumentClass::Future,
            asked: Some("continuous:ES.c.0".parse().unwrap()),
            from: Some(from),
            to: Some(from + 3_600),
            limit: None,
            words: std::collections::BTreeMap::from([("timeframe".to_string(), "1m".to_string())]),
            refresh: false,
        },
        Some(taji_databento::provider()),
    )
    .block()
    .expect("the read");
    assert_eq!(read.source, Source::Store, "{read:?}");
    assert_eq!(
        databento.asked(),
        [("continuous:ES.c.0".to_string(), Timeframe::OneMinute)],
        "the read asked no vendor"
    );
}

/// Every vendor answer but a price refuses a data key in the vendor's words;
/// only a transport failure or the timeout, both `Network`, leaves it
/// unreachable.
#[test]
fn every_vendor_answer_but_a_price_refuses_the_key() {
    use taji_databento::source::verdict;
    assert_eq!(verdict(Ok(Decimal::ZERO)), KeyVerdict::Accepted);
    // What a wrong key's `get_cost` became, measured 2026-09-24.
    assert_eq!(
        verdict(Err(BrokerageError::Auth("Authentication failed.".into()))),
        KeyVerdict::Refused("Authentication failed.".into())
    );
    assert_eq!(
        verdict(Err(BrokerageError::Refused {
            status: 400,
            body: r#"{"detail":"Invalid API key format."}"#.into(),
        })),
        KeyVerdict::Refused("Invalid API key format.".into())
    );
    assert!(matches!(
        verdict(Err(BrokerageError::Provider("databento metadata.get_cost: 500 oops".into()))),
        KeyVerdict::Refused(words) if words.contains("500 oops")
    ));
    assert_eq!(
        verdict(Err(BrokerageError::Network("dns".into()))),
        KeyVerdict::Unreachable
    );
}

/// The key check prices a daily equity bar, which reads `EQUS.SUMMARY`; a day
/// before that dataset starts is refused and no key ever links.
#[test]
fn the_key_check_asks_a_day_the_daily_dataset_holds() {
    assert_eq!(
        taji_databento::bars_dataset(
            taji_brokerage::InstrumentClass::Equity,
            taji_types::Timeframe::Daily
        )
        .ok(),
        Some(taji_databento::SUMMARY)
    );
    const { assert!(taji_databento::source::CHECK_DAY >= taji_databento::SUMMARY_START) };
}

// ── the net quote ───────────────────────────────────────────────────────
/// Four SPXW 260803 legs, bought to open.
fn snapshot_legs() -> Vec<taji_brokerage::intent::Leg> {
    use taji_brokerage::intent::{Instrument, Leg, OptionRight, PositionIntentEffect, Side};
    [
        (7580, OptionRight::Call),
        (7570, OptionRight::Put),
        (7635, OptionRight::Call),
        (7515, OptionRight::Put),
    ]
    .into_iter()
    .map(|(strike, right)| Leg {
        instrument: Instrument::Option {
            root: "SPXW".into(),
            expiry: jiff::civil::date(2026, 8, 3),
            strike: rust_decimal::Decimal::new(strike, 0),
            right,
        },
        side: Side::Buy,
        ratio: 1,
        effect: Some(PositionIntentEffect::Open),
    })
    .collect()
}

/// A vertical's net quotes its two contracts and, once, the underlying (the
/// model's spot): no chain read. A leg's IV and greeks are at 9 places, half
/// to even, as a chain's.
#[test]
fn a_net_quotes_its_legs_and_reads_no_chain() {
    use taji_brokerage::intent::{Instrument, Leg, Side};
    let (base, lines) = fake_vendor(4, |_| {
        (
            200,
            r#"{"snapshots":{
                "SPY261016P00500000":{"latestQuote":{"bp":2.1,"ap":2.2,"t":"2026-10-08T14:30:00Z"},
                    "impliedVolatility":0.2500000004123456,"greeks":{"delta":-0.4999999996}},
                "SPY261016P00495000":{"latestQuote":{"bp":1.1,"ap":1.2,"t":"2026-10-08T14:30:00Z"}}}}"#,
        )
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = hub_on(&rt, &base);
    let legs: Vec<Leg> = [
        (Side::Sell, "SPY261016P00500000"),
        (Side::Buy, "SPY261016P00495000"),
    ]
    .into_iter()
    .map(|(side, contract)| Leg {
        instrument: Instrument::of_symbol(contract).expect("an option"),
        side,
        ratio: 1,
        effect: None,
    })
    .collect();
    let net = read_net(&*hub, &legs).block();
    let asked: Vec<String> = lines.try_iter().collect();
    let net = net.expect("a net");
    assert_eq!(net.provider, taji_alpaca::provider());
    assert_eq!(net.legs.len(), 2);
    assert_eq!(net.legs[0].row.bid, Some(rust_decimal::Decimal::new(21, 1)));
    assert_eq!(
        (net.legs[0].row.iv, net.legs[0].row.delta),
        (
            Some(rust_decimal::Decimal::new(250_000_000, 9)),
            Some(rust_decimal::Decimal::new(-500_000_000, 9))
        )
    );
    let spot = "GET /v2/stocks/snapshots?symbols=SPY&feed=sip HTTP/1.1";
    assert_eq!(asked.iter().filter(|l| *l == spot).count(), 1, "{asked:?}");
    let asked: Vec<&String> = asked.iter().filter(|l| *l != spot).collect();
    assert!(!asked.is_empty(), "{asked:?}");
    for line in &asked {
        let symbols = line
            .strip_prefix("GET /v1beta1/options/snapshots?symbols=")
            .and_then(|rest| rest.split('&').next())
            .unwrap_or_else(|| panic!("a read past the legs' quotes: {asked:?}"));
        let mut named: Vec<&str> = symbols.split("%2C").collect();
        named.sort_unstable();
        assert_eq!(
            named,
            ["SPY261016P00495000", "SPY261016P00500000"],
            "{asked:?}"
        );
    }
}

/// The two legs of the resting spread the net tests poll.
fn resting_legs() -> Vec<Leg> {
    use taji_brokerage::intent::{Instrument, Side};
    [
        (Side::Sell, "SPY261016P00500000"),
        (Side::Buy, "SPY261016P00495000"),
    ]
    .into_iter()
    .map(|(side, contract)| Leg {
        instrument: Instrument::of_symbol(contract).expect("an option"),
        side,
        ratio: 1,
        effect: None,
    })
    .collect()
}

/// Each leg's tick upstream as `hub` opened it, by contract.
type LegSenders = Arc<Mutex<HashMap<String, TickTx>>>;

/// Fakes `hub`'s tick upstreams: each held until aborted, its sender kept by
/// contract; `unstreamed` contracts are refused.
fn leg_streams(hub: &Hub, unstreamed: &'static [&'static str]) -> LegSenders {
    let senders = LegSenders::default();
    let kept = senders.clone();
    *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |ask, _, tx| {
        let contract = ask.symbol();
        if unstreamed.contains(&contract.as_str()) {
            return Err(TradingError::NoSource("no stream".into()));
        }
        kept.lock()
            .expect("the senders")
            .insert(contract, tx.clone());
        Ok(tokio::spawn(async move {
            let _held = tx;
            std::future::pending::<()>().await;
        })
        .abort_handle())
    }));
    senders
}

/// `contract`'s quote `bid` x `ask` in cents on its upstream, now.
fn quote_leg(senders: &LegSenders, contract: &str, bid: i64, ask: i64) {
    let ns = i64::try_from(taji_types::clock::now().as_nanosecond()).expect("ns");
    let tick = stream::quote_tick(
        (contract, InstrumentClass::Option, taji_alpaca::provider()),
        [
            Some(Decimal::new(bid, 2)),
            Some(Decimal::new(ask, 2)),
            None,
            None,
        ],
        (Some(ns), ns),
        None,
    )
    .expect("a quote");
    let _ = senders.lock().expect("the senders")[contract].send(TickEvent::Quote(tick));
}

/// Whether `marks` holds a quote for `contract`.
fn holds_quote(marks: &HubMarks, contract: &str) -> bool {
    lock(&marks.held)
        .get(contract)
        .is_some_and(|held| held.newest.is_some())
}

/// The legs' snapshot reads since the last call.
fn legs_reads(lines: &std::sync::mpsc::Receiver<String>) -> usize {
    lines
        .try_iter()
        .filter(|l| l.starts_with("GET /v1beta1/options/snapshots"))
        .count()
}

const LEGS_SNAPSHOT: &str = r#"{"snapshots":{
    "SPY261016P00500000":{"latestQuote":{"bp":2.1,"ap":2.2,"t":"2026-10-08T14:30:00Z"}},
    "SPY261016P00495000":{"latestQuote":{"bp":1.1,"ap":1.2,"t":"2026-10-08T14:30:00Z"}}}}"#;

/// A resting spread's status polls, a minute of them at the reconcile cadence
/// (5 s, `taji::trading::config`): with both legs streaming, each net is off
/// the held quotes and no vendor is read; with one leg unstreamed, each poll
/// reads the legs' quotes.
#[test]
fn a_resting_spread_with_streaming_legs_reads_no_vendor() {
    use stadium::sim::Marks;
    let polls = 12;
    let legs = resting_legs();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");

    let (base, lines) = fake_vendor(100, |_| (200, LEGS_SNAPSHOT));
    let hub = hub_on(&rt, &base);
    let senders = leg_streams(&hub, &[]);
    let marks = HubMarks::new(hub);
    rt.block_on(marks.net(&legs));
    legs_reads(&lines);
    quote_leg(&senders, "SPY261016P00500000", 210, 220);
    quote_leg(&senders, "SPY261016P00495000", 110, 120);
    rt.block_on(settle("both legs quoted", || {
        holds_quote(&marks, "SPY261016P00500000") && holds_quote(&marks, "SPY261016P00495000")
    }));
    for _ in 0..polls {
        let (net, mids) = rt.block_on(marks.net(&legs)).expect("a net");
        assert_eq!((net.bid, net.ask, net.mid), (d(-1.1), d(-0.9), d(-1.0)));
        assert_eq!(mids, [d(2.15), d(1.15)]);
    }
    assert_eq!(legs_reads(&lines), 0, "a streamed net read the vendor");

    let (base, lines) = fake_vendor(100, |_| (200, LEGS_SNAPSHOT));
    let hub = hub_on(&rt, &base);
    let senders = leg_streams(&hub, &["SPY261016P00495000"]);
    let marks = HubMarks::new(hub);
    rt.block_on(marks.net(&legs));
    legs_reads(&lines);
    quote_leg(&senders, "SPY261016P00500000", 210, 220);
    rt.block_on(settle("the streamed leg quoted", || {
        holds_quote(&marks, "SPY261016P00500000")
    }));
    for _ in 0..polls {
        assert!(rt.block_on(marks.net(&legs)).is_some(), "a net");
    }
    assert_eq!(
        legs_reads(&lines),
        polls,
        "each poll fell back to the legs' read"
    );
}

/// A leg's stream lapsing unprices it: the net falls back to the legs' read
/// until a fresh quote arrives on the reopened stream, then reads no vendor.
#[test]
fn a_lapsed_leg_falls_back_and_a_fresh_quote_resumes() {
    use stadium::sim::Marks;
    let legs = resting_legs();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (base, lines) = fake_vendor(100, |_| (200, LEGS_SNAPSHOT));
    let hub = hub_on(&rt, &base);
    let senders = leg_streams(&hub, &[]);
    let marks = HubMarks::new(hub);
    rt.block_on(marks.net(&legs));
    quote_leg(&senders, "SPY261016P00500000", 210, 220);
    quote_leg(&senders, "SPY261016P00495000", 110, 120);
    rt.block_on(settle("both legs quoted", || {
        holds_quote(&marks, "SPY261016P00500000") && holds_quote(&marks, "SPY261016P00495000")
    }));
    legs_reads(&lines);
    assert!(rt.block_on(marks.net(&legs)).is_some());
    assert_eq!(legs_reads(&lines), 0, "streamed");

    let _ = senders.lock().expect("the senders")["SPY261016P00495000"]
        .send(TickEvent::Lapsed("the vendor ended it".into()));
    rt.block_on(settle("the lapse unpriced the leg", || {
        !holds_quote(&marks, "SPY261016P00495000")
    }));
    assert!(rt.block_on(marks.net(&legs)).is_some());
    assert_eq!(legs_reads(&lines), 1, "a lapsed leg fell back");

    quote_leg(&senders, "SPY261016P00495000", 120, 130);
    rt.block_on(settle("the reopened leg quoted", || {
        holds_quote(&marks, "SPY261016P00495000")
    }));
    let (net, _) = rt.block_on(marks.net(&legs)).expect("a net");
    assert_eq!(net.bid, d(-1.0));
    assert_eq!(legs_reads(&lines), 0, "a fresh quote resumed the stream");
}

/// Alpaca quotes every leg, on two expiries, in one `options/snapshots` GET.
#[test]
fn alpaca_quotes_two_legs_in_one_request() {
    let (base, lines) = fake_vendor(4, |_| {
        (
            200,
            r#"{"snapshots":{
                "SPY261016P00500000":{"latestQuote":{"bp":2.1,"ap":2.2,"t":"2026-10-08T14:30:00Z"},
                    "impliedVolatility":0.2500000004123456,"greeks":{"delta":-0.4999999996}},
                "SPY261120P00495000":{"latestQuote":{"bp":1.1,"ap":1.2,"t":"2026-10-08T14:30:00Z"}}}}"#,
        )
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = hub_on(&rt, &base);
    let mut rows: Vec<taji_brokerage::chain::ChainRow> =
        ["SPY261016P00500000", "SPY261120P00495000"]
            .iter()
            .map(|c| taji_brokerage::chain::ChainRow::listing("SPY", c).expect("an option"))
            .collect();
    (hub.plugin(taji_alpaca::provider()).expect("registered"))
        .quote_legs(&hub.cx(taji_alpaca::provider()), &mut rows)
        .block()
        .expect("quoted");
    let asked: Vec<String> = lines.try_iter().collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with(
            "GET /v1beta1/options/snapshots?symbols=SPY261016P00500000%2CSPY261120P00495000&feed=opra "
        ),
        "{asked:?}"
    );
    assert_eq!(rows[1].ask, Some(rust_decimal::Decimal::new(12, 1)));
}

/// The point quoters are those with a point quote row: Databento, history
/// alone, neither answers a now `quotes` read nor quotes or nets.
/// TradeStation's real-time options come before Alpaca's delayed ones.
#[tokio::test]
async fn databento_never_quotes_now() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [], None);
    *lock(&hub.wanted) = vec![
        taji_databento::provider(),
        taji_alpaca::provider(),
        taji_tradestation::provider(),
    ];
    assert_eq!(
        super::quoters(&*hub, &put()).expect("quoters"),
        [taji_tradestation::provider(), taji_alpaca::provider()]
    );
    *lock(&hub.wanted) = vec![taji_databento::provider()];
    let now = Get::new(
        DataProduct::Quotes,
        vec!["option:SPY261016P00500000".parse().unwrap()],
        0,
    );
    assert!(
        hub.source(
            &now,
            source::span(&now),
            InstrumentClass::Option,
            &Policy::default()
        )
        .is_err()
    );
    assert!(super::quoters(&*hub, &put()).is_err());
}

/// An option's quote, and so its net, is the preferred provider's where it is
/// linked, IBKR too; with none preferred, the first linked one but IBKR.
#[tokio::test]
async fn the_preferred_provider_quotes_an_option() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [], None);
    *lock(&hub.wanted) = vec![taji_ibkr::provider(), taji_tradestation::provider()];
    let pick = || super::quoters(&*hub, &put()).expect("a provider")[0];
    assert_eq!(pick(), taji_tradestation::provider());
    std::fs::write(
        dir.path().join(PREFER_FILE),
        json!({"data": {"option": ["ibkr"]}}).to_string(),
    )
    .expect("prefer");
    assert_eq!(pick(), taji_ibkr::provider());
}

/// A hub with no provider linked answers no net, and a leg that is no option
/// is unspellable: both refusals, never a silence.
#[test]
fn an_unlinked_hub_and_a_non_option_leg_both_refuse_a_net() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let legs = snapshot_legs();
    let Err(no_source) = read_net(&*hub, &legs).block() else {
        panic!("a keyless hub answered a net");
    };
    assert!(
        matches!(&no_source, ReadError::NotServed { .. }),
        "{no_source:?}"
    );
    let mut equity = legs[0].clone();
    equity.instrument = taji_brokerage::intent::Instrument::Equity {
        symbol: "SPY".into(),
    };
    let Err(unspellable) = read_net(&*hub, &[equity]).block() else {
        panic!("an equity leg priced a net");
    };
    assert!(
        matches!(&unspellable, ReadError::BadAsk { .. }),
        "{unspellable:?}"
    );
}

/// A store-only tail is each symbol's newest `limit` stored rows at any age:
/// a symbol it holds none of is missing, and no vendor is asked.
#[test]
fn a_store_only_tail_is_the_stores_newest_rows() {
    let (base, lines) = fake_vendor(1, |_| (200, "{}"));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = hub_on(&rt, &base);
    let bars: Vec<OHLCV> = (0..3)
        .map(|i| OHLCV {
            time: MINUTE + i * 60,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0 + i as f64),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        })
        .collect();
    let series = Series {
        symbol: SYMBOL.into(),
        class: InstrumentClass::Equity,
        interval: Interval::OneMinute,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: EquitySession::Regular,
    };
    let fetch = Fetch {
        at_utc: MINUTE,
        from: MINUTE,
        to: MINUTE + 180,
        rows: 3,
        cost_usd: Decimal::ZERO,
    };
    hub.store
        .seed(
            &series,
            &bars,
            (MINUTE, MINUTE + 180),
            false,
            fetch,
            None,
            None,
        )
        .expect("the bars are stored");
    let ask = Get {
        timeframe: Some(Timeframe::OneMinute),
        limit: Some(2),
        ..Get::new(
            DataProduct::Bars,
            vec![item(SYMBOL), "equity:MSFT".parse().unwrap()],
            taji_types::clock::now().as_second(),
        )
    };
    let answer = hub
        .fetch_cut(&ask, &store_only())
        .block()
        .expect("an answer");
    assert_eq!(answer.parts.len(), 1, "{answer:?}");
    let part = &answer.parts[0];
    assert_eq!(
        (part.symbol.clone(), part.provider, part.source),
        (
            Some(item(SYMBOL)),
            Some(taji_alpaca::provider()),
            Source::Store
        )
    );
    let times: Vec<i64> = bars_of(part).iter().map(|bar| bar.time).collect();
    assert_eq!(times, [MINUTE + 60, MINUTE + 120]);
    assert_eq!(answer.missing.len(), 1);
    assert_eq!(answer.missing[0].symbol.to_string(), "equity:MSFT");
    assert!(
        matches!(answer.missing[0].error, ReadError::NotServed { .. }),
        "{:?}",
        answer.missing[0]
    );
    assert!(lines.try_iter().next().is_none(), "a vendor was asked");
}

/// The store's newest row is the minute still forming: a tail of `limit 1`
/// answers the closed minute before it, not nothing.
#[test]
fn a_tail_skips_the_forming_row_before_the_limit() {
    let (base, _lines) = fake_vendor(1, |_| (200, "{}"));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = hub_on(&rt, &base);
    let forming = MINUTE;
    hold_in(&hub, forming);
    stored_minutes(&hub.store, SYMBOL, &[forming - 60, forming]);
    let ask = Get {
        timeframe: Some(Timeframe::OneMinute),
        limit: Some(1),
        ..Get::new(DataProduct::Bars, vec![item(SYMBOL)], hub.wall())
    };
    let answer = hub
        .fetch_cut(&ask, &store_only())
        .block()
        .expect("an answer");
    assert_eq!(answer.parts.len(), 1, "{answer:?}");
    let times: Vec<i64> = bars_of(&answer.parts[0])
        .iter()
        .map(|bar| bar.time)
        .collect();
    assert_eq!(times, [forming - 60]);
}

fn store_only() -> Policy {
    Policy {
        store_only: true,
        ..Policy::default()
    }
}

/// A plane with no hub behind it (`Local`, a snapshot boot) answers
/// `get/bars` uncut: a stored forming minute is still in the body.
#[test]
fn a_hubless_planes_bars_keep_the_forming_row() {
    struct Held(Store);
    #[async_trait::async_trait]
    impl HistoryPlane for Held {
        async fn fetch(&self, g: &Get, policy: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            read::held_bars_at(&self.0, g, policy, g.at.is_some(), MINUTE + 1)
        }
    }
    let (_tmp, store) = store();
    let forming = MINUTE;
    stored_minutes(&store, SYMBOL, &[forming - 60, forming]);
    let plane = Held(store);
    let ask = products::Unit {
        product: DataProduct::Bars,
        class: InstrumentClass::Equity,
        asked: Some(item(SYMBOL)),
        from: Some(forming - 60),
        to: Some(forming + 60),
        limit: None,
        words: BTreeMap::from([("timeframe".into(), "1m".into())]),
        refresh: false,
    };
    let part = wire_bars(&plane, &ask, None)
        .block()
        .expect("the stored bars");
    assert_eq!(
        bars_of(&part)
            .iter()
            .map(|bar| bar.time)
            .collect::<Vec<_>>(),
        [forming - 60, forming],
        "{part:?}"
    );
}

/// A caller asks for history from a thread inside no runtime at all (the runner's
/// `off_runtime`), and the Alpaca client it needs spawns its request
/// reporter on the ambient runtime. Built on the caller's thread that panics "there is no
/// reactor running" and takes the seat with it, so the hub builds every
/// client inside its own runtime.
#[test]
fn a_rest_client_builds_on_a_thread_inside_no_runtime() {
    let dir = tempfile::tempdir().expect("a state dir");
    // The vault-absent `.env` fallback: a fake pair, no vault, no network.
    std::fs::write(
        dir.path().join(".env"),
        "ALPACA_API_KEY=PA1EXAMPLE01\nALPACA_API_SECRET=not-a-secret\n",
    )
    .expect("the fallback pair");

    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(Vec::new()),
        runtime: rt.handle().clone(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(super::Vendors::builtin().seat().0),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::default(),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.path().to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(Vec::new()),
        seats: Mutex::new(Vec::new()),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.path().join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });

    // Boot's seat admits the pair; no row links the venue, so it builds nothing.
    hub.reseat(taji_alpaca::provider());
    // A bare thread, exactly as `off_runtime` spawns one.
    let asked = std::thread::spawn(move || hub.bars_client(taji_alpaca::provider()).is_ok())
        .join()
        .expect("the client build must not panic the thread");
    assert!(asked, "the fallback pair builds a client");
}

/// A credential change re-seats the root with a NEW hub — the running one holds
/// the old key — and the old one must leave nothing of the vendor session
/// behind: a key gets ONE stream connection, and the old socket still open made
/// the new dial answer 406 (measured 2026-09-17, two signings ten seconds
/// apart). The hub's own claim is narrower than the socket's: nothing it
/// spawned outlives it holding the client.
#[tokio::test]
async fn a_re_seat_leaves_no_live_session_behind() {
    let gone = Arc::new(AtomicBool::new(false));
    let hub = hub_over(FakeStream::watched(&gone));
    let bars = attach(&hub, SYMBOL, Policy::default()).expect("the upstream");
    settle("the relay subscribed", || !hub.rows().is_empty()).await;

    // What a re-seat does: the runners stop (their `Feed`s drop) and the old hub
    // is replaced.
    drop(bars);
    drop(hub);

    settle("the vendor client dropped", || gone.load(Ordering::Relaxed)).await;
}

/// The row says what ARRIVED. A socket that subscribed and never delivered a
/// bar reads `bars: 0`, and one being re-dialed does not read `live` — the two
/// facts nothing else on the wire tells apart (`live`, `consumers 2`, and no
/// minutes entry). Its opening and each re-dial's start and end are told
/// ([`Hub::on_moved`]) by when a row reads them; a bar is not.
#[tokio::test]
async fn the_row_says_what_arrived_and_whether_the_socket_is_up() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    hub.on_moved({
        let told = told.clone();
        Arc::new(move || {
            told.fetch_add(1, Ordering::SeqCst);
        })
    });
    let told = || told.load(Ordering::SeqCst);
    let _bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    assert_eq!(told(), 1, "told as it opened");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    let rows = hub.rows();
    assert_eq!(rows[0].bars, 0, "nothing has arrived yet: {rows:?}");
    assert_eq!(rows[0].last_bar_utc, None, "{rows:?}");
    assert_eq!(rows[0].status, UpstreamStatus::Live);

    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    // The vendor's next window is what proves the first one closed.
    vendor.publish(FakeStream::closed_bar(MINUTE + 60, 12.75));
    settle("the bars were counted", || hub.rows()[0].bars == 2).await;
    let rows = hub.rows();
    assert_eq!(rows[0].last_bar_utc, Some(MINUTE + 60), "{rows:?}");
    assert_eq!(told(), 1, "a bar is no move");

    // The provider is re-dialing: no bar can arrive until it lands, so the row
    // must not claim a feed.
    vendor.announce(taji_brokerage::StreamStatus::Reconnecting);
    settle("the row followed the rail", || {
        hub.rows()[0].status == UpstreamStatus::Dialing
    })
    .await;
    assert_eq!(told(), 2, "told as it began re-dialing");
    vendor.announce(taji_brokerage::StreamStatus::Connected);
    settle("the socket landed", || {
        hub.rows()[0].status == UpstreamStatus::Live
    })
    .await;
    assert_eq!(told(), 3, "told as it landed");
}

/// Each socket reports on its own rail: the crypto socket going dark lapses
/// the crypto wire alone, and the equity wire beside it stays live.
#[tokio::test]
async fn a_crypto_disconnect_is_not_seen_on_an_equity_wire() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let _equity = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    let _pair = attach(&hub, "BTC/USD", Policy::default()).expect("linked");
    settle("both relays subscribed", || vendor.asked().len() == 2).await;

    vendor.announce_crypto(taji_brokerage::StreamStatus::Disconnected);
    let status = |symbol: &str| {
        hub.rows()
            .into_iter()
            .find(|row| row.symbol == symbol)
            .map(|row| row.status)
    };
    settle("the crypto wire lapsed", || {
        status("crypto:BTC/USD") == Some(UpstreamStatus::Lapsed)
    })
    .await;
    assert_eq!(status(SHOWN), Some(UpstreamStatus::Live));
}

/// A re-seat over the same rows carries the hub itself: the vendor client is
/// not dropped and the upstream keeps the watermark it has counted. A row set
/// that adds a provider carries too (a first link beside the sim row keeps
/// its hub), the unlock seating it; one that no longer wants a
/// provider this hub links carries nothing.
#[tokio::test]
async fn a_carried_hub_keeps_its_upstream() {
    let dir = tempfile::tempdir().expect("a temp state dir");
    let gone = Arc::new(AtomicBool::new(false));
    let vendor = FakeStream::watched(&gone);
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(vec![(taji_alpaca::provider(), vendor.clone())]),
        runtime: tokio::runtime::Handle::current(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(super::Vendors::builtin().seat().0),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::default(),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.path().to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(vec![taji_alpaca::provider()]),
        seats: Mutex::new(vec![taji_alpaca::provider()]),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.path().join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });
    hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(true));
    let _bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    vendor.publish(FakeStream::closed_bar(MINUTE + 60, 12.75));
    settle("the bars were counted", || hub.rows()[0].bars == 2).await;
    let before = hub.rows();

    let paper = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    assert!(
        hub.carries(std::slice::from_ref(&paper), dir.path(), None),
        "the same rows want the same upstream",
    );
    let after = hub.rows();
    assert_eq!(after[0].since, before[0].since, "{after:?}");
    assert_eq!(after[0].bars, 2, "{after:?}");
    assert!(
        !gone.load(Ordering::Relaxed),
        "the vendor client was dropped"
    );

    let ts = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM1",
        "",
        "ts",
    )
    .expect("the sim row");
    assert!(
        hub.carries(&[paper, ts.clone()], dir.path(), None),
        "a provider the rows add is the unlock's to seat",
    );
    assert!(
        !hub.carries(&[ts], dir.path(), None),
        "a provider the rows dropped is a new hub",
    );
}

/// A credential change kept the hub's client
/// on the old key, so nothing could carry it. A relink drops the venue's
/// client and lapses its wires, the old client gone with its socket; the
/// venue stays wanted while a row links it, and no client is built off a
/// record the vault does not hold, which no new hub could build either, so
/// the hub still carries.
#[tokio::test]
async fn a_relinked_venue_drops_its_client_and_lapses_its_wires() {
    let dir = tempfile::tempdir().expect("a temp state dir");
    let gone = Arc::new(AtomicBool::new(false));
    let vendor = FakeStream::watched(&gone);
    let hub = Hub::new(
        vec![(
            taji_alpaca::provider(),
            vendor.clone() as Arc<dyn LiveStream>,
        )],
        tokio::runtime::Handle::current(),
    );
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.path().to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    drop(vendor);
    hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(true));
    let paper = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let mut open = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    assert_eq!(open.provider(), taji_alpaca::provider());

    hub.relink_venue(taji_alpaca::venue(), None);
    settle("the lapse was announced", || !open.is_empty()).await;
    assert!(
        matches!(&open.drain()[..], [Update::Lapsed { reason, .. }]
            if reason == "the alpaca credential changed"),
        "the open upstream did not lapse"
    );
    settle("the old client dropped", || gone.load(Ordering::Relaxed)).await;
    assert!(hub.seated_stream(taji_alpaca::provider()).is_none());
    assert!(
        hub.carries(std::slice::from_ref(&paper), dir.path(), None),
        "a wanted venue with no record and no client carries",
    );
}

/// A relink over a rotated pair builds the venue's client off the new
/// record, one client on the provider, the old one dropped before any new
/// socket can dial: two sockets on one key is the 406 (`TradingBridge`).
#[test]
fn a_relinked_venue_builds_its_client_off_the_new_record() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let seal = |key: &str| {
        assert!(taji_secrets::pair::store(
            Some(&pass),
            taji_alpaca::venue().wire(),
            key,
            "not-a-secret",
        ));
    };
    seal("PK00000000000001");
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.path().to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    hub.unlocked(Some(&pass));
    let old = Arc::downgrade(&hub.seated_stream(taji_alpaca::provider()).expect("seated"));
    assert!(old.upgrade().is_some());

    seal("PK00000000000002");
    hub.relink_venue(taji_alpaca::venue(), Some(&pass));
    assert!(old.upgrade().is_none(), "the old client is gone");
    assert!(
        hub.seated_stream(taji_alpaca::provider()).is_some(),
        "rebuilt"
    );
    assert_eq!(
        lock(&hub.clients)
            .iter()
            .filter(|(p, _)| *p == taji_alpaca::provider())
            .count(),
        1
    );
    assert!(
        lock(&hub.rest).contains_key(&taji_alpaca::provider()),
        "the one client seated"
    );
}

/// A Databento key sealed while the hub runs is seated as boot seats one: the
/// tier off the probe, and a history ask named to Databento routed to it —
/// metered, so the uncovered span is `fetch_first` rather than `not_linked`.
#[test]
fn a_databento_key_linked_while_running_is_read_without_a_relaunch() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = databento_unlinked(&rt, dir.path());
    let ask = Unit {
        product: DataProduct::Bars,
        class: InstrumentClass::Future,
        asked: Some("future:ESZ26".parse().unwrap()),
        from: Some(MINUTE),
        to: Some(MINUTE + 3_600),
        limit: None,
        words: std::collections::BTreeMap::from([("timeframe".into(), "1m".into())]),
        refresh: false,
    };
    // The wire refuses an unlinked pin before the read; the hub's own
    // judgement of it is `source`'s.
    let databento = Policy {
        provider: Some(taji_databento::provider()),
        ..Policy::default()
    };
    let source = || {
        let g = as_get(&ask);
        hub.source(&g, source::span(&g), InstrumentClass::Future, &databento)
    };
    assert!(
        matches!(
            source(),
            Err(ReadError::NotLinked {
                provider: p,
                ..
            }) if p == taji_databento::provider()
        ),
        "{:?}",
        source()
    );

    hub.link_probed(taji_databento::provider(), Some(&pass));
    let tier = link_tier(
        &Vendors::builtin(),
        Some(&hub),
        taji_databento::provider(),
        &hub.grants(),
    );
    assert_eq!(tier, Some("plan"));
    assert_eq!(
        hub.linked(),
        [taji_databento::provider(), taji_alpaca::provider()]
    );
    assert_eq!(source(), Ok(vec![taji_databento::provider()]));
    let routed = wire_bars(&*hub, &ask, Some(taji_databento::provider())).block();
    assert!(
        matches!(
            routed,
            Err(ReadError::FetchFirst {
                provider: p,
                ..
            }) if p == taji_databento::provider()
        ),
        "{routed:?}"
    );
}

/// An unlock while Databento is linked leaves its seat as it was: the stream
/// client seated at the link, first in the linked order, and every grant a
/// probe wrote since, a class the link's own answer did not cover included.
#[test]
fn an_unlock_keeps_a_linked_databento_seat_and_its_grants() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let equity = vec![(InstrumentClass::Equity, Access::Realtime)];
    let (hub, pass) = databento_unlinked_answering(&rt, dir.path(), equity);
    hub.link_probed(taji_databento::provider(), Some(&pass));
    // A later probe granted futures, which the link's own answer did not.
    let futures = [(InstrumentClass::Future, Access::Realtime)];
    hub.seat_grants(
        taji_databento::provider(),
        taji_databento::source::plan(&futures),
    );
    let stream = hub
        .seated_stream(taji_databento::provider())
        .expect("its stream");
    let access = |hub: &Hub, class| hub.grants().access(taji_databento::provider(), class, None);
    assert_eq!(
        access(&hub, InstrumentClass::Future),
        Some(Access::Realtime)
    );

    hub.unlocked(Some(&pass));
    let after = hub
        .seated_stream(taji_databento::provider())
        .expect("its stream");
    assert!(Arc::ptr_eq(&stream, &after), "the stream is not rebuilt");
    assert_eq!(hub.linked().first(), Some(&taji_databento::provider()));
    for class in [InstrumentClass::Equity, InstrumentClass::Future] {
        assert_eq!(access(&hub, class), Some(Access::Realtime), "{class:?}");
    }
}

/// A hub booted locked over `dir` registering `databento` alone, its key
/// sealed and the vault then opened, so Databento is linked and probed.
fn databento_linked(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    databento: taji_databento::source::Databento,
) -> (Arc<Hub>, Arc<UnlockedVault>) {
    let (hub, pass) = locked_hub(rt, dir, vec![Arc::new(databento)]);
    let id = taji_secrets::ProviderId::new("databento").expect("an id");
    pass.store(
        &id,
        &SecretBytes::from_slice(b"test-databento-key-link-00000000"),
    )
    .expect("the key sealed");
    hub.unlocked(Some(&pass));
    assert_eq!(hub.linked(), [taji_databento::provider()]);
    (hub, pass)
}

/// The vault locks in place: Databento's product reads, its chains and a
/// quoted cost each read the key anew, so they refuse and the vendor hears
/// nothing; its bars read on through the client seated, and the hub withholds
/// Databento as a vault-locked provider.
#[test]
fn a_vault_locked_in_place_refuses_databentos_product_reads() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let answers = vec![(InstrumentClass::Future, Access::Realtime)];
    let databento = taji_databento::source::Databento::at(&server.uri(), answers);
    let (hub, pass) = databento_linked(&rt, dir.path(), databento);
    assert_eq!(hub.withheld(), [], "open, nothing is held back");

    pass.lock();
    let source = hub
        .plugin(taji_databento::provider())
        .expect("registered")
        .clone();
    let cx = hub.cx(taji_databento::provider());
    let unit = |product, class, asked: &str| Unit {
        product,
        class,
        asked: Some(asked.parse().expect("an item")),
        from: Some(MINUTE),
        to: Some(MINUTE + 86_400),
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    };
    let statistics = unit(
        DataProduct::Statistics,
        InstrumentClass::Future,
        "future:ESZ26",
    );
    let chain = unit(DataProduct::Chains, InstrumentClass::Option, "equity:PFE");
    for ask in [&statistics, &chain] {
        let raw = rt.block_on(plugin::Source::raw_read(&*source, &cx, ask));
        assert!(
            matches!(raw, Some(Err(VendorError::NoStoredCredentials))),
            "{:?}: {raw:?}",
            ask.product
        );
    }
    let read = rt.block_on(plugin::Source::read(&*source, &cx, &statistics));
    assert!(
        matches!(read, Err(VendorError::NoStoredCredentials)),
        "{read:?}"
    );
    let cost = rt.block_on(plugin::Source::cost(&*source, &cx, &statistics));
    assert!(
        matches!(cost, Err(VendorError::NoStoredCredentials)),
        "{cost:?}"
    );
    let heard = rt.block_on(server.received_requests()).expect("recorded");
    assert!(heard.is_empty(), "the vendor heard {}", heard.len());

    assert!(
        hub.bars_client(taji_databento::provider()).is_ok(),
        "bars read on"
    );
    assert_eq!(hub.withheld(), [taji_databento::provider()]);
}

/// A hub with Databento linked carries across a re-seat whose session holds
/// the key, and not across one whose vault is locked: the key no longer reads.
#[test]
fn a_linked_databento_carries_only_while_its_key_reads() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let answers = vec![(InstrumentClass::Future, Access::Realtime)];
    let databento = taji_databento::source::Databento::answering(answers);
    let (hub, pass) = databento_linked(&rt, dir.path(), databento);
    assert!(hub.carries(&[], dir.path(), Some(&pass)), "the key reads");
    assert!(!hub.carries(&[], dir.path(), None), "no session");
    pass.lock();
    assert!(
        !hub.carries(&[], dir.path(), Some(&pass)),
        "the vault locked"
    );
}

/// The vault locks in place: a history client asked anew refuses as the
/// product reads do, though the seated login's values stay in the table.
#[test]
fn a_vault_locked_in_place_refuses_databentos_history_reads() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let answers = vec![(InstrumentClass::Future, Access::Realtime)];
    let databento = taji_databento::source::Databento::answering(answers);
    let (hub, pass) = databento_linked(&rt, dir.path(), databento);
    let source = hub
        .plugin(taji_databento::provider())
        .expect("registered")
        .clone();
    let cx = hub.cx(taji_databento::provider());
    let _inside = rt.enter();
    assert!(
        plugin::Source::history(&*source, &cx).is_ok(),
        "open, it reads"
    );
    pass.lock();
    let history = plugin::Source::history(&*source, &cx);
    assert!(
        matches!(history, Err(VendorError::NoStoredCredentials)),
        "{:?}",
        history.err()
    );
}

/// The data-key login the hub seated Databento on.
fn databento_seated_login(hub: &Hub) -> Option<taji_brokerage::egress::Login> {
    hub.egress().login("databento", "databento")
}

/// A key the link's check accepted is the very login the link then seats,
/// and the check's own record goes when its `Checked` drops; a refused
/// check's record goes the same way and leaves the seat as it was.
#[test]
fn a_checked_databento_key_and_its_seat_are_one_login() {
    use wiremock::matchers::path;
    use wiremock::{Mock, ResponseTemplate};
    const KEY: &str = "test-databento-key-check-0000000";
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    rt.block_on(
        Mock::given(path("/v0/metadata.get_cost"))
            .respond_with(ResponseTemplate::new(200).set_body_string("0.0123"))
            .mount(&server),
    );
    let answers = vec![(InstrumentClass::Future, Access::Realtime)];
    let databento = taji_databento::source::Databento::at(&server.uri(), answers);
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![Arc::new(databento)]);
    hub.unlocked(Some(&pass));
    let checking = |hub: &Hub| hub.egress().login("databento", crate::creds::CHECKING);

    let (verdict, plan, record) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_databento::provider(),
        KEY,
        Some(&hub),
    )
    .expect("databento checks a key");
    assert_eq!((verdict, plan), (KeyVerdict::Accepted, None));
    let checked = checking(&hub).expect("the checked key is held until it is seated");
    let id = taji_secrets::ProviderId::new("databento").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(KEY.as_bytes()))
        .expect("the key sealed");
    hub.link_probed(taji_databento::provider(), Some(&pass));
    let seated = databento_seated_login(&hub).expect("seated");
    assert_eq!(seated.id(), checked.id());
    drop((record, checked));
    assert!(checking(&hub).is_none());

    let (verdict, _, refused) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_databento::provider(),
        "db-FAKE-0000",
        Some(&hub),
    )
    .expect("databento checks a key");
    assert!(matches!(verdict, KeyVerdict::Refused(_)), "{verdict:?}");
    drop(refused);
    assert!(checking(&hub).is_none());
    assert_eq!(
        databento_seated_login(&hub).map(|login| login.id().clone()),
        Some(seated.id().clone())
    );
}

/// An unlinked key's record leaves the table, and the seat with it.
#[test]
fn an_unlinked_databento_key_leaves_the_table() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let answers = vec![(InstrumentClass::Future, Access::Realtime)];
    let databento = taji_databento::source::Databento::answering(answers);
    let (hub, pass) = databento_linked(&rt, dir.path(), databento);
    assert!(databento_seated_login(&hub).is_some(), "seated");
    let id = taji_secrets::ProviderId::new("databento").expect("an id");
    pass.delete(&id).expect("the key deleted");
    hub.unlink_data(taji_databento::provider());
    assert!(databento_seated_login(&hub).is_none());
    assert!(hub.seated_stream(taji_databento::provider()).is_none());
}

/// The vault locks in place: the seated stream and its login's values stay,
/// so an open session streams on and a new tick ask opens on it.
#[test]
fn a_databento_stream_stays_seated_after_the_vault_locks() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let answers = vec![(InstrumentClass::Future, Access::Realtime)];
    let databento = taji_databento::source::Databento::answering(answers);
    let (hub, pass) = databento_linked(&rt, dir.path(), databento);
    pass.lock();
    let source = hub.plugin(taji_databento::provider()).expect("registered");
    assert!(source.stream_spend().is_some());
    assert!(databento_seated_login(&hub).is_some());
}

/// The `option_flow` rows of `batch` as JSON objects: decimals as their
/// shortest text, a date as `YYYY-MM-DD`, a null as null.
fn option_flow_json(batch: &arrow::array::RecordBatch) -> Vec<Value> {
    use arrow::array::{Array, AsArray};
    use arrow::datatypes::{DataType, Date32Type, Decimal128Type, Int64Type};
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).expect("a date");
    (0..batch.num_rows())
        .map(|i| {
            let mut row = serde_json::Map::new();
            for (field, column) in batch.schema().fields().iter().zip(batch.columns()) {
                let cell = if column.is_null(i) {
                    Value::Null
                } else {
                    match column.data_type() {
                        DataType::Utf8 => json!(column.as_string::<i32>().value(i)),
                        DataType::Int64 => json!(column.as_primitive::<Int64Type>().value(i)),
                        DataType::Boolean => json!(column.as_boolean().value(i)),
                        DataType::Date32 => {
                            let days = column.as_primitive::<Date32Type>().value(i);
                            json!((epoch + chrono::Duration::days(days.into())).to_string())
                        }
                        DataType::Decimal128(..) => json!(
                            taji_brokerage::read::dec_at(
                                column.as_primitive::<Decimal128Type>(),
                                i
                            )
                            .expect("not null")
                            .to_string()
                        ),
                        DataType::List(_) => json!(
                            column
                                .as_list::<i32>()
                                .value(i)
                                .as_string::<i32>()
                                .iter()
                                .collect::<Vec<_>>()
                        ),
                        other => panic!("{}: {other:?}", field.name()),
                    }
                };
                row.insert(field.name().clone(), cell);
            }
            Value::Object(row)
        })
        .collect()
}

/// A one-part `option_flow` answer: its part and its rows as [`option_flow_json`].
fn option_flow_part(answer: Answer) -> (Part, Vec<Value>) {
    let [part] = <[Part; 1]>::try_from(answer.parts).unwrap_or_else(|p| panic!("one part: {p:?}"));
    assert!(answer.missing.is_empty(), "{:?}", answer.missing);
    let rows = option_flow_json(part.rows.batch().expect("a batch"));
    (part, rows)
}

/// `Row`'s key, then the contract.
/// A row's place: its stamps and contract, then its price and size, since a
/// contract prints several times in one nanosecond.
fn flow_order(row: &Value) -> (i64, i64, String, Decimal, Decimal) {
    let decimal = |field: &str| {
        let text = row[field].as_str().unwrap_or_else(|| panic!("{field}"));
        <Decimal as std::str::FromStr>::from_str(text).expect("a decimal")
    };
    (
        row["ts_event"].as_i64().expect("ts_event"),
        row["ts_init"].as_i64().expect("ts_init"),
        row["contract"].as_str().expect("contract").to_owned(),
        decimal("price"),
        decimal("size"),
    )
}

/// An hour of SPY option prints bought from a local Databento (`tcbbo` and
/// its `definition`, each once), classed by the hub, equals the fixture's
/// own classification, which `classify.py` computes from the same DBN with
/// the vendor's package: the synthetic hour, and a recorded one where
/// `recorded/` is held.
#[test]
fn option_flow_over_a_recorded_hour_equals_the_fixtures_classification() {
    use std::str::FromStr;
    use wiremock::matchers::{body_string_contains, path};
    use wiremock::{Mock, ResponseTemplate};
    const ROOT: &str = concat!(
        env!("TAJI_CHECKOUT"),
        "/plugins/databento/tests/option_flow/"
    );
    const DECIMALS: [&str; 7] = [
        "strike",
        "price",
        "size",
        "bid",
        "ask",
        "multiplier",
        "premium",
    ];
    let fixtures: Vec<&str> = ["synthetic", "recorded"]
        .into_iter()
        .filter(|name| Path::new(&format!("{ROOT}{name}")).is_dir())
        .collect();
    assert!(fixtures.contains(&"synthetic"), "{fixtures:?}");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    for name in fixtures {
        let dir = PathBuf::from(format!("{ROOT}{name}"));
        // The gateway's body is zstd; a recorded file may already be.
        let dbn = |schema: &str| {
            let file = std::fs::read_dir(&dir)
                .expect("the fixture")
                .map(|entry| entry.expect("an entry").path())
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(&format!("{schema}.dbn")))
                })
                .unwrap_or_else(|| panic!("{name}: no {schema}.dbn"));
            let bytes = std::fs::read(file).expect("readable");
            if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
                bytes
            } else {
                zstd::encode_all(&bytes[..], 0).expect("zstd")
            }
        };
        let json_of = |file: &str| -> Value {
            serde_json::from_slice(&std::fs::read(dir.join(file)).expect("readable")).expect("json")
        };
        let span = json_of("span.json");
        let (from, to) = (span["from"].as_i64().unwrap(), span["to"].as_i64().unwrap());

        let server = rt.block_on(wiremock::MockServer::start());
        rt.block_on(async {
            for mock in [
                Mock::given(path("/v0/metadata.list_datasets"))
                    .respond_with(ResponseTemplate::new(200).set_body_string(r#"["OPRA.PILLAR"]"#)),
                Mock::given(path("/v0/metadata.get_dataset_range")).respond_with(
                    ResponseTemplate::new(200).set_body_string(
                        r#"{"start":"2013-04-01T00:00:00.000000000Z","end":"2030-01-01T00:00:00.000000000Z","schema":{}}"#,
                    ),
                ),
                Mock::given(path("/v0/metadata.get_cost"))
                    .respond_with(ResponseTemplate::new(200).set_body_string("0.01")),
            ] {
                mock.mount(&server).await;
            }
            for schema in ["tcbbo", "definition"] {
                Mock::given(path("/v0/timeseries.get_range"))
                    .and(body_string_contains(format!("schema={schema}")))
                    .respond_with(ResponseTemplate::new(200).set_body_bytes(dbn(schema)))
                    .expect(1)
                    .mount(&server)
                    .await;
            }
        });

        let state = tempfile::tempdir().expect("a state dir");
        let databento = taji_databento::source::Databento::at(
            &server.uri(),
            vec![(InstrumentClass::Option, Access::Realtime)],
        );
        let (hub, _pass) = databento_linked(&rt, state.path(), databento);
        let ask = Get {
            from: Some(from),
            ..Get::new(
                DataProduct::OptionFlow,
                vec![span["symbols"].as_str().unwrap().parse().expect("an item")],
                to,
            )
        };
        let policy = Policy {
            buy: true,
            provider: Some(taji_databento::provider()),
            lane: taji_brokerage::read::Lane::Bulk,
            ..Policy::default()
        };
        let answer = HistoryPlane::fetch(&*hub, &ask, &policy, &Paid::default())
            .block()
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (part, mut got) = option_flow_part(answer);
        assert_eq!(part.provider, Some(taji_databento::provider()), "{name}");
        assert!(!part.clamped, "{name}");

        let Value::Array(mut want) = json_of("expected.json") else {
            panic!("{name}: expected.json is no array")
        };
        for row in &mut want {
            for field in DECIMALS {
                if let Some(text) = row[field].as_str() {
                    let text = Decimal::from_str(text).expect("a decimal").normalize();
                    row[field] = json!(text.to_string());
                }
            }
        }
        got.sort_by_key(flow_order);
        want.sort_by_key(flow_order);
        assert_eq!(got.len(), want.len(), "{name}: row count");
        for (g, w) in got.iter().zip(&want) {
            let at = format!("{name}: {} at {}", w["contract"], w["ts_init"]);
            assert_eq!(
                g.as_object().map(|o| o.keys().collect::<Vec<_>>()),
                w.as_object().map(|o| o.keys().collect::<Vec<_>>()),
                "{at}: columns"
            );
            for (field, expected) in w.as_object().expect("an object") {
                assert_eq!(&g[field], expected, "{at}: {field}");
            }
        }
        rt.block_on(server.verify());
    }
}

/// An unpinned read whose one server is metered and holds nothing of the span
/// is `fetch_first` without `buy`, bars and a native product alike.
#[test]
fn an_unpaid_metered_read_without_buy_is_fetch_first() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = databento_unlinked(&rt, dir.path());
    hub.link_probed(taji_databento::provider(), Some(&pass));
    for (product, timeframe) in [
        (DataProduct::Bars, Some(Timeframe::OneMinute)),
        (DataProduct::Trades, None),
    ] {
        let ask = Get {
            class: Some(InstrumentClass::Future),
            timeframe,
            from: Some(MINUTE),
            ..Get::new(
                product,
                vec!["future:ESZ26".parse().unwrap()],
                MINUTE + 3_600,
            )
        };
        let read = sole_part(hub.fetch_cut(&ask, &Policy::default()).block());
        assert!(
            matches!(
                read,
                Err(ReadError::FetchFirst {
                    provider: p,
                    from: MINUTE,
                    ..
                }) if p == taji_databento::provider()
            ),
            "{product:?}: {read:?}"
        );
    }
}

/// A future whose one statistics and bars source is Databento has no
/// previous settlement off `quotes::day`, and nothing was bought for it.
#[test]
fn a_quotes_day_on_databento_alone_buys_nothing() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = databento_unlinked(&rt, dir.path());
    hub.link_probed(taji_databento::provider(), Some(&pass));
    let now = jiff::Timestamp::from_second(1_792_000_000).expect("an instant");
    let day = crate::quotes::day(&*hub, &item("ESZ26"), now)
        .block()
        .expect("no read failed");
    assert_eq!((day.prev_close, day.regular_close), (None, None));
    assert_eq!(hub.store.spend(), Decimal::ZERO, "no purchase");
    let settlements = Get {
        class: Some(InstrumentClass::Future),
        from: Some(now.as_second() - 864_000),
        ..Get::new(
            DataProduct::Statistics,
            vec!["future:ESZ26".parse().unwrap()],
            now.as_second(),
        )
    };
    let read = sole_part(hub.fetch_cut(&settlements, &Policy::default()).block());
    assert!(
        matches!(
            read,
            Err(ReadError::FetchFirst {
                provider: p,
                ..
            }) if p == taji_databento::provider()
        ),
        "Databento passed over: {read:?}"
    );
}

/// Before an equity's regular close its day needs no bar of the session
/// running: a second `quotes::day` that session is the store's, its vendor
/// asked once, so a list's day figures are read once a member a session.
#[test]
fn a_quotes_day_mid_session_is_read_once() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let vendor = Arc::new(FakeHistory::new());
    let (_tmp, store) = store();
    let hub = alpaca_store_hub(&rt, &store);
    hub.seat(taji_alpaca::provider(), vendor.clone());
    let at = |s: i64| jiff::Timestamp::from_second(s).expect("an instant");
    for now in [MINUTE, MINUTE + 3_600] {
        hub.clock_at(now);
        rt.block_on(crate::quotes::day(&*hub, &item("AAPL"), at(now)))
            .expect("no read failed");
        hub.store.settled().expect("the fetch stored");
    }
    assert_eq!(
        vendor.asked(),
        [("equity:AAPL".to_string(), Timeframe::Daily)],
        "the second day read asked the vendor again"
    );
}

/// A pinned metered read fetches an uncovered span only as a buy: without
/// `buy` it is `fetch_first` and the vendor is not asked.
#[test]
fn a_pinned_metered_read_fetches_only_with_buy() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let databento = Arc::new(FakeHistory::new());
    hub.seat(taji_databento::provider(), databento.clone());
    let ask = HistoryAsk {
        item: it("future:ESZ26"),
        timeframe: Timeframe::OneMinute,
        from: MINUTE,
        to: MINUTE + 3_600,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    };
    let asked = bars_get(std::slice::from_ref(&ask));
    let pin = pinned(Some(taji_databento::provider()));
    let refused = sole_part(hub.fetch_cut(&asked, &pin).block());
    assert!(
        matches!(
            refused,
            Err(ReadError::FetchFirst {
                provider: p,
                ..
            }) if p == taji_databento::provider()
        ),
        "{refused:?}"
    );
    assert!(databento.asked().is_empty(), "no vendor ask without buy");
    let bought =
        sole_part(hub.fetch_cut(&asked, &Policy { buy: true, ..pin }).block()).expect("the buy");
    assert_eq!(bought.provider, Some(taji_databento::provider()));
    assert_eq!(
        databento.asked(),
        [("future:ESZ26".to_string(), Timeframe::OneMinute)]
    );
}

/// A metered series holding two spans with a hole between them: a read over
/// both without `buy` is `fetch_first` for the hole, asks no vendor, and its
/// `dry_run` prices the hole rather than calling the span held.
#[test]
fn a_metered_hole_inside_held_is_fetch_first_and_priced() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let databento = Arc::new(FakeHistory::new());
    hub.seat(taji_databento::provider(), databento.clone());
    let series = super::Series {
        symbol: "ESZ26".into(),
        class: InstrumentClass::Future,
        interval: Interval::OneMinute,
        adjustment: Adjustment::Raw,
        provider: taji_databento::provider(),
        session: EquitySession::Regular,
    };
    for (from, to) in [(D0, D0 + 10 * DAY), (D0 + 20 * DAY, D0 + 30 * DAY)] {
        store
            .seed(
                &series,
                &[],
                (from, to),
                false,
                Fetch {
                    at_utc: to,
                    from,
                    to,
                    rows: 0,
                    cost_usd: Decimal::ONE,
                },
                None,
                None,
            )
            .expect("the held span");
    }
    let ask = HistoryAsk {
        item: it("future:ESZ26"),
        timeframe: Timeframe::OneMinute,
        from: D0,
        to: D0 + 30 * DAY,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    };
    let asked = bars_get(std::slice::from_ref(&ask));
    let pin = pinned(Some(taji_databento::provider()));
    let refused = sole_part(hub.fetch_cut(&asked, &pin).block());
    assert!(
        matches!(
            refused,
            Err(ReadError::FetchFirst {
                provider: p,
                from,
                to,
                ..
            }) if p == taji_databento::provider() && from < D0 + 20 * DAY && to > D0 + 10 * DAY
        ),
        "{refused:?}"
    );
    assert!(databento.asked().is_empty(), "no vendor ask without buy");
    let priced = sole_part(
        hub.fetch_cut(
            &asked,
            &Policy {
                dry_run: true,
                buy: true,
                ..pin
            },
        )
        .block(),
    )
    .expect("a dry run");
    assert_eq!(priced.cost_usd, Some(FAKE_COST), "the hole is priced");
}

/// An unpinned read, and its `dry_run`, walk past a provider whose client does
/// not build to the next that serves; none building is `not_served` naming
/// each.
#[test]
fn an_unpinned_read_passes_a_provider_it_cannot_build() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let alpaca = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), alpaca.clone());
    *lock(&hub.wanted) = vec![taji_robinhood::provider(), taji_alpaca::provider()];
    let ask = |symbol: &str| {
        bars_get(&[HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
            timeframe: Timeframe::Daily,
            from: D0,
            to: D0 + 5 * DAY,
            adjustment: Adjustment::SplitSpinoff,
            session: EquitySession::Regular,
            limit: None,
        }])
    };
    let priced = Policy {
        dry_run: true,
        ..Policy::default()
    };
    let quote = sole_part(hub.fetch_cut(&ask("SPY"), &priced).block()).expect("alpaca prices");
    assert_eq!(quote.provider, Some(taji_alpaca::provider()));
    let read =
        sole_part(hub.fetch_cut(&ask("SPY"), &Policy::default()).block()).expect("alpaca answers");
    assert_eq!(read.provider, Some(taji_alpaca::provider()));

    *lock(&hub.wanted) = vec![taji_robinhood::provider(), taji_tradestation::provider()];
    let refused = sole_part(hub.fetch_cut(&ask("QQQ"), &Policy::default()).block());
    assert!(
        matches!(&refused, Err(ReadError::NotServed { skipped, .. })
        if skipped.iter().map(|s| s.provider).eq([
            taji_robinhood::provider(),
            taji_tradestation::provider()
        ])),
        "{refused:?}"
    );
}

/// The built-in sources, Databento's probe answering `answers`.
fn databento_answering(answers: Vec<(InstrumentClass, Access)>) -> Vec<Arc<dyn plugin::Source>> {
    let mut all = Vendors::builtin().seat().0;
    all.retain(|source| source.facts().id != taji_databento::source::FACTS.id);
    all.push(Arc::new(taji_databento::source::Databento::answering(
        answers,
    )));
    all
}

/// `key`, a Databento key admitted toward loopback, its value a declared
/// reveal: every test's Databento login.
fn databento_login(key: &str) -> taji_brokerage::egress::Login {
    taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "databento",
        record: "databento",
        identity: &["key"],
        fields: vec![("key", zeroize::Zeroizing::new(key.to_owned()))],
        hosts: &["127.0.0.1"],
        reveal: &["key"],
    })
}

/// `key`, a FRED key admitted toward loopback: every test's FRED login.
pub(crate) fn fred_login(key: &str) -> taji_brokerage::egress::Login {
    taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "fred",
        record: "fred",
        identity: &["key"],
        fields: vec![("key", zeroize::Zeroizing::new(key.to_owned()))],
        hosts: &["127.0.0.1"],
        reveal: &[],
    })
}

/// A hub over `dir` holding a sealed Databento key it has not linked, Alpaca
/// wanted and the probe's tier `Plan`.
fn databento_unlinked(rt: &tokio::runtime::Runtime, dir: &Path) -> (Arc<Hub>, Arc<UnlockedVault>) {
    let answers = vec![
        (InstrumentClass::Equity, Access::Realtime),
        (InstrumentClass::Future, Access::Realtime),
    ];
    databento_unlinked_answering(rt, dir, answers)
}

/// [`databento_unlinked`], its probe answering `answers`.
fn databento_unlinked_answering(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    answers: Vec<(InstrumentClass, Access)>,
) -> (Arc<Hub>, Arc<UnlockedVault>) {
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(Vec::new()),
        runtime: rt.handle().clone(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(databento_answering(answers)),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::default(),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(vec![taji_alpaca::provider()]),
        seats: Mutex::new(vec![taji_alpaca::provider()]),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });
    let pass = vault_at(dir);
    let id = taji_secrets::ProviderId::new("databento").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"db-FAKE-0000"))
        .expect("the key sealed");
    (hub, pass)
}

/// A hub booted locked reads the vault under the password the session unlocked
/// it with: a client built on its first ask after the unlock finds its key.
#[test]
fn a_client_built_after_the_unlock_reads_the_vault() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        "alpaca-live",
        "AK00000000000001",
        "not-a-secret",
    ));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(Vec::new()),
        runtime: rt.handle().clone(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(super::Vendors::builtin().seat().0),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::default(),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.path().to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(Vec::new()),
        seats: Mutex::new(Vec::new()),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.path().join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });
    assert!(matches!(
        hub.bars_client(taji_alpaca::provider()),
        Err(TradingError::NoStoredCredentials)
    ));

    hub.unlocked(Some(&pass));
    assert!(hub.bars_client(taji_alpaca::provider()).is_ok());
}

/// A hub booted locked over a venue row holds no stream client for it, so the
/// unlock boots a new hub that builds one rather than carrying this one.
#[test]
fn a_hub_booted_locked_does_not_carry_its_unbuilt_venue_across_the_unlock() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let record = taji_secrets::oauth::OAuthRecord {
        env: "paper".to_string(),
        client_id: "declaration-only".to_string(),
        client_secret: "declaration-only".to_string(),
        refresh_token: "booted-locked".to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: String::new(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    };
    let id = taji_secrets::ProviderId::new(taji_tradestation::venue().wire()).expect("an id");
    assert!(taji_secrets::oauth::store(Some(&pass), &id, &record));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(Vec::new()),
        runtime: rt.handle().clone(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(super::Vendors::builtin().seat().0),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::default(),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.path().to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(vec![taji_tradestation::provider()]),
        seats: Mutex::new(vec![taji_tradestation::provider()]),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.path().join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });
    let paper = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM1",
        "",
        "ts",
    )
    .expect("the paper row");
    assert!(
        !hub.carries(std::slice::from_ref(&paper), dir.path(), Some(&pass)),
        "the unlock boots a hub that builds the tradestation stream",
    );

    *lock(&hub.vault) = Some(pass.clone());
    let seated =
        (hub.vault_seat(taji_tradestation::provider())).expect("the unlocked record reads");
    hub.file(taji_tradestation::provider(), Some(seated));
    assert!(
        hub.carries(std::slice::from_ref(&paper), dir.path(), Some(&pass)),
        "a seated venue carries",
    );
}

/// While no vault is open, a row's venue and a data key the vault header
/// names are locked; the unlock empties the list.
#[test]
fn a_locked_vault_holds_back_its_rows_venues_and_its_keys() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        crate::config::key_record(Env::Paper, taji_alpaca::venue()).expect("a record"),
        "PKEXAMPLE01",
        "not-a-secret",
    ));
    let id = taji_secrets::ProviderId::new("databento").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"db-FAKE-0000"))
        .expect("the key sealed");
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.path().to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    hub.unlocked(None);
    assert_eq!(
        hub.locked(),
        [taji_alpaca::provider(), taji_databento::provider()]
    );
    hub.unlocked(Some(&pass));
    assert_eq!(hub.locked(), []);
}

/// A vault locked in place tears nothing down, so routing still reads none as
/// locked, but a client not yet built says the vault holds it, not "not linked".
#[test]
fn a_relock_refuses_an_unbuilt_client_as_vault_locked() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        crate::config::key_record(Env::Paper, taji_alpaca::venue()).expect("a record"),
        "PKEXAMPLE01",
        "not-a-secret",
    ));
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.path().to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    hub.unlocked(Some(&pass));
    assert_eq!(hub.withheld(), [], "open, nothing is held back");

    pass.lock();
    assert_eq!(hub.locked(), [], "routing keeps what a lock leaves running");
    let refused = super::read::refusal(
        DataProduct::Search,
        taji_alpaca::provider(),
        Some(InstrumentClass::Equity),
        TradingError::NoStoredCredentials,
        &hub.withheld(),
        &hub.unseated(),
    );
    assert!(
        matches!(refused, ReadError::VaultLocked { .. }),
        "{refused:?}"
    );
    let unlinked = super::read::refusal(
        DataProduct::Search,
        taji_schwab::provider(),
        Some(InstrumentClass::Equity),
        TradingError::NoStoredCredentials,
        &hub.withheld(),
        &hub.unseated(),
    );
    assert!(
        matches!(unlinked, ReadError::NotLinked { .. }),
        "{unlinked:?}"
    );

    hub.unlocked(Some(&pass));
    assert_eq!(hub.locked(), [], "a held vault routes as it did");
}

/// One Gateway found gone refuses only itself: another (the other env's, or
/// TWS beside the Gateway) is still asked. Nothing here dials.
#[test]
fn an_ibkr_failure_latches_its_own_gateway_alone() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let gateway = taji_ibkr::Gateway {
        host: "127.0.0.1".into(),
        port: 4002,
        client_id: 12345,
    };
    let tws = taji_ibkr::Gateway {
        port: 7497,
        ..gateway.clone()
    };
    let ibkr = taji_ibkr::source::Ibkr::default();
    ibkr.fell(&gateway, "gateway: connection refused".into());
    assert!(ibkr.latched(&gateway).is_some());
    assert!(ibkr.latched(&tws).is_none());
    let refused = ibkr
        .call(&hub.cx(taji_ibkr::provider()), gateway, |_| async {
            Err::<(), _>(taji_ibkr::IbkrError::Api("asked a latched Gateway".into()))
        })
        .block();
    assert!(
        matches!(&refused, Err(VendorError::Config(why)) if why.contains("redialled after")),
        "{refused:?}"
    );
}

// ── the population path ─────────────────────────────────────────────────

/// A [`HistoricalData`] whose wire takes many symbols at once, answering a
/// daily bar closing 1.5 for every day asked. Records every batch call's names,
/// window and tokio instant, and every single-symbol call apart, in order.
/// `refusals` answer the next batch calls in turn; a `late` name answers no bar
/// on its first ask.
struct BatchHistory {
    batch: usize,
    calls: Mutex<Vec<(Vec<String>, i64, i64)>>,
    at: Mutex<Vec<tokio::time::Instant>>,
    singles: Mutex<Vec<String>>,
    refusals: Mutex<std::collections::VecDeque<BrokerageError>>,
    late: Mutex<BTreeSet<String>>,
    /// What each name's span costs.
    cost: Mutex<Decimal>,
    /// The next quotes that fail.
    quotes_down: Mutex<usize>,
}

impl BatchHistory {
    fn new(batch: usize) -> Self {
        Self {
            batch,
            calls: Mutex::new(Vec::new()),
            at: Mutex::new(Vec::new()),
            singles: Mutex::new(Vec::new()),
            refusals: Mutex::default(),
            late: Mutex::default(),
            cost: Mutex::default(),
            quotes_down: Mutex::default(),
        }
    }

    fn calls(&self) -> Vec<(Vec<String>, i64, i64)> {
        self.calls.lock().expect("the call log").clone()
    }

    fn at(&self) -> Vec<tokio::time::Instant> {
        self.at.lock().expect("the call log").clone()
    }
}

/// A daily bar closing 1.5 for every US equity session of `[start, end)`.
fn days(start: i64, end: i64) -> Vec<OHLCV> {
    session_bars(Timeframe::Daily, start, end)
}

/// A bar closing 1.5 at `timeframe` (1m or D) for every US equity regular
/// session minute or day of `[start, end)`.
fn session_bars(timeframe: Timeframe, start: i64, end: i64) -> Vec<OHLCV> {
    let date = |t: i64| {
        jiff::Timestamp::from_second(t)
            .expect("a time")
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
    };
    let midnight = |d: jiff::civil::Date| {
        d.to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("a UTC day")
            .timestamp()
            .as_second()
    };
    calendar::sessions(
        SessionCalendar::UsEquities,
        date(start).yesterday().expect("a day"),
        date(end),
    )
    .iter()
    .flat_map(|s| {
        if timeframe == Timeframe::Daily {
            vec![midnight(s.date)]
        } else {
            (s.open.as_second()..s.close.as_second())
                .step_by(60)
                .collect()
        }
    })
    .filter(|t| (start..end).contains(t))
    .map(|time| daily(time, 1.5))
    .collect()
}

impl HistoricalData for BatchHistory {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.singles.lock().expect("the call log").push(item.key());
        Box::pin(async move { Ok(session_bars(timeframe, start, end)) })
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.get_bars(item, timeframe, start, end)
    }

    fn fetch_cost(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Decimal, BrokerageError>> + Send + '_>,
    > {
        let mut down = lock(&self.quotes_down);
        let answer = if *down > 0 {
            *down -= 1;
            Err(BrokerageError::Provider("the quote is down".into()))
        } else {
            Ok(*lock(&self.cost))
        };
        Box::pin(async move { answer })
    }

    fn batch(&self) -> usize {
        self.batch
    }

    fn get_bars_many<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<(usize, Vec<OHLCV>)>, BrokerageError>>
                + Send
                + 'a,
        >,
    > {
        self.calls.lock().expect("the call log").push((
            items.iter().map(Subject::key).collect(),
            start,
            end,
        ));
        self.at
            .lock()
            .expect("the call log")
            .push(tokio::time::Instant::now());
        let refusal = self.refusals.lock().expect("the refusals").pop_front();
        let mut late = self.late.lock().expect("the late names");
        let answer = refusal.map_or_else(
            || {
                Ok(items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let bars = if late.remove(&item.key()) {
                            Vec::new()
                        } else if item.class() == Some(InstrumentClass::Crypto) {
                            // A pair trades every UTC day.
                            (start.div_euclid(DAY) * DAY..end)
                                .step_by(86_400)
                                .filter(|t| *t >= start)
                                .map(|t| daily(t, 1.5))
                                .collect()
                        } else {
                            session_bars(timeframe, start, end)
                        };
                        (i, bars)
                    })
                    .collect())
            },
            Err,
        );
        Box::pin(async move { answer })
    }
}

fn population(symbols: &[String]) -> Vec<HistoryAsk> {
    symbols
        .iter()
        .map(|symbol| HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
            timeframe: Timeframe::Daily,
            from: D0,
            to: D0 + 10 * DAY,
            adjustment: Adjustment::SplitSpinoff,
            session: EquitySession::Regular,
            limit: None,
        })
        .collect()
}

/// A vendor that takes ten names at a time is asked three times for
/// twenty-five, and every one of them lands in the store under its own series.
#[test]
fn a_twenty_five_symbol_ask_on_a_batch_of_ten_is_three_calls_and_twenty_five_series() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_robinhood::provider(), vendor.clone());

    let names: Vec<String> = (0..25).map(|i| format!("S{i:02}")).collect();
    let answer = hub
        .fetch_cut(
            &bars_get(&population(&names)),
            &pinned(Some(taji_robinhood::provider())),
        )
        .block()
        .expect("an answer");

    assert_eq!(answer.parts.len(), 25, "{:?}", answer.missing);
    store.settled().expect("landed");
    for (symbol, found) in names.iter().zip(&answer.parts) {
        assert_eq!(found.symbol, Some(item(symbol)));
        assert_eq!(
            (found.source, found.provider),
            (Source::Vendor, Some(taji_robinhood::provider()))
        );
        assert!(
            store
                .find(
                    symbol,
                    Interval::Daily,
                    Adjustment::SplitSpinoff,
                    Some(taji_robinhood::provider()),
                    EquitySession::Regular,
                )
                .is_some(),
            "{symbol} did not reach the store"
        );
    }
    let calls = vendor.calls();
    assert_eq!(
        calls
            .iter()
            .map(|(names, ..)| names.len())
            .collect::<Vec<_>>(),
        [10, 10, 5],
        "one call per batch, and no per-symbol fallback: {calls:?}"
    );
}

// ── the daily closer ────────────────────────────────────────────────────

/// A hub streaming Robinhood off a fake and reading its bars off `vendor`, the
/// closers' clock at [`AFTER_CLOSE`]: [`TODAY`]'s bar knowable since 20:00 UTC.
fn closing_hub(store: &Store, vendor: &Arc<BatchHistory>) -> Arc<Hub> {
    closing_hub_on(taji_robinhood::provider(), AFTER_CLOSE, store, vendor)
}

/// [`closing_hub`] on `provider`, the closers' clock at `clock`.
fn closing_hub_on(
    provider: ProviderId,
    clock: i64,
    store: &Store,
    vendor: &Arc<BatchHistory>,
) -> Arc<Hub> {
    let hub = Hub::stored(
        vec![(provider, FakeStream::new() as Arc<dyn LiveStream>)],
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    hub.seat(provider, vendor.clone());
    *lock(&hub.clock) = Some((clock, tokio::time::Instant::now()));
    hub
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("S{i:03}")).collect()
}

fn daily_wires(symbols: &[String]) -> StreamAsk {
    StreamAsk {
        symbols: symbols.iter().map(|s| item(s)).collect(),
        timeframe: Some(Timeframe::Daily),
        ..minutes(&item(SYMBOL), EquitySession::Regular)
    }
}

/// The symbols `feed` closed [`TODAY`]'s bar on, once `want` have. A paused
/// clock is moved by hand: a read on the blocking pool holds it still.
async fn closed_on(feed: &mut Feed, want: usize, paused: bool) -> BTreeSet<String> {
    let today = |update: Update| match update {
        Update::Closed { symbol, bar, .. } if bar.t == TODAY => Some(symbol.key()),
        _ => None,
    };
    let mut closed = BTreeSet::new();
    if !paused {
        while closed.len() < want {
            let update = tokio::time::timeout(fake::HANG, feed.recv())
                .await
                .unwrap_or_else(|_| panic!("{} of {want} wires closed", closed.len()))
                .expect("the feed ended");
            closed.extend(today(update));
        }
        return closed;
    }
    for _ in 0..2_000 {
        closed.extend(feed.drain().into_iter().filter_map(today));
        if closed.len() >= want {
            return closed;
        }
        tokio::time::advance(Duration::from_millis(500)).await;
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("{} of {want} wires closed", closed.len());
}

/// 250 daily wires on a vendor taking 100 names a call are one read of three
/// calls for the session day, and every wire gets its bar. One thread, so the
/// closer first runs once every wire is attached.
#[tokio::test]
async fn daily_wires_close_in_batches() {
    let (_tmp, store) = store();
    let vendor = Arc::new(BatchHistory::new(100));
    let hub = closing_hub(&store, &vendor);
    let names = names(250);
    let mut feed = hub
        .stream(&daily_wires(&names), &Policy::default())
        .expect("linked");

    let closed = closed_on(&mut feed, 250, false).await;

    assert_eq!(closed, names.iter().cloned().collect::<BTreeSet<_>>());
    let calls = vendor.calls();
    assert_eq!(
        calls
            .iter()
            .map(|(names, ..)| names.len())
            .collect::<Vec<_>>(),
        [100, 100, 50],
        "{calls:?}"
    );
    assert!(lock(&vendor.singles).is_empty());
}

/// A batch refused `RateLimited` is asked again once its `retry_after` passed,
/// never sooner, and the retry's rows close the wires.
#[tokio::test(start_paused = true)]
async fn a_rate_limited_close_waits_retry_after() {
    let (_tmp, store) = store();
    let vendor = Arc::new(BatchHistory::new(100));
    lock(&vendor.refusals).push_back(BrokerageError::RateLimited {
        retry_after_ms: 5_000,
    });
    let hub = closing_hub(&store, &vendor);
    let names = names(3);
    let mut feed = hub
        .stream(&daily_wires(&names), &Policy::default())
        .expect("linked");

    assert_eq!(closed_on(&mut feed, 3, true).await.len(), 3);

    let (calls, at) = (vendor.calls(), vendor.at());
    assert_eq!(calls[1].0, names, "{calls:?}");
    assert!(
        at[1] - at[0] >= Duration::from_secs(5),
        "{:?}",
        at[1] - at[0]
    );
}

/// The names the vendor answered no bar for are asked again alone, in one call.
#[tokio::test(start_paused = true)]
async fn missing_names_are_re_asked_alone() {
    let (_tmp, store) = store();
    let vendor = Arc::new(BatchHistory::new(100));
    let late = ["S003".to_string(), "S007".to_string()];
    lock(&vendor.late).extend(late.clone());
    let hub = closing_hub(&store, &vendor);
    let mut feed = hub
        .stream(&daily_wires(&names(10)), &Policy::default())
        .expect("linked");

    assert_eq!(closed_on(&mut feed, 10, true).await.len(), 10);

    let calls = vendor.calls();
    assert_eq!(calls[0].0.len(), 10, "{calls:?}");
    assert_eq!(calls[1].0, late, "{calls:?}");
}

/// What `hub` has spent. Tests only.
pub(crate) fn spent(hub: &Hub) -> Decimal {
    hub.store.spend()
}

/// A hub on a Databento plan under `dir` at device `ceiling`, its bars off
/// `vendor` at $1 a name, the closers' clock at [`AFTER_CLOSE`].
fn metered_closing_hub(dir: &Path, ceiling: Decimal, vendor: &Arc<BatchHistory>) -> Arc<Hub> {
    budget::set_device_at(dir, ceiling).expect("a ceiling");
    let hub = tiered(dir, [taji_databento::provider()], Some(Access::Realtime));
    *lock(&vendor.cost) = Decimal::ONE;
    hub.seat(taji_databento::provider(), vendor.clone());
    *lock(&hub.clock) = Some((AFTER_CLOSE, tokio::time::Instant::now()));
    hub
}

/// Each `Update::Refused` a feed told of, as name and error.
fn refusals(updates: Vec<Update>) -> Vec<(String, ReadError)> {
    updates
        .into_iter()
        .filter_map(|update| match update {
            Update::Refused(missing) => Some((missing.symbol.key(), missing.error)),
            _ => None,
        })
        .collect()
}

/// Moves a paused clock `secs`, letting the blocking pool's reads land.
async fn pass(secs: u64) {
    for _ in 0..secs * 2 {
        tokio::time::advance(Duration::from_millis(500)).await;
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Below the ceiling a metered close buys every name, at its quote on the pull.
#[tokio::test]
async fn a_metered_close_buys_below_the_ceiling_at_its_cost() {
    let dir = tempfile::tempdir().unwrap();
    let vendor = Arc::new(BatchHistory::new(100));
    let hub = metered_closing_hub(dir.path(), Decimal::TEN, &vendor);
    let names = names(3);
    let mut feed = hub
        .stream(&daily_wires(&names), &Policy::default())
        .expect("a plan admits a D wire");
    assert_eq!(feed.provider(), taji_databento::provider());

    assert_eq!(closed_on(&mut feed, 3, false).await.len(), 3);

    assert_eq!(spent(&hub), Decimal::from(3));
}

/// At the ceiling a metered close buys nothing and tells the holder why, once.
/// A re-ask is priced and gated again: raised within the hour, it buys.
#[tokio::test(start_paused = true)]
async fn a_metered_close_at_the_ceiling_says_why_until_it_rises() {
    let dir = tempfile::tempdir().unwrap();
    let vendor = Arc::new(BatchHistory::new(100));
    let hub = metered_closing_hub(dir.path(), Decimal::new(5, 1), &vendor);
    let names = names(2);
    let mut feed = hub
        .stream(&daily_wires(&names), &Policy::default())
        .expect("a plan admits a D wire");

    pass(5).await;
    let told = refusals(feed.drain());
    assert_eq!(told.len(), 2, "{told:?}");
    for (_, error) in &told {
        assert!(
            matches!(error, ReadError::Budget { .. })
                && reason(error).contains("the data budget refuses"),
            "{error:?}"
        );
    }
    assert!(vendor.calls().is_empty() && lock(&vendor.singles).is_empty());
    assert_eq!(spent(&hub), Decimal::ZERO);

    pass(130).await;
    assert_eq!(refusals(feed.drain()), Vec::new(), "said once");
    assert!(vendor.calls().is_empty());

    budget::set_device_at(dir.path(), Decimal::TEN).expect("raised");
    assert_eq!(closed_on(&mut feed, 2, true).await.len(), 2);
    assert_eq!(spent(&hub), Decimal::from(2));
}

/// A quote that fails is a refused buy for that pass: the holder is told, and
/// the next pass, priced, buys.
#[tokio::test(start_paused = true)]
async fn a_metered_close_buys_nothing_unpriced() {
    let dir = tempfile::tempdir().unwrap();
    let vendor = Arc::new(BatchHistory::new(100));
    let hub = metered_closing_hub(dir.path(), Decimal::TEN, &vendor);
    *lock(&vendor.quotes_down) = 1;
    let mut feed = hub
        .stream(&daily_wires(&names(1)), &Policy::default())
        .expect("a plan admits a D wire");

    pass(5).await;
    assert_eq!(refusals(feed.drain()).len(), 1);
    assert!(vendor.calls().is_empty() && lock(&vendor.singles).is_empty());

    assert_eq!(closed_on(&mut feed, 1, true).await.len(), 1);
    assert_eq!(spent(&hub), Decimal::ONE);
}

/// Alpaca's SIP equity bars answer only to `now - 960 s`, so its closer asks
/// no earlier than the session close plus that lag: a read before it would
/// store a bar cut short of the close.
#[tokio::test(start_paused = true)]
async fn an_alpaca_close_waits_out_its_ceiling() {
    let (_tmp, store) = store();
    let vendor = Arc::new(BatchHistory::new(100));
    // TODAY's session closes 20:00 UTC; the clock starts a minute after.
    let close = TODAY + 20 * HOUR;
    let start = tokio::time::Instant::now();
    let hub = closing_hub_on(taji_alpaca::provider(), close + 60, &store, &vendor);
    let mut feed = hub
        .stream(&daily_wires(&names(2)), &Policy::default())
        .expect("linked");

    let mut rows = Vec::new();
    for _ in 0..4_000 {
        rows.extend(feed.drain().into_iter().filter_map(|update| match update {
            Update::Closed { bar, .. } if bar.t == TODAY => Some(bar),
            _ => None,
        }));
        if rows.len() == 2 {
            break;
        }
        tokio::time::advance(Duration::from_millis(500)).await;
        std::thread::sleep(Duration::from_millis(1));
    }

    assert_eq!(rows.len(), 2, "{rows:?}");
    let asked = vendor.at()[0] - start;
    assert!(
        close + 60 + i64::try_from(asked.as_secs()).expect("secs") >= close + 960,
        "asked {asked:?} after the close's minute"
    );
    assert!(rows.iter().all(|bar| bar.c == d(1.5)), "{rows:?}");
}

/// A rate-limited batch is that refusal at once, `retry_after` and all: a
/// one-symbol read never sleeps the wait out (the clock is paused and never
/// advanced, so a sleep would never end).
#[test]
fn a_rate_limited_batch_answers_at_once() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(100));
    lock(&vendor.refusals).push_back(BrokerageError::RateLimited {
        retry_after_ms: 30_000,
    });
    hub.seat(taji_robinhood::provider(), vendor.clone());
    let asked = bars_get(&population(&["AAPL".to_string()]));
    let (read, waited) = runtime.block_on(async {
        let start = tokio::time::Instant::now();
        let read = hub
            .fetch_cut(&asked, &pinned(Some(taji_robinhood::provider())))
            .await;
        (sole_part(read), start.elapsed())
    });
    assert!(
        waited < Duration::from_secs(1),
        "the read waited {waited:?}"
    );
    assert!(
        matches!(
            read,
            Err(ReadError::RateLimited {
                rest_after: Some(_),
                ..
            })
        ),
        "{read:?}"
    );
    assert_eq!(vendor.calls().len(), 1);
}

/// `refresh` re-asks a held span, so on a metered provider it is a buy: without
/// `buy` it is `fetch_first` and the vendor is not asked.
#[test]
fn a_metered_refresh_without_buy_is_fetch_first() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let databento = Arc::new(FakeHistory::new());
    hub.seat(taji_databento::provider(), databento.clone());
    let series = super::Series {
        symbol: "ESZ26".into(),
        class: InstrumentClass::Future,
        interval: Interval::OneMinute,
        adjustment: Adjustment::Raw,
        provider: taji_databento::provider(),
        session: EquitySession::Regular,
    };
    store
        .seed(
            &series,
            &[],
            (D0, D0 + 10 * DAY),
            false,
            Fetch {
                at_utc: D0 + 10 * DAY,
                from: D0,
                to: D0 + 10 * DAY,
                rows: 0,
                cost_usd: Decimal::ONE,
            },
            None,
            None,
        )
        .expect("the held span");
    let asked = bars_get(&[HistoryAsk {
        item: it("future:ESZ26"),
        timeframe: Timeframe::OneMinute,
        from: D0,
        to: D0 + 10 * DAY,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    }]);
    let pin = pinned(Some(taji_databento::provider()));
    let refresh = Policy {
        refresh: true,
        ..pin
    };
    assert!(
        sole_part(hub.fetch_cut(&asked, &pin).block()).is_ok(),
        "held is answered"
    );
    let refused = sole_part(hub.fetch_cut(&asked, &refresh).block());
    assert!(
        matches!(
            refused,
            Err(ReadError::FetchFirst {
                provider: p,
                from: D0,
                ..
            }) if p == taji_databento::provider()
        ),
        "{refused:?}"
    );
    assert!(databento.asked().is_empty(), "no vendor ask without buy");
}

/// A pair attached while an equity closer sleeps out the weekend is woken for:
/// Friday's and Saturday's crypto bars each land at their knowable instant
/// plus 60 s, not at Monday's equity close.
#[tokio::test(start_paused = true)]
async fn a_pair_attached_over_the_weekend_closes_each_day() {
    let (_tmp, store) = store();
    let vendor = Arc::new(BatchHistory::new(100));
    // Friday 2026-09-18, an hour after its equity close.
    let friday = TODAY + 3 * DAY;
    let begin = friday + 21 * HOUR;
    let start = tokio::time::Instant::now();
    let hub = closing_hub_on(taji_alpaca::provider(), begin, &store, &vendor);
    let wall =
        |at: tokio::time::Instant| begin + i64::try_from((at - start).as_secs()).expect("secs");
    let mut equities = hub
        .stream(&daily_wires(&["S000".to_string()]), &Policy::default())
        .expect("linked");
    let mut closed = 0;
    while closed == 0 {
        closed += equities
            .drain()
            .into_iter()
            .filter(|u| matches!(u, Update::Closed { bar, .. } if bar.t == friday))
            .count();
        tokio::time::advance(Duration::from_millis(500)).await;
    }
    // Saturday noon: the equity closer sleeps until Monday.
    let saturday_noon = friday + DAY + 12 * HOUR;
    tokio::time::advance(Duration::from_secs(
        u64::try_from(saturday_noon - wall(tokio::time::Instant::now())).expect("ahead"),
    ))
    .await;
    let pair = "BTC/USD".to_string();
    let mut crypto = hub
        .stream(
            &daily_wires(std::slice::from_ref(&pair)),
            &Policy::default(),
        )
        .expect("linked");

    let mut days = BTreeMap::new();
    for _ in 0..2_000 {
        for update in crypto.drain() {
            if let Update::Closed { bar, .. } = update {
                days.entry(bar.t)
                    .or_insert(wall(tokio::time::Instant::now()));
            }
        }
        if days.len() == 2 {
            break;
        }
        tokio::time::advance(Duration::from_secs(60)).await;
    }

    let asked: Vec<i64> = vendor
        .calls()
        .iter()
        .zip(vendor.at())
        .filter(|((names, ..), _)| names == std::slice::from_ref(&pair))
        .map(|(_, at)| wall(at))
        .collect();
    assert_eq!(
        days.keys().copied().collect::<Vec<_>>(),
        [friday, friday + DAY],
        "{days:?}"
    );
    // The clock runs on in minutes while a read is on the blocking pool, so a
    // call is stamped up to some minutes late; Monday is two days off.
    let late = 600;
    // Friday's bar was knowable before the attach: asked at once.
    assert!(asked[0] < saturday_noon + late, "{asked:?}");
    // Saturday's: a minute after midnight, not Monday.
    let sunday = friday + 2 * DAY;
    assert!(
        (sunday + 60..sunday + 60 + late).contains(&asked[1]),
        "{asked:?}"
    );
}

/// The last wire's detach ends its provider's closer: no day is read after it.
#[tokio::test(start_paused = true)]
async fn the_closer_ends_with_its_last_wire() {
    let (_tmp, store) = store();
    let vendor = Arc::new(BatchHistory::new(100));
    let hub = closing_hub(&store, &vendor);
    let mut feed = hub
        .stream(&daily_wires(&names(3)), &Policy::default())
        .expect("linked");
    closed_on(&mut feed, 3, true).await;
    assert_eq!(vendor.calls().len(), 1);

    drop(feed);
    assert!(lock(&hub.closers).is_empty());
    // Days pass: a closer still running would read each one.
    tokio::time::sleep(Duration::from_secs(3 * 86_400)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
        std::thread::sleep(Duration::from_millis(5));
    }

    assert_eq!(vendor.calls().len(), 1, "{:?}", vendor.calls());
}

/// `symbol`'s daily series off Robinhood holding `held` and a 1.5 close every
/// day of it, written one interval at a time as top-ups would.
fn seed(store: &Store, symbol: &str, held: &[(i64, i64)]) {
    for &(from, to) in held {
        seed_rows(store, symbol, &days(from, to), (from, to));
    }
}

/// `symbol`'s daily series off Robinhood: `rows`, with `piece` held.
fn seed_rows(store: &Store, symbol: &str, rows: &[OHLCV], (from, to): (i64, i64)) {
    store
        .seed(
            &super::Series {
                symbol: symbol.to_string(),
                class: InstrumentClass::Equity,
                interval: Interval::Daily,
                adjustment: Adjustment::SplitSpinoff,
                provider: taji_robinhood::provider(),
                session: EquitySession::Regular,
            },
            rows,
            (from, to),
            false,
            Fetch {
                at_utc: AFTER_CLOSE,
                from,
                to,
                rows: rows.len(),
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the seeded series");
}

/// A top-up of a population held to one end asks the vendor only the gaps,
/// each a window every name shares, in the vendor's batches: never the span
/// already held, never a name held whole, never one name at a time. A hole
/// inside `held` is asked alone.
#[test]
fn a_top_up_over_many_symbols_asks_only_the_gaps() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_robinhood::provider(), vendor.clone());
    let (d1, overlap) = (D0 + 20 * DAY, 7 * DAY);
    let (from, to) = (D0 - 10 * DAY, d1 + 5 * DAY);

    let mut names: Vec<String> = (0..25).map(|i| format!("S{i:02}")).collect();
    for symbol in &names {
        seed(&store, symbol, &[(D0, d1)]);
    }
    seed(&store, "WHOLE", &[(from, to)]);
    names.push("WHOLE".into());
    let asks: Vec<HistoryAsk> = population(&names)
        .into_iter()
        .map(|ask| HistoryAsk { from, to, ..ask })
        .collect();
    let answer = hub
        .fetch_cut(&bars_get(&asks), &pinned(Some(taji_robinhood::provider())))
        .block()
        .expect("an answer");
    assert_eq!(answer.parts.len(), 26, "{:?}", answer.missing);

    let calls = vendor.calls();
    let windows: BTreeSet<(i64, i64)> = calls.iter().map(|(_, a, b)| (*a, *b)).collect();
    let (head, tail) = ((from, D0 + overlap), (d1 - overlap, to));
    assert_eq!(windows, BTreeSet::from([head, tail]), "{calls:?}");
    for window in [head, tail] {
        let sizes: Vec<usize> = calls
            .iter()
            .filter(|(_, a, b)| (*a, *b) == window)
            .map(|(names, ..)| names.len())
            .collect();
        assert_eq!(sizes, [10, 10, 5], "{window:?}: {calls:?}");
    }
    assert!(
        calls
            .iter()
            .all(|(_, a, b)| *b <= D0 + overlap || *a >= d1 - overlap),
        "a window reached into the held span: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .all(|(names, ..)| !names.contains(&"WHOLE".to_string())),
        "the name held whole was asked: {calls:?}"
    );
    assert!(
        vendor.singles.lock().expect("the call log").is_empty(),
        "a name was asked alone"
    );

    seed(&store, "HOLE", &[(D0, D0 + 5 * DAY), (D0 + 8 * DAY, d1)]);
    let asked = calls.len();
    let hole = HistoryAsk {
        from: D0,
        to: d1,
        ..population(&["HOLE".to_string()]).remove(0)
    };
    hub.fetch_cut(
        &bars_get(&[hole]),
        &pinned(Some(taji_robinhood::provider())),
    )
    .block()
    .expect("an answer");
    assert_eq!(
        vendor.calls()[asked..],
        [(
            vec!["HOLE".to_string()],
            D0 + 5 * DAY - overlap,
            D0 + 8 * DAY + overlap
        )],
    );
}

/// A stored series that will not read fails its name, whether read alone or
/// among twenty-five: the same refusal, no vendor window for it, and the rows
/// left as they were.
#[test]
fn an_unreadable_series_fails_alike_alone_and_in_a_batch() {
    let (from, to) = (D0, D0 + 20 * DAY);
    let read = |names: &[String]| {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let hub = stored_hub(&runtime, &store);
        let vendor = Arc::new(BatchHistory::new(10));
        hub.seat(taji_robinhood::provider(), vendor.clone());
        seed(&store, "S00", &[(D0, D0 + 10 * DAY)]);
        let held = store
            .find(
                "S00",
                Interval::Daily,
                Adjustment::SplitSpinoff,
                None,
                EquitySession::Regular,
            )
            .expect("the seeded series");
        // A volume DECIMAL(38,10) holds and a `Decimal` does not.
        super::store::execute(
            &store.root,
            &format!(
                "UPDATE bars_d SET volume = 1e27 WHERE dataset = {}",
                super::store::layout::dataset_id(&held.id)
            ),
        )
        .expect("an unreadable volume");
        let asks: Vec<HistoryAsk> = population(names)
            .into_iter()
            .map(|ask| HistoryAsk { from, to, ..ask })
            .collect();
        let answer = hub
            .fetch_cut(&bars_get(&asks), &pinned(Some(taji_robinhood::provider())))
            .block()
            .expect("an answer");
        let windows = vendor
            .calls()
            .into_iter()
            .filter(|(names, ..)| names.contains(&"S00".to_string()))
            .count()
            + vendor
                .singles
                .lock()
                .expect("the call log")
                .iter()
                .filter(|name| *name == "S00")
                .count();
        let refused = (answer.missing.iter()).any(|missing| missing.symbol == item("S00"));
        let left = store
            .read(&held, Timeframe::Daily, D0, D0 + 10 * DAY)
            .is_err();
        (refused, windows, left)
    };
    let alone = read(&["S00".to_string()]);
    let names: Vec<String> = (0..25).map(|i| format!("S{i:02}")).collect();
    let batch = read(&names);
    assert_eq!(alone, batch);
    assert!(alone.0, "S00 was not refused");
    assert_eq!(alone.1, 0, "the unreadable series was asked for");
    assert!(alone.2, "the unreadable rows were rewritten");
}

/// A one-day top-up of two years of minutes keeps every row it does not
/// touch; a restatement still replaces the whole series.
#[test]
fn a_minute_top_up_keeps_what_it_does_not_touch() {
    let (_tmp, store) = store();
    let end = D0 + 745 * DAY;
    let at_open = |bar: OHLCV| OHLCV {
        time: bar.time + 14 * HOUR + 1_800,
        ..bar
    };
    let held: Vec<OHLCV> = days(D0, end).into_iter().map(at_open).collect();
    seed_alpaca(&store, Interval::OneMinute, &held, end);
    let fresh = at_open(daily(end, 1.5));
    let vendor = Vendor::new(held.iter().copied().chain([fresh]).collect());
    let ask = HistoryAsk {
        timeframe: Timeframe::OneMinute,
        ..daily_ask(end - DAY, end + DAY)
    };

    let answer = serve_over(&vendor, &store, &ask, end + 3 * DAY).expect("the top-up");
    assert_eq!(answer.rows, [held[held.len() - 1], fresh]);
    let series = store
        .find(
            SYMBOL,
            Interval::OneMinute,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
        .expect("the series");
    let kept = store
        .read(&series, Timeframe::OneMinute, D0, end + DAY)
        .expect("the series reads");
    assert_eq!(
        kept.len(),
        held.len() + 1,
        "a row outside the top-up was lost"
    );

    for bar in vendor.rows.lock().expect("the rows").iter_mut() {
        bar.close /= Decimal::TWO;
    }
    let ask = HistoryAsk {
        to: end + 2 * DAY,
        ..ask
    };
    let restated = serve_over(&vendor, &store, &ask, end + 3 * DAY).expect("the restatement");
    assert_eq!(restated.rows.len(), 2);
    let series = store
        .find(
            SYMBOL,
            Interval::OneMinute,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
        .expect("the series");
    assert_eq!(series.held(), [(ask.from, ask.to)]);
    let left = store
        .read(&series, Timeframe::OneMinute, D0, ask.to)
        .expect("the series reads");
    assert_eq!(
        left.iter().map(|bar| bar.close).collect::<Vec<_>>(),
        [d(0.75), d(0.75)]
    );
}

/// A tail on a linked hub: a name held through its end with `limit` bars is
/// the store's; a name held nowhere asks its head window once. Both answer
/// the newest `limit` bars before `to`.
#[test]
fn a_tail_asks_only_what_held_lacks() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_robinhood::provider(), vendor.clone());
    let to = D0 + 20 * DAY;
    seed(&store, "HELD", &[(D0, to)]);
    let ask = Get {
        timeframe: Some(Timeframe::Daily),
        limit: Some(5),
        ..Get::new(
            DataProduct::Bars,
            vec![
                "equity:HELD".parse().unwrap(),
                "equity:COLD".parse().unwrap(),
            ],
            to,
        )
    };
    let answer = hub
        .fetch_cut(&ask, &pinned(Some(taji_robinhood::provider())))
        .block()
        .expect("an answer");
    assert_eq!(answer.parts.len(), 2, "{:?}", answer.missing);
    // The five sessions before the 22nd, MLK day (the 15th) out.
    let newest: Vec<i64> = [10, 14, 15, 16, 17].map(|i| D0 + i * DAY).to_vec();
    for part in &answer.parts {
        let times: Vec<i64> = bars_of(part).iter().map(|bar| bar.time).collect();
        assert_eq!(times, newest, "{:?}", part.symbol);
    }
    assert_eq!(answer.parts[0].source, Source::Store);
    assert_eq!(
        vendor.calls(),
        [(
            vec!["COLD".to_string()],
            D0 + 10 * DAY, // five sessions back over MLK day: the 12th
            D0 + 18 * DAY, // the end of the 19th, the newest stamp's UTC day
        )]
    );
}

/// A tail of 1,000 `D` bars reaches back over a real calendar's weekends and
/// holidays: the store answers all 1,000, not the fewer a weekdays-only
/// window holds.
#[test]
fn a_thousand_bar_daily_tail_spans_the_holidays() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let midnight = |date: jiff::civil::Date| {
        date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("a UTC day")
            .timestamp()
            .as_second()
    };
    let sessions = calendar::sessions(
        SessionCalendar::UsEquities,
        jiff::civil::date(2017, 1, 3),
        jiff::civil::date(2023, 12, 29),
    );
    let rows: Vec<OHLCV> = sessions
        .iter()
        .map(|s| daily(midnight(s.date), 1.5))
        .collect();
    let to = midnight(jiff::civil::date(2024, 1, 2));
    seed_rows(&store, "AAPL", &rows, (rows[0].time, to));
    let ask = Get {
        timeframe: Some(Timeframe::Daily),
        limit: Some(1_000),
        ..Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], to)
    };
    let answer = hub
        .fetch_cut(&ask, &store_only())
        .block()
        .expect("an answer");
    let got = bars_of(&answer.parts[0]);
    assert_eq!(got.len(), 1_000);
    assert_eq!(got, rows[rows.len() - 1_000..]);
}

/// A 5m tail counts each session's bars to its real close: across the
/// 2023-11-24 half day (42 bars) and Thanksgiving, exactly `limit` bars.
#[test]
fn a_five_minute_tail_counts_the_half_day() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let to = 1_701_097_200; // 2023-11-27 15:00 UTC, 30 minutes into the session
    let rows: Vec<OHLCV> = calendar::sessions(
        SessionCalendar::UsEquities,
        jiff::civil::date(2023, 11, 20),
        jiff::civil::date(2023, 11, 27),
    )
    .iter()
    .flat_map(|s| (s.open.as_second()..s.close.as_second().min(to)).step_by(60))
    .map(|time| daily(time, 1.5))
    .collect();
    seed_tiers(&store, ("AAPL", InstrumentClass::Equity), &rows, to);
    let ask = Get {
        timeframe: Some(Timeframe::FiveMinute),
        limit: Some(58),
        ..Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], to)
    };
    let answer = hub
        .fetch_cut(&ask, &store_only())
        .block()
        .expect("an answer");
    let got = bars_of(&answer.parts[0]);
    assert_eq!(got.len(), 58);
    // The 22nd's last ten bars, from 15:10 ET.
    assert_eq!(got[0].time, 1_700_683_800);
}

/// AAPL's 1m or D series off Alpaca holding `rows` through `to`.
fn seed_alpaca(store: &Store, interval: Interval, rows: &[OHLCV], to: i64) {
    seed_symbol(store, ("AAPL", InstrumentClass::Equity), interval, rows, to);
}

/// AAPL's tail of `limit` at `timeframe` ending at `to`, read store-only with
/// the clock at `to`, so its running bar is cut.
fn tail_at(store: &Store, timeframe: Timeframe, limit: usize, to: i64) -> Vec<OHLCV> {
    let ask = Get {
        timeframe: Some(timeframe),
        limit: Some(limit),
        ..Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], to)
    };
    let answer =
        super::read::held_bars_at(store, &ask, &store_only(), true, to).expect("an answer");
    bars_of(&answer.parts[0])
}

/// A D tail read mid-session, and before the open, is `limit` CLOSED bars
/// ending yesterday: today's bar, forming or not yet begun, is not one of them.
#[test]
fn a_daily_tail_mid_session_is_limit_closed_bars() {
    let (_tmp, store) = store();
    let today = 1_791_849_600; // 2026-10-13 00:00 UTC, a Tuesday
    let rows: Vec<OHLCV> = calendar::sessions(
        SessionCalendar::UsEquities,
        jiff::civil::date(2026, 9, 1),
        jiff::civil::date(2026, 10, 12),
    )
    .iter()
    .filter_map(|s| s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
    .map(|z| daily(z.timestamp().as_second(), 1.5))
    .collect();
    let midday = today + 18 * 3_600; // 14:00 ET
    seed_alpaca(&store, Interval::Daily, &rows, midday);
    for to in [midday, today + 12 * 3_600] {
        let got = tail_at(&store, Timeframe::Daily, 5, to);
        assert_eq!(got.len(), 5, "at {to}");
        assert_eq!(got.last().map(|b| b.time), Some(today - DAY), "at {to}");
    }
}

/// A 1W tail's oldest bar aggregates its whole week, not the days after a
/// clock-length start.
#[test]
fn a_weekly_tail_has_no_partial_oldest_bar() {
    let (_tmp, store) = store();
    let now = 1_792_004_400; // Wed 2026-10-14 19:00 UTC, 15:00 ET
    let rows: Vec<OHLCV> = calendar::sessions(
        SessionCalendar::UsEquities,
        jiff::civil::date(2026, 8, 3),
        jiff::civil::date(2026, 10, 13),
    )
    .iter()
    .filter_map(|s| s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
    .enumerate()
    .map(|(i, z)| OHLCV {
        time: z.timestamp().as_second(),
        open: d(100.0 + i as f64),
        high: d(200.0 + i as f64),
        low: d(50.0 - i as f64),
        close: d(100.0),
        volume: d(1_000.0 + i as f64),
        vwap: None,
        ..OHLCV::default()
    })
    .collect();
    seed_alpaca(&store, Interval::Daily, &rows, now);
    let ask = Get {
        timeframe: Some(Timeframe::Weekly),
        limit: Some(4),
        ..Get::new(DataProduct::Bars, vec![item(SYMBOL)], now)
    };
    let part = sole_part(
        read_over(
            &ask,
            &pinned(Some(taji_alpaca::provider())),
            &Paid::default(),
            &store,
            now,
            (None, Decimal::ZERO),
            &|_| {},
            &|_, _, _| Ok(Vec::new()),
        )
        .block(),
    )
    .expect("the tail");
    let got = bars_of(&part);
    assert_eq!(got.len(), 4, "{got:?}");
    let oldest = got[0];
    let week: Vec<&OHLCV> = rows
        .iter()
        .filter(|bar| {
            taji_types::bar_start(bar.time, Timeframe::Weekly)
                == taji_types::bar_start(oldest.time, Timeframe::Weekly)
        })
        .collect();
    assert_eq!(oldest.open, week[0].open);
    assert_eq!(oldest.high, week.iter().map(|bar| bar.high).max().unwrap());
    assert_eq!(oldest.low, week.iter().map(|bar| bar.low).min().unwrap());
    assert_eq!(
        oldest.volume,
        week.iter().map(|bar| bar.volume).sum::<Decimal>()
    );
}

/// A W and an M tail read while their last bucket runs (Tue 2026-10-13 14:00
/// ET: Monday held, Tuesday forming) answer it uncut as forming, folded from
/// the days held, its `knowable` past now; cut, it is no bar and the bucket
/// before it is the newest. An equity and a future alike.
#[test]
fn weekly_and_monthly_tails_answer_a_running_bucket_as_forming() {
    let today = 1_791_849_600; // 2026-10-13 00:00 UTC
    let now = today + 18 * 3_600;
    for (symbol, class) in [
        ("AAPL", InstrumentClass::Equity),
        ("ESZ26", InstrumentClass::Future),
    ] {
        let (_tmp, store) = store();
        let rows: Vec<OHLCV> = calendar::sessions(
            SessionCalendar::UsEquities,
            jiff::civil::date(2026, 6, 1),
            jiff::civil::date(2026, 10, 12),
        )
        .iter()
        .filter_map(|s| s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
        .enumerate()
        .map(|(i, z)| daily(z.timestamp().as_second(), 100.0 + i as f64))
        .collect();
        seed_symbol(&store, (symbol, class), Interval::Daily, &rows, today);
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = stored_hub(&runtime, &store);
        for timeframe in [Timeframe::Weekly, Timeframe::Monthly] {
            let bucket = taji_types::bar_start(today - DAY, timeframe);
            let read = |cut| {
                let ask = Get {
                    timeframe: Some(timeframe),
                    limit: Some(3),
                    ..Get::new(DataProduct::Bars, vec![item(symbol)], now)
                };
                let answer = super::read::held_bars_at(&store, &ask, &store_only(), cut, now)
                    .expect("an answer");
                answer.parts[0].rows.batch().expect("a batch").clone()
            };
            let uncut = read(false);
            let bars = taji_brokerage::read::ohlcv(&uncut);
            let last = bars.last().expect("a bar");
            let held: Vec<&OHLCV> = rows
                .iter()
                .filter(|bar| taji_types::bar_start(bar.time, timeframe) == bucket)
                .collect();
            assert_eq!(
                (last.time, last.open, last.close),
                (bucket, held[0].open, held[held.len() - 1].close),
                "{symbol} {timeframe}: {bars:?}"
            );
            assert_eq!(
                last.volume,
                held.iter().map(|bar| bar.volume).sum::<Decimal>(),
                "{symbol} {timeframe}"
            );
            let knowable = micros(&uncut, "knowable");
            assert!(
                knowable.last().is_some_and(|k| *k > now * 1_000_000),
                "{symbol} {timeframe}: forming, {knowable:?}"
            );
            let cut = taji_brokerage::read::ohlcv(&read(true));
            assert_eq!(cut.len(), 3, "{symbol} {timeframe}: {cut:?}");
            assert!(
                cut.iter().all(|bar| bar.time < bucket),
                "{symbol} {timeframe}: {cut:?}"
            );
            // A `get` tail likewise: unnamed `at` keeps the running bucket,
            // `at` now cuts it.
            let newest = |at| {
                let g = Get {
                    symbols: vec![item(symbol)],
                    class: None,
                    timeframe: Some(timeframe),
                    limit: Some(3),
                    from: None,
                    to: now,
                    at,
                    ..unpinned(&[])
                };
                let answer = hub
                    .get(&g, &store_only(), now)
                    .block()
                    .expect("an answer")
                    .expect("rows");
                bars_of(&answer.parts[0]).last().map(|bar| bar.time)
            };
            assert_eq!(newest(None), Some(bucket), "{symbol} {timeframe}");
            assert!(
                newest(Some(now)).is_some_and(|t| t < bucket),
                "{symbol} {timeframe}"
            );
        }
    }
}

/// A 5m tail read at a minute inside a 5m bar is `limit` CLOSED bars: the
/// running one is not counted.
#[test]
fn a_five_minute_tail_inside_a_bar_is_limit_closed_bars() {
    let (_tmp, store) = store();
    let to = 1_791_900_120; // 2026-10-13 14:02 UTC, 10:02 ET
    let rows: Vec<OHLCV> = calendar::sessions(
        SessionCalendar::UsEquities,
        jiff::civil::date(2026, 10, 12),
        jiff::civil::date(2026, 10, 13),
    )
    .iter()
    .flat_map(|s| (s.open.as_second()..s.close.as_second().min(to)).step_by(60))
    .map(|time| daily(time, 1.5))
    .collect();
    seed_tiers(&store, ("AAPL", InstrumentClass::Equity), &rows, to);
    let got = tail_at(&store, Timeframe::FiveMinute, 10, to);
    assert_eq!(got.len(), 10);
    assert_eq!(
        got[0].time, 1_791_834_000,
        "the 12th's last four from 15:40 ET"
    );
    assert_eq!(got[9].time, to - 420, "09:55 ET, the last closed bar");
}

/// A cut 1h tail read at 16:10 ET holds the 15:30 bar the close cut short,
/// as replay serves it from 16:00; read at 15:59 it does not.
#[test]
fn a_cut_hour_tail_after_the_close_holds_the_short_last_bar() {
    let (_tmp, store) = store();
    let close = 1_791_921_600; // 2026-10-13 20:00 UTC, 16:00 ET
    let rows: Vec<OHLCV> = (close - 390 * 60..close)
        .step_by(60)
        .map(|time| daily(time, 1.5))
        .collect();
    seed_tiers(
        &store,
        ("AAPL", InstrumentClass::Equity),
        &rows,
        close + 600,
    );
    let last = |to| {
        tail_at(&store, Timeframe::OneHour, 3, to)
            .last()
            .map(|bar| bar.time)
    };
    assert_eq!(last(close + 600), Some(close - 1_800), "16:10 holds 15:30");
    assert_eq!(last(close - 60), Some(close - 5_400), "15:59 holds 14:30");
}

/// A bar is closed only once knowable and whole within the read's reach: a
/// span whose past `to`, or a tail whose held end, falls inside a bucket
/// answers no partial last bar, cut or not.
#[test]
fn a_bucket_the_reach_ends_inside_is_no_closed_bar() {
    let (_tmp, store) = store();
    let close = 1_791_921_600; // 2026-10-13 20:00 UTC, 16:00 ET
    let open = close - 390 * 60;
    let reach = open + 5_400; // 11:00 ET, inside the 10:30 bucket
    let rows: Vec<OHLCV> = (open..reach)
        .step_by(60)
        .map(|time| daily(time, 1.5))
        .collect();
    seed_tiers(&store, ("AAPL", InstrumentClass::Equity), &rows, reach);
    let now = close + 600;
    // `limit` 0 reads minutes, unlimited.
    let read = |(from, to): (Option<i64>, i64), limit: Option<usize>, cut| {
        let ask = Get {
            timeframe: Some(if limit == Some(0) {
                Timeframe::OneMinute
            } else {
                Timeframe::OneHour
            }),
            limit: limit.filter(|&n| n > 0),
            from,
            ..Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], to)
        };
        let answer =
            super::read::held_bars_at(&store, &ask, &store_only(), cut, now).expect("an answer");
        bars_of(&answer.parts[0])
            .iter()
            .map(|bar| bar.time)
            .collect::<Vec<_>>()
    };
    for cut in [true, false] {
        let span = (Some(open), reach);
        assert_eq!(read(span, None, cut), [open], "a span, cut {cut}");
        let tail = (None, now);
        assert_eq!(read(tail, Some(3), cut), [open], "a tail, cut {cut}");
        // A stored minute is whole: a `to` a second past its start holds it.
        let minute = (Some(reach - 120), reach - 59);
        assert_eq!(
            read(minute, Some(0), cut),
            [reach - 120, reach - 60],
            "a minute span, cut {cut}"
        );
    }
}

/// A bar is closed only once knowable and whole within the reach: an uncut
/// minute span whose `to` falls inside the clock's forming minute, and a daily
/// span whose past `to` falls inside that day's session, answer no bar of it.
#[test]
fn a_reach_inside_a_forming_minute_or_a_session_holds_no_bar_of_it() {
    let (_tmp, store) = store();
    let close = 1_791_921_600; // 2026-10-13 20:00 UTC, 16:00 ET
    let open = close - 390 * 60;
    let at = open + 3_600; // 10:30 ET
    let rows: Vec<OHLCV> = (open..=at).step_by(60).map(|t| daily(t, 1.5)).collect();
    seed_alpaca(&store, Interval::OneMinute, &rows, at + 60);
    let midnight = 1_791_849_600; // 2026-10-13 00:00 UTC
    seed_alpaca(
        &store,
        Interval::Daily,
        &[daily(midnight, 2.0)],
        midnight + 86_400,
    );
    let read = |timeframe, from, to, now| {
        let ask = Get {
            timeframe: Some(timeframe),
            from: Some(from),
            ..Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], to)
        };
        let answer =
            super::read::held_bars_at(&store, &ask, &store_only(), false, now).expect("an answer");
        bars_of(&answer.parts[0])
            .iter()
            .map(|bar| bar.time)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        read(Timeframe::OneMinute, at - 60, at + 30, at + 45),
        [at - 60]
    );
    let noon = midnight + 57_600; // 12:00 ET
    assert_eq!(
        read(Timeframe::Daily, midnight, noon, close + 3_600),
        Vec::<i64>::new()
    );
}

/// An hour bar the close cuts short stops forming at the close, not an hour
/// after its open.
#[test]
fn a_session_short_bucket_stops_forming_at_the_close() {
    let close = 1_791_921_600; // 2026-10-13 20:00 UTC, 16:00 ET
    let last = close - 1_800;
    let forming = |now| {
        super::shown_forming(
            "AAPL",
            InstrumentClass::Equity,
            Timeframe::OneHour,
            EquitySession::Regular,
            last,
            now,
        )
    };
    assert!(forming(close - 1));
    assert!(!forming(close + 30));
}

/// A tail held through the newest closed session asks no vendor: read on the
/// Saturday after it, nothing; read after Monday's close, Monday's bar.
#[test]
fn a_tail_with_no_new_closed_bar_asks_no_vendor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_robinhood::provider(), vendor.clone());
    let friday = 1_791_504_000; // 2026-10-09 00:00 UTC
    let after_close = friday + 21 * 3_600;
    seed_rows(
        &store,
        "AAPL",
        &days(friday - 30 * DAY, friday + DAY),
        (friday - 30 * DAY, after_close),
    );
    let tail = |to| Get {
        timeframe: Some(Timeframe::Daily),
        limit: Some(5),
        ..Get::new(DataProduct::Bars, vec!["equity:AAPL".parse().unwrap()], to)
    };
    let policy = pinned(Some(taji_robinhood::provider()));
    let saturday = hub
        .fetch_cut(&tail(friday + DAY + 15 * 3_600), &policy)
        .block()
        .expect("an answer");
    assert_eq!(
        bars_of(&saturday.parts[0]).last().map(|b| b.time),
        Some(friday)
    );
    assert!(vendor.calls().is_empty(), "{:?}", vendor.calls());
    let monday = friday + 3 * DAY;
    hub.fetch_cut(&tail(monday + 21 * 3_600), &policy)
        .block()
        .expect("an answer");
    assert_eq!(vendor.calls().len(), 1, "{:?}", vendor.calls());
}

/// `symbols`' tail of `limit` at `timeframe`, ending now.
fn tail_now(symbol: &str, timeframe: Timeframe, limit: usize, to: Option<i64>) -> Get {
    Get {
        timeframe: Some(timeframe),
        limit: Some(limit),
        ..Get::new(
            DataProduct::Bars,
            vec![item(symbol)],
            to.unwrap_or(taji_types::clock::now().as_second()),
        )
    }
}

/// 2026-10-13 00:00 UTC, a Tuesday.
const TUE: i64 = 1_791_849_600;

/// A D tail read after the close, or on a Sunday evening, is the newest
/// `limit` CLOSED sessions, off the store a held series answers: the next
/// session's bar, stamped before the evening's UTC instant, is not one.
#[test]
fn a_daily_tail_after_the_close_is_closed_sessions_and_asks_no_vendor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_robinhood::provider(), vendor.clone());
    let evening = TUE + 26 * 3_600; // 22:00 EDT
    seed_rows(
        &store,
        "AAPL",
        &days(TUE - 40 * DAY, TUE + DAY),
        (TUE - 40 * DAY, evening),
    );
    let policy = pinned(Some(taji_robinhood::provider()));
    let ask = tail_now("AAPL", Timeframe::Daily, 5, None);
    for (now, last) in [(evening + 3_600, TUE), (TUE - DAY + 3_600, TUE - 4 * DAY)] {
        let answer = hub
            .read_cut(&ask, &policy, &Paid::default(), true, now)
            .block()
            .expect("an answer");
        let got = bars_of(&answer.parts[0]);
        assert_eq!(got.len(), 5, "at {now}");
        assert_eq!(got.last().map(|b| b.time), Some(last), "at {now}");
        assert!(vendor.calls().is_empty(), "at {now}: {:?}", vendor.calls());
    }
}

/// Daily bars of every session before `through`: a vendor whose D history
/// holds no forming day.
struct ClosedDays {
    through: i64,
}

impl HistoricalData for ClosedDays {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        let through = self.through;
        Box::pin(async move { Ok(days(start, end.min(through))) })
    }
}

/// An uncut D tail inside the session is `limit` bars ending at the newest
/// the vendor serves: the forming day where it serves one, else the last
/// closed sessions, never one fewer.
#[test]
fn an_uncut_daily_tail_in_session_is_limit_bars() {
    let now = TUE + 18 * HOUR + 300; // 14:05 EDT
    let closed: Vec<i64> = days(TUE - 10 * DAY, TUE).iter().map(|b| b.time).collect();
    for (forming, newest) in [(false, TUE - DAY), (true, TUE)] {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let hub = stored_hub(&runtime, &store);
        let vendor: Arc<dyn HistoricalData> = if forming {
            Arc::new(BatchHistory::new(10))
        } else {
            Arc::new(ClosedDays { through: TUE })
        };
        hub.seat(taji_robinhood::provider(), vendor);
        let policy = pinned(Some(taji_robinhood::provider()));
        for limit in [1, 5] {
            let ask = tail_now("AAPL", Timeframe::Daily, limit, Some(now));
            let answer = hub
                .read_cut(&ask, &policy, &Paid::default(), false, now)
                .block()
                .expect("an answer");
            let got: Vec<i64> = bars_of(&answer.parts[0]).iter().map(|b| b.time).collect();
            let served: Vec<i64> = (closed.iter().copied())
                .chain(forming.then_some(TUE))
                .collect();
            let want = &served[served.len() - limit..];
            assert_eq!(got, want, "forming {forming}, limit {limit}");
            assert_eq!(got.last(), Some(&newest));
        }
    }
}

/// A 5m tail on a linked hub read twice inside a 5m bar is `limit` closed
/// bars both times: the held answer's partial bar is not counted.
#[test]
fn a_held_five_minute_tail_is_limit_closed_bars() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_robinhood::provider(), Arc::new(BatchHistory::new(10)));
    let now = 1_791_900_150; // 10:02:30 ET
    let policy = pinned(Some(taji_robinhood::provider()));
    let ask = tail_now("AAPL", Timeframe::FiveMinute, 10, None);
    for read in 0..2 {
        let answer = hub
            .read_cut(&ask, &policy, &Paid::default(), true, now)
            .block()
            .expect("an answer");
        let got = bars_of(&answer.parts[0]);
        assert_eq!(got.len(), 10, "read {read}");
        assert_eq!(
            got.last().map(|b| b.time),
            Some(now - 450),
            "read {read}: 09:55"
        );
    }
}

/// A tail with a past `to` is cut at `to`, not at the wall clock: no bar
/// closing after `to` is answered (the store holding the whole day).
#[test]
fn a_past_tail_holds_no_bar_closing_after_its_to() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let wed = TUE + DAY;
    seed_alpaca(&store, Interval::Daily, &days(TUE - 40 * DAY, wed), wed);
    seed_tiers(
        &store,
        ("AAPL", InstrumentClass::Equity),
        &session_bars(Timeframe::OneMinute, TUE - DAY, wed),
        wed,
    );
    let daily = hub
        .fetch_cut(
            &tail_now("AAPL", Timeframe::Daily, 5, Some(TUE + 18 * 3_600)),
            &store_only(),
        )
        .block()
        .expect("an answer");
    let got = bars_of(&daily.parts[0]);
    assert_eq!(got.len(), 5);
    assert_eq!(
        got.last().map(|b| b.time),
        Some(TUE - DAY),
        "Tuesday's close is after 14:00"
    );
    let to = TUE + 14 * 3_600 + 120; // 10:02 ET
    let five = hub
        .fetch_cut(
            &tail_now("AAPL", Timeframe::FiveMinute, 10, Some(to)),
            &store_only(),
        )
        .block()
        .expect("an answer");
    let got = bars_of(&five.parts[0]);
    assert_eq!(got.len(), 10);
    assert_eq!(
        got.last().map(|b| b.time),
        Some(to - 420),
        "09:55, not a 10:00 of two minutes"
    );
}

/// A forming read (`fetch` with no `at`, uncut) whose `to` is past keeps no bar
/// closing after `to`: the forming bar is only the wall clock's.
#[test]
fn a_forming_tail_with_a_past_to_holds_no_bar_closing_after_it() {
    let (_tmp, store) = store();
    let wed = TUE + DAY;
    seed_alpaca(&store, Interval::Daily, &days(TUE - 40 * DAY, wed), wed);
    seed_tiers(
        &store,
        ("AAPL", InstrumentClass::Equity),
        &session_bars(Timeframe::OneMinute, TUE - DAY, wed),
        wed,
    );
    let forming = |timeframe, limit, to| {
        let ask = tail_now("AAPL", timeframe, limit, Some(to));
        let answer = super::read::held_bars_at(&store, &ask, &store_only(), false, wed + 5 * DAY)
            .expect("an answer");
        bars_of(&answer.parts[0])
    };
    let daily = forming(Timeframe::Daily, 5, TUE + 18 * 3_600);
    assert_eq!(daily.len(), 5);
    assert_eq!(
        daily.last().map(|b| b.time),
        Some(TUE - DAY),
        "Tuesday's close is after 14:00"
    );
    let to = TUE + 14 * 3_600 + 120; // 10:02 ET
    let five = forming(Timeframe::FiveMinute, 10, to);
    assert_eq!(five.len(), 10);
    assert_eq!(
        five.last().map(|b| b.time),
        Some(to - 420),
        "09:55, not a 10:00 of two minutes"
    );
}

/// A tail ends at its own `to`: one asked a moment before the clock answers
/// no bar opened after it, while one at the caller's own now keeps its
/// forming bar unless the read cuts.
#[test]
fn a_tail_ends_at_its_own_to_inside_the_slack() {
    let (_tmp, store) = store();
    let wed = TUE + DAY;
    seed_alpaca(
        &store,
        Interval::OneMinute,
        &session_bars(Timeframe::OneMinute, TUE - DAY, wed),
        wed,
    );
    let ten = TUE + 14 * 3_600; // 10:00 ET
    let now = ten + 150; // 10:02:30
    let last = |to, cut| {
        let ask = tail_now("AAPL", Timeframe::OneMinute, 5, Some(to));
        let answer =
            super::read::held_bars_at(&store, &ask, &store_only(), cut, now).expect("an answer");
        bars_of(&answer.parts[0]).last().map(|b| b.time)
    };
    assert_eq!(
        last(now - 45, false),
        Some(ten + 60),
        "10:01, none after 10:01:45"
    );
    assert_eq!(last(now, false), Some(ten + 120), "the forming 10:02");
    assert_eq!(last(now, true), Some(ten + 60), "cut: the closed 10:01");
}

/// A crypto pair's D tail at noon UTC is `limit` closed UTC days: the running
/// day is not counted.
#[test]
fn a_crypto_daily_tail_is_limit_closed_days() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let noon = TUE + 12 * 3_600;
    let rows: Vec<OHLCV> = (0..13)
        .map(|i| daily(TUE - 12 * DAY + i * DAY, 1.5))
        .collect();
    seed_symbol(
        &store,
        ("BTC/USD", InstrumentClass::Crypto),
        Interval::Daily,
        &rows,
        noon,
    );
    let answer = hub
        .read_cut(
            &tail_now("BTC/USD", Timeframe::Daily, 3, None),
            &store_only(),
            &Paid::default(),
            true,
            noon,
        )
        .block()
        .expect("an answer");
    let got: Vec<i64> = bars_of(&answer.parts[0]).iter().map(|b| b.time).collect();
    assert_eq!(got, [TUE - 3 * DAY, TUE - 2 * DAY, TUE - DAY]);
}

/// An Alpaca 1m tail at 11:00 ET is `limit` bars ending at its SIP ceiling,
/// and a second read with the series held to that ceiling asks no vendor.
#[test]
fn an_alpaca_minute_tail_counts_from_the_ceiling() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_alpaca::provider(), vendor.clone());
    let now = TUE + 15 * 3_600; // 11:00 ET
    let policy = pinned(Some(taji_alpaca::provider()));
    let ask = tail_now("AAPL", Timeframe::OneMinute, 100, None);
    let calls = || vendor.calls().len() + vendor.singles.lock().expect("the call log").len();
    let mut asked = Vec::new();
    for read in 0..2 {
        let answer = hub
            .read_cut(&ask, &policy, &Paid::default(), true, now)
            .block()
            .expect("an answer");
        assert_eq!(bars_of(&answer.parts[0]).len(), 100, "read {read}");
        asked.push(calls());
        store.settled().expect("landed");
    }
    assert_eq!(asked[0], asked[1], "the held read asked the vendor");
}

/// The order that makes the store worth having, at population scale: a covered
/// roster asks the vendor nothing at all.
#[test]
fn a_covered_population_makes_no_vendor_call() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(BatchHistory::new(10));
    hub.seat(taji_robinhood::provider(), vendor.clone());

    let names: Vec<String> = (0..3).map(|i| format!("S{i}")).collect();
    for symbol in &names {
        store
            .seed(
                &super::Series {
                    symbol: symbol.clone(),
                    class: InstrumentClass::Equity,
                    interval: Interval::Daily,
                    adjustment: Adjustment::SplitSpinoff,
                    provider: taji_robinhood::provider(),
                    session: EquitySession::Regular,
                },
                &(0..20)
                    .map(|i| daily(D0 + i * DAY, 10.0 + i as f64))
                    .collect::<Vec<_>>(),
                (D0, D0 + 20 * DAY),
                false,
                Fetch {
                    at_utc: AFTER_CLOSE,
                    from: D0,
                    to: D0 + 20 * DAY,
                    rows: 20,
                    cost_usd: Decimal::ZERO,
                },
                None,
                None,
            )
            .expect("the seeded series");
    }

    let answer = hub
        .fetch_cut(
            &bars_get(&population(&names)),
            &pinned(Some(taji_robinhood::provider())),
        )
        .block()
        .expect("the store answers");
    assert_eq!(answer.parts.len(), names.len(), "{:?}", answer.missing);
    for part in &answer.parts {
        assert_eq!(part.source, Source::Store);
    }
    assert!(
        vendor.calls().is_empty(),
        "a covered roster was bought again: {:?}",
        vendor.calls()
    );
}

/// What `ask` off Alpaca answers, whichever way its source reads it.
async fn alpaca_read(hub: &Hub, ask: &products::Unit) -> Result<Value, TradingError> {
    match super::raw::read(hub, taji_alpaca::provider(), ask).await {
        Some(answer) => {
            let answer = answer?;
            super::raw::parse(
                taji_alpaca::provider(),
                answer.format,
                &answer.pages,
                ask,
                0,
            )
            .map_err(TradingError::Vendor)
        }
        None => Ok((hub.plugin(taji_alpaca::provider())?)
            .read(&hub.cx(taji_alpaca::provider()), ask)
            .await?),
    }
}

/// A loopback HTTP server answering `[]` to each of `requests` requests, and
/// handing back each request's head: the fake vendor for a trading-host read.
fn fake_http(requests: usize) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", listener.local_addr().expect("its address"));
    let (heads, seen) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.expect("a connection");
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            heads
                .send(String::from_utf8_lossy(&head).to_lowercase())
                .expect("the test is listening");
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n[]",
                )
                .expect("the answer");
        }
    });
    (base, seen)
}

/// Paper and live keys are separate pairs, so the assets and calendar reads go
/// to the host of the record that answered, with that record's key: a
/// live-only link reads the live host, a paper one the paper host.
#[test]
fn alpaca_reference_reads_take_the_records_host_and_key() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let live = tempfile::tempdir().expect("a state dir");
    let vault = vault_at(live.path());
    assert!(taji_secrets::pair::store(
        Some(&vault),
        "alpaca-live",
        "AKL1EXAMPLE01",
        "not-a-secret",
    ));
    let linked = alpaca_hub(&rt, live.path());
    linked.unlocked(Some(&vault));
    let (login, trading_url) = taji_alpaca::source::Alpaca::default()
        .login(&linked.cx(taji_alpaca::provider()))
        .expect("the live record");
    assert_eq!(login.label(), "LE01");
    assert_eq!(trading_url, taji_alpaca::LIVE_TRADING_URL);

    let paper = tempfile::tempdir().expect("a state dir");
    std::fs::write(
        paper.path().join(".env"),
        "ALPACA_API_KEY=PA1EXAMPLE01\nALPACA_API_SECRET=not-a-secret\n",
    )
    .expect("the fallback pair");
    let linked = alpaca_hub(&rt, paper.path());
    linked.reseat(taji_alpaca::provider());
    let (_, paper_url) = taji_alpaca::source::Alpaca::default()
        .login(&linked.cx(taji_alpaca::provider()))
        .expect("the paper record");
    assert_eq!(paper_url, taji_alpaca::PAPER_TRADING_URL);

    // Both planes send to the host they are handed, with the key they are handed.
    let (base, heads) = fake_http(1);
    let client = {
        let _inside = rt.enter();
        taji_alpaca::AlpacaClient::new(
            alpaca_login("AKL1EXAMPLE01", "not-a-secret"),
            &base,
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        )
    };
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    assert!(
        taji_alpaca::source::assets(&hub.cx(taji_alpaca::provider()), &client)
            .block()
            .expect("assets")
            .is_empty()
    );
    let head = heads.recv().expect("a request");
    assert!(head.starts_with("get /v2/assets?"), "{head}");
    assert!(head.contains("apca-api-key-id: akl1example01"), "{head}");
}

/// A vendor on loopback answering each request line with `answer`'s status and
/// body, sending every line it was asked back to the test.
fn fake_vendor(
    requests: usize,
    answer: fn(&str) -> (u16, &'static str),
) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", listener.local_addr().expect("its address"));
    let (lines, seen) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.expect("a connection");
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let line = String::from_utf8_lossy(&head)
                .lines()
                .next()
                .unwrap_or_default()
                .to_string();
            let (status, body) = answer(&line);
            let _ = lines.send(line);
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });
    (base, seen)
}

/// A keyless hub linked to Alpaca alone, its client seated on `base`.
fn hub_on(rt: &tokio::runtime::Runtime, base: &str) -> Arc<Hub> {
    let _inside = rt.enter();
    Hub::sourced(
        vec![(taji_alpaca::provider(), FakeStream::new())],
        alpaca_on(base),
        rt.handle().clone(),
        Store::temp(),
    )
}

/// `p` linked with no key: wanted, granted `plan`.
pub(crate) fn linked_on(hub: &Hub, p: ProviderId, plan: plugin::Plan) {
    lock(&hub.wanted).push(p);
    hub.seat_grants(p, plan);
}

/// A login on a synthetic Alpaca pair, granted 127.0.0.1 only.
pub(crate) fn alpaca_login(key: &str, secret: &str) -> taji_brokerage::egress::Login {
    taji_brokerage::egress::harness::fixed("alpaca", &["key"], &[("key", key), ("secret", secret)])
        .1
}

/// An Alpaca arm that counts its binds and binds nothing.
#[derive(Default)]
struct Counted(Arc<std::sync::atomic::AtomicUsize>);

#[async_trait::async_trait]
impl plugin::VenueArm for Counted {
    fn id(&self) -> &'static str {
        taji_alpaca::venue().wire()
    }

    async fn bind(
        &self,
        _cx: &plugin::Cx,
        _row: plugin::Bind<'_>,
    ) -> Result<plugin::Bound, plugin::BindError> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(plugin::BindError::Never(VendorError::NoSource(
            "counted".into(),
        )))
    }
}

/// A hub whose Alpaca arm only counts, and how many binds reached it.
/// Inside a runtime.
pub(crate) fn counted_alpaca_hub() -> (Arc<Hub>, impl Fn() -> usize) {
    let arm = Counted::default();
    let binds = arm.0.clone();
    let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        venues: vec![Arc::new(arm)],
        ..Arc::into_inner(hub).expect("the one hub")
    });
    (hub, move || binds.load(std::sync::atomic::Ordering::SeqCst))
}

/// The built-in sources, Alpaca's on a REST client whose data host is `base`.
/// Called inside a runtime.
pub(crate) fn alpaca_on(base: &str) -> Vec<Arc<dyn plugin::Source>> {
    alpaca_over(
        taji_alpaca::AlpacaClient::new(
            alpaca_login("PK", "not-a-secret"),
            taji_alpaca::PAPER_TRADING_URL,
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        )
        .with_data_url(base),
    )
}

/// The built-in sources, TradeStation's reading the server at `base`, its
/// budgets and caps its own as a sign-in's are.
pub(crate) fn tradestation_on(base: &str) -> Vec<Arc<dyn plugin::Source>> {
    let limits = Arc::new(taji_tradestation::ratelimit::RateLimits::new());
    let mut all = Vendors::builtin().seat().0;
    all.retain(|source| source.facts().id != taji_tradestation::source::FACTS.id);
    all.push(Arc::new(taji_tradestation::source::TradeStation::on(
        base, limits,
    )));
    all
}

/// The built-in sources, Alpaca's seated on `client`.
pub(crate) fn alpaca_over(client: taji_alpaca::AlpacaClient) -> Vec<Arc<dyn plugin::Source>> {
    let mut all = Vendors::builtin().seat().0;
    all.retain(|source| source.facts().id != taji_alpaca::source::FACTS.id);
    all.push(Arc::new(taji_alpaca::source::Alpaca::over(client)));
    all
}

/// The built-in sources, Robinhood agentic's `agentic`.
pub(crate) fn robinhood_agentic_over(
    agentic: Arc<taji_robinhood::source::RobinhoodAgentic>,
) -> Vec<Arc<dyn plugin::Source>> {
    let mut all = Vendors::builtin().seat().0;
    all.retain(|source| source.facts().id != taji_robinhood::source::FACTS.id);
    all.push(agentic);
    all
}

/// A hub over `store` with Yahoo seated on `client`. A test's own.
pub(crate) fn yahoo_hub(
    client: taji_yahoo::Client,
    runtime: tokio::runtime::Handle,
    store: Store,
) -> Arc<Hub> {
    let all = yahoo_over(Vendors::builtin().seat().0, client);
    let hub = Hub::sourced(Vec::new(), all, runtime, store);
    hub.seat_asked();
    hub
}

/// `seats` with Yahoo over `client` in place of the built-in one, which a hub
/// with no Python worker leaves unseated.
pub(crate) fn yahoo_over(
    mut seats: Vec<Arc<dyn plugin::Source>>,
    client: taji_yahoo::Client,
) -> Vec<Arc<dyn plugin::Source>> {
    seats.retain(|source| source.facts().id != taji_yahoo::source::FACTS.id);
    seats.push(Arc::new(taji_yahoo::source::Yahoo::over(client)));
    seats
}

/// A Yahoo client whose every call is refused: a seat no read asks.
pub(crate) fn unasked_yahoo() -> taji_yahoo::Client {
    let refused = |_: &str, name: &str, _: &Value| {
        Err(taji_python::CallError::Worker(format!(
            "yahoo.{name} was asked"
        )))
    };
    taji_yahoo::Client::stubbed(taji_python::Worker::fake(refused), "")
}

/// A Yahoo client whose `yahoo.py` functions answer `answer(name, args)`,
/// wrapped as `yahoo.py` wraps them: `page`'s `{"request", "answer"}` text,
/// its call's arguments by position, and `days`' dates. No yfinance call.
pub(crate) fn yahoo_answering(
    answer: impl Fn(&str, &[Value]) -> Value + Send + Sync + 'static,
) -> taji_yahoo::Client {
    let worker = taji_python::Worker::fake(move |_, name, args| {
        let args = args.as_array().map(Vec::as_slice).unwrap_or_default();
        let text = |i: usize| args[i].as_str().expect("a text argument");
        Ok(match name {
            "page" => {
                let asked: Vec<Value> = serde_json::from_str(text(1)).expect("its arguments");
                let request = json!([{"method": "yfinance", "url": text(0), "params": asked}]);
                json!({"request": request, "answer": answer(text(0), &asked)})
                    .to_string()
                    .into()
            }
            "days" => {
                let day = |i: usize| text(i).parse::<jiff::civil::Date>().expect("a date");
                let (mut at, end) = (day(0), day(1));
                let mut days = Vec::new();
                while at < end {
                    let next = at.tomorrow().expect("a next day");
                    days.push(json!([at.to_string(), next.to_string()]));
                    at = next;
                }
                Value::Array(days)
            }
            _ => answer(name, args),
        })
    });
    taji_yahoo::Client::stubbed(worker, "")
}

/// A past chain day off Alpaca is that day's listing, held unquoted: the
/// contracts of its window asked `status=inactive`, no snapshot, its strikes
/// centred on 2025-02-28's raw close (never 03-03's), knowable at the open,
/// no open interest (the vendor's is now's). Priced, it is free; over two
/// days, or missing the open, refused. A day listing nothing is held empty.
#[test]
fn a_past_chain_is_its_days_listing() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let bar =
        |t: &str, c: f64| serde_json::json!({"t": t, "o": c, "h": c, "l": c, "c": c, "v": 1000});
    let contract = |symbol: &str| {
        serde_json::json!({"symbol": symbol, "status": "inactive", "tradable": false,
            "style": "american", "multiplier": "100", "open_interest": "62", "ppind": true})
    };
    let contracts: Vec<Value> = [
        "SPY250303C00593000",
        "SPY250303P00593000",
        "SPY250303C00594000",
        "SPY250303P00594000",
        "SPY250303C00595000",
        "SPY250303P00595000",
        "SPY250303C00583000",
        "SPY250304P00594000",
    ]
    .into_iter()
    .map(contract)
    .collect();
    let server = rt.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v2/stocks/bars"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "bars": {"SPY": [
                    bar("2025-02-27T05:00:00Z", 584.0),
                    bar("2025-02-28T05:00:00Z", 594.18),
                    bar("2025-03-03T05:00:00Z", 583.0)]},
                "next_page_token": null})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v2/options/contracts"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"option_contracts": contracts, "next_page_token": null}),
            ))
            .mount(&server)
            .await;
        server
    });
    let (_tmp, store) = store();
    let client = {
        let _inside = rt.enter();
        taji_alpaca::AlpacaClient::new(
            alpaca_login("PK", "not-a-secret"),
            &server.uri(),
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        )
        .with_data_url(&server.uri())
    };
    let hub = Hub::sourced(
        vec![(
            taji_alpaca::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        alpaca_over(client),
        rt.handle().clone(),
        store.clone(),
    );
    // 2025-03-03's New York day, `[midnight, next midnight)`.
    let (midnight, next) = (1_740_978_000, 1_741_064_400);
    let day = |to: i64| Get {
        from: Some(midnight),
        to,
        ..products::chain_ask(&"equity:SPY".parse().unwrap(), "dte=0&strikes=2")
    };
    let answer = hub
        .fetch(&day(next), &alpaca(), &Paid::default())
        .block()
        .expect("the listing");
    assert_eq!(answer.parts.len(), 1, "{answer:?}");
    store.settled().expect("landed");
    assert!(super::store::chain_day(&store.root, &item("SPY"), "2025-03-03").is_some());
    let rows = super::store::read_chain(
        &store.root,
        &super::store::chain_id(&item("SPY"), taji_alpaca::provider()),
        "2025-03-03",
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    let open_us = 1_741_012_200 * 1_000_000;
    let mut held: Vec<String> = rows
        .iter()
        .map(|(ts, knowable, line)| {
            let r = &line.row;
            assert_eq!((*ts, *knowable), (open_us, open_us), "{}", r.contract);
            assert_eq!(
                (r.bid, r.ask, r.mid, r.open_interest),
                (None, None, None, None),
                "{}",
                r.contract
            );
            r.contract.clone()
        })
        .collect();
    held.sort();
    assert_eq!(
        held,
        [
            "SPY250303C00594000",
            "SPY250303C00595000",
            "SPY250303P00594000",
            "SPY250303P00595000"
        ]
    );
    let asked = rt.block_on(server.received_requests()).expect("recorded");
    let contracts: Vec<String> = asked
        .iter()
        .filter(|r| r.url.path() == "/v2/options/contracts")
        .map(|r| r.url.query().unwrap_or_default().to_string())
        .collect();
    assert!(!contracts.is_empty(), "{asked:?}");
    assert!(
        contracts.iter().all(|q| q.contains("status=inactive")),
        "{contracts:?}"
    );
    assert!(
        asked.iter().all(|r| !r.url.path().contains("snapshots")),
        "{asked:?}"
    );
    let pricing = Policy {
        dry_run: true,
        ..alpaca()
    };
    let priced = hub
        .fetch(&day(next), &pricing, &Paid::default())
        .block()
        .expect("a price");
    assert_eq!(priced.parts[0].cost_usd, Some(rust_decimal::Decimal::ZERO));
    let refused = hub
        .fetch(&day(next + 86_400), &alpaca(), &Paid::default())
        .block();
    assert!(
        format!("{refused:?}").contains("a past chain is one New York day"),
        "{refused:?}"
    );
    let after_open = Get {
        from: Some(1_741_014_000),
        ..day(next)
    };
    let refused = hub.fetch(&after_open, &alpaca(), &Paid::default()).block();
    assert!(
        format!("{refused:?}").contains("a past chain's span holds its day's open"),
        "{refused:?}"
    );
    // 2025-03-05 lists no contract the mock serves: its day is held, empty.
    let (wed, wed_next) = (midnight + 2 * 86_400, next + 2 * 86_400);
    let empty = Get {
        from: Some(wed),
        ..day(wed_next)
    };
    hub.fetch(&empty, &alpaca(), &Paid::default())
        .block()
        .expect("the empty listing");
    store.settled().expect("landed");
    assert!(super::store::chain_day(&store.root, &item("SPY"), "2025-03-05").is_some());
}

/// A source that serves chains at now only takes no span: a past chain's dry
/// run pinned to Schwab is refused, never priced, as its fetch is.
#[test]
fn a_past_chain_on_a_now_only_source_is_refused_even_priced() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = Hub::stored(
        vec![(
            taji_schwab::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        rt.handle().clone(),
        store,
    );
    let g = Get {
        from: Some(1_740_978_000),
        to: 1_741_064_400,
        ..products::chain_ask(&"equity:SPY".parse().unwrap(), "dte=0&strikes=2")
    };
    let pricing = Policy {
        provider: Some(taji_schwab::provider()),
        dry_run: true,
        ..Policy::default()
    };
    let priced = hub.fetch(&g, &pricing, &Paid::default()).block();
    assert!(
        format!("{priced:?}").contains("does not take from"),
        "{priced:?}"
    );
}

/// An index chain asked `$SPX` asks Alpaca for `SPX`, never answering
/// `502 · $SPX is not a symbol`.
#[test]
fn an_alpaca_chain_asked_dollar_spx_asks_for_spx() {
    let (base, lines) = fake_vendor(8, |_| {
        (
            200,
            r#"{"option_contracts":[],"snapshots":{},"next_page_token":null}"#,
        )
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let client = {
        let _inside = rt.enter();
        taji_alpaca::AlpacaClient::new(
            alpaca_login("PK", "not-a-secret"),
            &base,
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        )
        .with_data_url(&base)
    };
    let hub = Hub::sourced(
        vec![(taji_alpaca::provider(), FakeStream::new())],
        alpaca_over(client),
        rt.handle().clone(),
        Store::temp(),
    );
    let read = hub.fetch_cut(&chain_ask(&["index:SPX"]), &alpaca()).block();
    let asked: Vec<String> = lines.try_iter().collect();
    assert!(
        asked
            .iter()
            .any(|l| l.contains("/v2/options/contracts?") && l.contains("underlying_symbols=SPX&")),
        "{read:?} {asked:?}"
    );
}

/// A chain of an item with no chain (an option) is the ask's fault, refused
/// before any vendor is asked.
#[test]
fn a_malformed_underlying_is_a_bad_ask_unsent() {
    let (base, lines) = fake_vendor(1, |_| (200, "{}"));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = hub_on(&rt, &base);
    for policy in [Policy::default(), alpaca()] {
        let read = hub
            .fetch_cut(&chain_ask(&["option:AAPL261218C00330000"]), &policy)
            .block();
        assert!(matches!(read, Err(ReadError::BadAsk { .. })), "{read:?}");
    }
    assert!(lines.try_iter().next().is_none());
}

/// A Basic key's SIP history asks no `end` inside the last [`SIP_CLIP_SECS`],
/// which the vendor 403s: `statistics` (its auctions and its option bars),
/// `quotes` and `trades` asked up to now each end short of it.
#[test]
fn a_basic_keys_sip_history_ends_short_of_now() {
    // Statistics: the auctions, the active and inactive listings (one contract
    // each, so one bars call), then quotes and trades.
    let (base, lines) = fake_vendor(6, |line| {
        if line.contains("/v2/options/contracts?") {
            let contract = r#"{"option_contracts":[{"symbol":"AAPL991231C00100000","type":"call","expiration_date":"2099-12-31"}],"next_page_token":null}"#;
            return (200, contract);
        }
        (200, "{}")
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    // Its trading host is `base` too: the listings are asked there.
    let client = {
        let _inside = rt.enter();
        taji_alpaca::AlpacaClient::new(
            alpaca_login("PK", "not-a-secret"),
            &base,
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        )
        .with_data_url(&base)
    };
    let hub = Hub::sourced(
        vec![(taji_alpaca::provider(), FakeStream::new())],
        alpaca_over(client),
        rt.handle().clone(),
        Store::temp(),
    );
    hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(false));
    let now = taji_types::clock::now().as_second();
    for product in [
        DataProduct::Statistics,
        DataProduct::Quotes,
        DataProduct::Trades,
    ] {
        let ask = products::Unit {
            product,
            class: InstrumentClass::Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: Some(now - 86_400),
            to: Some(now),
            limit: None,
            words: std::collections::BTreeMap::new(),
            refresh: false,
        };
        let read = alpaca_read(&hub, &ask).block();
        assert!(read.is_ok(), "{product:?}: {read:?}");
    }
    // The clip reads its own clock after `now`: the bound is the clock after it.
    let now_after = taji_types::clock::now().as_second();
    let asked: Vec<String> = (lines.try_iter())
        .filter(|line| !line.contains("/v2/options/contracts?"))
        .collect();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert!(asked.iter().any(|l| l.contains("/v1beta1/options/bars?")));
    for line in asked {
        let end = line
            .replace("%3A", ":")
            .split("end=")
            .nth(1)
            .and_then(|rest| rest.split(['&', ' ']).next().map(str::to_string))
            .expect("an end");
        let end: jiff::Timestamp = end.parse().expect("RFC 3339");
        assert!(
            end.as_second() <= now_after - taji_alpaca::source::SIP_CLIP_SECS,
            "{line}"
        );
    }
}

/// Alpaca's bars ceiling is SIP's: an equity read stops [`SIP_CLIP_SECS`]
/// short of now, a crypto pair's runs to now.
#[test]
fn alpacas_bars_ceiling_clips_sip_only() {
    let now = taji_types::clock::now().as_second();
    for (symbol, class, ceiling) in [
        (
            "AAPL",
            InstrumentClass::Equity,
            now - taji_alpaca::source::SIP_CLIP_SECS,
        ),
        ("BTC/USD", InstrumentClass::Crypto, now),
    ] {
        let (_tmp, store) = store();
        let vendor = Vendor::new(Vec::new());
        let ask = HistoryAsk {
            item: Subject::of_row(class, symbol).unwrap(),
            timeframe: Timeframe::OneMinute,
            from: now - 3_600,
            to: now,
            adjustment: Adjustment::SplitSpinoff,
            session: EquitySession::Extended,
            limit: None,
        };
        serve_over(&vendor, &store, &ask, now).expect("an answer");
        let ends: Vec<i64> = vendor.asked().iter().map(|(_, to)| *to).collect();
        assert_eq!(ends, vec![ceiling], "{symbol}");
    }
}

/// An ask wholly inside the window a Basic key cannot read is no rows, and
/// asks the vendor nothing.
#[test]
fn a_basic_keys_sip_history_inside_the_window_is_empty() {
    let (base, lines) = fake_vendor(1, |_| (200, "{}"));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = hub_on(&rt, &base);
    hub.seat_grants(taji_alpaca::provider(), taji_alpaca::source::plan(false));
    let now = taji_types::clock::now().as_second();
    let ask = products::Unit {
        product: DataProduct::Statistics,
        class: InstrumentClass::Equity,
        asked: Some("equity:AAPL".parse().unwrap()),
        from: Some(now - 60),
        to: Some(now),
        limit: None,
        words: std::collections::BTreeMap::new(),
        refresh: false,
    };
    let read = alpaca_read(&hub, &ask).block().expect("a read");
    assert_eq!(read["rows"], serde_json::json!([]));
    assert!(lines.try_iter().next().is_none());
}

/// `symbol`'s `quotes` read now off `hub`: its one part, else its refusal.
fn quote_read(hub: &Hub, symbol: &str) -> Result<Part, ReadError> {
    let ask = Get::new(
        DataProduct::Quotes,
        vec![item(symbol)],
        taji_types::clock::now().as_second(),
    );
    sole_part(hub.fetch_cut(&ask, &Policy::default()).block())
}

/// SIP or nothing: the equity quote asks `feed=sip` and, refused it on a Basic
/// key (the vendor's 403, `plugins/alpaca/README.md`), `delayed_sip` — never the
/// unnamed feed, which is IEX.
#[test]
fn an_equity_quote_asks_sip_then_delayed_sip() {
    let (base, lines) = fake_vendor(2, |line| {
        if line.contains("feed=sip ") {
            (
                403,
                r#"{"message":"subscription does not permit querying recent SIP data"}"#,
            )
        } else {
            (
                200,
                r#"{"AAPL":{"latestTrade":{"p":100.25,"t":"2026-01-02T15:00:00Z"},"symbol":"AAPL"}}"#,
            )
        }
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let part = quote_read(&hub_on(&rt, &base), "AAPL").expect("a quote");
    let row = quoted(&part);
    assert_eq!(row.delayed, Some(true), "{row:?}");
    assert_eq!(part.provider, Some(taji_alpaca::provider()), "{row:?}");
    assert_eq!(
        row.last,
        Some(rust_decimal::Decimal::new(10025, 2)),
        "{row:?}"
    );
    let asked: Vec<String> = lines.try_iter().collect();
    assert!(
        asked[0].starts_with("GET /v2/stocks/snapshots?symbols=AAPL&feed=sip "),
        "{asked:?}"
    );
    assert!(asked[1].contains("feed=delayed_sip"), "{asked:?}");
}

/// A pair prices off the crypto snapshot, shaped as the vendor answers it.
#[test]
fn a_crypto_quote_reads_the_crypto_snapshot() {
    let (base, lines) = fake_vendor(1, |_| {
        (
            200,
            r#"{"snapshots":{"BTC/USD":{"latestTrade":{"i":1001,"p":50000.5,"s":0.001,"t":"2026-01-02T15:00:00.5Z","tks":"B"}}}}"#,
        )
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let part = quote_read(&hub_on(&rt, &base), "BTC/USD").expect("a quote");
    let row = quoted(&part);
    assert_eq!(
        row.last,
        Some(rust_decimal::Decimal::new(5_000_050, 2)),
        "{row:?}"
    );
    let asked = lines.recv().expect("one request");
    assert!(
        asked.starts_with("GET /v1beta3/crypto/us-1/snapshots?symbols=BTC%2FUSD "),
        "{asked}"
    );
}

/// An OCC contract prices off the options snapshot, `opra` then `indicative`.
#[test]
fn an_option_quote_reads_the_options_snapshot() {
    let (base, lines) = fake_vendor(2, |line| {
        if line.contains("feed=opra") {
            (
                403,
                r#"{"message":"subscription does not permit querying OPRA data"}"#,
            )
        } else {
            (
                200,
                r#"{"snapshots":{"AAPL260925C00120000":{"latestTrade":{"c":"g","p":2.15,"s":1,"t":"2026-01-02T15:00:00Z","x":"C"}}}}"#,
            )
        }
    });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let part = quote_read(&hub_on(&rt, &base), "AAPL260925C00120000").expect("a quote");
    assert_eq!(part.provider, Some(taji_alpaca::provider()));
    let row = quoted(&part);
    assert_eq!(row.delayed, Some(true), "{row:?}");
    assert_eq!(
        row.last,
        Some(rust_decimal::Decimal::new(215, 2)),
        "{row:?}"
    );
    assert_eq!(row.last_conditions, ["g"], "{row:?}");
    let asked: Vec<String> = lines.try_iter().collect();
    assert!(
        asked[0]
            .starts_with("GET /v1beta1/options/snapshots?symbols=AAPL260925C00120000&feed=opra "),
        "{asked:?}"
    );
}

/// A quote goes to the first linked source that reads a point quote for the
/// symbol's class: an index to TradeStation (here keyless, so its own refusal
/// is what proves it was asked), and with only Alpaca linked, a refusal naming
/// the class.
#[test]
fn a_quote_routes_by_the_symbols_class() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let both = Hub::new(
        vec![
            (taji_alpaca::provider(), FakeStream::new()),
            (taji_tradestation::provider(), FakeStream::new()),
        ],
        rt.handle().clone(),
    );
    let Err(err) = quote_read(&both, "$SPX.X") else {
        panic!("a keyless TradeStation answered");
    };
    assert!(
        matches!(
            err,
            ReadError::NotLinked {
                provider: p,
                ..
            } if p == taji_tradestation::provider()
        ),
        "{err:?}"
    );

    let alpaca = Hub::new(
        vec![(taji_alpaca::provider(), FakeStream::new())],
        rt.handle().clone(),
    );
    let Err(err) = quote_read(&alpaca, "$SPX.X") else {
        panic!("Alpaca quoted an index");
    };
    assert!(
        matches!(
            err,
            ReadError::NotServed {
                class: Some(InstrumentClass::Index),
                ..
            }
        ),
        "{err:?}"
    );
}

/// Robinhood alone quotes an index and a stock, as it streams them (here
/// keyless, so its own refusal proves it was asked).
#[test]
fn robinhood_quotes_an_index_and_a_stock() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(
        vec![(taji_robinhood::provider(), FakeStream::new())],
        rt.handle().clone(),
    );
    let Err(err) = quote_read(&hub, "$SPX") else {
        panic!("a keyless Robinhood answered");
    };
    assert!(
        matches!(
            err,
            ReadError::NotLinked {
                provider: p,
                ..
            } if p == taji_robinhood::provider()
        ),
        "{err:?}"
    );
    let Err(err) = quote_read(&hub, "AAPL") else {
        panic!("a keyless Robinhood answered");
    };
    assert!(
        matches!(
            err,
            ReadError::NotLinked {
                provider: p,
                ..
            } if p == taji_robinhood::provider()
        ),
        "{err:?}"
    );
}

/// A quote tick's book is a sim quote at the vendor's quote time, else when
/// Taji took it unless delayed, each to the second; a one-sided book is no
/// quote.
#[test]
fn a_quote_tick_is_a_sim_quote() {
    let tick = |bid, ask, ts_event: Option<i64>| taji_brokerage::QuoteTick {
        volume: None,
        symbol: "AMD".into(),
        class: InstrumentClass::Equity,
        provider: taji_alpaca::provider(),
        bid_price: bid,
        ask_price: ask,
        bid_size: None,
        ask_size: None,
        ts_event: ts_event.map(|s| s * 1_000_000_000 + 335_689_322),
        ts_init: 1_614_009_107_000_000_000,
        delayed: Some(false),
        halted: None,
        session: None,
    };
    let (bid, ask) = (Some(Decimal::new(8766, 2)), Some(Decimal::new(8768, 2)));
    assert_eq!(
        quote_of(&tick(bid, ask, Some(1_614_009_105))),
        Some(stadium::sim::Quote {
            at: jiff::Timestamp::from_nanosecond(1_614_009_105_335_689_322).unwrap(),
            bid: Decimal::new(8766, 2),
            ask: Decimal::new(8768, 2),
            source: taji_alpaca::provider(),
            delayed: false,
        })
    );
    // A streamed undated book (TradeStation's) is dated at its arrival: a
    // stream pushes on change, and the sim takes a quote only in session and
    // newer than the order. Gate safety is the quote row's `book_ts`.
    assert_eq!(
        quote_of(&tick(bid, ask, None)).map(|q| q.at),
        jiff::Timestamp::from_second(1_614_009_107).ok()
    );
    assert_eq!(quote_of(&tick(bid, None, None)), None);
    let delayed = |ts_event| taji_brokerage::QuoteTick {
        delayed: Some(true),
        halted: None,
        session: None,
        ..tick(bid, ask, ts_event)
    };
    assert_eq!(
        quote_of(&delayed(None)),
        None,
        "a delayed book's arrival is not its age"
    );
    assert_eq!(
        quote_of(&delayed(Some(1_614_009_105))).map(|q| (q.at, q.delayed)),
        jiff::Timestamp::from_nanosecond(1_614_009_105_335_689_322)
            .ok()
            .map(|at| (at, true))
    );
}

/// With no provider linked the tick upstream refuses, so the sim fills off
/// bars alone.
#[test]
fn a_keyless_hub_quotes_nothing_to_the_sim() {
    use stadium::sim::Marks;

    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let marks = HubMarks::new(Hub::new(Vec::new(), rt.handle().clone()));
    assert_eq!(marks.quote("SPY"), None);
    assert!(
        marks.held.lock().unwrap().is_empty(),
        "a refusal is not held"
    );
}

/// One `ESZ26` minute off the vendor, its low `low`.
pub(crate) fn future_bar(time: i64, low: f64, is_closed: bool) -> BarEvent {
    BarEvent::Live(BarSnapshot {
        symbol: "ESZ26".into(),
        timeframe: Timeframe::OneMinute,
        bar: OHLCV {
            time,
            open: d(6810.0),
            high: d(6812.0),
            low: d(low),
            close: d(6805.0),
            volume: d(10.0),
            vwap: None,
            ..OHLCV::default()
        },
        is_closed,
    })
}

/// A buy limit at 6800 on `ESZ26`, Gtc, for the sim.
pub(crate) fn future_limit() -> taji_brokerage::intent::OrderIntent {
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
    };
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_types::ids::mint("intent"),
        account: "taji_sim".into(),
        source: OrderSource::Human,
        ref_price: Decimal::new(6810, 0),
        ref_price_asof: taji_types::clock::now(),
        kind: OrderKind::Order {
            instrument: Instrument::Future {
                root: "ES".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::new(6800, 0))),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

/// A future's resting limit on the sim fills off the hub's live bars, where
/// the store holds none of a running session: it rests until a closed bar
/// trades through it, then fills at the limit.
#[tokio::test(flavor = "multi_thread")]
async fn a_sim_future_limit_fills_off_the_live_feed() {
    use stadium::sim::Marks;
    use taji_brokerage::traits::ExecutionOps;

    let vendor = FakeStream::new();
    let hub = hub_over_many(vec![(taji_tradestation::provider(), vendor.clone())]);
    let marks = Arc::new(HubMarks::new(hub));
    let sim = stadium::sim::SimBroker::with_marks(stadium::clock::Clock::Wall, marks.clone());
    let placed = sim
        .place_order("tok", &future_limit())
        .await
        .expect("placed");
    let status = || async {
        sim.order_status("tok", &placed.order_id)
            .await
            .expect("status")
    };
    assert_eq!(status().await.state, "confirmed");
    settle("the future subscribed", || !vendor.asked().is_empty()).await;

    let minute = taji_types::clock::now().as_second() / 60 * 60;
    vendor.publish(future_bar(minute, 6801.0, true));
    let before = jiff::Timestamp::from_second(minute - 60).expect("a stamp");
    settle("the bar folded", || {
        !marks.since("ESZ26", before).is_empty()
    })
    .await;
    assert_eq!(
        status().await.state,
        "confirmed",
        "a bar above the limit rests it"
    );

    vendor.publish(future_bar(minute + 60, 6799.0, true));
    let at = jiff::Timestamp::from_second(minute + 60).expect("a stamp");
    settle("the second bar folded", || {
        !marks.since("ESZ26", at).is_empty()
    })
    .await;
    assert_eq!(status().await.state, "filled");
}

/// An equity's resting limit on the sim fills off the hub's live quote with
/// no bar stored or streamed: `watch` opens the quote upstream at placement,
/// each quote wakes the marks, an ask over the limit rests it, and the next
/// at it fills it at that ask, stamped with the quote's time.
#[tokio::test(flavor = "multi_thread")]
async fn a_sim_equity_limit_fills_off_a_live_quote() {
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{
        Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
    };
    use taji_brokerage::traits::ExecutionOps;

    let (hub, slot) = hub_serving_ticks(taji_alpaca::provider());
    let marks = Arc::new(HubMarks::new(hub));
    let mut wakes = marks.wakes();
    // 10:30 ET on a session day.
    let open: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let clock = Arc::new(stadium::clock::VirtualClock::new(open));
    let sim = stadium::sim::SimBroker::with_marks(
        stadium::clock::Clock::Virtual(clock.clone()),
        marks.clone(),
    );
    let limit = OrderIntent {
        hedge_ref: None,
        intent_id: taji_types::ids::mint("intent"),
        account: "taji_sim".into(),
        source: OrderSource::Human,
        ref_price: Decimal::new(100, 0),
        ref_price_asof: open,
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::new(100, 0))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    };
    let placed = sim.place_order("tok", &limit).await.expect("placed");
    let tx = opened(&slot).await;
    let mut quote = async |secs: i64, bid: i64, ask: i64| {
        let at = open + jiff::SignedDuration::from_secs(secs);
        tx.send(TickEvent::Quote(taji_brokerage::QuoteTick {
            volume: None,
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            bid_price: Some(Decimal::new(bid, 2)),
            ask_price: Some(Decimal::new(ask, 2)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(i64::try_from(at.as_nanosecond()).unwrap()),
            ts_init: 0,
            delayed: Some(false),
            halted: None,
            session: None,
        }))
        .expect("the upstream holds");
        tokio::time::timeout(fake::HANG, wakes.recv())
            .await
            .expect("the quote woke the marks")
            .expect("a wake");
        clock.set(at);
        sim.order_status("tok", &placed.order_id)
            .await
            .expect("status")
    };
    assert_eq!(quote(1, 10010, 10020).await.state, "confirmed");
    let snap = quote(2, 9990, 10000).await;
    assert_eq!(snap.state, "filled", "{snap:?}");
    let exec = &snap.legs[0].executions[0];
    assert_eq!(
        (exec.price, exec.timestamp.as_str()),
        (Decimal::new(100, 0), "2026-07-06T14:30:02Z")
    );
}

/// Yahoo streams prints and no book, and no bars: an equity's resting limit
/// on the sim is heard through its quote stream's prints alone, each print
/// waking the marks, and fills at the print that crosses it.
#[tokio::test(flavor = "multi_thread")]
async fn a_sim_equity_limit_fills_off_a_quote_streams_prints() {
    use stadium::sim::Marks;
    use taji_brokerage::traits::ExecutionOps;

    let (hub, slot) = hub_serving_ticks(taji_yahoo::provider());
    let marks = Arc::new(HubMarks::new(hub));
    assert!(marks.live_source(SYMBOL).is_err(), "yahoo streams no bars");
    assert_eq!(marks.quote_source(SYMBOL), Ok(()));
    let mut wakes = marks.wakes();
    let open: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let clock = Arc::new(stadium::clock::VirtualClock::new(open));
    let sim = stadium::sim::SimBroker::with_marks(
        stadium::clock::Clock::Virtual(clock.clone()),
        marks.clone(),
    );
    let placed = sim
        .place_order("tok", &equity_limit(SYMBOL, open))
        .await
        .expect("the limit rests");
    let tx = opened(&slot).await;
    let mut print = async |secs: i64, price: i64| {
        let at = open + jiff::SignedDuration::from_secs(secs);
        tx.send(TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: SYMBOL.into(),
            class: InstrumentClass::Equity,
            provider: taji_yahoo::provider(),
            price: Decimal::new(price, 2),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(i64::try_from(at.as_nanosecond()).unwrap()),
            ts_init: 0,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }))
        .expect("the upstream holds");
        tokio::time::timeout(fake::HANG, wakes.recv())
            .await
            .expect("the print woke the marks")
            .expect("a wake");
        clock.set(at);
        sim.order_status("tok", &placed.order_id)
            .await
            .expect("status")
    };
    assert_eq!(print(1, 10010).await.state, "confirmed");
    let snap = print(2, 9995).await;
    assert_eq!(snap.state, "filled", "{snap:?}");
    let exec = &snap.legs[0].executions[0];
    assert_eq!(
        (exec.price, exec.timestamp.as_str(), snap.why.as_deref()),
        (
            Decimal::new(9995, 2),
            "2026-07-06T14:30:02Z",
            Some("filled at yahoo's print of 2026-07-06T14:30:02Z")
        )
    );
}

/// The tick upstreams a [`sided_hub`] opened, by product.
type ProductSenders = Arc<Mutex<HashMap<DataProduct, TickTx>>>;

/// A hub over a faked TradeStation whose tick upstreams hand their senders out
/// by product, and SPY's live trades held on it.
fn sided_hub() -> (Arc<Hub>, ProductSenders, Feed) {
    let hub = hub_over_many(vec![(taji_tradestation::provider(), FakeStream::new())]);
    let senders = ProductSenders::default();
    let kept = senders.clone();
    *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |ask, _, tx| {
        kept.lock()
            .expect("the senders")
            .insert(ask.product, tx.clone());
        Ok(tokio::spawn(async move {
            let _held = tx;
            std::future::pending::<()>().await;
        })
        .abort_handle())
    }));
    let ask = StreamAsk {
        product: DataProduct::Trades,
        symbols: vec![item("SPY")],
        timeframe: None,
        since_utc: None,
        session: Some(EquitySession::H24),
        words: BTreeMap::new(),
    };
    let feed = hub.stream(&ask, &Policy::default()).expect("SPY's prints");
    (hub, senders, feed)
}

/// 2026-07-06 14:30:00 UTC plus `secs`, in nanoseconds.
fn sided_at(secs: i64) -> i64 {
    (1_783_348_200 + secs) * 1_000_000_000
}

/// SPY's live quote `bid` x `ask` in cents at `secs`, landed as the item's live quote.
async fn sided_quote(hub: &Hub, senders: &ProductSenders, secs: i64, [bid, ask]: [i64; 2]) {
    let quote = taji_brokerage::QuoteTick {
        volume: None,
        symbol: "SPY".into(),
        class: InstrumentClass::Equity,
        provider: taji_tradestation::provider(),
        bid_price: Some(Decimal::new(bid, 2)),
        ask_price: Some(Decimal::new(ask, 2)),
        bid_size: None,
        ask_size: None,
        ts_event: Some(sided_at(secs)),
        ts_init: sided_at(secs),
        delayed: Some(false),
        halted: None,
        session: None,
    };
    let tx = senders.lock().expect("the senders")[&DataProduct::Quotes].clone();
    tx.send(TickEvent::Quote(quote))
        .expect("the quotes upstream holds");
    let landed = Some(sided_at(secs));
    settle("the quote landed", || {
        hub.live_quote(&item("SPY")).and_then(|q| q.ts_event) == landed
    })
    .await;
}

/// SPY's print at `price` cents at `secs`, stated `aggressor`, `delayed`.
fn sided_tick(
    (secs, price): (i64, i64),
    aggressor: Option<taji_brokerage::Aggressor>,
    delayed: bool,
) -> taji_brokerage::TradeTick {
    taji_brokerage::TradeTick {
        symbol: "SPY".into(),
        class: InstrumentClass::Equity,
        provider: taji_tradestation::provider(),
        price: Decimal::new(price, 2),
        size: None,
        exchange: None,
        conditions: Vec::new(),
        ts_event: Some(sided_at(secs)),
        ts_init: sided_at(secs),
        delayed: Some(delayed),
        last_eligible: None,
        aggressor,
        off_exchange: None,
        bid: None,
        ask: None,
        side: None,
    }
}

/// `print` sent up SPY's trades upstream.
fn sided_send(senders: &ProductSenders, print: taji_brokerage::TradeTick) {
    let tx = senders.lock().expect("the senders")[&DataProduct::Trades].clone();
    tx.send(TickEvent::Trade(print))
        .expect("the trades upstream holds");
}

fn sided_print(
    senders: &ProductSenders,
    at: (i64, i64),
    aggressor: Option<taji_brokerage::Aggressor>,
    delayed: bool,
) {
    sided_send(senders, sided_tick(at, aggressor, delayed));
}

/// The next print `feed` hands out: its side as `(sign, by)`.
async fn sided_next(feed: &mut Feed) -> Option<(i64, &'static str)> {
    let update = tokio::time::timeout(fake::HANG, feed.recv())
        .await
        .expect("a print in time");
    match update {
        Some(Update::Trade(tick)) => tick.side.map(|s| (s.sign, s.by.word())),
        other => panic!("a print: {other:?}"),
    }
}

/// With 10.00 x 10.10 standing, a print nearer the ask is a buy by the quote,
/// nearer the bid a sell, and one at the exact mid goes to the tick rule.
#[tokio::test]
async fn live_trades_are_sided_by_the_standing_quote() {
    let (hub, senders, mut feed) = sided_hub();
    sided_quote(&hub, &senders, 0, [1000, 1010]).await;
    for (print, side) in [
        ((1, 1008), Some((1, "quote"))),
        ((2, 1000), Some((-1, "quote"))),
        ((3, 1005), Some((1, "tick"))),
    ] {
        sided_print(&senders, print, None, false);
        assert_eq!(sided_next(&mut feed).await, side, "{print:?}");
    }
}

/// A quote stamped after the print, or with another `delayed`, cannot class
/// it: the print goes to the tick rule.
#[tokio::test]
async fn live_trades_are_sided_by_tick_past_a_later_or_unlike_quote() {
    let (hub, senders, mut feed) = sided_hub();
    sided_quote(&hub, &senders, 10, [1000, 1010]).await;
    sided_print(&senders, (1, 1000), None, false);
    assert_eq!(sided_next(&mut feed).await, None, "the tape's first");
    sided_print(&senders, (2, 1008), None, false);
    assert_eq!(sided_next(&mut feed).await, Some((1, "tick")));
    sided_print(&senders, (11, 1001), None, true);
    assert_eq!(
        sided_next(&mut feed).await,
        Some((-1, "tick")),
        "a delayed print past a live quote"
    );
}

/// A print's own bid and ask win over the live quote standing at it: 10.08 is
/// nearer the live ask, but the print's own 10.00 x 10.20 puts it nearer the bid.
#[tokio::test]
async fn live_trades_are_sided_by_their_own_quote_first() {
    let (hub, senders, mut feed) = sided_hub();
    sided_quote(&hub, &senders, 0, [1000, 1010]).await;
    let mut print = sided_tick((1, 1008), None, false);
    (print.bid, print.ask) = (Some(Decimal::new(1000, 2)), Some(Decimal::new(1020, 2)));
    sided_send(&senders, print);
    assert_eq!(sided_next(&mut feed).await, Some((-1, "quote")));
}

/// The venue's stated side wins over the quote standing at the print.
#[tokio::test]
async fn live_trades_are_sided_as_stated() {
    let (hub, senders, mut feed) = sided_hub();
    sided_quote(&hub, &senders, 0, [1000, 1010]).await;
    sided_print(
        &senders,
        (1, 990),
        Some(taji_brokerage::Aggressor::Buy),
        false,
    );
    assert_eq!(sided_next(&mut feed).await, Some((1, "stated")));
}

/// A lag starts a new tape: the first unstated, quoteless print after
/// `Lost` is unsided, though every print rose.
#[tokio::test]
async fn live_trades_are_sided_anew_after_a_lag() {
    let (_hub, senders, mut feed) = sided_hub();
    sided_print(&senders, (0, 1000), None, false);
    assert_eq!(sided_next(&mut feed).await, None);
    sided_print(&senders, (1, 1001), None, false);
    assert_eq!(sided_next(&mut feed).await, Some((1, "tick")));
    for secs in 2..200 {
        sided_print(&senders, (secs, 1000 + secs), None, false);
    }
    let lost = tokio::time::timeout(fake::HANG, feed.recv())
        .await
        .expect("an update in time");
    assert!(matches!(lost, Some(Update::Lost { .. })), "{lost:?}");
    assert_eq!(sided_next(&mut feed).await, None, "a new tape");
    assert_eq!(sided_next(&mut feed).await, Some((1, "tick")));
}

/// A live trades hold holds its item's live quotes beside it: `live_quote`
/// answers once a quote is sent.
#[tokio::test]
async fn live_trades_are_sided_off_a_quotes_hold_of_their_own() {
    let (hub, senders, _feed) = sided_hub();
    assert!(
        (senders.lock().expect("the senders")).contains_key(&DataProduct::Quotes),
        "the trades hold opened SPY's quotes"
    );
    sided_quote(&hub, &senders, 0, [1000, 1010]).await;
}

/// `watch` opens the future's upstream before any read, and a bar that closes
/// before the first `since` is in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_watched_future_keeps_a_bar_closed_before_the_first_read() {
    use stadium::sim::Marks;

    let vendor = FakeStream::new();
    let marks = HubMarks::new(hub_over_many(vec![(
        taji_tradestation::provider(),
        vendor.clone(),
    )]));
    marks.watch("ESZ26");
    settle("the future subscribed", || !vendor.asked().is_empty()).await;
    let minute = taji_types::clock::now().as_second() / 60 * 60 - 120;
    vendor.publish(future_bar(minute, 6799.0, true));
    let after = jiff::Timestamp::from_second(minute - 60).expect("a stamp");
    settle("the bar folded", || !marks.since("ESZ26", after).is_empty()).await;
    let seen: Vec<i64> = marks
        .since("ESZ26", after)
        .iter()
        .map(|mark| mark.open_at.as_second())
        .collect();
    assert_eq!(seen, vec![minute]);
}

/// A forming minute that trades through a resting buy limit fills it before
/// the minute closes, once that minute opened after the order was placed: the
/// placement's own minute, above the limit or through it, rests it.
#[tokio::test(flavor = "multi_thread")]
async fn a_forming_minute_through_a_sim_future_limit_fills_it() {
    use stadium::sim::Marks;
    use taji_brokerage::traits::ExecutionOps;

    let vendor = FakeStream::new();
    let marks = Arc::new(HubMarks::new(hub_over_many(vec![(
        taji_tradestation::provider(),
        vendor.clone(),
    )])));
    // Placed mid-minute on the sim's clock: on the wall's, a minute turning after the placement made `minute` a later one.
    let minute = taji_types::clock::now().as_second() / 60 * 60;
    let at = |s| jiff::Timestamp::from_second(s).expect("an instant");
    let clock = Arc::new(stadium::clock::VirtualClock::new(at(minute + 30)));
    let sim = stadium::sim::SimBroker::with_marks(
        stadium::clock::Clock::Virtual(clock.clone()),
        marks.clone(),
    );
    let placed = sim
        .place_order("tok", &future_limit())
        .await
        .expect("placed");
    settle("the future subscribed", || !vendor.asked().is_empty()).await;

    vendor.publish(future_bar(minute, 6801.0, false));
    settle("the minute formed", || marks.forming("ESZ26").is_some()).await;
    let status = sim
        .order_status("tok", &placed.order_id)
        .await
        .expect("status");
    assert_eq!(status.state, "confirmed", "above the limit it rests");

    vendor.publish(future_bar(minute, 6799.0, false));
    settle("the low moved", || {
        marks
            .forming("ESZ26")
            .is_some_and(|f| f.low == Decimal::new(6799, 0))
    })
    .await;
    let forming = marks.forming("ESZ26").expect("the forming minute");
    assert_eq!(
        (forming.open_at.as_second(), forming.low),
        (minute, Decimal::new(6799, 0))
    );
    let status = sim
        .order_status("tok", &placed.order_id)
        .await
        .expect("status");
    assert_eq!(
        status.state, "confirmed",
        "the minute it was placed in opened before it: {status:?}"
    );

    clock.set(at(minute + 61));
    vendor.publish(future_bar(minute + 60, 6799.0, false));
    settle("the next minute formed", || {
        marks
            .forming("ESZ26")
            .is_some_and(|f| f.open_at.as_second() == minute + 60)
    })
    .await;
    let status = sim
        .order_status("tok", &placed.order_id)
        .await
        .expect("status");
    assert_eq!(status.state, "filled", "{status:?}");
}

/// A watched future's forming minute wakes the marks' receiver on its own,
/// with no read asking, and the next read sees it.
#[tokio::test(flavor = "multi_thread")]
async fn a_watched_futures_forming_bar_wakes_the_marks() {
    use stadium::sim::Marks;

    let vendor = FakeStream::new();
    let marks = HubMarks::new(hub_over_many(vec![(
        taji_tradestation::provider(),
        vendor.clone(),
    )]));
    let mut wakes = marks.wakes();
    marks.watch("ESZ26");
    settle("the future subscribed", || !vendor.asked().is_empty()).await;
    let minute = taji_types::clock::now().as_second() / 60 * 60;
    vendor.publish(future_bar(minute, 6799.0, false));
    tokio::time::timeout(fake::HANG, wakes.recv())
        .await
        .expect("the bar woke the marks")
        .expect("a wake");
    let forming = marks.forming("ESZ26").expect("the forming minute");
    assert_eq!(
        (forming.open_at.as_second(), forming.low),
        (minute, Decimal::new(6799, 0))
    );
}

/// Robinhood's one poll, seated on fakes, relays equity, crypto, option and
/// index quotes through `Hub::stream` and an equity's book as depth frames; its
/// `open_ticks` streams no other product.
#[tokio::test]
async fn the_robinhood_poll_relays_quotes_and_books_and_nothing_else() {
    use taji_robinhood::mcp::poll::{BarsFetch, BooksFetch, QuotesFetch, RhPoller};

    let bars: BarsFetch = Arc::new(|_, _, _, _| Box::pin(async { Ok(Vec::new()) }));
    let quotes: QuotesFetch = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![json!({
                "symbol": SYMBOL,
                "last_trade_price": "100",
                "venue_last_trade_time": "2026-09-15T14:00:00Z",
                "bid_price": "99.9",
                "venue_bid_time": "2026-09-15T14:00:01Z",
                "ask_price": "100.1",
                "venue_ask_time": "2026-09-15T14:00:00Z",
            })])
        })
    });
    let crypto: QuotesFetch = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![json!({
                "symbol": "BTCUSD",
                "bid_price": "83655.5",
                "bid_time": "2026-09-15T14:00:01Z",
                "ask_price": "85253.4",
                "ask_time": "2026-09-15T14:00:00Z",
                "mark_price": "84454.4",
                "updated_at": "2026-09-15T14:00:01Z",
            })])
        })
    });
    let books: BooksFetch = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![json!({
                "symbol": SYMBOL,
                "updated_at": "2026-09-15T14:00:01Z",
                "bids": [{"price": "99.9", "quantity": 300}],
                "asks": [{"price": "100.1", "quantity": 200}, {"price": "100.2", "quantity": 400}],
            })])
        })
    });
    let index_rows: QuotesFetch = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![json!({
                "instrument_id": "00000000-0000-4000-8000-00000000000a",
                "symbol": "SPX", "value": 5000.25, "state": "active", "ts_utc": 1_789_480_801,
            })])
        })
    });
    let option_rows: QuotesFetch = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![json!({
                "instrument_id": "00000000-0000-4000-8000-000000000001",
                "symbol": "ZZA", "bid": 1.2, "bid_size": 12, "ask": 1.3, "ask_size": 10,
                "ts_utc": 1_789_480_801,
            })])
        })
    });
    let poll = RhPoller::new(
        bars,
        quotes.clone(),
        quotes,
        crypto,
        index_rows,
        Arc::new(|_, _, _| Box::pin(async { Ok(Vec::new()) })),
        option_rows,
        books,
        Arc::new(|_| Box::pin(async { Ok("00000000-0000-4000-8000-00000000000a".into()) })),
        Arc::new(|_| Box::pin(async { Ok("00000000-0000-4000-8000-000000000001".into()) })),
        Arc::new(|| Some(taji_robinhood::mcp::Bounds::Extended)),
        Arc::new(|| true),
        Arc::new(|| true),
    );
    let hub = Hub::sourced(
        vec![(
            taji_robinhood::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        robinhood_agentic_over(Arc::new(taji_robinhood::source::RobinhoodAgentic::polling(
            poll,
        ))),
        tokio::runtime::Handle::current(),
        Store::temp(),
    );
    let (source, cx) = (
        hub.plugin(taji_robinhood::provider()).expect("registered"),
        hub.cx(taji_robinhood::provider()),
    );
    use taji_brokerage::InstrumentClass::{Crypto, Equity};

    for (class, symbol) in [(Equity, SYMBOL), (Crypto, "BTC/USD")] {
        let policy = Policy {
            provider: Some(taji_robinhood::provider()),
            ..lagged()
        };
        let mut ticks = hub
            .stream(&quote_ask(class, symbol), &policy)
            .expect("the poll streams quotes");
        let mut drained = Vec::new();
        settle("the poll streamed a quote", || {
            drained = ticks.drain();
            !drained.is_empty()
        })
        .await;
        assert!(
            matches!(&drained[..], [.., Update::Quote(tick)] if tick.symbol == symbol && tick.bid_price.is_some()),
            "{drained:?}"
        );
        assert!(
            drained[..drained.len() - 1]
                .iter()
                .all(|update| matches!(update, Update::Trade(t) if t.symbol == symbol)),
            "a pair's trade comes first: {drained:?}"
        );
    }

    use taji_brokerage::InstrumentClass::{Index, Option as Opt};

    for (class, symbol) in [(Opt, "ZZA260116C00012500"), (Index, "$SPX")] {
        let policy = Policy {
            provider: Some(taji_robinhood::provider()),
            ..lagged()
        };
        let mut ticks = hub
            .stream(&quote_ask(class, symbol), &policy)
            .expect("the poll streams quotes");
        let mut drained = Vec::new();
        settle("the poll streamed a quote", || {
            drained = ticks.drain();
            !drained.is_empty()
        })
        .await;
        match (class, &drained[..]) {
            (Opt, [Update::Quote(tick)]) => {
                assert_eq!(tick.symbol, symbol);
                assert_eq!(tick.bid_price, Some(Decimal::new(12, 1)));
                assert_eq!(tick.ask_price, Some(Decimal::new(13, 1)));
            }
            (Index, [Update::Trade(tick)]) => {
                assert_eq!(tick.symbol, symbol);
                assert_eq!(tick.price, Decimal::new(500_025, 2));
            }
            _ => panic!("{class:?}: {drained:?}"),
        }
    }

    let mut trades = stream::TickAsk {
        class: Equity,
        product: DataProduct::Depth,
        asked: item(SYMBOL),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    let (tx, mut rx) = crate::hub::tick_channel(8);
    let _book = source
        .open_ticks(&cx, &trades, tx)
        .expect("the poll streams books");
    let event = tokio::time::timeout(fake::HANG, rx.recv())
        .await
        .expect("a book in time")
        .expect("a frame");
    let TickEvent::Batch(batch) = event else {
        panic!("a depth frame: {event:?}");
    };
    assert_eq!(
        batch.schema(),
        stream::schema(DataProduct::Depth).expect("depth's")
    );
    assert_eq!(batch.num_rows(), 3, "one row per level");

    trades.product = DataProduct::Trades;
    assert!(matches!(
        source.open_ticks(&cx, &trades, crate::hub::tick_channel(1).0),
        Err(VendorError::NoSource(_))
    ));
}

/// Massive answers the classes its key's plan serves, first from the vendor
/// and then from the store, and is skipped as `not_served` on the rest.
#[test]
fn massive_serves_an_entitled_class_and_is_skipped_on_the_rest() {
    use products::Unit;
    /// 2024-01-02 09:30 ET.
    const OPEN: i64 = 1_704_205_800;
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    linked_on(
        &hub,
        taji_massive::provider(),
        BTreeMap::from([
            (InstrumentClass::Equity, granted(Access::History)),
            (InstrumentClass::Crypto, granted(Access::Refused)),
            (InstrumentClass::Index, granted(Access::Refused)),
        ]),
    );
    let fake = Arc::new(FakeHistory::new());
    hub.seat(taji_massive::provider(), fake.clone());
    let bars = |class, symbol: &str| Unit {
        product: DataProduct::Bars,
        class,
        asked: Some(item(symbol)),
        from: Some(OPEN),
        to: Some(OPEN + 3_600),
        limit: None,
        words: BTreeMap::from([
            ("timeframe".into(), "1m".into()),
            ("adjustment".into(), "split".into()),
        ]),
        refresh: false,
    };
    for source in [Source::Vendor, Source::Store] {
        hub.store.settled().expect("landed");
        let part = wire_bars(&*hub, &bars(InstrumentClass::Equity, "AAPL"), None)
            .block()
            .expect("an entitled class");
        assert_eq!(part.source, source, "{part:?}");
    }
    assert_eq!(fake.asked().len(), 1, "the repeat asks no vendor");
    for (class, symbol) in [
        (InstrumentClass::Crypto, "BTC/USD"),
        (InstrumentClass::Index, "$SPX.X"),
    ] {
        for named in [None, Some(taji_massive::provider())] {
            let refused = wire_bars(&*hub, &bars(class, symbol), named).block();
            assert!(
                matches!(&refused, Err(ReadError::NotServed { skipped, .. }) if skipped.iter().map(|s| s.provider).eq([taji_massive::provider()])),
                "{class:?} {named:?}: {refused:?}"
            );
        }
    }
}

/// A pair's wire opens on TradeStation where it is the one linked streamer.
#[tokio::test]
async fn a_pairs_wire_opens_on_tradestation() {
    let ts = FakeStream::new();
    let hub = Hub::new(
        vec![(
            taji_tradestation::provider(),
            ts.clone() as Arc<dyn LiveStream>,
        )],
        tokio::runtime::Handle::current(),
    );
    let bars =
        attach(&hub, "BTC/USD", Policy::default()).expect("tradestation streams crypto bars");
    assert_eq!(bars.provider(), taji_tradestation::provider());
    settle("the pair subscribed", || !ts.asked().is_empty()).await;
    assert_eq!(ts.asked(), [("BTC/USD".to_string(), Timeframe::OneMinute)]);
}

/// A hub booted on a locked vault over `dir`, its Massive client dialing
/// `base`, the vault's password with a Massive key sealed under it, and the
/// Massive source it registered beside FRED's.
fn locked_hub_with_a_massive_key(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    dials: (String, Option<(String, String)>),
) -> (
    Arc<Hub>,
    Arc<UnlockedVault>,
    Arc<taji_massive::source::Massive>,
) {
    locked_hub_with_a_massive_key_beside(rt, dir, dials, Vec::new())
}

/// [`locked_hub_with_a_massive_key`], registering `more` too.
fn locked_hub_with_a_massive_key_beside(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    (base, ws): (String, Option<(String, String)>),
    more: Vec<Arc<dyn plugin::Source>>,
) -> (
    Arc<Hub>,
    Arc<UnlockedVault>,
    Arc<taji_massive::source::Massive>,
) {
    let massive = Arc::new(taji_massive::source::Massive::at(base, ws));
    let fred = Arc::new(taji_fred::source::Fred::default());
    let mut all: Vec<Arc<dyn plugin::Source>> = vec![massive.clone(), fred];
    all.extend(more);
    let (hub, pass) = locked_hub(rt, dir, all);
    let id = taji_secrets::ProviderId::new("massive").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(MASSIVE_KEY.as_bytes()))
        .expect("the key sealed");
    (hub, pass, massive)
}

/// A hub booted on a locked vault over `dir`, registering `sources`, and the
/// vault's password.
fn locked_hub(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    sources: Vec<Arc<dyn plugin::Source>>,
) -> (Arc<Hub>, Arc<UnlockedVault>) {
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        clients: Mutex::new(Vec::new()),
        runtime: rt.handle().clone(),
        open: Mutex::new(HashMap::new()),
        leaving: Mutex::default(),
        closers: Mutex::default(),
        warms: Mutex::default(),
        clock: Mutex::default(),
        fetch_on_clock: AtomicBool::new(false),
        rest: Mutex::new(HashMap::new()),
        sources: RwLock::new(sources),
        seating: Mutex::default(),
        venues: super::Vendors::builtin().seat().1,
        ties: super::ties::build(),
        grants: Arc::new(Mutex::new(Grants::load(dir))),
        prefetched: Mutex::default(),
        behind: super::join::Ledger::default(),
        landed: tokio::sync::broadcast::channel(64).0,
        search_candidates: Mutex::new(super::join::SEARCH_CANDIDATES),
        moved: Mutex::default(),
        state_dir: dir.to_path_buf(),
        vault: Mutex::default(),
        egress: Egress::new(),
        wanted: Mutex::new(Vec::new()),
        seats: Mutex::new(Vec::new()),
        locked: Mutex::default(),
        unseated: Mutex::default(),
        off: Mutex::default(),
        options: Mutex::default(),
        store: Store::new(dir.join("store")),
        gates: RwLock::new(super::gate::gates(&Vendors::builtin().seat().0)),
        ticks: stream::Streams::default(),
        quote_asks: Mutex::default(),
        vendor_quotes: Mutex::default(),
    });
    (hub, vault_at(dir))
}

/// Massive: one AAPL minute for any AAPL ask, 403 for every other class.
fn massive_vendor(line: &str) -> (u16, &'static str) {
    if line.contains("/v2/aggs/ticker/AAPL/") {
        (
            200,
            r#"{"results":[{"t":1704205800000,"o":1.0,"h":2.0,"l":0.5,"c":1.5,"v":10}]}"#,
        )
    } else {
        (403, r#"{"message":"You are not entitled to this data."}"#)
    }
}

/// An hour of AAPL 1m split bars from 2024-01-02 09:30 ET, read through the
/// routing.
fn massive_aapl_rows(hub: &Hub) -> Result<Part, ReadError> {
    const OPEN: i64 = 1_704_205_800;
    wire_bars(
        hub,
        &products::Unit {
            product: DataProduct::Bars,
            class: InstrumentClass::Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: Some(OPEN),
            to: Some(OPEN + 3_600),
            limit: None,
            words: BTreeMap::from([
                ("timeframe".into(), "1m".into()),
                ("adjustment".into(), "split".into()),
            ]),
            refresh: false,
        },
        None,
    )
    .block()
}

/// A Massive key linked on a hub booted without the vault's password serves
/// its bars at once: the link reads the key with the session's password.
#[test]
fn a_massive_key_linked_while_running_serves_bars() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (base, _seen) = fake_vendor(20, massive_vendor);
    let (hub, pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (base, None));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::History))]),
    );
    let part = massive_aapl_rows(&hub).expect("the linked key reads");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
    assert_eq!(part.count, 1, "{part:?}");
}

/// An hour of SPY option prints read through Massive's `/v3/trades` and
/// `/v3/quotes` is each print at the quote standing at it: a quote at the
/// print's own instant is the one it joins, a first print the quote before
/// the span stands at is read off the seed, a mid-priced print takes the
/// tick rule, a contract's first print before any quote has no side, and a
/// contract Massive states no `shares_per_contract` for has no premium.
#[test]
fn massive_option_flow_is_each_print_at_its_standing_quote() {
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, ResponseTemplate};
    const FROM: i64 = 1_795_618_800;
    const NS: i64 = 1_000_000_000;
    const CALL: &str = "O:SPY261218C00600000";
    const PUT: &str = "O:SPY261218P00590000";
    const IDLE: &str = "O:SPY261218C00610000";
    let at = |s: i64| (FROM + s) * NS;
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    let print = |s: i64, price: f64, size: u32| json!({"sip_timestamp": at(s), "price": price, "size": size});
    let quote = |s: i64, bid: f64, ask: f64| json!({"sip_timestamp": at(s), "bid_price": bid, "ask_price": ask, "bid_size": 1, "ask_size": 1});
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    rt.block_on(async {
        Mock::given(path("/v3/reference/options/contracts"))
            .respond_with(ok(json!({"results": [
                {"ticker": CALL, "expiration_date": "2026-12-18", "shares_per_contract": 100},
                {"ticker": PUT, "expiration_date": "2026-12-18"},
                {"ticker": IDLE, "expiration_date": "2026-12-18", "shares_per_contract": 100},
            ]})))
            .mount(&server)
            .await;
        let trades = [
            (
                CALL,
                vec![
                    print(1, 1.2, 3),
                    print(10, 1.4, 1),
                    print(20, 1.5, 5),
                    print(40, 2.05, 2),
                ],
            ),
            (
                PUT,
                vec![print(5, 3.0, 4), print(15, 3.05, 1), print(55, 3.02, 2)],
            ),
            (IDLE, vec![]),
        ];
        for (ticker, prints) in trades {
            Mock::given(path(format!("/v3/trades/{ticker}")))
                .respond_with(ok(json!({"results": prints})))
                .expect(1)
                .mount(&server)
                .await;
        }
        // The call's first print precedes its first quote in the span, so its
        // seed is asked; the put's first quote follows its prints, and nothing stood before.
        let quotes = [
            (
                CALL,
                vec![quote(10, 1.4, 1.6), quote(30, 2.0, 2.2)],
                vec![quote(-100, 1.0, 1.2)],
            ),
            (PUT, vec![quote(50, 3.0, 3.2)], vec![]),
        ];
        for (ticker, span, seed) in quotes {
            Mock::given(path(format!("/v3/quotes/{ticker}")))
                .and(query_param("limit", "50000"))
                .respond_with(ok(json!({"results": span})))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(path(format!("/v3/quotes/{ticker}")))
                .and(query_param("limit", "1"))
                .and(query_param("order", "desc"))
                .respond_with(ok(json!({"results": seed})))
                .expect(1)
                .mount(&server)
                .await;
        }
        Mock::given(path(format!("/v3/quotes/{IDLE}")))
            .respond_with(ok(json!({"results": []})))
            .expect(0)
            .mount(&server)
            .await;
    });

    let (hub, pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (server.uri(), None));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Option, granted(Access::History))]),
    );
    let ask = Get {
        from: Some(FROM),
        ..Get::new(
            DataProduct::OptionFlow,
            vec!["equity:SPY".parse().expect("an item")],
            FROM + 600,
        )
    };
    let answer = HistoryPlane::get(&*hub, &ask, &Policy::default(), FROM + 86_400)
        .block()
        .expect("a read")
        .unwrap_or_else(|miss| panic!("a miss: {miss:?}"));
    let (part, rows) = option_flow_part(answer);
    assert_eq!(part.provider, Some(taji_massive::provider()));
    assert!(!part.clamped, "{part:?}");

    let by_hand: Vec<Value> = [
        // (contract, price, size, bid, ask, side, side_by, premium)
        (
            "SPY261218C00600000",
            "1.2",
            "3",
            Some("1"),
            Some("1.2"),
            Some(1),
            Some("quote"),
            Some("360"),
        ),
        ("SPY261218P00590000", "3", "4", None, None, None, None, None),
        (
            "SPY261218C00600000",
            "1.4",
            "1",
            Some("1.4"),
            Some("1.6"),
            Some(-1),
            Some("quote"),
            Some("140"),
        ),
        (
            "SPY261218P00590000",
            "3.05",
            "1",
            None,
            None,
            Some(1),
            Some("tick"),
            None,
        ),
        (
            "SPY261218C00600000",
            "1.5",
            "5",
            Some("1.4"),
            Some("1.6"),
            Some(1),
            Some("tick"),
            Some("750"),
        ),
        (
            "SPY261218C00600000",
            "2.05",
            "2",
            Some("2"),
            Some("2.2"),
            Some(-1),
            Some("quote"),
            Some("410"),
        ),
        (
            "SPY261218P00590000",
            "3.02",
            "2",
            Some("3"),
            Some("3.2"),
            Some(-1),
            Some("quote"),
            None,
        ),
    ]
    .into_iter()
    .map(|(contract, price, size, bid, ask, side, by, premium)| {
        json!([
            format!("option:{contract}"),
            price,
            size,
            bid,
            ask,
            side,
            by,
            premium
        ])
    })
    .collect();
    let got: Vec<Value> = rows
        .iter()
        .map(|r| {
            let cells = [
                "contract", "price", "size", "bid", "ask", "side", "side_by", "premium",
            ];
            Value::Array(cells.iter().map(|c| r[*c].clone()).collect())
        })
        .collect();
    assert_eq!(got.len(), by_hand.len(), "{got:?}");
    for (i, (g, w)) in got.iter().zip(&by_hand).enumerate() {
        assert_eq!(g, w, "row {i}");
    }
    assert_eq!(part.count, 7);
    rt.block_on(server.verify());
}

/// A linked source over Massive's facts whose vendor never answers a probe.
#[derive(Default)]
struct Unanswered {
    probed: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl plugin::Source for Unanswered {
    fn facts(&self) -> &'static plugin::Facts {
        &taji_massive::source::FACTS
    }

    fn seat(&self, _cx: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: Some(Arc::new(FakeHistory::new())),
            live: Some(FakeStream::new()),
            kept: true,
        })
    }

    async fn probe(&self, _cx: &plugin::Cx) -> Option<plugin::Plan> {
        self.probed
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        None
    }

    async fn read(&self, _cx: &plugin::Cx, _ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource("no reads".into()))
    }
}

/// A linked source over Massive's facts whose every read panics.
struct Panics;

#[async_trait::async_trait]
impl plugin::Source for Panics {
    fn facts(&self) -> &'static plugin::Facts {
        &taji_massive::source::FACTS
    }

    fn seat(&self, _cx: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: Some(Arc::new(FakeHistory::new())),
            live: Some(FakeStream::new()),
            kept: true,
        })
    }

    async fn probe(&self, _cx: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _cx: &plugin::Cx, _ask: &Unit) -> Result<Value, VendorError> {
        panic!("a read that breaks")
    }
}

/// A `first` search whose provider's read panics is that provider's refusal,
/// never the panic raised in the asker.
#[test]
fn a_first_search_whose_read_panics_is_refused() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::sourced(
        vec![(
            taji_massive::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        vec![Arc::new(Panics) as Arc<dyn plugin::Source>],
        runtime.handle().clone(),
        Store::temp(),
    );
    let g = Get {
        class: Some(InstrumentClass::Equity),
        words: [("search".to_string(), "AAP".to_string())].into(),
        ..Get::new(
            DataProduct::Search,
            Vec::new(),
            taji_types::clock::now().as_second(),
        )
    };
    let first = Policy {
        first: true,
        ..Policy::default()
    };
    let read = runtime.block_on(hub.fetch_cut(&g, &first));
    assert_eq!(
        read.err(),
        Some(ReadError::Vendor {
            tried: Vec::new(),
            provider: taji_massive::provider(),
            reason: "panicked".into()
        })
    );
}

/// A probe the vendor never answered seats nothing: a refusal learned before
/// it still refuses.
#[tokio::test]
async fn an_unanswered_probe_keeps_what_was_learned() {
    let source = Arc::new(Unanswered::default());
    let hub = Hub::sourced(
        Vec::new(),
        vec![source.clone()],
        tokio::runtime::Handle::current(),
        Store::temp(),
    );
    let refused = || {
        hub.grants().access(
            taji_massive::provider(),
            InstrumentClass::Equity,
            Some(DataProduct::Bars),
        )
    };
    hub.learn_refusal(
        taji_massive::provider(),
        InstrumentClass::Equity,
        DataProduct::Bars,
        products::Span::History,
    );
    assert_eq!(refused(), Some(Access::Refused));
    hub.probe_source(taji_massive::provider());
    // One runtime thread: the probe's task seats its plan in the poll that
    // counts it.
    let probed = || source.probed.load(std::sync::atomic::Ordering::SeqCst) == 1;
    settle("the probe ran", probed).await;
    assert_eq!(refused(), Some(Access::Refused));
}

/// A FRED key seats on unlock and on a link, shows in `linked`, and unlinks.
/// The kernel deletes the key before it unlinks, and seals it before it links.
#[test]
fn a_fred_key_seats_on_unlock_and_link_and_empties_on_unlink() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let fred = Arc::new(taji_fred::source::Fred::default());
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![fred.clone()]);
    assert!(!hub.linked().contains(&taji_fred::provider()));
    assert!(matches!(
        fred.client(),
        Err(VendorError::NoStoredCredentials)
    ));

    let id = taji_secrets::ProviderId::new("fred").expect("an id");
    pass.store(
        &id,
        &SecretBytes::from_slice(b"0123456789abcdef0123456789abcdef"),
    )
    .expect("the key sealed");
    hub.unlocked(Some(&pass));
    assert!(hub.linked().contains(&taji_fred::provider()));
    assert!(fred.client().is_ok());

    pass.delete(&id).expect("the key deleted");
    hub.unlink_data(taji_fred::provider());
    assert!(!hub.linked().contains(&taji_fred::provider()));
    assert!(matches!(
        fred.client(),
        Err(VendorError::NoStoredCredentials)
    ));
    pass.store(
        &id,
        &SecretBytes::from_slice(b"fedcba9876543210fedcba9876543210"),
    )
    .expect("the key sealed");
    hub.link(taji_fred::provider(), Some(&pass), BTreeMap::new());
    assert!(hub.linked().contains(&taji_fred::provider()));
    assert!(fred.client().is_ok());
}

/// The data-key login the hub seated FRED on.
fn fred_seated_login(hub: &Hub) -> Option<taji_brokerage::egress::Login> {
    hub.egress().login("fred", "fred")
}

const FRED_KEY: &str = "0123456789abcdef0123456789abcdef";

/// FRED's fake vendor: `series` and `releases/dates` answer [`FRED_KEY`]
/// alone; any other key is refused as FRED refuses one it does not know.
fn fred_for(rt: &tokio::runtime::Runtime) -> wiremock::MockServer {
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, ResponseTemplate};
    let server = rt.block_on(wiremock::MockServer::start());
    rt.block_on(
        Mock::given(path("/series"))
            .and(query_param("api_key", FRED_KEY))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .with_priority(1)
            .mount(&server),
    );
    rt.block_on(
        Mock::given(path("/releases/dates"))
            .and(query_param("api_key", FRED_KEY))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"count":1,"release_dates":[{"release_id":10,"release_name":"Consumer Price Index","date":"2026-10-14"}]}"#,
            ))
            .with_priority(1)
            .mount(&server),
    );
    rt.block_on(
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(400).set_body_string(
                r#"{"error_code":400,"error_message":"Bad Request.  The value for variable api_key is not registered."}"#,
            ))
            .mount(&server),
    );
    server
}

/// A FRED key the link's check accepted is the very login the link then
/// seats, and the check's own record goes when its `Checked` drops; a
/// refused relink's check goes the same way and leaves the seat as it was.
#[test]
fn a_checked_fred_key_and_its_seat_are_one_login() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = fred_for(&rt);
    let fred = Arc::new(taji_fred::source::Fred::at(&server.uri()));
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![fred.clone()]);
    hub.unlocked(Some(&pass));
    let checking = |hub: &Hub| hub.egress().login("fred", crate::creds::CHECKING);

    let (verdict, plan, record) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_fred::provider(),
        FRED_KEY,
        Some(&hub),
    )
    .expect("fred checks a key");
    assert_eq!((verdict, plan), (KeyVerdict::Accepted, None));
    let checked = checking(&hub).expect("the checked key is held until it is seated");
    let id = taji_secrets::ProviderId::new("fred").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(FRED_KEY.as_bytes()))
        .expect("the key sealed");
    hub.link(taji_fred::provider(), Some(&pass), BTreeMap::new());
    let seated = fred_seated_login(&hub).expect("seated");
    assert_eq!(seated.id(), checked.id());
    drop((record, checked));
    assert!(checking(&hub).is_none());

    let (verdict, _, refused) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_fred::provider(),
        "fedcba9876543210fedcba9876543210",
        Some(&hub),
    )
    .expect("fred checks a key");
    assert_eq!(
        verdict,
        KeyVerdict::Refused(
            "Bad Request.  The value for variable api_key is not registered.".into()
        )
    );
    drop(refused);
    assert!(checking(&hub).is_none());
    assert_eq!(
        fred_seated_login(&hub).map(|login| login.id().clone()),
        Some(seated.id().clone())
    );
}

/// An unlinked FRED key's record leaves the table, and the seat with it.
#[test]
fn an_unlinked_fred_key_leaves_the_table() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let fred = Arc::new(taji_fred::source::Fred::default());
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![fred.clone()]);
    let id = taji_secrets::ProviderId::new("fred").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(FRED_KEY.as_bytes()))
        .expect("the key sealed");
    hub.unlocked(Some(&pass));
    assert!(fred_seated_login(&hub).is_some(), "seated");
    pass.delete(&id).expect("the key deleted");
    hub.unlink_data(taji_fred::provider());
    assert!(fred_seated_login(&hub).is_none());
    assert!(fred.client().is_err());
}

/// A keyless registered id that names a vault record reads nothing: a
/// first-party credential is never a registered source's key.
#[test]
fn a_registered_id_reads_no_vault_record() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = locked_hub(&rt, dir.path(), Vec::new());
    for record in ["alpaca-live", "fred"] {
        let id = taji_secrets::ProviderId::new(record).expect("an id");
        pass.store(&id, &SecretBytes::from_slice(b"FAKE-0000"))
            .expect("the record sealed");
    }
    hub.unlocked(Some(&pass));
    let outsider = ProviderId::register("alpaca-live").expect("a valid id");
    assert!(hub.data_key(taji_fred::provider(), &hub.records()).is_ok());
    assert!(matches!(
        hub.data_key(outsider, &hub.records()),
        Err(TradingError::NoStoredCredentials)
    ));
}

/// A registered source that declares hosts is admitted on the OAuth sign-in
/// sealed under its id, else on the data key there, its markers reaching
/// its hosts alone; with neither it is forgotten.
#[test]
fn a_registered_keyed_source_is_admitted_toward_its_hosts_alone() {
    struct Keyed;
    static KEYED: plugin::Facts = plugin::Facts {
        id: "hub-keyed",
        reads: &[(
            InstrumentClass::Equity,
            DataProduct::Quotes,
            products::Span::Now,
        )],
        permits: 2,
        ..plugin::Facts::NONE
    };
    #[async_trait::async_trait]
    impl plugin::Source for Keyed {
        fn facts(&self) -> &'static plugin::Facts {
            &KEYED
        }

        fn seat(&self, cx: &plugin::Cx) -> Option<plugin::Seated> {
            cx.login(None).map(|_| plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
            None
        }

        async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
            Err(VendorError::NoSource("hub-keyed".into()))
        }

        fn hosts(&self) -> Vec<String> {
            vec!["data.keyed.invalid".into()]
        }
    }
    let p = ProviderId::register("hub-keyed").expect("a valid id");
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![Arc::new(Keyed)]);
    let id = taji_secrets::ProviderId::new(p.wire()).expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"made-up-hub-key-c0de"))
        .expect("the key sealed");
    hub.unlocked(Some(&pass));
    let login = || hub.egress().login(p.wire(), p.wire());
    let key = login().expect("admitted on its key");
    assert_eq!(key.label(), "c0de");
    assert!(hub.linked().contains(&p));
    let closed = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:9").expect("a proxy"))
        .build()
        .expect("a client");
    let toward = |login: &taji_brokerage::egress::Login, field: &str, host: &str| {
        let url = format!("https://{host}/?k={}", login.secret(field));
        let sent = rt.block_on(login.send(closed.get(url)));
        matches!(sent, Err(taji_brokerage::egress::SendError::Refused(_)))
    };
    assert!(
        toward(&key, "key", "other.keyed.invalid"),
        "an undeclared host"
    );
    assert!(!toward(&key, "key", "data.keyed.invalid"), "its host");
    let sign_in = taji_secrets::oauth::OAuthRecord {
        client_id: "made-up-client-a1b2".to_string(),
        client_secret: "made-up-secret".to_string(),
        refresh_token: "made-up-refresh".to_string(),
        ..agentic_sign_in()
    };
    assert!(taji_secrets::oauth::store(Some(&pass), &id, &sign_in));
    hub.unlocked(Some(&pass));
    let signed = login().expect("admitted on its sign-in");
    assert_eq!(signed.label(), "a1b2");
    assert!(toward(&signed, "refresh_token", "other.keyed.invalid"));
    assert!(!toward(&signed, "refresh_token", "data.keyed.invalid"));
    pass.delete(&id).expect("the record deleted");
    hub.unlocked(Some(&pass));
    assert!(login().is_none(), "forgotten");
}

/// A registered source that seats nothing is not linked: a pin on it, which
/// the kernel lets through ([`plugin::seats`]), is refused `NotLinked`.
#[test]
fn a_registered_source_that_seats_nothing_refuses_its_pin_not_linked() {
    struct Unseated;
    static UNSEATED: plugin::Facts = plugin::Facts {
        id: "unseated",
        reads: &[(
            InstrumentClass::Equity,
            DataProduct::Quotes,
            products::Span::Now,
        )],
        permits: 2,
        ..plugin::Facts::NONE
    };
    #[async_trait::async_trait]
    impl plugin::Source for Unseated {
        fn facts(&self) -> &'static plugin::Facts {
            &UNSEATED
        }

        fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
            None
        }

        async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
            None
        }

        async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
            Err(VendorError::NoSource("unseated".into()))
        }
    }
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let (mut seats, arms) = Vendors::builtin().seat();
    seats.push(Arc::new(Unseated));
    let hub = booted_over(&rt, dir.path(), None, &[], (seats, arms));
    let p = ProviderId::from_wire("unseated").expect("registered");
    assert!(plugin::seats().iter().any(|(seated, _)| *seated == p));
    assert!(!hub.linked().contains(&p), "{:?}", hub.linked());
    let ask = Get::new(
        DataProduct::Quotes,
        vec![item("AAPL")],
        taji_types::clock::now().as_second(),
    );
    let pinned = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    let read = sole_part(hub.fetch_cut(&ask, &pinned).block());
    assert!(
        matches!(&read, Err(ReadError::NotLinked { provider, .. }) if *provider == p),
        "{read:?}"
    );
}

/// The vault locks in place: the seated key's values stay, so its reads go on.
#[test]
fn a_seated_fred_reads_on_after_the_vault_locks() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = fred_for(&rt);
    let fred = Arc::new(taji_fred::source::Fred::at(&server.uri()));
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![fred]);
    let id = taji_secrets::ProviderId::new("fred").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(FRED_KEY.as_bytes()))
        .expect("the key sealed");
    hub.unlocked(Some(&pass));
    pass.lock();
    let source = hub
        .plugin(taji_fred::provider())
        .expect("registered")
        .clone();
    let cx = hub.cx(taji_fred::provider());
    let day = |d: &str| d.parse().expect("a date");
    let ask = taji_plugin::vendor::releases::dates_ask(day("2026-10-12"), day("2026-10-19"));
    let body = rt
        .block_on(source.read(&cx, &ask))
        .expect("the seated key reads while locked");
    let dates = taji_plugin::vendor::releases::dates_of(&body).expect("FRED's rows");
    assert_eq!(dates.len(), 1, "{dates:?}");
}

/// A Databento key is linked first, ahead of every provider linked before or
/// after it, on unlock and on a link while running: the linked order breaks
/// every ranked read's ties.
#[test]
fn a_databento_key_is_first_in_the_linked_order() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (base, _seen) = fake_vendor(20, massive_vendor);
    let (hub, pass) = locked_hub(
        &rt,
        dir.path(),
        vec![
            Arc::new(taji_massive::source::Massive::at(base, None)),
            Arc::new(taji_fred::source::Fred::default()),
            Arc::new(taji_databento::source::Databento::answering(vec![(
                InstrumentClass::Equity,
                Access::Realtime,
            )])),
            Arc::new(taji_yahoo::source::Yahoo::over(unasked_yahoo())),
        ],
    );
    let seal = |record: &str, key: &[u8]| {
        let id = taji_secrets::ProviderId::new(record).expect("an id");
        pass.store(&id, &SecretBytes::from_slice(key))
            .expect("the key sealed");
    };
    seal("massive", MASSIVE_KEY.as_bytes());
    hub.seat_asked();
    hub.unlocked(Some(&pass));
    assert_eq!(
        hub.linked(),
        [taji_massive::provider(), taji_yahoo::provider()]
    );

    seal("databento", b"db-FAKE-0000");
    hub.unlocked(Some(&pass));
    assert_eq!(
        hub.linked(),
        [
            taji_databento::provider(),
            taji_massive::provider(),
            taji_yahoo::provider()
        ]
    );
    seal("fred", b"fedcba9876543210fedcba9876543210");
    hub.link(taji_fred::provider(), Some(&pass), BTreeMap::new());
    assert_eq!(
        hub.linked(),
        [
            taji_databento::provider(),
            taji_massive::provider(),
            taji_fred::provider(),
            taji_yahoo::provider()
        ]
    );
    hub.link_probed(taji_databento::provider(), Some(&pass));
    assert_eq!(
        hub.linked(),
        [
            taji_databento::provider(),
            taji_massive::provider(),
            taji_fred::provider(),
            taji_yahoo::provider()
        ]
    );
}

/// Databento's place in every rank it shares is its rank's, not where it is
/// linked: each read it serves orders alike linked before or after any other
/// provider, every class granted real-time to both.
#[tokio::test]
async fn databento_ranks_alike_linked_before_or_after_any_provider() {
    let _table = crate::hub::plugin::TABLE.read().await;
    let symbol = |class: InstrumentClass| match class {
        InstrumentClass::Equity => "equity:AAPL",
        InstrumentClass::Future => "future:ESZ26",
        InstrumentClass::Index => "index:SPX",
        InstrumentClass::Option => "option:SPY261016P00500000",
        InstrumentClass::FutureOption => "future_option:NQZ26 C30750",
        other => panic!("Databento reads no {other:?}"),
    };
    let realtime = || {
        (InstrumentClass::ALL.iter())
            .map(|class| (*class, granted(Access::Realtime)))
            .collect::<BTreeMap<_, _>>()
    };
    let others = (crate::hub::capped().into_iter())
        .map(|(p, _)| p)
        .filter(|p| *p != taji_databento::provider() && *p != ProviderId::SYNTHETIC);
    let mut served = 0;
    for other in others {
        let ranked = |linked: [ProviderId; 2]| {
            let dir = tempfile::tempdir().expect("a state dir");
            let hub = tiered(dir.path(), linked, None);
            for p in linked {
                hub.seat_grants(p, realtime());
            }
            (products::reads(taji_databento::provider()).iter())
                .map(|&(class, product, span)| {
                    let g = Get {
                        class: Some(class),
                        timeframe: (product == DataProduct::Bars).then_some(Timeframe::OneMinute),
                        from: (span == products::Span::History).then_some(MINUTE),
                        ..Get::new(
                            product,
                            vec![symbol(class).parse().expect("a subject")],
                            MINUTE + 3_600,
                        )
                    };
                    (hub.judged(&g, span, class, &Policy::default()).ok()).map(|(order, _)| order)
                })
                .collect::<Vec<_>>()
        };
        let first = ranked([taji_databento::provider(), other]);
        assert_eq!(
            first,
            ranked([other, taji_databento::provider()]),
            "{other:?}"
        );
        served += first.iter().flatten().count();
    }
    assert!(served > 0, "no read was ranked");
}

/// A FRED key linking moves no other provider in the linked order, which
/// breaks every ranked read's ties: FRED reads `economic` alone, which ranks
/// by the bars rows.
#[test]
fn a_fred_key_moves_no_other_provider_in_the_linked_order() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (base, _seen) = fake_vendor(20, massive_vendor);
    let yahoo: Arc<dyn plugin::Source> = Arc::new(taji_yahoo::source::Yahoo::over(unasked_yahoo()));
    let (hub, pass, _) =
        locked_hub_with_a_massive_key_beside(&rt, dir.path(), (base, None), vec![yahoo]);
    hub.seat_asked();
    hub.unlocked(Some(&pass));
    let before = hub.linked();
    assert_eq!(before, [taji_massive::provider(), taji_yahoo::provider()]);

    let id = taji_secrets::ProviderId::new("fred").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"fred-FAKE-0000"))
        .expect("the key sealed");
    hub.unlocked(Some(&pass));
    let mut after = hub.linked();
    assert!(after.contains(&taji_fred::provider()), "{after:?}");
    after.retain(|p| *p != taji_fred::provider());
    assert_eq!(after, before);
}

/// A TradeStation row keeps its place among the rows' venues, booted or
/// unlocked: before Robinhood agentic and Schwab, whose ranks it shares, so
/// on equal plans a live bar, a live quote and a now quote ask TradeStation
/// before Schwab.
#[test]
fn a_tradestation_row_keeps_its_place_in_the_linked_order() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    for venue in [taji_tradestation::venue(), taji_schwab::venue()] {
        seal_sign_in(&pass, venue);
    }
    let rows = [
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_schwab::venue()),
            true,
            "SC1",
            "",
            "schwab",
        ),
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_robinhood::venue()),
            true,
            "RA1",
            "",
            "ra",
        ),
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_tradestation::venue()),
            false,
            "SIM1",
            "",
            "ts",
        ),
    ]
    .map(|row| row.expect("the row"));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let realtime = || {
        BTreeMap::from([(
            InstrumentClass::Equity,
            Some(grants::ClassGrant {
                access: Some(Access::Realtime),
                ..grants::ClassGrant::default()
            }),
        )])
    };
    let now = taji_types::clock::now().as_second();
    let asked = |hub: &Hub| {
        assert_eq!(
            hub.linked(),
            [
                taji_tradestation::provider(),
                taji_robinhood::provider(),
                taji_schwab::provider(),
                cboe_daily::provider()
            ]
        );
        for p in [taji_tradestation::provider(), taji_schwab::provider()] {
            hub.seat_grants(p, realtime());
        }
        for (product, span) in [
            (DataProduct::Bars, products::Span::Live),
            (DataProduct::Quotes, products::Span::Live),
            (DataProduct::Quotes, products::Span::Now),
        ] {
            let g = Get::new(product, vec!["equity:AAPL".parse().expect("an item")], now);
            let mut order = (hub.source(&g, span, InstrumentClass::Equity, &Policy::default()))
                .expect("served");
            order.retain(|p| [taji_tradestation::provider(), taji_schwab::provider()].contains(p));
            assert_eq!(
                order,
                [taji_tradestation::provider(), taji_schwab::provider()],
                "{product:?} {span:?}"
            );
        }
    };

    asked(&booted(&rt, dir.path(), Some(&pass), &rows));

    let locked = booted(&rt, dir.path(), None, &[]);
    assert_eq!(locked.linked(), [cboe_daily::provider()]);
    locked.unlocked(Some(&pass));
    asked(&locked);
}

/// A hub booted over `dir`'s `rows` on `vault`, as a root boots one, its
/// Yahoo over an unasked client.
fn booted(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    rows: &[Account],
) -> Arc<Hub> {
    let (seats, arms) = Vendors::builtin().seat();
    let mut seats = yahoo_over(seats, unasked_yahoo());
    seats.push(keyless_tail());
    booted_over(rt, dir, vault, rows, (seats, arms))
}

/// A keyless source under these facts that reads nothing: a vendor's place
/// in the linked order pinned with no call to it.
struct Keyless(&'static plugin::Facts);

/// The id of cboe-daily, which a plugin registers (`plugins/cboe-daily`): the
/// hub's keyless tail names that provider; it declares nothing else.
static KEYLESS_TAIL: plugin::Facts = plugin::Facts {
    id: "cboe-daily",
    ..plugin::Facts::NONE
};

/// A [`Keyless`] source under [`KEYLESS_TAIL`], its id registered as the
/// plugin registers it.
fn keyless_tail() -> Arc<dyn plugin::Source> {
    cboe_daily::provider();
    Arc::new(Keyless(&KEYLESS_TAIL))
}

#[async_trait::async_trait]
impl plugin::Source for Keyless {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} reads nothing here",
            self.0.id
        )))
    }
}

/// A source under [`KEYLESS_TAIL`]'s facts that never seats: an unlinked one.
struct Unseated;

#[async_trait::async_trait]
impl plugin::Source for Unseated {
    fn facts(&self) -> &'static plugin::Facts {
        &KEYLESS_TAIL
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        None
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource("nothing is seated".into()))
    }
}

/// An unseat aborts the source's warm timers.
#[test]
fn an_unseat_ends_the_sources_warm_timers() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = booted_over(
        &rt,
        dir.path(),
        None,
        &[],
        (vec![Arc::new(Unseated)], vec![]),
    );
    let p = ProviderId::from_wire(KEYLESS_TAIL.id).expect("a provider");
    let timer = rt.spawn(std::future::pending::<()>());
    hub.warming(p, timer.abort_handle());

    hub.unlink_data(p);
    let ended = rt.block_on(async { tokio::time::timeout(fake::HANG, timer).await });
    assert!(
        ended
            .expect("the timer ended")
            .expect_err("aborted")
            .is_cancelled()
    );
}

/// The sources and arms a test hub registers.
type Seats = (Vec<Arc<dyn plugin::Source>>, Vec<Arc<dyn plugin::VenueArm>>);

/// [`booted`], registering `seats` and `arms`.
fn booted_over(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    rows: &[Account],
    seats: Seats,
) -> Arc<Hub> {
    booted_on(rt, dir, vault, rows, seats, Egress::new())
}

/// [`booted_over`] on `egress`.
fn booted_on(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    rows: &[Account],
    seats: Seats,
    egress: Egress,
) -> Arc<Hub> {
    let mut vendors = Vendors::of(seats.0, seats.1);
    vendors.ties(super::ties::build());
    let config = config_on(dir, vault, rows, egress);
    Hub::boot(&config, rt.handle().clone(), &vendors)
}

/// The config a root boots a hub on over `dir`'s `rows` on `vault`.
fn config_on(
    dir: &Path,
    vault: Option<&Arc<UnlockedVault>>,
    rows: &[Account],
    egress: Egress,
) -> TradingConfig {
    TradingConfig {
        state_dir: dir.to_path_buf(),
        vault: vault.cloned(),
        egress,
        accounts: (rows.iter())
            .map(|row| crate::config::AccountConfig {
                account: row.id.clone(),
                arm: row.arm(),
                hash: String::new(),
                tail: String::new(),
            })
            .collect(),
        reconcile_cadence: Duration::from_secs(1),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
        carry: None,
    }
}

/// A maker of a [`Keyless`] source under `facts`.
fn maker(facts: &'static plugin::Facts) -> plugin::Make {
    Arc::new(move || Arc::new(Keyless(facts)))
}

/// Whether `hub` is enrolled with `vendors`, so a swap on them reaches it.
fn enrolled(vendors: &Vendors, hub: &Arc<Hub>) -> bool {
    (vendors.held().hubs.iter())
        .any(|held| held.upgrade().is_some_and(|held| Arc::ptr_eq(&held, hub)))
}

/// The facts of `hub`'s source under `id`.
fn seated_facts(hub: &Hub, id: &str) -> Option<&'static plugin::Facts> {
    let p = ProviderId::from_wire(id)?;
    hub.plugin(p).ok().map(|source| source.facts())
}

/// A swap is one step against every boot on its handle: a hub booted before
/// it and one whose boot holds the handle's lock as it starts are seated with
/// its source, one booted after holds its makers, and every clone and the
/// facts table answer the swapped facts.
#[test]
fn a_swap_reaches_hubs_booted_before_during_and_after_it() {
    static OLD: plugin::Facts = plugin::Facts {
        id: "toy-l13-6",
        ..plugin::Facts::NONE
    };
    static NEW: plugin::Facts = plugin::Facts {
        id: "toy-l13-6",
        permits: 2,
        ..plugin::Facts::NONE
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let config = config_on(dir.path(), None, &[], Egress::new());
    let pause = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered) = std::sync::mpsc::sync_channel::<()>(0);
    let (release, release_rx) = std::sync::mpsc::sync_channel::<()>(0);
    let release_rx = Mutex::new(release_rx);
    let paused = pause.clone();
    let old: plugin::Make = Arc::new(move || {
        if paused.load(Ordering::SeqCst) {
            entered_tx.send(()).expect("the test waits");
            lock(&release_rx).recv().expect("the test releases");
        }
        Arc::new(Keyless(&OLD))
    });
    let mut vendors = Vendors::default();
    vendors
        .add(vec![old], Vec::new(), Vec::new())
        .expect("a fresh id");
    let before = Hub::boot(&config, rt.handle().clone(), &vendors);

    pause.store(true, Ordering::SeqCst);
    let booting = std::thread::spawn({
        let (config, runtime, vendors) = (config.clone(), rt.handle().clone(), vendors.clone());
        move || Hub::boot(&config, runtime, &vendors)
    });
    entered.recv().expect("the boot makes its seat");
    pause.store(false, Ordering::SeqCst);
    let swapping = std::thread::spawn({
        let vendors = vendors.clone();
        move || vendors.swap(&["toy-l13-6"], vec![maker(&NEW)])
    });
    release.send(()).expect("the boot waits");
    let during = booting.join().expect("the boot");
    assert_eq!(swapping.join().expect("the swap"), Ok(()));
    let after = Hub::boot(&config, rt.handle().clone(), &vendors);

    for hub in [&before, &during, &after] {
        assert!(enrolled(&vendors, hub));
        assert!(seated_facts(hub, "toy-l13-6").is_some_and(|facts| std::ptr::eq(facts, &NEW)));
    }
    let (seats, _) = vendors.clone().seat();
    assert_eq!(seats.len(), 1);
    assert!(std::ptr::eq(seats[0].facts(), &NEW));
    let p = ProviderId::from_wire("toy-l13-6").expect("registered");
    assert!(plugin::facts(p).is_some_and(|facts| std::ptr::eq(facts, &NEW)));
}

/// A swap refused by its incoming source's facts leaves the makers, the
/// facts table and the enrolled hub as they were.
#[test]
fn a_refused_vendors_swap_changes_nothing() {
    static HELD: plugin::Facts = plugin::Facts {
        id: "toy-l13-7",
        ..plugin::Facts::NONE
    };
    static OTHER: plugin::Facts = plugin::Facts {
        id: "toy-l13-8",
        ..plugin::Facts::NONE
    };
    static CLASH: plugin::Facts = plugin::Facts {
        id: "toy-l13-8",
        permits: 2,
        ..plugin::Facts::NONE
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let mut vendors = Vendors::default();
    vendors
        .add(vec![maker(&HELD)], Vec::new(), Vec::new())
        .expect("a fresh id");
    let mut others = Vendors::default();
    others
        .add(vec![maker(&OTHER)], Vec::new(), Vec::new())
        .expect("a fresh id");
    let config = config_on(dir.path(), None, &[], Egress::new());
    let hub = Hub::boot(&config, rt.handle().clone(), &vendors);

    assert_eq!(
        vendors.swap(&["toy-l13-7"], vec![maker(&CLASH)]),
        Err("toy-l13-8 is another source's id".to_string())
    );
    let (seats, _) = vendors.seat();
    assert_eq!(seats.len(), 1);
    assert!(std::ptr::eq(seats[0].facts(), &HELD));
    let facts = |id| plugin::facts(ProviderId::from_wire(id).expect("registered"));
    assert!(facts("toy-l13-7").is_some_and(|facts| std::ptr::eq(facts, &HELD)));
    assert!(facts("toy-l13-8").is_some_and(|facts| std::ptr::eq(facts, &OTHER)));
    assert!(enrolled(&vendors, &hub));
    assert!(seated_facts(&hub, "toy-l13-7").is_some_and(|facts| std::ptr::eq(facts, &HELD)));
}

/// A source over [`FakeHistory`] and a [`FakeStream`] the test publishes on.
struct Streaming(&'static plugin::Facts, Arc<FakeStream>);

#[async_trait::async_trait]
impl plugin::Source for Streaming {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: Some(Arc::new(FakeHistory::new())),
            live: Some(self.1.clone()),
            kept: true,
        })
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} reads bars alone",
            self.0.id
        )))
    }
}

/// A source a swap adds to a running hub is seated there: a pin on it reads
/// its bars and streams its closed minute.
#[tokio::test(flavor = "multi_thread")]
async fn a_source_swapped_in_serves_a_running_hub() {
    static SEATED: plugin::Facts = plugin::Facts {
        id: "toy-l13-9",
        reads: &[
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::History,
            ),
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::Live,
            ),
        ],
        permits: 2,
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let config = config_on(dir.path(), None, &[], Egress::new());
    let vendors = Vendors::default();
    let hub = Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
    let vendor = FakeStream::new();
    let made = vendor.clone();
    let make: plugin::Make = Arc::new(move || Arc::new(Streaming(&SEATED, made.clone())));
    assert_eq!(vendors.swap(&[], vec![make]), Ok(()));
    let p = ProviderId::from_wire("toy-l13-9").expect("registered");
    assert!(hub.linked().contains(&p));
    assert!(hub.gate(p).is_ok());

    let unit = products::Unit {
        product: DataProduct::Bars,
        class: InstrumentClass::Equity,
        asked: Some(item(SYMBOL)),
        from: Some(MINUTE),
        to: Some(MINUTE + 3_600),
        limit: None,
        words: BTreeMap::from([("timeframe".into(), "1m".into())]),
        refresh: false,
    };
    let part = wire_bars(&*hub, &unit, Some(p)).await.expect("read");
    assert_eq!(part.provider, Some(p), "{part:?}");
    assert!(!bars_of(&part).is_empty(), "{part:?}");

    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    let mut feed = attach(&hub, SYMBOL, policy).expect("streamed");
    assert_eq!(feed.provider(), p);
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;
    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    let got = tokio::time::timeout(fake::HANG, feed.recv())
        .await
        .expect("a bar arrived in time");
    assert!(
        matches!(got, Some(Update::Closed { bar, .. }) if bar.t == MINUTE),
        "{got:?}"
    );
}

/// A live 15 s future folds off a 1 s wire: a source preferred over another that streams 1m
/// bars alone is passed over for the one that streams the 1 s base.
#[tokio::test(start_paused = true)]
async fn a_seconds_future_streams_off_the_source_of_its_one_second_base() {
    const READS: &[(InstrumentClass, DataProduct, products::Span)] = &[(
        InstrumentClass::Future,
        DataProduct::Bars,
        products::Span::Live,
    )];
    static MINUTES: plugin::Facts = plugin::Facts {
        id: "toy-t19-1m",
        reads: READS,
        permits: 2,
        refuses: |_, ask| {
            (ask.timeframe.is_some_and(|tf| tf != Timeframe::OneMinute))
                .then(|| "streams 1m bars alone".into())
        },
        ..plugin::Facts::NONE
    };
    static SECONDS: plugin::Facts = plugin::Facts {
        id: "toy-t19-1s",
        reads: READS,
        permits: 2,
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let config = config_on(dir.path(), None, &[], Egress::new());
    let vendors = Vendors::default();
    let hub = Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
    let (slow, fast) = (FakeStream::new(), FakeStream::new());
    let make = |facts: &'static plugin::Facts, client: &Arc<FakeStream>| -> plugin::Make {
        let client = client.clone();
        Arc::new(move || Arc::new(Streaming(facts, client.clone())))
    };
    assert_eq!(
        vendors.swap(&[], vec![make(&MINUTES, &slow), make(&SECONDS, &fast)]),
        Ok(())
    );
    let minutes_p = ProviderId::from_wire(MINUTES.id).expect("registered");
    let seconds_p = ProviderId::from_wire(SECONDS.id).expect("registered");
    let es = Subject::of_row(InstrumentClass::Future, "ESZ26").expect("a future");
    let ask = |tf: &str| StreamAsk {
        symbols: vec![es.clone()],
        timeframe: Some(Timeframe::from_word(tf).expect("a timeframe")),
        ..minutes(&es, EquitySession::Extended)
    };
    let policy = Policy {
        prefer: Some(minutes_p),
        ..Policy::default()
    };

    let feed = hub.stream(&ask("15s"), &policy).expect("streamed");
    assert_eq!(feed.provider(), seconds_p);
    settle("the base relay subscribed", || !fast.asked().is_empty()).await;
    assert_eq!(fast.asked(), [(es.key(), Timeframe::OneSecond)]);
    assert!(slow.asked().is_empty(), "{:?}", slow.asked());

    let feed = hub.stream(&ask("5m"), &policy).expect("streamed");
    assert_eq!(feed.provider(), minutes_p, "a 5m folds off 1m");
}

/// A [`Streaming`] source whose stream refusals read as its second field words them.
struct Refusing(Streaming, fn(String) -> VendorError);

#[async_trait::async_trait]
impl plugin::Source for Refusing {
    fn facts(&self) -> &'static plugin::Facts {
        self.0.facts()
    }

    fn seat(&self, cx: &plugin::Cx) -> Option<plugin::Seated> {
        self.0.seat(cx)
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, cx: &plugin::Cx, unit: &Unit) -> Result<Value, VendorError> {
        self.0.read(cx, unit).await
    }

    fn error(&self, _: &Subject, e: BrokerageError) -> VendorError {
        (self.1)(e.to_string())
    }
}

/// Each source's client and provider.
type Clients = [(Arc<FakeStream>, ProviderId); 2];

/// A running hub over `refuses`, a [`Refusing`] source whose every subscribe is refused in
/// `refusal`'s words, and `serves`, a [`Streaming`] one.
fn refused_then_served(
    dir: &Path,
    refuses: &'static plugin::Facts,
    refusal: fn(String) -> VendorError,
    serves: &'static plugin::Facts,
) -> (Arc<Hub>, Vendors, Clients) {
    let config = config_on(dir, None, &[], Egress::new());
    let vendors = Vendors::default();
    let hub = Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
    let (refused, served) = (FakeStream::refusing("the window closed"), FakeStream::new());
    let (r, s) = (refused.clone(), served.clone());
    let makes: Vec<plugin::Make> = vec![
        Arc::new(move || Arc::new(Refusing(Streaming(refuses, r.clone()), refusal))),
        Arc::new(move || Arc::new(Streaming(serves, s.clone()))),
    ];
    assert_eq!(vendors.swap(&[], makes), Ok(()));
    let p = |facts: &plugin::Facts| ProviderId::from_wire(facts.id).expect("registered");
    (hub, vendors, [(refused, p(refuses)), (served, p(serves))])
}

/// A live 1m wire whose ranked provider refuses its subscribe at the open, routing having
/// admitted it, learns the refusal and moves to the next provider, as a tick hold does.
#[tokio::test(start_paused = true)]
async fn a_bars_subscribe_refused_at_open_moves_to_the_next_provider() {
    static REFUSES: plugin::Facts = streamed("toy-t20-1");
    static SERVES: plugin::Facts = streamed("toy-t20-2");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, [(refused, refuses_p), (served, serves_p)]) =
        refused_then_served(dir.path(), &REFUSES, VendorError::PlanRefused, &SERVES);
    let policy = Policy {
        prefer: Some(refuses_p),
        ..Policy::default()
    };
    let mut feed = attach(&hub, SYMBOL, policy).expect("streamed");
    assert_eq!(feed.provider(), refuses_p, "routing admits it");
    // The hold moves as it reads the refusal.
    let publisher = served.clone();
    tokio::spawn(async move {
        settle("the next provider subscribed", || {
            !publisher.asked().is_empty()
        })
        .await;
        publisher.publish(FakeStream::closed_bar(MINUTE, 12.5));
    });
    let got = tokio::time::timeout(fake::HANG, feed.recv())
        .await
        .expect("a bar arrived in time");
    assert!(
        matches!(got, Some(Update::Closed { provider, bar, .. }) if provider == serves_p && bar.t == MINUTE),
        "{got:?}"
    );
    assert_eq!(refused.asked().len(), 1, "{:?}", refused.asked());
    assert_eq!(feed.provider(), serves_p);
    let again = attach(&hub, SYMBOL, policy).expect("streamed");
    assert_eq!(again.provider(), serves_p, "the refusal is learned");
    let pinned = Policy {
        provider: Some(refuses_p),
        ..Policy::default()
    };
    let pinned = attach(&hub, SYMBOL, pinned);
    assert!(pinned.is_err(), "a pin moves to nothing: {pinned:?}");
}

/// A bars subscribe refused at its open as `NoSource`, a source not ready (Robinhood's window
/// restarting), is no plan refusal: the wire lapses, nothing is learned, and routing still
/// reaches that provider.
#[tokio::test(start_paused = true)]
async fn a_bars_subscribe_refused_as_no_source_lapses_unlearned() {
    static REFUSES: plugin::Facts = streamed("toy-t20-5");
    static SERVES: plugin::Facts = streamed("toy-t20-6");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, [(refused, refuses_p), (served, _)]) =
        refused_then_served(dir.path(), &REFUSES, VendorError::NoSource, &SERVES);
    let policy = Policy {
        prefer: Some(refuses_p),
        ..Policy::default()
    };
    let mut feed = attach(&hub, SYMBOL, policy).expect("streamed");
    let got = tokio::time::timeout(fake::HANG, feed.recv())
        .await
        .expect("an update in time");
    assert!(matches!(got, Some(Update::Lapsed { .. })), "{got:?}");
    assert_eq!(refused.asked().len(), 1, "{:?}", refused.asked());
    assert!(served.asked().is_empty(), "{:?}", served.asked());
    let again = attach(&hub, SYMBOL, policy).expect("streamed");
    assert_eq!(again.provider(), refuses_p, "nothing learned");
}

/// A series whose stream is refused at its open re-opens on the next provider, not on the
/// refusing one after a wait.
#[tokio::test(start_paused = true)]
async fn a_series_stream_refused_at_open_reopens_on_the_next_provider() {
    static REFUSES: plugin::Facts = streamed("toy-t20-3");
    static SERVES: plugin::Facts = streamed("toy-t20-4");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, [(refused, refuses_p), (served, serves_p)]) =
        refused_then_served(dir.path(), &REFUSES, VendorError::PlanRefused, &SERVES);
    // The history is the refusing provider's, so the stream prefers it.
    let minutes: Vec<i64> = (MINUTE..MINUTE + 3_600).step_by(60).collect();
    let adjustment = Adjustment::SplitSpinoff;
    fake::stored_minutes_on(&hub.store, SYMBOL, &minutes, refuses_p, adjustment);
    let ask = series::SeriesAsk {
        symbol: item(SYMBOL),
        timeframe: Timeframe::OneMinute,
        adjustment: None,
        session: EquitySession::Regular,
        from: MINUTE,
    };
    let mut series = hub.series(&ask, &Policy::default());
    let mut moved = std::pin::pin!(settle("the next provider subscribed", || {
        !served.asked().is_empty()
    }));
    while series.recv_or(moved.as_mut()).await.is_ok() {}
    assert_eq!(refused.asked().len(), 1, "{:?}", refused.asked());
    assert_eq!(series.feed().map(Feed::provider), Some(serves_p));
}

/// A [`Streaming`] source's facts under `id`: equity bars and quotes, live.
const fn streamed(id: &'static str) -> plugin::Facts {
    plugin::Facts {
        id,
        reads: &[
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::History,
            ),
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::Live,
            ),
            (
                InstrumentClass::Equity,
                DataProduct::Quotes,
                products::Span::Live,
            ),
        ],
        permits: 2,
        ..plugin::Facts::NONE
    }
}

/// A running hub with `facts`' [`Streaming`] source swapped in, its handle,
/// the source's maker and its provider.
fn swapped_in(
    dir: &Path,
    facts: &'static plugin::Facts,
) -> (Arc<Hub>, Vendors, plugin::Make, ProviderId) {
    let config = config_on(dir, None, &[], Egress::new());
    let vendors = Vendors::default();
    let hub = Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
    let vendor = FakeStream::new();
    let make: plugin::Make = Arc::new(move || Arc::new(Streaming(facts, vendor.clone())));
    assert_eq!(vendors.swap(&[], vec![make.clone()]), Ok(()));
    let p = ProviderId::from_wire(facts.id).expect("registered");
    (hub, vendors, make, p)
}

/// `holds(true)` as the hub stands, again after a swap refused by its
/// incoming facts (a second source of `id`), then `holds(false)` once a swap
/// takes `id` out.
fn unseated(vendors: &Vendors, make: &plugin::Make, id: &str, holds: impl Fn(bool)) {
    holds(true);
    assert_eq!(
        vendors.swap(&[id], vec![make.clone(), make.clone()]),
        Err(format!("source {id}: registered twice"))
    );
    holds(true);
    assert_eq!(vendors.swap(&[id], Vec::new()), Ok(()));
    holds(false);
}

/// An unseat drops its id's source and gate.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_drops_its_source_and_gate() {
    static FACTS: plugin::Facts = streamed("toy-l13-10");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    unseated(&vendors, &make, FACTS.id, |held| {
        assert_eq!(hub.plugin(p).is_ok(), held);
        assert_eq!(hub.gate(p).is_ok(), held);
    });
}

/// An unseat files its id's seat empty: its stream client, its REST client
/// and its place in `wanted` go.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_drops_its_clients_and_wanted() {
    static FACTS: plugin::Facts = streamed("toy-l13-11");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    unseated(&vendors, &make, FACTS.id, |held| {
        assert_eq!(lock(&hub.clients).iter().any(|(q, _)| *q == p), held);
        assert_eq!(lock(&hub.rest).contains_key(&p), held);
        assert_eq!(lock(&hub.wanted).contains(&p), held);
    });
}

/// An unseat lapses its id's bar wires and ends its tick upstreams.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_lapses_its_wires_and_tick_upstreams() {
    static FACTS: plugin::Facts = streamed("toy-l13-12");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    let _ticks = hub.serve_ticks();
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    let _bars = attach(&hub, SYMBOL, policy).expect("streamed");
    let _quotes =
        (hub.stream(&quote_ask(InstrumentClass::Equity, SYMBOL), &policy)).expect("streamed");
    unseated(&vendors, &make, FACTS.id, |held| {
        let open = lock(&hub.open);
        let wires: Vec<&Open> = (open.iter())
            .filter(|(wire, _)| wire.provider == p)
            .map(|(_, upstream)| upstream)
            .collect();
        assert_eq!(wires.len(), 1);
        assert_eq!(wires[0].lapsed.load(Ordering::Relaxed), !held);
        let ticking = hub
            .ticks
            .streaming(InstrumentClass::Equity, DataProduct::Quotes);
        assert_eq!(ticking.iter().any(|(q, _)| *q == p), held);
    });
}

/// An unlink lapses the provider's bar wires and ends its tick upstreams.
#[tokio::test(flavor = "multi_thread")]
async fn an_unlink_lapses_its_wires_and_tick_upstreams() {
    static FACTS: plugin::Facts = streamed("toy-b454-1");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, _make, p) = swapped_in(dir.path(), &FACTS);
    let _ticks = hub.serve_ticks();
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    let _bars = attach(&hub, SYMBOL, policy).expect("streamed");
    let _quotes =
        (hub.stream(&quote_ask(InstrumentClass::Equity, SYMBOL), &policy)).expect("streamed");
    hub.unlink_data(p);
    let open = lock(&hub.open);
    let wires: Vec<&Open> = (open.iter())
        .filter(|(wire, _)| wire.provider == p)
        .map(|(_, upstream)| upstream)
        .collect();
    assert_eq!(wires.len(), 1);
    assert!(wires[0].lapsed.load(Ordering::Relaxed), "the wire lapsed");
    let ticking = hub
        .ticks
        .streaming(InstrumentClass::Equity, DataProduct::Quotes);
    assert!(!ticking.iter().any(|(q, _)| *q == p), "the ticks ended");
}

/// An unseat aborts its id's daily closer.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_aborts_its_daily_closer() {
    static FACTS: plugin::Facts = streamed("toy-l13-13");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    let _daily = hub
        .stream(&daily_wires(&names(1)), &policy)
        .expect("streamed");
    unseated(&vendors, &make, FACTS.id, |held| {
        assert_eq!(lock(&hub.closers).contains_key(&p), held);
    });
}

/// An unseat forgets its id's probed and learned grants in memory and on disk.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_forgets_its_grants() {
    static FACTS: plugin::Facts = plugin::Facts {
        gated: &[InstrumentClass::Equity],
        ..streamed("toy-l13-14")
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    hub.seat_grants(
        p,
        BTreeMap::from([(
            InstrumentClass::Equity,
            Some(grants::ClassGrant {
                access: Some(Access::History),
                ..grants::ClassGrant::default()
            }),
        )]),
    );
    hub.learn_refusal(
        p,
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        products::Span::Now,
    );
    let grants_path = dir.path().join("sources").join("grants.json");
    unseated(&vendors, &make, FACTS.id, |held| {
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(&grants_path).expect("grants.json was written"),
        )
        .expect("valid grants.json");
        assert_eq!(on_disk.get(FACTS.id).is_some(), held);
        assert_eq!(
            hub.grants().access(p, InstrumentClass::Equity, None),
            Some(if held {
                Access::History
            } else {
                Access::Realtime
            })
        );
        assert_eq!(
            hub.grants()
                .access(p, InstrumentClass::Equity, Some(DataProduct::Fundamentals)),
            Some(if held {
                Access::Refused
            } else {
                Access::Realtime
            })
        );
        assert_eq!(
            Grants::load(dir.path()).access(p, InstrumentClass::Equity, None),
            Some(if held {
                Access::History
            } else {
                Access::Realtime
            })
        );
    });
    // Re-seating the gated source confirms both memory and disk grants are gone.
    assert_eq!(vendors.swap(&[], vec![make]), Ok(()));
    assert_eq!(hub.grants().access(p, InstrumentClass::Equity, None), None);
    assert_eq!(
        hub.grants()
            .access(p, InstrumentClass::Equity, Some(DataProduct::Fundamentals)),
        None
    );
    assert_eq!(
        Grants::load(dir.path()).access(p, InstrumentClass::Equity, None),
        None
    );
}

/// An unseat forgets its id's behind-read states and gate in `join::Ledger`.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_forgets_its_behind_reads() {
    static FACTS: plugin::Facts = streamed("toy-l13-15");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    let mut landed = hub.landed();
    let now = taji_types::clock::now().as_second();
    let ask = Get {
        class: Some(InstrumentClass::Equity),
        ..Get::new(
            DataProduct::Fundamentals,
            vec![format!("equity:{SYMBOL}").parse().unwrap()],
            now,
        )
    };
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    assert_eq!(
        hub.behind(DataProduct::Earnings, &ask, &policy),
        Behind::Running
    );
    tokio::time::timeout(fake::HANG, landed.recv())
        .await
        .expect("a landing")
        .expect("a product");
    unseated(&vendors, &make, FACTS.id, |held| {
        assert_eq!(hub.behind.holds(p), (held, held));
    });
}

/// A keyed source that never seats while locked.
struct Locked(&'static plugin::Facts);

#[async_trait::async_trait]
impl plugin::Source for Locked {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        None
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!("{} is locked", self.0.id)))
    }
}

/// An unseat removes its id from `locked` and `off`.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_drops_its_locked_and_off() {
    static FACTS: plugin::Facts = plugin::Facts {
        id: "toy-l13-16",
        seat: plugin::Seat::Key { anew: false },
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let id = taji_secrets::ProviderId::new(FACTS.id).expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"made-up-l13-16-key"))
        .expect("the key sealed");
    drop(pass);

    let vendors = Vendors::default();
    let make: plugin::Make = Arc::new(|| Arc::new(Locked(&FACTS)));
    assert_eq!(vendors.swap(&[], vec![make.clone()]), Ok(()));
    let p = ProviderId::from_wire(FACTS.id).expect("registered");
    let config = config_on(dir.path(), None, &[], Egress::new());
    let hub = Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
    hub.data_off(vec![p]);
    unseated(&vendors, &make, FACTS.id, |held| {
        assert_eq!(hub.locked().contains(&p), held);
        assert_eq!(hub.off().contains(&p), held);
    });
}

/// An unseat aborts its id's warm timers via `file`'s `end_warms`.
#[tokio::test(flavor = "multi_thread")]
async fn an_unseat_aborts_its_warm_timers() {
    static FACTS: plugin::Facts = streamed("toy-l13-17");
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, vendors, make, p) = swapped_in(dir.path(), &FACTS);
    let timer = tokio::spawn(std::future::pending::<()>());
    hub.warming(p, timer.abort_handle());
    unseated(&vendors, &make, FACTS.id, |held| {
        assert_eq!(lock(&hub.warms).iter().any(|(q, _)| *q == p), held);
        if held {
            assert!(!timer.is_finished());
        }
    });
    let ended = tokio::time::timeout(fake::HANG, timer).await;
    assert!(
        ended
            .expect("the timer ended")
            .expect_err("aborted")
            .is_cancelled()
    );
}

/// A [`Streaming`] source whose `seat` returns `None` while `seated` is
/// false and pauses at a test gate while `pause` is true.
struct Gated {
    facts: &'static plugin::Facts,
    seated: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    entered: std::sync::mpsc::SyncSender<()>,
    release: Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
    stream: Arc<FakeStream>,
}

#[async_trait::async_trait]
impl plugin::Source for Gated {
    fn facts(&self) -> &'static plugin::Facts {
        self.facts
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        if !self.seated.load(Ordering::SeqCst) {
            return None;
        }
        if self.pause.load(Ordering::SeqCst) {
            self.entered.send(()).expect("the test waits at the gate");
            lock(&self.release).recv().expect("the test opens the gate");
        }
        Some(plugin::Seated {
            history: Some(Arc::new(FakeHistory::new())),
            live: Some(self.stream.clone()),
            kept: true,
        })
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} reads bars alone",
            self.facts.id
        )))
    }
}

/// Holds `probe` at `Gated::seat`'s gate, unseats `facts.id`, then opens the
/// gate and verifies `p` was not filed back into `wanted`, `rest`, or
/// `clients` and that the hub still carries.
fn drive_probe_race(
    facts: &'static plugin::Facts,
    initially_seated: bool,
    probe: impl FnOnce(Arc<Hub>, ProviderId) + Send + 'static,
) {
    let dir = tempfile::tempdir().expect("a state dir");
    let config = config_on(dir.path(), None, &[], Egress::new());
    let vendors = Vendors::default();
    let hub = Hub::boot(&config, tokio::runtime::Handle::current(), &vendors);
    let seated = Arc::new(AtomicBool::new(initially_seated));
    let pause = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered) = std::sync::mpsc::sync_channel::<()>(0);
    let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(0);
    let release = Arc::new(Mutex::new(release_rx));
    let stream = FakeStream::new();
    let make: plugin::Make = Arc::new({
        let (seated, pause, release) = (seated.clone(), pause.clone(), release.clone());
        move || {
            Arc::new(Gated {
                facts,
                seated: seated.clone(),
                pause: pause.clone(),
                entered: entered_tx.clone(),
                release: release.clone(),
                stream: stream.clone(),
            })
        }
    });
    assert_eq!(vendors.swap(&[], vec![make]), Ok(()));
    let p = ProviderId::from_wire(facts.id).expect("registered");

    seated.store(true, Ordering::SeqCst);
    pause.store(true, Ordering::SeqCst);
    let probing = std::thread::spawn({
        let hub = hub.clone();
        move || probe(hub, p)
    });
    entered.recv().expect("the probe waits at the gate");
    assert_eq!(vendors.swap(&[facts.id], Vec::new()), Ok(()));
    release_tx
        .send(())
        .expect("the test opens the gate after the unseat");
    probing.join().expect("the probe thread");

    assert!(!lock(&hub.wanted).contains(&p));
    assert!(!lock(&hub.rest).contains_key(&p));
    assert!(!lock(&hub.clients).iter().any(|(q, _)| *q == p));
    assert!(hub.carries(&[], dir.path(), None));
}

/// A `link_probed` in flight when its source unseats does not put `p` back
/// in `wanted`, so `carries` stays true.
#[tokio::test(flavor = "multi_thread")]
async fn an_in_flight_link_probed_does_not_refile_an_unseated_source() {
    static FACTS: plugin::Facts = streamed("toy-l13-18");
    drive_probe_race(&FACTS, true, |hub, p| hub.link_probed(p, None));
}

/// An `unlocked` probe in flight when its source unseats does not put `p`
/// back in `wanted`, so `carries` stays true.
#[tokio::test(flavor = "multi_thread")]
async fn an_in_flight_unlocked_probe_does_not_refile_an_unseated_source() {
    static FACTS: plugin::Facts = streamed("toy-l13-19");
    drive_probe_race(&FACTS, false, |hub, _| hub.unlocked(None));
}

/// Two registration orders seat in one order, so a vendor moved out of this
/// crate, registered after the rest, keeps its place in `linked`.
#[test]
fn two_registration_orders_seat_in_one_order() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let seated = |reversed: bool| {
        let (mut seats, arms) = Vendors::builtin().seat();
        seats.push(keyless_tail());
        if reversed {
            seats.reverse();
        }
        booted_over(&rt, dir.path(), None, &[], (seats, arms)).registered()
    };
    assert_eq!(seated(false), seated(true));
}

/// As today's Taji (`wanted` and `venues`, `seat_databento`
/// first, `seated` with Yahoo last): a Databento key, Alpaca and TradeStation
/// rows and Yahoo, seated as the kernel seats it after boot, link Databento,
/// Alpaca, TradeStation, Yahoo, booted on the open vault or unlocked after a
/// locked boot. Databento's probe dials nothing.
#[test]
fn three_inverted_sources_and_an_alpaca_row_link_in_todays_order() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let id = taji_secrets::ProviderId::new("databento").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"db-FAKE-0000"))
        .expect("the key sealed");
    assert!(taji_secrets::pair::store(
        Some(&pass),
        taji_alpaca::venue().wire(),
        "PKPAPR00000001",
        "not-a-secret",
    ));
    seal_sign_in(&pass, taji_tradestation::venue());
    let rows = [
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_tradestation::venue()),
            false,
            "SIM1",
            "",
            "ts",
        ),
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        ),
    ]
    .map(|row| row.expect("the row"));
    let seats = || {
        let (seats, arms) = Vendors::builtin().seat();
        let mut seats = yahoo_over(seats, unasked_yahoo());
        for seat in &mut seats {
            if seat.facts().id == taji_databento::provider().wire() {
                *seat = Arc::new(taji_databento::source::Databento::answering(vec![(
                    InstrumentClass::Equity,
                    Access::Realtime,
                )]));
            }
        }
        seats.push(keyless_tail());
        (seats, arms)
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let today = [
        taji_databento::provider(),
        taji_alpaca::provider(),
        taji_tradestation::provider(),
        cboe_daily::provider(),
        taji_yahoo::provider(),
    ];

    let hub = booted_over(&rt, dir.path(), Some(&pass), &rows, seats());
    hub.seat_asked();
    assert_eq!(hub.linked(), today);

    let locked = booted_over(&rt, dir.path(), None, &[], seats());
    assert_eq!(locked.linked(), [cboe_daily::provider()]);
    locked.seat_asked();
    assert_eq!(
        locked.linked(),
        [cboe_daily::provider(), taji_yahoo::provider()]
    );
    locked.unlocked(Some(&pass));
    assert_eq!(locked.linked(), today);
}

/// A Robinhood agentic sign-in, a public client's, never used.
fn agentic_sign_in() -> taji_secrets::oauth::OAuthRecord {
    taji_secrets::oauth::OAuthRecord {
        env: "live".to_string(),
        client_id: "client-1".to_string(),
        client_secret: String::new(),
        refresh_token: "refresh-1".to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: String::new(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    }
}

/// [`agentic_sign_in`] sealed in `pass`.
fn seal_agentic(pass: &UnlockedVault) {
    let id = taji_secrets::ProviderId::new(taji_robinhood::venue().wire()).expect("an id");
    assert!(taji_secrets::oauth::store(
        Some(pass),
        &id,
        &agentic_sign_in()
    ));
}

/// The hub's agentic login, which the source seats and the arm binds on.
fn agentic_login(hub: &Hub) -> Option<taji_brokerage::egress::Login> {
    let word = taji_robinhood::venue().wire();
    hub.egress().login(word, word)
}

/// A hub booted over `pass` with the sealed sign-in, an agentic row and the
/// source `agentic`.
fn agentic_hub(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    pass: &Arc<UnlockedVault>,
    agentic: Arc<taji_robinhood::source::RobinhoodAgentic>,
) -> Arc<Hub> {
    seal_agentic(pass);
    let row = crate::accounts::mint(
        dir,
        None,
        Brokerage::of(taji_robinhood::venue()),
        true,
        "RA1",
        "",
        "ra",
    )
    .expect("the row");
    let seats = (robinhood_agentic_over(agentic), Vendors::builtin().seat().1);
    booted_over(rt, dir, Some(pass), &[row], seats)
}

/// The hub reads and polls Robinhood agentic on the one session the arm
/// trades on: a second over the single-use refresh token would spend it.
#[test]
fn robinhood_agentic_reads_on_the_arms_one_session() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_agentic(&pass);
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_robinhood::venue()),
        true,
        "RA1",
        "",
        "ra",
    )
    .expect("the row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let agentic = Arc::new(taji_robinhood::source::RobinhoodAgentic::default());
    let seats = (
        robinhood_agentic_over(agentic.clone()),
        Vendors::builtin().seat().1,
    );
    let hub = booted_over(&rt, dir.path(), Some(&pass), &[row], seats);
    assert!(hub.seated_stream(taji_robinhood::provider()).is_some());
    let login = agentic_login(&hub).expect("the seated login");
    let arms = taji_robinhood::mcp::McpSession::of(login);
    let hubs = (agentic.session(&hub.cx(taji_robinhood::provider()))).expect("the hub's session");
    assert!(Arc::ptr_eq(&hubs, &arms), "one session per credential");
}

/// Unlinked, the agentic login leaves the table with its last session: the
/// same fields admitted after the reseat are a new login, not one a seat,
/// the session list or a warm still held.
#[test]
fn an_unlinked_agentic_login_leaves_the_table() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = agentic_hub(&rt, dir.path(), &pass, Arc::default());
    let seated = agentic_login(&hub).expect("the seated login").id().clone();
    let id = taji_secrets::ProviderId::new(taji_robinhood::venue().wire()).expect("an id");
    pass.delete(&id).expect("unlinked");
    hub.relink_venue(taji_robinhood::venue(), Some(&pass));
    assert!(agentic_login(&hub).is_none(), "the record is forgotten");
    let again = crate::creds::admit_oauth(
        hub.egress(),
        taji_robinhood::venue().wire(),
        taji_robinhood::venue().wire(),
        &agentic_sign_in(),
        &["127.0.0.1".to_string()],
    );
    assert_ne!(again.id(), &seated, "nothing held the unlinked login");
}

/// An unlink forgets a bound TradeStation row's record with the venue's, so
/// the row keeps no unlinked login in the table.
#[test]
fn an_unlink_forgets_a_tradestation_rows_record() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let venue = taji_tradestation::venue();
    let sign_in = taji_secrets::oauth::OAuthRecord {
        client_secret: "secret-1".to_string(),
        ..agentic_sign_in()
    };
    let id = taji_secrets::ProviderId::new(venue.wire()).expect("an id");
    assert!(taji_secrets::oauth::store(Some(&pass), &id, &sign_in));
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        true,
        "TS1",
        "margin",
        "",
    )
    .expect("the row");
    let bound = hub
        .admit_oauth(venue, Some(Env::Live), &row.id, dir.path(), Some(&pass))
        .expect("the row's login");
    let first = bound.id().clone();
    drop(bound);
    pass.delete(&id).expect("unlinked");
    crate::accounts::forget_unlinked(hub.egress(), dir.path(), venue, &[venue.wire()]);
    let again = crate::creds::admit_oauth(
        hub.egress(),
        venue.wire(),
        venue.wire(),
        &sign_in,
        &["127.0.0.1".to_string()],
    );
    assert_ne!(again.id(), &first, "the row's record held nothing");
}

/// A link's check holds a login of its own in the table while it runs: the
/// rate row stays the seated login's, during the check and after it fails.
#[test]
fn a_failed_agentic_link_leaves_the_seated_login_listed() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = agentic_hub(&rt, dir.path(), &pass, Arc::default());
    let agentic_rows = || {
        (crate::arms::rate_limits(Some(&hub)).into_iter())
            .filter(|row| row.provider == taji_robinhood::provider())
            .map(|row| row.login)
            .collect::<Vec<_>>()
    };
    assert_eq!(agentic_rows(), ["nt-1"]);
    let checking = taji_secrets::oauth::OAuthRecord {
        client_id: "client-2".to_string(),
        refresh_token: "refresh-2".to_string(),
        ..agentic_sign_in()
    };
    let check = crate::creds::admit_oauth(
        hub.egress(),
        taji_robinhood::venue().wire(),
        crate::creds::CHECKING,
        &checking,
        &["127.0.0.1".to_string()],
    );
    let checked = Checked::new(hub.egress().clone(), taji_robinhood::venue().wire());
    let listing = taji_robinhood::mcp::McpSession::of(check);
    assert_eq!(agentic_rows(), ["nt-1"], "while the check runs");
    drop((listing, checked));
    assert_eq!(agentic_rows(), ["nt-1"], "after it failed");
}

/// Under test the agentic source's login reaches the loopback alone: its
/// refresh token toward the vendor's hosts is refused before it leaves. Each
/// goes through a proxy on the closed loopback port, so even a granted one
/// reaches nothing.
#[test]
fn every_test_agentic_source_is_granted_loopback_alone() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = agentic_hub(&rt, dir.path(), &pass, Arc::default());
    let login = agentic_login(&hub).expect("the seated login");
    let closed = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:9").expect("a proxy"))
        .build()
        .expect("a client");
    for host in taji_robinhood::mcp::HOSTS {
        let bearer = format!(
            "Bearer {}",
            login.secret(taji_robinhood::mcp::REFRESH_TOKEN)
        );
        let request = closed
            .post(format!("https://{host}/"))
            .header("Authorization", bearer);
        let sent = rt.block_on(login.send(request));
        assert!(
            matches!(sent, Err(taji_brokerage::egress::SendError::Refused(_))),
            "{host}: {sent:?}"
        );
    }
}

/// A poll the hub dropped ends the source's reads, though another holder
/// (an arm) keeps the login's session alive.
#[test]
fn a_dropped_poll_ends_agentic_reads() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let agentic = Arc::new(taji_robinhood::source::RobinhoodAgentic::default());
    let hub = agentic_hub(&rt, dir.path(), &pass, agentic.clone());
    let p = taji_robinhood::provider();
    let arm = taji_robinhood::mcp::McpSession::of(agentic_login(&hub).expect("the login"));
    let read = agentic.session(&hub.cx(p)).expect("seated");
    assert!(Arc::ptr_eq(&read, &arm));
    drop(read);
    hub.file(p, None);
    let after = agentic.session(&hub.cx(p));
    assert!(
        matches!(after, Err(VendorError::NoStoredCredentials)),
        "{:?}",
        after.map(drop)
    );
}

/// A Robinhood agentic row keeps its place among the rows' venues, booted or
/// unlocked, with or without TradeStation and Schwab rows, and a relink of its credential moves it behind them, its poll
/// seated each time.
#[test]
fn a_robinhood_agentic_row_keeps_its_place_and_a_relink_moves_it_last() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    for (ts, schwab) in (0..4).map(|n| (n & 1 == 1, n & 2 == 2)) {
        let dir = tempfile::tempdir().expect("a state dir");
        let pass = vault_at(dir.path());
        seal_agentic(&pass);
        seal_sign_in(&pass, taji_tradestation::venue());
        seal_sign_in(&pass, taji_schwab::venue());
        let mut rows = vec![(Brokerage::of(taji_robinhood::venue()), true, "RA1")];
        if ts {
            rows.push((Brokerage::of(taji_tradestation::venue()), false, "SIM1"));
        }
        if schwab {
            rows.push((Brokerage::of(taji_schwab::venue()), true, "SC1"));
        }
        let rows: Vec<Account> = (rows.into_iter())
            .map(|(brokerage, live, id)| {
                crate::accounts::mint(dir.path(), None, brokerage, live, id, "", "row")
                    .expect("the row")
            })
            .collect();
        let with = |p: ProviderId, on: bool| on.then_some(p);
        let placed: Vec<ProviderId> = [
            with(taji_tradestation::provider(), ts),
            Some(taji_robinhood::provider()),
            with(taji_schwab::provider(), schwab),
            Some(cboe_daily::provider()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let relinked: Vec<ProviderId> = [
            with(taji_tradestation::provider(), ts),
            with(taji_schwab::provider(), schwab),
            Some(taji_robinhood::provider()),
            Some(cboe_daily::provider()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let case = format!("ts {ts} schwab {schwab}");
        let unlocked = booted(&rt, dir.path(), None, &[]);
        unlocked.unlocked(Some(&pass));
        for hub in [booted(&rt, dir.path(), Some(&pass), &rows), unlocked] {
            assert_eq!(hub.linked(), placed, "{case}");
            assert_eq!(hub.seated(), placed, "{case}");
            assert!(
                hub.seated_stream(taji_robinhood::provider()).is_some(),
                "{case}"
            );
            hub.relink_venue(taji_robinhood::venue(), Some(&pass));
            assert_eq!(hub.linked(), relinked, "{case}");
            assert!(
                hub.seated_stream(taji_robinhood::provider()).is_some(),
                "{case}"
            );
        }
    }
}
/// A Robinhood agentic poll that publishes no window and whose every fetch
/// refuses: a tick open on it asks nothing.
fn closed_agentic_poll() -> Arc<taji_robinhood::mcp::poll::RhPoller> {
    use taji_robinhood::mcp::poll::{Fetched, RhPoller};
    fn refused<T: Send + 'static>() -> Fetched<T> {
        Box::pin(async { Err(BrokerageError::NotFound("none".into())) })
    }
    RhPoller::new(
        Arc::new(|_, _, _, _| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_, _, _| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_| refused()),
        Arc::new(|_| refused()),
        Arc::new(|| None),
        Arc::new(|| false),
        Arc::new(|| false),
    )
}

/// Robinhood agentic's quote legs, product reads, quote and forming day on
/// `hub` each refuse unlinked; the empty legs first, which ask the vendor
/// nothing even where the refusal is lost.
fn agentic_reads_refuse(rt: &tokio::runtime::Runtime, hub: &Hub) {
    let p = taji_robinhood::provider();
    let (source, cx) = (hub.plugin(p).expect("registered").clone(), hub.cx(p));
    let unlinked = |what: &str, got: Result<(), VendorError>| {
        assert!(
            matches!(got, Err(VendorError::NoStoredCredentials)),
            "{what}: {got:?}"
        );
    };
    unlinked(
        "legs",
        rt.block_on(source.quote_legs(&cx, &mut [])).map(drop),
    );
    let unit = |product, class, asked: &str| Unit {
        product,
        class,
        asked: Some(asked.parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::from([("search".to_string(), "AAPL".to_string())]),
        refresh: false,
    };
    let book = unit(DataProduct::Depth, InstrumentClass::Equity, "equity:AAPL");
    unlinked("book", rt.block_on(source.read(&cx, &book)).map(drop));
    for ask in [
        unit(DataProduct::Chains, InstrumentClass::Option, "equity:AAPL"),
        unit(
            DataProduct::Screener,
            InstrumentClass::Equity,
            "equity:AAPL",
        ),
        unit(DataProduct::Search, InstrumentClass::Equity, "equity:AAPL"),
        unit(
            DataProduct::Fundamentals,
            InstrumentClass::Equity,
            "equity:AAPL",
        ),
        unit(
            DataProduct::Instrument,
            InstrumentClass::Equity,
            "equity:AAPL",
        ),
    ] {
        let raw = rt.block_on(plugin::Source::raw_read(&*source, &cx, &ask));
        let raw = raw.expect("a raw product").map(drop);
        unlinked(&format!("{:?} {:?}", ask.class, ask.product), raw);
    }
    let aapl: Subject = "equity:AAPL".parse().expect("an item");
    let quote = rt.block_on(source.quote(&cx, &aapl, &BTreeMap::new(), 0));
    unlinked("quote", quote.map(drop));
    let day = rt.block_on(source.forming_day(&cx, &aapl, 0));
    unlinked("forming day", day.map(drop));
}

/// The vault locks in place: Robinhood agentic's reads each read the record
/// anew, so they refuse, as before (`Hub::robinhood` read the record
/// per ask); a tick open and `shut` on its seated poll go on.
#[test]
fn a_vault_locked_in_place_refuses_robinhood_agentics_reads() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_agentic(&pass);
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_robinhood::venue()),
        true,
        "RA1",
        "",
        "ra",
    )
    .expect("the row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let agentic = Arc::new(taji_robinhood::source::RobinhoodAgentic::polling(
        closed_agentic_poll(),
    ));
    let seats = (robinhood_agentic_over(agentic), Vendors::builtin().seat().1);
    let hub = booted_over(
        &rt,
        dir.path(),
        Some(&pass),
        std::slice::from_ref(&row),
        seats,
    );
    let p = taji_robinhood::provider();
    assert!(hub.seated_stream(p).is_some(), "seated");

    pass.lock();
    agentic_reads_refuse(&rt, &hub);
    let (source, cx) = (hub.plugin(p).expect("registered").clone(), hub.cx(p));
    assert_eq!(
        source.shut(&cx, &schwab_tick_ask()).as_deref(),
        Some("robinhood-agentic: equity quotes publish Sun 20:00 to Fri 20:00 ET")
    );
    let opened = {
        let _inside = rt.enter();
        source.open_ticks(&cx, &schwab_tick_ask(), crate::hub::tick_channel(4).0)
    };
    assert!(opened.is_ok(), "the poll opens: {opened:?}");
}

/// A Robinhood agentic credential the vault reads, its source unseated (no
/// row links the venue): every read refuses unlinked and builds no session,
/// a tick open refuses too, and nothing says it is shut.
#[test]
fn an_unseated_robinhood_agentic_refuses_every_read() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_agentic(&pass);
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = booted(&rt, dir.path(), Some(&pass), &[]);
    let p = taji_robinhood::provider();
    assert!(hub.seated_stream(p).is_none(), "unseated");
    let _row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_robinhood::venue()),
        true,
        "RA1",
        "",
        "ra",
    )
    .expect("the row");
    agentic_reads_refuse(&rt, &hub);
    let (source, cx) = (hub.plugin(p).expect("registered").clone(), hub.cx(p));
    let opened = {
        let _inside = rt.enter();
        source.open_ticks(&cx, &schwab_tick_ask(), crate::hub::tick_channel(4).0)
    };
    assert!(
        matches!(opened, Err(VendorError::NoStoredCredentials)),
        "tick open: {opened:?}"
    );
    assert_eq!(source.shut(&cx, &schwab_tick_ask()), None);
}

/// A Robinhood agentic row whose seat failed on a locked boot is seated by
/// the unlock that opens the vault, as `seat_venues` seated it
/// there.
#[test]
fn an_unlock_seats_a_robinhood_agentic_row_its_locked_boot_could_not() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_agentic(&pass);
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_robinhood::venue()),
        true,
        "RA1",
        "",
        "ra",
    )
    .expect("the row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = booted(&rt, dir.path(), None, std::slice::from_ref(&row));
    hub.unlocked(None);
    let p = taji_robinhood::provider();
    assert!(hub.seated_stream(p).is_none(), "no vault, no seat");
    assert_eq!(
        hub.linked(),
        [p, cboe_daily::provider()],
        "its row keeps it wanted"
    );
    hub.unlocked(Some(&pass));
    assert!(hub.seated_stream(p).is_some(), "the open vault seats it");
}

/// `venue`'s OAuth sign-in sealed in `pass`, refreshable and never used.
fn seal_sign_in(pass: &UnlockedVault, venue: Venue) {
    let record = taji_secrets::oauth::OAuthRecord {
        env: "paper".to_string(),
        client_id: format!("{}-id", venue.wire()),
        client_secret: "not-a-secret".to_string(),
        refresh_token: "not-a-token".to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: String::new(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    };
    let id = taji_secrets::ProviderId::new(venue.wire()).expect("an id");
    assert!(taji_secrets::oauth::store(Some(pass), &id, &record));
}

/// A venue whose seat failed on an unlock with no vault is seated by the
/// unlock that opens one, as boot over the open vault seats it: its row put
/// it in `wanted`, but nothing was filed.
#[test]
fn an_unlock_seats_a_venue_an_earlier_unlock_could_not() {
    crate::hub::plugin::seeded();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let mut unseated = Vec::new();
    for (venue, brokerage) in [
        (
            taji_tradestation::venue(),
            Brokerage::of(taji_tradestation::venue()),
        ),
        (taji_alpaca::venue(), Brokerage::of(taji_alpaca::venue())),
    ] {
        let dir = tempfile::tempdir().expect("a state dir");
        let pass = vault_at(dir.path());
        match venue {
            p if p == taji_alpaca::venue() => assert!(taji_secrets::pair::store(
                Some(&pass),
                venue.wire(),
                "PKPAPR00000001",
                "not-a-secret",
            )),
            _ => seal_sign_in(&pass, venue),
        }
        crate::accounts::mint(dir.path(), None, brokerage, false, "P1", "", "row")
            .expect("the row");
        let p = crate::venues::provider(venue).expect("a provider");
        let hub = booted(&rt, dir.path(), None, &[]);
        hub.unlocked(None);
        assert!(
            hub.seated_stream(p).is_none(),
            "{venue:?}: no vault, no seat"
        );
        hub.unlocked(Some(&pass));
        if hub.seated_stream(p).is_none() {
            unseated.push(venue);
        }
    }
    assert_eq!(unseated, [], "the open vault seats each");
}

/// As today's Taji: a row's venue stays linked when its seat
/// fails, an Alpaca row whose key a relink found gone and an IBKR row with
/// no Gateway record alike, and a read it ranks first refuses it unlinked.
#[test]
fn a_venue_row_whose_seat_fails_stays_linked_and_refuses_unlinked() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let unlinked = |hub: &Hub, p: ProviderId| {
        assert_eq!(hub.linked(), [p, cboe_daily::provider()]);
        assert!(hub.seated_stream(p).is_none(), "{p:?} seated");
        let read = quote_read(hub, "AAPL");
        assert!(
            matches!(&read, Err(ReadError::NotLinked { provider, .. }) if *provider == p),
            "{read:?}"
        );
    };

    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let record = taji_alpaca::venue().wire();
    assert!(taji_secrets::pair::store(
        Some(&pass),
        record,
        "PKPAPR00000001",
        "not-a-secret"
    ));
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the row");
    let hub = booted(&rt, dir.path(), Some(&pass), &[row]);
    assert!(hub.seated_stream(taji_alpaca::provider()).is_some());
    (pass.delete(&taji_secrets::ProviderId::new(record).expect("an id"))).expect("the key gone");
    hub.relink_venue(taji_alpaca::venue(), Some(&pass));
    unlinked(&hub, taji_alpaca::provider());

    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_ibkr::venue()),
        false,
        "DU1",
        "",
        "ibkr",
    )
    .expect("the row");
    unlinked(
        &booted(&rt, dir.path(), Some(&pass), &[row]),
        taji_ibkr::provider(),
    );
}

/// Alpaca, TradeStation, IBKR and Schwab rows, none signed in, minted out of
/// order, booted on an open vault.
fn four_venues(rt: &tokio::runtime::Runtime, dir: &Path) -> Arc<Hub> {
    let pass = vault_at(dir);
    let rows = [
        (Brokerage::of(taji_schwab::venue()), true),
        (Brokerage::of(taji_ibkr::venue()), false),
        (Brokerage::of(taji_tradestation::venue()), false),
        (Brokerage::of(taji_alpaca::venue()), false),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (brokerage, live))| {
        crate::accounts::mint(dir, None, brokerage, live, &format!("R{n}"), "", "row")
            .expect("the row")
    })
    .collect::<Vec<_>>();
    booted(rt, dir, Some(&pass), &rows)
}

/// As today's Taji (`wanted` and `venues`): the rows' venues
/// link in the venues' own order, whichever row was minted first.
#[test]
fn four_venue_rows_link_in_the_venues_order() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    assert_eq!(
        four_venues(&rt, dir.path()).linked(),
        [
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
            cboe_daily::provider()
        ]
    );
}

/// A row minted after boot links where the same row present at boot does:
/// cboe-daily, seated by every boot, keeps its place in the keyless tail, so
/// a refusal names the providers in one order across a restart.
#[test]
fn a_row_minted_after_boot_links_as_one_present_at_boot() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        taji_alpaca::venue().wire(),
        "PKPAPR00000001",
        "not-a-secret",
    ));
    let later = booted(&rt, dir.path(), Some(&pass), &[]);
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the row");
    later.unlocked(Some(&pass));
    let present = booted(&rt, dir.path(), Some(&pass), &[row]);
    assert_eq!(later.linked(), present.linked());
}

/// A search names the linked providers that chart its class in the linked
/// order.
#[test]
fn a_searchs_served_by_follows_the_linked_order() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = four_venues(&rt, dir.path());
    let exact = Get {
        class: Some(InstrumentClass::Equity),
        words: [
            ("search".to_string(), "AAPL".to_string()),
            ("exact".to_string(), "1".to_string()),
        ]
        .into(),
        ..Get::new(
            DataProduct::Search,
            Vec::new(),
            taji_types::clock::now().as_second(),
        )
    };
    let body =
        sole_body(rt.block_on(hub.fetch_cut(&exact, &Policy::default()))).expect("the exact read");
    assert_eq!(
        body["served_by"],
        json!(["alpaca", "tradestation", "ibkr", "schwab"]),
        "{body}"
    );
}

/// A read no linked provider serves names each skipped in the linked order.
#[test]
fn a_not_served_refusal_skips_in_the_linked_order() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = four_venues(&rt, dir.path());
    let g = Get::new(
        DataProduct::Economic,
        vec!["equity:AAPL".parse().expect("an item")],
        taji_types::clock::now().as_second(),
    );
    let refused = hub.source(
        &g,
        products::Span::History,
        InstrumentClass::Equity,
        &Policy::default(),
    );
    let Err(ReadError::NotServed { skipped, .. }) = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        skipped.iter().map(|s| s.provider).collect::<Vec<_>>(),
        [
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
            cboe_daily::provider()
        ]
    );
}

/// As today's Taji (`wanted`, `venues` and `relink_venue`): a
/// signed-in Schwab row links after the other rows' venues in the venues'
/// order, beside any of Alpaca, TradeStation and Robinhood agentic rows or
/// none, booted on the open vault, relinked, or unlocked after a locked
/// boot, its one stream seated once.
#[test]
fn a_schwab_row_keeps_its_place_in_the_linked_order() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let others = [
        (taji_alpaca::venue(), Brokerage::of(taji_alpaca::venue())),
        (
            taji_tradestation::venue(),
            Brokerage::of(taji_tradestation::venue()),
        ),
        (
            taji_robinhood::venue(),
            Brokerage::of(taji_robinhood::venue()),
        ),
    ];
    for mask in 0..1_usize << others.len() {
        let beside: Vec<(Venue, Brokerage)> = (others.iter().enumerate())
            .filter(|(n, _)| mask & 1 << n != 0)
            .map(|(_, other)| *other)
            .collect();
        let dir = tempfile::tempdir().expect("a state dir");
        let pass = vault_at(dir.path());
        seal_sign_in(&pass, taji_schwab::venue());
        let mut rows = vec![
            crate::accounts::mint(
                dir.path(),
                None,
                Brokerage::of(taji_schwab::venue()),
                true,
                "SC1",
                "",
                "schwab",
            )
            .expect("the row"),
        ];
        for (n, (venue, brokerage)) in beside.iter().enumerate() {
            match venue {
                p if *p == taji_alpaca::venue() => assert!(taji_secrets::pair::store(
                    Some(&pass),
                    venue.wire(),
                    "PKPAPR00000001",
                    "not-a-secret",
                )),
                p if *p == taji_tradestation::venue() => seal_sign_in(&pass, *venue),
                _ => {}
            }
            let live = *venue == taji_robinhood::venue();
            let row = crate::accounts::mint(
                dir.path(),
                None,
                *brokerage,
                live,
                &format!("R{n}"),
                "",
                "r",
            );
            rows.push(row.expect("the row"));
        }
        let mut today: Vec<ProviderId> = (beside.iter())
            .filter_map(|(venue, _)| crate::venues::provider(*venue))
            .collect();
        today.push(taji_schwab::provider());
        today.push(cboe_daily::provider());
        let held = |hub: &Hub, when: &str| {
            assert_eq!(hub.linked(), today, "{when} beside {beside:?}");
            assert_eq!(hub.seated(), today, "{when} beside {beside:?}");
            let streams = (lock(&hub.clients).iter())
                .filter(|(p, _)| *p == taji_schwab::provider())
                .count();
            assert_eq!(streams, 1, "{when} beside {beside:?}");
        };

        let hub = booted(&rt, dir.path(), Some(&pass), &rows);
        held(&hub, "booted");
        hub.relink_venue(taji_schwab::venue(), Some(&pass));
        held(&hub, "relinked");

        let locked = booted(&rt, dir.path(), None, &[]);
        assert_eq!(locked.linked(), [cboe_daily::provider()]);
        locked.unlocked(Some(&pass));
        held(&locked, "unlocked");
    }
}

/// A Schwab sign-in no row links seats nothing, booted, unlocked or
/// relinked: no stream, and not linked.
#[test]
fn a_schwab_sign_in_no_row_links_seats_nothing() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_sign_in(&pass, taji_schwab::venue());
    let unseated = |hub: &Hub, when: &str| {
        assert!(!hub.seated().contains(&taji_schwab::provider()), "{when}");
        assert!(
            hub.seated_stream(taji_schwab::provider()).is_none(),
            "{when}"
        );
    };
    let hub = booted(&rt, dir.path(), Some(&pass), &[]);
    unseated(&hub, "booted");
    hub.unlocked(Some(&pass));
    unseated(&hub, "unlocked");
    hub.relink_venue(taji_schwab::venue(), Some(&pass));
    unseated(&hub, "relinked");
    let locked = booted(&rt, dir.path(), None, &[]);
    locked.unlocked(Some(&pass));
    unseated(&locked, "unlocked after a locked boot");
}

/// Schwab and TradeStation share a quote's rank now on equal plans, so the
/// linked order breaks the tie: the rows' venues' order booted, and a
/// relinked venue's place last. Live, TradeStation's stream tie leads.
#[test]
fn schwab_and_tradestation_tie_on_a_quote_now_in_the_linked_order() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_sign_in(&pass, taji_schwab::venue());
    seal_sign_in(&pass, taji_tradestation::venue());
    let rows = [
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_schwab::venue()),
            true,
            "SC1",
            "",
            "schwab",
        ),
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_tradestation::venue()),
            false,
            "SIM1",
            "",
            "ts",
        ),
    ]
    .map(|row| row.expect("the row"));
    let hub = booted(&rt, dir.path(), Some(&pass), &rows);
    let now = taji_types::clock::now().as_second();
    let order = |hub: &Hub, span| {
        for p in [taji_tradestation::provider(), taji_schwab::provider()] {
            hub.seat_grants(
                p,
                BTreeMap::from([(
                    InstrumentClass::Equity,
                    Some(grants::ClassGrant {
                        access: Some(Access::Realtime),
                        ..grants::ClassGrant::default()
                    }),
                )]),
            );
        }
        let g = Get::new(DataProduct::Quotes, vec![item("AAPL")], now);
        let mut order =
            (hub.source(&g, span, InstrumentClass::Equity, &Policy::default())).expect("served");
        order.retain(|p| [taji_tradestation::provider(), taji_schwab::provider()].contains(p));
        order
    };
    for span in [products::Span::Now, products::Span::Live] {
        assert_eq!(
            order(&hub, span),
            [taji_tradestation::provider(), taji_schwab::provider()],
            "booted {span:?}"
        );
    }
    hub.relink_venue(taji_tradestation::venue(), Some(&pass));
    assert_eq!(
        order(&hub, products::Span::Now),
        [taji_schwab::provider(), taji_tradestation::provider()],
        "relinked Now"
    );
    assert_eq!(
        order(&hub, products::Span::Live),
        [taji_tradestation::provider(), taji_schwab::provider()],
        "relinked Live"
    );
    hub.relink_venue(taji_schwab::venue(), Some(&pass));
    for span in [products::Span::Now, products::Span::Live] {
        assert_eq!(
            order(&hub, span),
            [taji_tradestation::provider(), taji_schwab::provider()],
            "relinked {span:?}"
        );
    }
}

/// The vault locks in place: TradeStation's product reads and tick opens each
/// read the sign-in anew, so they refuse and the vendor hears nothing, as at
/// the lane's base; its bars read on through the client seated.
#[test]
fn a_vault_locked_in_place_refuses_tradestations_product_reads() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass) = locked_hub(
        &rt,
        dir.path(),
        vec![Arc::new(taji_tradestation::source::TradeStation::at(
            &server.uri(),
        ))],
    );
    seal_sign_in(&pass, taji_tradestation::venue());
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM1",
        "",
        "ts",
    )
    .expect("the row");
    hub.unlocked(Some(&pass));
    let ts = taji_tradestation::provider();
    assert!(hub.seated_stream(ts).is_some(), "seated");
    assert!(hub.bars_client(ts).is_ok(), "bars read");

    pass.lock();
    let source = hub.plugin(ts).expect("registered").clone();
    let cx = hub.cx(ts);
    let unit = |product, class, asked: &str| Unit {
        product,
        class,
        asked: Some(asked.parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    };
    for ask in [
        unit(
            DataProduct::Instrument,
            InstrumentClass::Equity,
            "equity:AAPL",
        ),
        unit(DataProduct::Chains, InstrumentClass::Option, "equity:AAPL"),
    ] {
        let raw = rt.block_on(plugin::Source::raw_read(&*source, &cx, &ask));
        assert!(
            matches!(raw, Some(Err(VendorError::NoStoredCredentials))),
            "{:?}: {raw:?}",
            ask.product
        );
    }
    let aapl: Subject = "equity:AAPL".parse().expect("an item");
    let quote = rt.block_on(plugin::Source::quote(
        &*source,
        &cx,
        &aapl,
        &BTreeMap::new(),
        0,
    ));
    assert!(
        matches!(quote, Err(VendorError::NoStoredCredentials)),
        "{quote:?}"
    );
    let ask = stream::TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Quotes,
        asked: item("AAPL"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::Regular,
    };
    let opened = {
        let _inside = rt.enter();
        source.open_ticks(&cx, &ask, crate::hub::tick_channel(4).0)
    };
    assert!(
        matches!(opened, Err(VendorError::NoStoredCredentials)),
        "{opened:?}"
    );
    let heard = rt.block_on(server.received_requests()).expect("recorded");
    assert!(heard.is_empty(), "the vendor heard {}", heard.len());
    assert!(hub.bars_client(ts).is_ok(), "bars read on");
}

/// A Schwab seated off `server` over a sealed sign-in and a live row, the
/// hub booted locked and unlocked; the row.
fn schwab_seated_at(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    server: &wiremock::MockServer,
) -> (Arc<Hub>, Arc<UnlockedVault>, Account) {
    let schwab = Arc::new(taji_schwab::source::Schwab::at(&server.uri()));
    let (hub, pass) = locked_hub(rt, dir, vec![schwab]);
    seal_sign_in(&pass, taji_schwab::venue());
    let row = crate::accounts::mint(
        dir,
        None,
        Brokerage::of(taji_schwab::venue()),
        true,
        "SC1",
        "",
        "schwab",
    )
    .expect("the row");
    hub.unlocked(Some(&pass));
    (hub, pass, row)
}

/// Every Schwab read refused unlinked, off a fresh ask each: raw products,
/// a quote, an option's legs, the forming day and a tick open.
fn schwab_reads_refuse(rt: &tokio::runtime::Runtime, hub: &Hub) {
    let p = taji_schwab::provider();
    let (source, cx) = (hub.plugin(p).expect("registered").clone(), hub.cx(p));
    let unit = |product, class, asked: &str| Unit {
        product,
        class,
        asked: Some(asked.parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::from([("search".to_string(), "AAPL".to_string())]),
        refresh: false,
    };
    let unlinked = |what: &str, got: Result<(), VendorError>| {
        assert!(
            matches!(got, Err(VendorError::NoStoredCredentials)),
            "{what}: {got:?}"
        );
    };
    for ask in [
        unit(DataProduct::Chains, InstrumentClass::Option, "equity:AAPL"),
        unit(
            DataProduct::Instrument,
            InstrumentClass::Future,
            "future:ESZ26",
        ),
        unit(
            DataProduct::Screener,
            InstrumentClass::Equity,
            "equity:AAPL",
        ),
        unit(DataProduct::Search, InstrumentClass::Equity, "equity:AAPL"),
        unit(
            DataProduct::Instrument,
            InstrumentClass::Equity,
            "equity:AAPL",
        ),
    ] {
        let raw = rt.block_on(plugin::Source::raw_read(&*source, &cx, &ask));
        let raw = raw.expect("a raw product").map(drop);
        unlinked(&format!("{:?} {:?}", ask.class, ask.product), raw);
    }
    let aapl: Subject = "equity:AAPL".parse().expect("an item");
    let quote = rt.block_on(source.quote(&cx, &aapl, &BTreeMap::new(), 0));
    unlinked("quote", quote.map(drop));
    let listed = taji_brokerage::chain::ChainRow::listing("AAPL", "AAPL261218C00200000");
    let mut legs = [listed.expect("an option")];
    unlinked(
        "legs",
        rt.block_on(source.quote_legs(&cx, &mut legs)).map(drop),
    );
    let day = rt.block_on(source.forming_day(&cx, &aapl, 0));
    unlinked("forming day", day.map(drop));
    let opened = {
        let _inside = rt.enter();
        source.open_ticks(&cx, &schwab_tick_ask(), crate::hub::tick_channel(4).0)
    };
    unlinked("tick open", opened.map(drop));
}

/// A live AAPL quotes ask.
fn schwab_tick_ask() -> stream::TickAsk {
    stream::TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Quotes,
        asked: item("AAPL"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::Regular,
    }
}

/// The requests `server` heard bar the streamer's own login (its token and
/// `userPreference`).
fn heard_reads(rt: &tokio::runtime::Runtime, server: &wiremock::MockServer) -> Vec<String> {
    let heard = rt.block_on(server.received_requests()).expect("recorded");
    (heard.iter())
        .map(|r| r.url.path().to_string())
        .filter(|path| path != taji_schwab::auth::TOKEN_PATH && path != "/trader/v1/userPreference")
        .collect()
}

/// The vault locks in place: Schwab's product reads, quotes, quote legs,
/// forming day, account reads and a new tick open each read the sign-in anew,
/// so they refuse and the vendor hears nothing, as before
/// (`Hub::schwab` and `Hub::schwab_stream` read the record per ask); its
/// seated streamer, its bars client and a tick stream opened before go on.
#[test]
fn a_vault_locked_in_place_refuses_schwabs_reads() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(async {
        let server = wiremock::MockServer::start().await;
        // The streamer logs in and waits there, so the open stream stays open.
        Mock::given(method("POST"))
            .and(path(taji_schwab::auth::TOKEN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access", "expires_in": 1800,
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/userPreference"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        server
    });
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, _row) = schwab_seated_at(&rt, dir.path(), &server);
    let p = taji_schwab::provider();
    let seated = hub.seated_stream(p).expect("seated");
    assert!(hub.bars_client(p).is_ok(), "bars read");
    let (ticks, mut heard) = crate::hub::tick_channel(4);
    let open = {
        let _inside = rt.enter();
        let source = hub.plugin(p).expect("registered").clone();
        source.open_ticks(&hub.cx(p), &schwab_tick_ask(), ticks)
    }
    .expect("opened");

    pass.lock();
    schwab_reads_refuse(&rt, &hub);
    assert_eq!(heard_reads(&rt, &server), Vec::<String>::new());
    let still = hub.seated_stream(p).expect("still seated");
    assert!(Arc::ptr_eq(&seated, &still), "the one streamer");
    assert!(hub.bars_client(p).is_ok(), "bars read on");
    assert!(!open.is_finished(), "the open stream goes on");
    assert!(
        matches!(heard.try_recv(), Err(broadcast::error::TryRecvError::Empty)),
        "nothing lapsed"
    );
}

/// A Schwab sign-in the vault reads, its source unseated (no row links the
/// venue): every read refuses unlinked and asks the vendor nothing, no client
/// taken for it.
#[test]
fn an_unseated_schwab_refuses_every_read_and_builds_nothing() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_sign_in(&pass, taji_schwab::venue());
    let mut sources = Vendors::builtin().seat().0;
    sources.retain(|source| source.facts().id != taji_schwab::source::FACTS.id);
    sources.push(Arc::new(taji_schwab::source::Schwab::at(&server.uri())));
    let hub = booted_over(&rt, dir.path(), Some(&pass), &[], (sources, Vec::new()));
    assert!(
        hub.seated_stream(taji_schwab::provider()).is_none(),
        "unseated"
    );
    let _row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_schwab::venue()),
        true,
        "SC1",
        "",
        "schwab",
    )
    .expect("the row");
    schwab_reads_refuse(&rt, &hub);
    assert_eq!(heard_reads(&rt, &server), Vec::<String>::new());
    let heard = rt.block_on(server.received_requests()).expect("recorded");
    assert!(heard.is_empty(), "the vendor heard {}", heard.len());
}

/// A Schwab row whose seat failed on a locked boot is seated by the unlock
/// that opens the vault, as today's Taji seats it there.
#[test]
fn an_unlock_seats_a_schwab_row_its_locked_boot_could_not() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_sign_in(&pass, taji_schwab::venue());
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_schwab::venue()),
        true,
        "SC1",
        "",
        "schwab",
    )
    .expect("the row");
    let hub = booted(&rt, dir.path(), None, std::slice::from_ref(&row));
    hub.unlocked(None);
    let p = taji_schwab::provider();
    assert!(hub.seated_stream(p).is_none(), "no vault, no seat");
    assert_eq!(
        hub.linked(),
        [p, cboe_daily::provider()],
        "its row keeps it wanted"
    );
    hub.unlocked(Some(&pass));
    assert!(hub.seated_stream(p).is_some(), "the open vault seats it");
}

/// Yahoo links last, after a key linked after it: the linked order breaks
/// every ranked read's ties and orders a search's `served_by`.
#[test]
fn yahoo_stays_last_in_the_linked_order() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (base, _seen) = fake_vendor(20, massive_vendor);
    let yahoo: Arc<dyn plugin::Source> = Arc::new(taji_yahoo::source::Yahoo::over(unasked_yahoo()));
    let (hub, pass, _) =
        locked_hub_with_a_massive_key_beside(&rt, dir.path(), (base, None), vec![yahoo]);
    hub.seat_asked();
    hub.unlocked(Some(&pass));
    assert_eq!(
        hub.linked(),
        [taji_massive::provider(), taji_yahoo::provider()]
    );

    let id = taji_secrets::ProviderId::new("fred").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"fred-FAKE-0000"))
        .expect("the key sealed");
    hub.unlocked(Some(&pass));
    assert_eq!(
        hub.linked(),
        [
            taji_massive::provider(),
            taji_fred::provider(),
            taji_yahoo::provider()
        ]
    );
}

/// `hub` over `state_dir`, its sources `sources` where given. A test's own.
pub(crate) fn kept_at(
    hub: Arc<Hub>,
    state_dir: &Path,
    sources: Option<Vec<Arc<dyn plugin::Source>>>,
) -> Arc<Hub> {
    let hub = Arc::into_inner(hub).expect("the one hub");
    Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        state_dir: state_dir.to_path_buf(),
        sources: RwLock::new(sources.unwrap_or_else(|| hub.sources())),
        seating: Mutex::default(),
        ..hub
    })
}

/// A hub with no state dir, like any hub without the kernel's workers, seats
/// no Yahoo, so no test starts a worker or writes its cache; given a worker
/// (here a fake), it seats.
#[test]
fn a_hub_with_no_state_dir_seats_no_yahoo() {
    let dir = tempfile::tempdir().expect("a store");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::stored(
        Vec::new(),
        rt.handle().clone(),
        Store::new(dir.path().to_path_buf()),
    );
    hub.seat_asked();
    assert!(
        !hub.linked().contains(&taji_yahoo::provider()),
        "{:?}",
        hub.linked()
    );
    let hub = Arc::into_inner(kept_at(hub, dir.path(), None)).expect("the one hub");
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: Some(Arc::new(|_: &str, _| {
            Ok(taji_python::Worker::fake(|_, name, _| {
                Err(taji_python::CallError::Worker(format!("{name} was asked")))
            }))
        })),
        ..hub
    });
    hub.seat_asked();
    assert_eq!(hub.linked(), [taji_yahoo::provider()]);
}

/// A seated Yahoo holds back no row's venue: an unlock with no vault, nothing
/// but Yahoo linked, wants the venue a row on disk links, before Yahoo.
#[test]
fn a_seated_yahoo_holds_back_no_rows_venue() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let mut sources = yahoo_over(Vendors::builtin().seat().0, unasked_yahoo());
    sources.push(keyless_tail());
    let hub = kept_at(
        Hub::new(Vec::new(), rt.handle().clone()),
        dir.path(),
        Some(sources),
    );
    hub.seat_asked();
    assert_eq!(hub.linked(), [taji_yahoo::provider()]);
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM1",
        "",
        "ts",
    )
    .expect("the paper row");
    hub.unlocked(None);
    assert_eq!(
        hub.linked(),
        [
            taji_tradestation::provider(),
            cboe_daily::provider(),
            taji_yahoo::provider()
        ]
    );
}

/// A boot whose `wanted` holds only the keyless sources holds back no row's
/// venue: an unlock with no vault wants the venue a row minted since links,
/// cboe-daily alone or with Yahoo seated after boot.
#[test]
fn a_keyless_boot_holds_back_no_rows_venue() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    for yahoo in [false, true] {
        let dir = tempfile::tempdir().expect("a state dir");
        let hub = booted(&rt, dir.path(), None, &[]);
        if yahoo {
            hub.seat_asked();
        }
        let keyless = if yahoo {
            vec![cboe_daily::provider(), taji_yahoo::provider()]
        } else {
            vec![cboe_daily::provider()]
        };
        assert_eq!(hub.linked(), keyless);
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_tradestation::venue()),
            false,
            "SIM1",
            "",
            "ts",
        )
        .expect("the paper row");
        hub.unlocked(None);
        let linked: Vec<ProviderId> = std::iter::once(taji_tradestation::provider())
            .chain(keyless)
            .collect();
        assert_eq!(hub.linked(), linked, "yahoo seated: {yahoo}");
    }
}

/// A source under its own facts that seats on every ask and holds a session
/// while its flag is up.
struct Declared(&'static plugin::Facts, Arc<AtomicBool>);

impl Declared {
    fn of(facts: &'static plugin::Facts) -> (ProviderId, Arc<dyn plugin::Source>) {
        let p = ProviderId::register(facts.id).expect("a valid id");
        (p, Arc::new(Self(facts, Arc::default())))
    }
}

#[async_trait::async_trait]
impl plugin::Source for Declared {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    fn in_session(&self, _: &plugin::Cx) -> bool {
        self.1.load(Ordering::Relaxed)
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "{} reads nothing here",
            self.0.id
        )))
    }
}

/// An unlock with no vault wants the venue a row minted since links where
/// every wanted source is keyless, and not where a keyed one is wanted.
#[test]
fn an_unlock_with_no_vault_wants_the_rows_only_beside_keyless_sources() {
    static VENUE: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
        name: "Unlock venue",
        handle: "unlockvenue",
        records: &[(Env::Paper, "unlock-venue")],
        ..taji_plugin::vendor::VenueFacts::NONE
    };
    static KEYLESS: plugin::Facts = plugin::Facts {
        id: "unlock-keyless",
        ..plugin::Facts::NONE
    };
    static KEYED: plugin::Facts = plugin::Facts {
        id: "unlock-keyed",
        seat: plugin::Seat::Key { anew: false },
        ..plugin::Facts::NONE
    };
    let venue = Venue::register("unlock-venue").expect("a valid id");
    crate::venues::admit(&[("unlock-venue", &VENUE)]).expect("admitted");
    let row_provider = ProviderId::register("unlock-venue").expect("a valid id");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    for (facts, rows_join) in [(&KEYLESS, true), (&KEYED, false)] {
        let dir = tempfile::tempdir().expect("a state dir");
        let (p, source) = Declared::of(facts);
        let hub = booted_over(&rt, dir.path(), None, &[], (vec![source], Vec::new()));
        assert_eq!(hub.linked(), [p]);
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(venue),
            false,
            "ROW1",
            "",
            "row",
        )
        .expect("the row");
        hub.unlocked(None);
        let linked = if rows_join {
            vec![p, row_provider]
        } else {
            vec![p]
        };
        assert_eq!(hub.linked(), linked, "{}", facts.id);
    }
}

/// A source seated only when asked is left out of boot and an unlock, and
/// seated by [`Hub::seat_asked`], where it stays.
#[test]
fn a_source_seated_when_asked_is_left_out_of_boot_and_seated_on_the_ask() {
    static ASKED: plugin::Facts = plugin::Facts {
        id: "hub-asked",
        seat: plugin::Seat::Asked,
        ..plugin::Facts::NONE
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let (p, source) = Declared::of(&ASKED);
    let hub = booted_over(&rt, dir.path(), None, &[], (vec![source], Vec::new()));
    assert!(hub.linked().is_empty(), "{:?}", hub.linked());
    hub.unlocked(None);
    assert!(hub.linked().is_empty(), "{:?}", hub.linked());
    hub.seat_asked();
    assert_eq!(hub.linked(), [p]);
    hub.seat_asked();
    hub.unlocked(None);
    assert_eq!(hub.linked(), [p]);
}

/// A session source is never seated by boot or an unlock, and is linked
/// exactly while its arm holds a session.
#[test]
fn a_session_source_is_linked_only_while_its_arm_holds_a_session() {
    static SESSION: plugin::Facts = plugin::Facts {
        id: "hub-session",
        seat: plugin::Seat::Session,
        ..plugin::Facts::NONE
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    let p = ProviderId::register(SESSION.id).expect("a valid id");
    let held = Arc::new(AtomicBool::new(false));
    let source = Arc::new(Declared(&SESSION, held.clone()));
    let hub = booted_over(&rt, dir.path(), None, &[], (vec![source], Vec::new()));
    hub.unlocked(None);
    assert!(hub.linked().is_empty(), "{:?}", hub.linked());
    held.store(true, Ordering::Relaxed);
    assert_eq!(hub.linked(), [p]);
    held.store(false, Ordering::Relaxed);
    assert!(hub.linked().is_empty(), "{:?}", hub.linked());
}

/// The keyless tail stands in the build's listed order, after every keyed
/// source, whatever order the sources were seated in; a keyless source the
/// build does not name stands after that tail, by id.
#[test]
fn a_registered_keyless_source_stands_after_the_named_tail_by_id() {
    static TIES: Ties = Ties {
        seat: &["tail-keyed", "tail-first", "tail-second"],
        listed: &["tail-second", "tail-first", "tail-keyed"],
        ..Ties::NONE
    };
    static KEYED: plugin::Facts = plugin::Facts {
        id: "tail-keyed",
        seat: plugin::Seat::Key { anew: false },
        ..plugin::Facts::NONE
    };
    static FIRST: plugin::Facts = plugin::Facts {
        id: "tail-first",
        ..plugin::Facts::NONE
    };
    static SECOND: plugin::Facts = plugin::Facts {
        id: "tail-second",
        ..plugin::Facts::NONE
    };
    static ALPHA: plugin::Facts = plugin::Facts {
        id: "tail-alpha",
        ..plugin::Facts::NONE
    };
    static ZETA: plugin::Facts = plugin::Facts {
        id: "tail-zeta",
        ..plugin::Facts::NONE
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a store");
    let declared = [&ZETA, &FIRST, &ALPHA, &KEYED, &SECOND].map(Declared::of);
    let sources = declared.iter().map(|(_, s)| s.clone()).collect();
    let hub = Hub::sourced(
        Vec::new(),
        sources,
        rt.handle().clone(),
        Store::new(dir.path().to_path_buf()),
    );
    let hub = Arc::into_inner(hub).expect("the one hub");
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        ties: &TIES,
        ..hub
    });
    for (p, _) in &declared {
        hub.probe_source(*p);
    }
    let [zeta, first, alpha, keyed, second] = declared.map(|(p, _)| p);
    assert_eq!(hub.linked(), [keyed, second, first, alpha, zeta]);
}

/// A seated EDGAR holds back no row's venue: an unlock with no vault, nothing
/// but EDGAR linked, wants the venue a row on disk links, before EDGAR.
#[test]
fn a_seated_edgar_holds_back_no_rows_venue() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let edgar =
        taji_edgar::source::Edgar::over(Arc::new(edgar_fake(|name, _| Err(no_function(name)))));
    let (hub, _pass) = locked_hub(&rt, dir.path(), vec![Arc::new(edgar)]);
    hub.probe_source(taji_edgar::provider());
    assert_eq!(hub.linked(), [taji_edgar::provider()]);
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM1",
        "",
        "ts",
    )
    .expect("the paper row");
    hub.unlocked(None);
    assert_eq!(
        hub.linked(),
        [taji_tradestation::provider(), taji_edgar::provider()]
    );
}

/// A kernel with no Python home seats no EDGAR: a boot links none, and a read
/// pinned to it refuses in today's words.
#[test]
fn no_python_home_seats_no_edgar() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = booted(&rt, dir.path(), None, &[]);
    assert!(!hub.linked().contains(&taji_edgar::provider()));
    let mut g = reference_get(
        DataProduct::Fundamentals,
        InstrumentClass::Equity,
        &["AAPL"],
        &[("kind", "income")],
        None,
    );
    g.provider = Some(taji_edgar::provider());
    let refused = hub.got(&g, &Policy::default()).block();
    assert!(
        matches!(
            &refused,
            Err(ReadError::NotLinked { provider: p, reason })
                if *p == taji_edgar::provider() && reason == "edgar is not linked; run taji-link"
        ),
        "{refused:?}"
    );
}

/// Unlinking Massive drops it from the route at once: an unpinned read after
/// the unlink never asks it.
#[test]
fn an_unlinked_massive_is_never_asked_again() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let massive = Arc::new(FakeHistory::new());
    hub.seat(taji_massive::provider(), massive.clone());
    *lock(&hub.wanted) = vec![taji_massive::provider()];
    hub.seat_grants(
        taji_massive::provider(),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::History))]),
    );
    let read = |from| {
        sole_part(
            hub.fetch_cut(
                &bars_get(&[HistoryAsk {
                    adjustment: Adjustment::Split,
                    ..daily_ask(from, from + 2 * DAY)
                }]),
                &Policy::default(),
            )
            .block(),
        )
    };
    let part = read(D0).expect("massive serves while linked");
    assert_eq!(part.provider, Some(taji_massive::provider()), "{part:?}");
    assert_eq!(massive.asked().len(), 1);
    hub.unlink_data(taji_massive::provider());
    assert!(!hub.linked().contains(&taji_massive::provider()));
    let refused = read(D0 + 30 * DAY).expect_err("nothing linked serves");
    assert!(
        matches!(refused, ReadError::NotServed { .. }),
        "{refused:?}"
    );
    assert_eq!(massive.asked().len(), 1, "the unlinked provider was asked");
}

/// A hub booted on a locked vault holding a Massive key probes it once the
/// vault is unlocked, without a relaunch. Both sockets refuse the key: Basic,
/// history for two years, so a 2024 minute span skips Massive on the plan.
#[test]
fn a_massive_key_is_probed_on_unlock_as_basic() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (base, _seen) = fake_vendor(20, massive_vendor);
    let (refusing, _, _) = massive_socket(&rt, "auth_failed");
    let ws = Some((refusing.clone(), refusing));
    let (hub, pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (base, ws));
    hub.unlocked(Some(&pass));
    let equity = || {
        hub.grants()
            .access(taji_massive::provider(), InstrumentClass::Equity, None)
    };
    until("the probe seated a grant", || equity().is_some());
    assert_eq!(equity(), Some(Access::History));
    assert_eq!(
        Grants::load(dir.path()).depth(
            taji_massive::provider(),
            InstrumentClass::Equity,
            Interval::OneMinute,
            taji_types::clock::now().as_second()
        ),
        Some(Depth::Rolling(730))
    );
    let refused = massive_aapl_rows(&hub).expect_err("2024 is past Basic's two years");
    assert_eq!(
        reason(&refused),
        "massive: serves 1-minute bars for the last 730 days on your plan"
    );
}

/// A socket host that never answers takes nothing from what REST found: a
/// first probe reads the class history and serves its bars, and a re-probe
/// keeps the word the key held.
#[test]
fn a_silent_socket_host_never_takes_history_away() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let probed = |dir: &Path| {
        let (host, ended) = silent_host();
        let (base, seen) = fake_vendor(20, massive_vendor);
        let massive = taji_massive::source::Massive::at(base, Some((host.clone(), host)))
            .handshake(Duration::from_millis(100));
        let fred = Arc::new(taji_fred::source::Fred::default());
        let (hub, pass) = locked_hub(&rt, dir, vec![Arc::new(massive), fred]);
        let id = taji_secrets::ProviderId::new("massive").expect("an id");
        pass.store(&id, &SecretBytes::from_slice(MASSIVE_KEY.as_bytes()))
            .expect("the key sealed");
        hub.unlocked(Some(&pass));
        seen.recv_timeout(fake::HANG).expect("the REST probe");
        // The probe has given up once every cluster's socket it dialled is closed.
        let clusters = (taji_massive::CLASSES.into_iter())
            .filter_map(taji_massive::live::Cluster::of)
            .count();
        for _ in 0..clusters {
            ended
                .recv_timeout(fake::HANG)
                .expect("a probe socket given up");
        }
        hub
    };

    let first = tempfile::tempdir().expect("a state dir");
    let again = tempfile::tempdir().expect("a state dir");
    std::fs::create_dir_all(again.path().join("sources")).expect("sources");
    std::fs::write(
        again.path().join("sources").join("grants.json"),
        r#"{"massive":{"equity":{"access":"realtime"}}}"#,
    )
    .expect("written");
    let unknown = probed(first.path());
    let held = probed(again.path());
    assert_eq!(equity(&unknown), None, "unknown: no socket answered");
    let part = massive_aapl_rows(&unknown).expect("unknown history is served");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
    assert_eq!(equity(&held), Some(Access::Realtime));
}

/// A loopback host that takes every socket and never answers on it: the
/// receiver hears each one end, once its dialler gives it up.
fn silent_host() -> (String, std::sync::mpsc::Receiver<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let host = format!("ws://{}", listener.local_addr().expect("bound"));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let (Ok(mut socket), tx) = (socket, tx.clone()) else {
                return;
            };
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut socket, &mut std::io::sink());
                let _ = tx.send(());
            });
        }
    });
    (host, rx)
}

fn equity(hub: &Hub) -> Option<Access> {
    hub.grants()
        .access(taji_massive::provider(), InstrumentClass::Equity, None)
}

/// A Massive class grant of `access`, the delayed socket's taking no bars.
fn granted(access: Access) -> Option<grants::ClassGrant> {
    let products = match access {
        Access::Delayed { .. } => BTreeMap::from([(DataProduct::Bars, Access::History)]),
        _ => BTreeMap::new(),
    };
    Some(grants::ClassGrant {
        access: Some(access),
        depth: None,
        products,
    })
}

const DELAYED: Access = Access::Delayed { late_s: 900 };

/// A hub over a sealed Massive key whose REST probe never answers, linked
/// with `classes`: what it serves is the link's verdict alone.
fn massive_linked(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    classes: &[(InstrumentClass, Option<grants::ClassGrant>)],
) -> (Arc<Hub>, Arc<UnlockedVault>, std::net::TcpListener) {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", silent.local_addr().expect("bound"));
    let (hub, pass, _) = locked_hub_with_a_massive_key(rt, dir, (base, None));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        classes.iter().cloned().collect(),
    );
    (hub, pass, silent)
}

/// A delayed class is Massive's for a bounded tick read, and never an upstream
/// for a consumer or the window; a class read only as history streams nothing.
#[test]
fn a_delayed_massive_class_serves_ticks_and_refuses_a_bars_stream() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, _pass, _silent) = massive_linked(
        &rt,
        dir.path(),
        &[
            (InstrumentClass::Equity, granted(DELAYED)),
            (InstrumentClass::Crypto, granted(Access::History)),
        ],
    );
    let refused = attach(&hub, "AAPL", Policy::default()).err();
    assert!(
        refused
            .as_ref()
            .is_some_and(|e| reason(e).starts_with("no linked provider streams equity bars")),
        "{refused:?}"
    );
    let handle = rt.handle().clone();
    *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, _, tx| {
        Ok(handle
            .spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            })
            .abort_handle())
    }));
    let ticks = hub
        .stream(&quote_ask(InstrumentClass::Equity, "AAPL"), &lagged())
        .expect("served");
    assert_eq!(ticks.provider(), taji_massive::provider());
    assert!(matches!(
        hub.stream(&quote_ask(InstrumentClass::Crypto, "BTC/USD"), &lagged()),
        Err(ReadError::NotServed { skipped, .. })
            if skipped == [Skipped {
                provider: taji_massive::provider(),
                reason: "your plan does not stream crypto quotes".into(),
                continuous: false,
            }]
    ));
}

/// Two consumers of one real-time wire hold ONE Massive upstream.
#[test]
fn a_realtime_massive_class_opens_one_upstream_for_two_consumers() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, _pass, _silent) = massive_linked(
        &rt,
        dir.path(),
        &[(InstrumentClass::Equity, granted(Access::Realtime))],
    );
    let first = attach(&hub, "AAPL", Policy::default()).expect("streams");
    let second = attach(&hub, "AAPL", Policy::default()).expect("streams");
    assert_eq!(
        (first.provider(), second.provider()),
        (taji_massive::provider(), taji_massive::provider())
    );
    let rows = hub.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].provider, rows[0].consumers), ("massive", 2));
}

/// The grants the last probe wrote serve `stream` at once, before a
/// probe that has not answered lands.
#[test]
fn the_written_massive_grants_serve_stream_before_the_probe_lands() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    std::fs::create_dir_all(dir.path().join("sources")).expect("sources");
    std::fs::write(
        dir.path().join("sources").join("grants.json"),
        r#"{"massive":{"equity":{"access":"realtime"},"option":{"access":"history"}}}"#,
    )
    .expect("written");
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", silent.local_addr().expect("bound"));
    let (hub, pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (base, None));
    let hub = Arc::new(hub);
    hub.unlocked(Some(&pass));
    let grants = hub.grants();
    let access = |class| grants.access(taji_massive::provider(), class, None);
    assert_eq!(access(InstrumentClass::Equity), Some(Access::Realtime));
    assert_eq!(access(InstrumentClass::Option), Some(Access::History));
    let bars = attach(&hub, "AAPL", Policy::default()).expect("streams off the written verdict");
    assert_eq!(bars.provider(), taji_massive::provider());
}

/// A re-link on the same key keeps the one stream and its sockets; a new key
/// ends it, so its consumers lapse, and seats a fresh one.
#[test]
fn a_same_key_relink_keeps_the_stream_and_a_new_key_lapses_it() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let classes = [(InstrumentClass::Equity, granted(Access::Realtime))];
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", silent.local_addr().expect("bound"));
    let (hub, pass, massive) = locked_hub_with_a_massive_key(&rt, dir.path(), (base, None));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        classes.iter().cloned().collect(),
    );
    let first = massive.stream().expect("seated");
    let _inside = rt.enter();
    let mut held = first
        .subscribe_ticks(taji_massive::live::Channel::Trade, &it("equity:AAPL"))
        .expect("subscribed");
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        classes.iter().cloned().collect(),
    );
    let same = massive.stream().expect("seated");
    assert!(Arc::ptr_eq(&first, &same), "the same key keeps the stream");
    assert!(held.try_recv().is_err(), "nothing lapsed");

    let id = taji_secrets::ProviderId::new("massive").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(b"ms-FAKE-1111"))
        .expect("the new key sealed");
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Equity, None)]),
    );
    let fresh = massive.stream().expect("seated");
    assert!(!Arc::ptr_eq(&first, &fresh), "a new key seats a new stream");
    assert_eq!(equity(&hub), None, "a new key forgets the old key's grants");
    let lapse = held.try_recv().expect("the old stream's consumer lapsed");
    assert_eq!(lapse["message"], "the massive key changed");
    assert!(
        first
            .subscribe_ticks(taji_massive::live::Channel::Trade, &it("equity:AAPL"),)
            .is_err(),
        "the old stream is ended"
    );
}

/// A relink whose key does not read forgets the grants the old key was given.
#[test]
fn a_relink_whose_key_does_not_read_forgets_its_grants() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", silent.local_addr().expect("bound"));
    let (hub, pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (base, None));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::Realtime))]),
    );
    assert_eq!(equity(&hub), Some(Access::Realtime));
    let id = taji_secrets::ProviderId::new("massive").expect("an id");
    pass.delete(&id).expect("the key deleted");
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Equity, None)]),
    );
    assert_eq!(equity(&hub), None, "an unreadable key keeps no grants");
}

/// The key `locked_hub_with_a_massive_key` seals.
const MASSIVE_KEY: &str = "ms-FAKE-0000";

/// Massive answering one AAPL minute to `key` alone, and refusing anything
/// else, any other key's AAPL included.
fn massive_for(rt: &tokio::runtime::Runtime, key: &str) -> wiremock::MockServer {
    use wiremock::matchers::{any, header, path_regex};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    rt.block_on(async {
        let server = MockServer::start().await;
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/"))
            .and(header("authorization", format!("Bearer {key}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"results":[{"t":1704205800000,"o":1.0,"h":2.0,"l":0.5,"c":1.5,"v":10}]}"#,
            ))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_string(r#"{"status":"ERROR","message":"Unknown API Key"}"#),
            )
            .mount(&server)
            .await;
        server
    })
}

/// A hub whose sealed Massive key is linked and seated, its client dialing
/// `server`; its vault's password.
fn massive_seated(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    server: &wiremock::MockServer,
) -> (Arc<Hub>, Arc<UnlockedVault>) {
    let (hub, pass, _) = locked_hub_with_a_massive_key(rt, dir, (server.uri(), None));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::History))]),
    );
    (hub, pass)
}

/// The data-key login the hub seated Massive on.
fn massive_login(hub: &Hub) -> Option<taji_brokerage::egress::Login> {
    hub.egress().login("massive", "massive")
}

/// A key the link's check accepted is the very login the link then seats,
/// and the check's own record goes once it is seated.
#[test]
fn a_checked_key_and_its_seat_are_one_login() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, MASSIVE_KEY);
    let (hub, pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (server.uri(), None));
    let egress = hub.egress().clone();
    let (verdict, plan, record) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_massive::provider(),
        MASSIVE_KEY,
        Some(&hub),
    )
    .expect("massive checks a key");
    assert_eq!(verdict, KeyVerdict::Accepted);
    let checked = egress
        .login("massive", crate::creds::CHECKING)
        .expect("the checked key is held until it is seated");
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        plan.expect("massive's check learns the plan"),
    );
    let seated = massive_login(&hub).expect("seated");
    assert_eq!(seated.id(), checked.id());
    drop(record);
    assert!(egress.login("massive", crate::creds::CHECKING).is_none());
    let part = massive_aapl_rows(&hub).expect("the seated key reads");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
}

/// A relink whose key the vendor refuses leaves the seated login, and every
/// read on it, as they were.
#[test]
fn a_refused_check_keeps_the_seated_login() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, MASSIVE_KEY);
    let (hub, _pass) = massive_seated(&rt, dir.path(), &server);
    let seated = massive_login(&hub).expect("seated");
    let (verdict, _, _) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_massive::provider(),
        "ms-FAKE-2222",
        Some(&hub),
    )
    .expect("massive checks a key");
    assert_eq!(verdict, KeyVerdict::Refused("403: Unknown API Key".into()));
    assert_eq!(
        massive_login(&hub).map(|login| login.id().clone()),
        Some(seated.id().clone())
    );
    assert!(
        hub.egress()
            .login("massive", crate::creds::CHECKING)
            .is_none()
    );
    let part = massive_aapl_rows(&hub).expect("the seated key reads on");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
}

/// An unlinked key's values leave the table with its record.
#[test]
fn an_unlinked_massive_key_leaves_the_table() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, MASSIVE_KEY);
    let (hub, pass) = massive_seated(&rt, dir.path(), &server);
    assert!(massive_login(&hub).is_some(), "seated");
    let id = taji_secrets::ProviderId::new("massive").expect("an id");
    pass.delete(&id).expect("the key deleted");
    hub.unlink_data(taji_massive::provider());
    assert!(massive_login(&hub).is_none());
}

/// The vault locks in place: the seated key's values stay, so its reads go on.
#[test]
fn a_seated_massive_reads_on_after_the_vault_locks() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, MASSIVE_KEY);
    let (hub, pass) = massive_seated(&rt, dir.path(), &server);
    pass.lock();
    let part = massive_aapl_rows(&hub).expect("the seated key reads while locked");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
    assert_eq!(part.count, 1, "{part:?}");
}

/// A relink with a new key: a read that took the old client before the new
/// key was admitted still answers on the key its client holds; the next read
/// answers on the new key.
#[test]
fn a_read_in_flight_across_a_new_key_answers_on_the_key_it_holds() {
    use wiremock::matchers::{header, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    const NEW: &str = "ms-FAKE-3333";
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, NEW);
    rt.block_on(
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/"))
            .and(header(
                "authorization",
                format!("Bearer {MASSIVE_KEY}").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"results":[{"t":1704205800000,"o":1.0,"h":2.0,"l":0.5,"c":1.5,"v":10}]}"#,
            ))
            .with_priority(1)
            .mount(&server),
    );
    let (hub, pass) = massive_seated(&rt, dir.path(), &server);
    let old = hub
        .bars_client(taji_massive::provider())
        .expect("the old key's client");
    let id = taji_secrets::ProviderId::new("massive").expect("an id");
    pass.store(&id, &SecretBytes::from_slice(NEW.as_bytes()))
        .expect("the new key sealed");
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::History))]),
    );
    let in_flight = rt
        .block_on(old.get_bars(&it("equity:AAPL"), Timeframe::OneMinute, OPEN, OPEN + 3_600))
        .expect("the old client answers on its own key");
    assert_eq!(in_flight.len(), 1, "{in_flight:?}");
    let heard = rt.block_on(server.received_requests()).expect("recorded");
    let last = heard.last().expect("the in-flight read reached the vendor");
    assert_eq!(
        last.headers.get("authorization").map(|v| v.as_bytes()),
        Some(format!("Bearer {MASSIVE_KEY}").as_bytes())
    );
    let part = massive_aapl_rows(&hub).expect("the next read answers on the new key");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
    assert_eq!(part.count, 1, "{part:?}");
}

/// A key the check accepted whose seal then fails (the kernel answers 409
/// and never links) leaves the table; the seated login stays.
#[test]
fn a_checked_key_whose_seal_fails_leaves_the_table() {
    const NEW: &str = "ms-FAKE-4444";
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, NEW);
    let (hub, _pass) = massive_seated(&rt, dir.path(), &server);
    let seated = massive_login(&hub).expect("seated");
    let (verdict, _, checked) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_massive::provider(),
        NEW,
        Some(&hub),
    )
    .expect("massive checks a key");
    assert_eq!(verdict, KeyVerdict::Accepted);
    // The seal failed: the kernel answers 409 and never links.
    drop(checked);
    assert!(
        hub.egress()
            .login("massive", crate::creds::CHECKING)
            .is_none()
    );
    assert_eq!(
        massive_login(&hub).map(|login| login.id().clone()),
        Some(seated.id().clone())
    );
}

/// A check given a hub admits into that hub's table.
#[test]
fn a_check_with_a_hub_admits_into_the_hubs_table() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = massive_for(&rt, MASSIVE_KEY);
    let (hub, _pass, _) = locked_hub_with_a_massive_key(&rt, dir.path(), (server.uri(), None));
    let (verdict, _, _checked) = super::check(
        rt.handle(),
        &Vendors::builtin(),
        taji_massive::provider(),
        MASSIVE_KEY,
        Some(&hub),
    )
    .expect("massive checks a key");
    assert_eq!(verdict, KeyVerdict::Accepted);
    assert!(
        hub.egress()
            .login("massive", crate::creds::CHECKING)
            .is_some(),
        "the checked key is in the hub's table"
    );
}

/// A re-probe of the same key that could not read a class keeps its word.
#[test]
fn a_probe_that_could_not_read_a_class_keeps_its_word() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass, _silent) = massive_linked(
        &rt,
        dir.path(),
        &[
            (InstrumentClass::Equity, granted(Access::Realtime)),
            (InstrumentClass::Option, granted(Access::History)),
        ],
    );
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        BTreeMap::from([
            (InstrumentClass::Equity, None),
            (InstrumentClass::Option, granted(Access::Refused)),
        ]),
    );
    for grants in [hub.grants(), Grants::load(dir.path())] {
        let access = |class| grants.access(taji_massive::provider(), class, None);
        assert_eq!(access(InstrumentClass::Equity), Some(Access::Realtime));
        assert_eq!(access(InstrumentClass::Option), Some(Access::Refused));
    }
}

/// A Massive socket on 127.0.0.1 answering every auth with `auth`: its host,
/// every subscribe's params it heard, and a sender whose frames go to each
/// authenticated socket.
fn massive_socket(
    rt: &tokio::runtime::Runtime,
    auth: &'static str,
) -> (String, Arc<Mutex<Vec<String>>>, broadcast::Sender<String>) {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("a local port");
    let host = format!("ws://{}", listener.local_addr().expect("bound"));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let push = broadcast::channel(16).0;
    let (heard_all, push_all) = (heard.clone(), push.clone());
    rt.spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let (heard, mut pushed) = (heard_all.clone(), push_all.subscribe());
            tokio::spawn(async move {
                let Ok(ws) = tokio_tungstenite::accept_async(sock).await else {
                    return;
                };
                let (mut tx, mut rx) = ws.split();
                let status = |s: &str| {
                    Message::text(json!([{"ev": "status", "status": s, "message": s}]).to_string())
                };
                let _ = tx.send(status("connected")).await;
                let _ = rx.next().await;
                let _ = tx.send(status(auth)).await;
                if auth != "auth_success" {
                    return;
                }
                loop {
                    tokio::select! {
                        frame = rx.next() => match frame {
                            Some(Ok(Message::Text(text))) => {
                                let frame: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
                                if let Some(params) = frame["params"].as_str() {
                                    heard.lock().expect("heard").push(params.to_string());
                                }
                            }
                            Some(Ok(_)) => {}
                            _ => return,
                        },
                        Ok(frame) = pushed.recv() => {
                            let _ = tx.send(Message::text(frame)).await;
                        }
                    }
                }
            });
        }
    });
    (host, heard, push)
}

/// A hub whose Massive stream dials `hosts`, linked with `classes`.
fn massive_on_sockets(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    hosts: (String, String),
    classes: &[(InstrumentClass, Option<grants::ClassGrant>)],
) -> (Arc<Hub>, std::net::TcpListener) {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", silent.local_addr().expect("bound"));
    let (hub, pass, _) = locked_hub_with_a_massive_key(rt, dir, (base, Some(hosts)));
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        classes.iter().cloned().collect(),
    );
    (hub, silent)
}

/// `hold=` on imbalance reads NOI, an imbalance frame off its nanosecond `t`.
#[test]
fn a_massive_imbalance_reads_live_off_the_noi_channel() {
    assert!(stream::streamed(DataProduct::Imbalance));
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (host, heard, push) = massive_socket(&rt, "auth_success");
    let (hub, _silent) = massive_on_sockets(
        &rt,
        dir.path(),
        (host.clone(), host),
        &[(InstrumentClass::Equity, granted(DELAYED))],
    );
    let mut ticks = hub
        .stream(
            &StreamAsk {
                product: DataProduct::Imbalance,
                ..quote_ask(InstrumentClass::Equity, "AAPL")
            },
            &lagged(),
        )
        .expect("served");
    assert_eq!(ticks.provider(), taji_massive::provider());
    until("NOI subscribed", || {
        heard.lock().expect("heard").iter().any(|p| p == "NOI.AAPL")
    });
    push.send(
        json!([{"ev": "NOI", "T": "AAPL", "i": 5, "t": 1_601_318_039_223_013_600_i64}]).to_string(),
    )
    .expect("a socket");
    let mut rows = Vec::new();
    until("the row", || {
        rows.extend(ticks.drain().into_iter().filter_map(|update| match update {
            Update::Batch { batch, .. } => Some(batch),
            _ => None,
        }));
        !rows.is_empty()
    });
    assert_eq!(
        rows[0].schema(),
        taji_brokerage::reference::imbalance::schema()
    );
    let events = rows[0].column_by_name("ts_event").expect("ts_event");
    assert_eq!(
        arrow::array::AsArray::as_primitive::<arrow::datatypes::Int64Type>(events).value(0),
        1_601_318_039_223_013_600
    );
}

/// Real-time refusing the key lapses a consumer's Massive bars rather than feed it
/// the delayed host's.
#[test]
fn a_realtime_refusal_lapses_a_pods_massive_bars() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (no, _, _) = massive_socket(&rt, "auth_failed");
    let (yes, heard, _) = massive_socket(&rt, "auth_success");
    let (hub, _silent) = massive_on_sockets(
        &rt,
        dir.path(),
        (no, yes),
        &[(InstrumentClass::Equity, granted(Access::Realtime))],
    );
    assert_eq!(
        Grants::load(dir.path()).access(taji_massive::provider(), InstrumentClass::Equity, None),
        Some(Access::Realtime)
    );
    let mut bars = attach(&hub, "AAPL", Policy::default()).expect("streams");
    assert_eq!(bars.provider(), taji_massive::provider());
    let mut seen = Vec::new();
    until("the lapse", || {
        seen.extend(bars.drain());
        seen.iter().any(|e| matches!(e, Update::Lapsed { .. }))
    });
    assert!(
        heard.lock().expect("heard").is_empty(),
        "nothing subscribed on delayed"
    );
}

/// A Massive key is accepted on any class REST serves, refused in the
/// vendor's words when every answer refused it, and unreachable when nothing
/// answered; each class's grant reads both answers.
#[test]
fn a_massive_key_is_accepted_refused_or_unreachable() {
    use InstrumentClass::{Crypto, Equity, Future, Index, Option as Opt};
    let words = || Some("403: You are not entitled to this data.".to_string());
    let refused = || (Some(Access::Refused), None, words());
    let history = |socket| (Some(Access::History), socket, None);
    let (verdict, classes) = taji_massive::source::verdict(BTreeMap::from([
        (Equity, history(Some(Access::History))),
        (Opt, refused()),
        (Index, history(Some(Access::History))),
        (Future, history(Some(Access::Delayed { late_s: 600 }))),
        (Crypto, history(None)),
    ]));
    assert_eq!(verdict, KeyVerdict::Accepted);
    let basic = |depth| grants::ClassGrant {
        depth,
        ..granted(Access::History).expect("a grant")
    };
    assert_eq!(classes[&Equity], Some(basic(Some(Depth::Rolling(730)))));
    assert_eq!(classes[&Index], Some(basic(None)), "index depth unmeasured");
    assert_eq!(classes[&Opt], granted(Access::Refused));
    assert_eq!(
        classes[&Future],
        granted(Access::Delayed { late_s: 600 }),
        "the delayed socket takes no bars"
    );
    assert_eq!(
        classes[&Crypto], None,
        "an unanswered socket learns nothing"
    );
    assert_eq!(
        taji_massive::source::verdict(BTreeMap::from([(Equity, refused()), (Opt, refused())])).0,
        KeyVerdict::Refused("403: You are not entitled to this data.".into())
    );
    let (verdict, classes) = taji_massive::source::verdict(BTreeMap::from([
        (Equity, (None, None, None)),
        (Opt, (None, None, None)),
    ]));
    assert_eq!(verdict, KeyVerdict::Unreachable);
    assert_eq!(classes[&Equity], None);
}

/// The Gateway's probe: accepted with its map wherever the hub's connection
/// came up, refused in its own words when another client holds the id, and
/// unreachable when nothing answered.
#[test]
fn an_ibkr_gateway_is_accepted_refused_or_unreachable() {
    use taji_ibkr::IbkrError;
    let map = BTreeMap::from([(
        InstrumentClass::Equity,
        Some(Access::Delayed { late_s: 900 }),
    )]);
    assert_eq!(
        taji_ibkr::source::verdict(Ok(map.clone())),
        (KeyVerdict::Accepted, taji_ibkr::source::grants_of(&map))
    );
    assert_eq!(
        taji_ibkr::source::verdict(Err(IbkrError::ClientIdTaken)).0,
        KeyVerdict::Refused("client id in use (326)".into())
    );
    assert_eq!(
        taji_ibkr::source::verdict(Err(IbkrError::Unreachable("no answer".into()))).0,
        KeyVerdict::Unreachable
    );
}

/// A class whose market data the probe read refused still answers what is no
/// market data: IB lists a pair's contract with no data permission (paper,
/// 2026-09-30), so search and the instrument pass the plan and bars do not.
#[test]
fn a_refused_class_still_answers_search_and_the_instrument() {
    use products::Unit;
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    lock(&hub.wanted).push(taji_ibkr::provider());
    ibkr_plan(&hub, &[(InstrumentClass::Crypto, Some(Access::Refused))]);
    let gated = |product, words: &[(&str, &str)]| {
        let ask = Unit {
            product,
            class: InstrumentClass::Crypto,
            asked: Some("crypto:BTC/USD".parse().unwrap()),
            from: Some(1_704_205_800),
            to: Some(1_704_209_400),
            limit: None,
            words: words
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
            refresh: false,
        };
        let read = if product == DataProduct::Bars {
            wire_bars(&*hub, &ask, Some(taji_ibkr::provider()))
                .block()
                .map(|_| Value::Null)
        } else {
            read_body(&hub, &ask, Some(taji_ibkr::provider())).block()
        };
        let whys: Vec<String> = match read {
            Err(ReadError::NotServed { skipped, .. }) => {
                skipped.into_iter().map(|s| s.reason).collect()
            }
            _ => Vec::new(),
        };
        whys.iter()
            .any(|why| why.contains("your plan refuses crypto"))
    };
    assert!(gated(DataProduct::Bars, &[("timeframe", "1m")]));
    assert!(gated(DataProduct::Quotes, &[]));
    assert!(!gated(DataProduct::Search, &[("search", "BTC")]));
    assert!(!gated(DataProduct::Instrument, &[]));
}

#[test]
fn ibkr_is_skipped_only_where_the_probe_refused() {
    use products::Unit;
    /// 2024-01-02 09:30 ET.
    const OPEN: i64 = 1_704_205_800;
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    lock(&hub.wanted).push(taji_ibkr::provider());
    let fake = Arc::new(FakeHistory::new());
    hub.seat(taji_ibkr::provider(), fake.clone());
    let ask = Unit {
        product: DataProduct::Bars,
        class: InstrumentClass::Equity,
        asked: Some("equity:AAPL".parse().unwrap()),
        from: Some(OPEN),
        to: Some(OPEN + 3_600),
        limit: None,
        words: BTreeMap::from([("timeframe".into(), "1m".into())]),
        refresh: false,
    };
    ibkr_plan(&hub, &[(InstrumentClass::Equity, Some(Access::Refused))]);
    let refused = wire_bars(&*hub, &ask, Some(taji_ibkr::provider())).block();
    assert!(
        matches!(&refused, Err(ReadError::NotServed { skipped, .. })
            if skipped.len() == 1
                && skipped[0].provider == taji_ibkr::provider()
                && skipped[0].reason.contains("your plan refuses equity")),
        "{refused:?}"
    );
    ibkr_plan(&hub, &[]);
    let part = wire_bars(&*hub, &ask, Some(taji_ibkr::provider()))
        .block()
        .expect("an unknown class routes");
    assert_eq!(part.source, Source::Vendor, "{part:?}");
}

/// IBKR streams equity bars on a real-time plan, ranked ahead of TradeStation
/// and behind a paper seat's pick and `link.prefer.data`; on an unknown
/// plan only where nothing else streams; on a delayed plan the refusal names
/// it.
#[test]
fn ibkr_streams_bars_on_a_realtime_plan_alone() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let _inside = rt.enter();
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [taji_tradestation::provider(), taji_ibkr::provider()],
        None,
    );
    let mut held = Vec::new();
    let mut opened = |symbol: &str, first: Option<ProviderId>| {
        let bars = attach(
            &hub,
            symbol,
            Policy {
                prefer: first,
                ..Policy::default()
            },
        );
        let provider = bars.as_ref().ok().map(Feed::provider);
        held.extend(bars);
        provider
    };
    ibkr_plan(&hub, &[(InstrumentClass::Equity, Some(Access::Realtime))]);
    assert_eq!(opened("AAA", None), Some(taji_ibkr::provider()));
    assert_eq!(
        opened("BBB", Some(taji_tradestation::provider())),
        Some(taji_tradestation::provider())
    );
    std::fs::write(
        dir.path().join(PREFER_FILE),
        json!({"data": {"equity": ["tradestation"]}}).to_string(),
    )
    .expect("prefer");
    assert_eq!(opened("CCC", None), Some(taji_tradestation::provider()));
    std::fs::remove_file(dir.path().join(PREFER_FILE)).expect("unpreferred");
    ibkr_plan(&hub, &[]);
    assert_eq!(opened("UUU", None), Some(taji_tradestation::provider()));
    ibkr_plan(
        &hub,
        &[(
            InstrumentClass::Equity,
            Some(Access::Delayed { late_s: 900 }),
        )],
    );
    assert_eq!(opened("DDD", None), Some(taji_tradestation::provider()));
    lock(&hub.clients).retain(|(provider, _)| *provider == taji_ibkr::provider());
    let refused = attach(&hub, "EEE", Policy::default()).err();
    assert_eq!(
        refused.as_ref().map(skipped_words),
        Some(vec![
            "ibkr: your plan streams equity 15 min late, and no bars".to_string()
        ])
    );
    ibkr_plan(&hub, &[]);
    assert_eq!(
        opened("FFF", None),
        Some(taji_ibkr::provider()),
        "an unknown plan dials alone"
    );
}

/// The bars' dial on a plan no probe had learned: the dial learns it delayed
/// and the subscribe is refused in the plan's words; learned real-time, the
/// stream opens.
#[tokio::test]
async fn the_bars_dial_follows_the_plan_it_learns() {
    use taji_brokerage::traits::LiveStream;
    use taji_ibkr::fake::FakeTws;
    let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let fake = Arc::new(FakeTws::default());
    fake.details(vec![taji_ibkr::ibapi::contracts::ContractDetails {
        contract: taji_ibkr::ibapi::contracts::Contract::stock("AAPL").build(),
        ..Default::default()
    }]);
    let snapshot = |ticks: Vec<i32>| {
        Some(taji_ibkr::Snapshot {
            ticks,
            ..Default::default()
        })
    };
    *fake.snapshot.lock().unwrap() = snapshot(vec![66]);
    let tws: Arc<dyn taji_ibkr::Tws> = fake.clone();
    let learned = hub.cx(taji_ibkr::provider());
    let live = taji_ibkr::IbkrLive::new(taji_ibkr::source::bars_gated(
        Arc::new(move |_| {
            let (tws, learned) = (tws.clone(), learned.clone());
            Box::pin(async move {
                taji_ibkr::source::learn(tws.as_ref(), false, &learned).await;
                Ok(tws)
            })
        }),
        hub.cx(taji_ibkr::provider()),
    ));
    let refused = live
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .err()
        .map(|e| e.to_string());
    assert!(
        refused
            .as_deref()
            .is_some_and(|e| e.contains("your plan streams equity 15 min late, and no bars")),
        "{refused:?}"
    );
    assert!(fake.streams.lock().unwrap().is_empty());
    hub.forget_grants(taji_ibkr::provider());
    *fake.snapshot.lock().unwrap() = snapshot(vec![1, 2, 4]);
    assert!(
        live.subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .is_ok()
    );
    assert_eq!(
        hub.grants()
            .access(taji_ibkr::provider(), InstrumentClass::Equity, None),
        Some(Access::Realtime)
    );
}

/// The bars dial gates on the class it streams: a delayed equity plan
/// refuses AAPL while a real-time future plan opens MNQZ26.
#[tokio::test]
async fn the_bars_dial_gates_on_the_streams_class() {
    use taji_brokerage::traits::LiveStream;
    use taji_ibkr::fake::FakeTws;
    let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
    hub.seat_grants(
        taji_ibkr::provider(),
        taji_ibkr::source::grants_of(&BTreeMap::from([
            (
                InstrumentClass::Equity,
                Some(Access::Delayed { late_s: 900 }),
            ),
            (InstrumentClass::Future, Some(Access::Realtime)),
        ])),
    );
    let fake = Arc::new(FakeTws::default());
    fake.details(vec![taji_ibkr::ibapi::contracts::ContractDetails {
        contract: taji_ibkr::contract::contract_of(
            &it("future:MNQZ26"),
            taji_brokerage::EquitySession::Regular,
        )
        .unwrap(),
        ..Default::default()
    }]);
    let tws: Arc<dyn taji_ibkr::Tws> = fake.clone();
    let live = taji_ibkr::IbkrLive::new(taji_ibkr::source::bars_gated(
        Arc::new(move |_| {
            let tws = tws.clone();
            Box::pin(async move { Ok(tws) })
        }),
        hub.cx(taji_ibkr::provider()),
    ));
    let refused = live
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .err()
        .map(|e| e.to_string());
    assert!(
        refused
            .as_deref()
            .is_some_and(|e| e.contains("your plan streams equity 15 min late, and no bars")),
        "{refused:?}"
    );
    let opened = live
        .subscribe_bars(&it("future:MNQZ26"), Timeframe::OneMinute, None)
        .await;
    assert!(opened.is_ok(), "{:?}", opened.err());
    assert_eq!(
        *fake.streams.lock().unwrap(),
        ["realtime_bars MNQ Extended TRADES"]
    );
}

/// A stream's dial on a Gateway that is not there latches it, and the next
/// dial answers the latch without dialling. The port is a loopback one just
/// closed, never a Gateway's.
#[tokio::test]
async fn a_gateway_not_there_latches_the_stream_dial() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let gateway = taji_ibkr::Gateway {
        host: "127.0.0.1".into(),
        port: closed.local_addr().expect("bound").port(),
        client_id: 12345,
    };
    drop(closed);
    let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let down = taji_ibkr::source::Down::default();
    let dial =
        taji_ibkr::source::dial(gateway.clone(), down.clone(), hub.cx(taji_ibkr::provider()));
    let first = dial(InstrumentClass::Equity).await.err();
    assert!(
        matches!(first, Some(taji_ibkr::IbkrError::Unreachable(_))),
        "{first:?}"
    );
    assert!(taji_ibkr::source::latched(&down, &gateway).is_some());
    let latched = dial(InstrumentClass::Equity).await.err();
    assert!(
        matches!(&latched, Some(taji_ibkr::IbkrError::Unreachable(why)) if why.contains("redialled")),
        "{latched:?}"
    );
}

/// A Gateway that did not answer is not dialled again on the next ask: each
/// dial holds a read for up to the connect timeout. A missing record latches
/// nothing, so a Gateway linked mid-session answers the next ask. Nothing
/// here dials.
#[tokio::test]
async fn a_failed_ibkr_dial_is_not_redialled_at_once() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [], None);
    let ibkr = Arc::new(taji_ibkr::source::Ibkr::default());
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        sources: RwLock::new(vec![ibkr.clone()]),
        seating: Mutex::default(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    for _ in 0..2 {
        assert!(matches!(
            hub.bars_client(taji_ibkr::provider()),
            Err(TradingError::NoStoredCredentials)
        ));
    }
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        crate::config::key_record(Env::Paper, taji_ibkr::venue()).expect("a record"),
        "127.0.0.1:1",
        "12345",
    ));
    hub.unlocked(Some(&pass));
    let gateway =
        taji_ibkr::source::gateway(&hub.cx(taji_ibkr::provider())).expect("the paper record");
    ibkr.fell(&gateway, "gateway: connection refused".into());
    let latched = hub
        .bars_client(taji_ibkr::provider())
        .err()
        .expect("latched");
    assert!(latched.to_string().contains("redialled"), "{latched}");
}

/// A hub at `dir` registering `ibkr` alone, the vault holding a paper Gateway
/// record at `at`; no row links IBKR yet. The store's dir is the third.
fn gateway_hub(
    dir: &Path,
    ibkr: Arc<dyn plugin::Source>,
    at: &str,
) -> (Arc<Hub>, Arc<UnlockedVault>, tempfile::TempDir) {
    let (held, store) = store();
    let hub = Hub::sourced(
        Vec::new(),
        vec![ibkr],
        tokio::runtime::Handle::current(),
        store,
    );
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    let pass = vault_at(dir);
    assert!(taji_secrets::pair::store(
        Some(&pass),
        crate::config::key_record(Env::Paper, taji_ibkr::venue()).expect("a record"),
        at,
        "12345",
    ));
    (hub, pass, held)
}

/// A hub over `fake`, its record at an address nothing dials.
fn faked_gateway_hub(
    dir: &Path,
    fake: Arc<taji_ibkr::fake::FakeTws>,
) -> (Arc<Hub>, Arc<UnlockedVault>, tempfile::TempDir) {
    gateway_hub(
        dir,
        Arc::new(taji_ibkr::source::Ibkr::over(fake)),
        "127.0.0.1:1",
    )
}

/// A paper IBKR row.
fn ibkr_account() -> Account {
    Account::new(
        Brokerage::of(taji_ibkr::venue()),
        false,
        "4567".into(),
        "hash".into(),
        String::new(),
        "ibkr".into(),
        &[],
    )
}

/// [`ibkr_account`], written under `dir`.
fn ibkr_row(dir: &Path) {
    crate::accounts::write(dir, &ibkr_account()).expect("the row");
}

/// A Gateway that answers every probe snapshot real-time.
fn realtime_gateway() -> Arc<taji_ibkr::fake::FakeTws> {
    let fake = Arc::new(taji_ibkr::fake::FakeTws::default());
    *fake.snapshot.lock().unwrap() = Some(taji_ibkr::Snapshot {
        ticks: vec![1, 2, 4],
        ..Default::default()
    });
    fake
}

/// IBKR's source is a venue's: a Gateway record with no row linking IBKR
/// seats and probes nothing; with the row it is seated and probed once, and
/// a later unlock leaves it be.
#[tokio::test(start_paused = true)]
async fn a_venue_source_is_seated_only_while_a_row_links_it() {
    let dir = tempfile::tempdir().expect("a state dir");
    let fake = realtime_gateway();
    let (hub, pass, _store) = faked_gateway_hub(dir.path(), fake.clone());
    hub.unlocked(Some(&pass));
    assert!(!hub.seated().contains(&taji_ibkr::provider()));
    assert!(fake.snapshot_asked.lock().unwrap().is_empty(), "no probe");

    ibkr_row(dir.path());
    hub.unlocked(Some(&pass));
    assert!(hub.seated().contains(&taji_ibkr::provider()));
    settle("the probe", || {
        hub.grants()
            .access(taji_ibkr::provider(), InstrumentClass::Equity, None)
            .is_some()
    })
    .await;
    let one = realtime_gateway();
    taji_ibkr::probe(one.as_ref()).await;
    let probe = one.snapshot_asked.lock().unwrap().len();
    hub.unlocked(Some(&pass));
    // The clock is paused: the sleep ends once every task here is idle.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        fake.snapshot_asked.lock().unwrap().len(),
        probe,
        "probed once"
    );
}

/// A reseat on the Gateway IBKR was seated on keeps the bars client its first
/// ask dialled: the source answers `kept` and files no history.
#[tokio::test]
async fn a_reseat_keeps_the_history_client_it_dialled() {
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, _store) = faked_gateway_hub(dir.path(), realtime_gateway());
    ibkr_row(dir.path());
    hub.unlocked(Some(&pass));
    let dialled = hub
        .bars_client(taji_ibkr::provider())
        .expect("the bars client");
    assert_eq!(
        hub.reseat(taji_ibkr::provider()),
        Some(true),
        "the same Gateway"
    );
    let kept = lock(&hub.rest)
        .get(&taji_ibkr::provider())
        .cloned()
        .expect("still filed");
    assert!(Arc::ptr_eq(&dialled, &kept));
}

/// A relink on the Gateway IBKR was seated on keeps its stream client and the
/// warm timer built around it. The hub registers no timer under test, so one
/// stands in for the first seat's.
#[tokio::test(start_paused = true)]
async fn a_relink_on_the_same_gateway_keeps_its_warm_timer() {
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, _store) = faked_gateway_hub(dir.path(), realtime_gateway());
    ibkr_row(dir.path());
    hub.unlocked(Some(&pass));
    let p = taji_ibkr::provider();
    let seated = hub.seated_stream(p).expect("the stream client");
    let timer = tokio::spawn(std::future::pending::<()>());
    hub.warming(p, timer.abort_handle());
    hub.relink_venue(taji_ibkr::venue(), Some(&pass));
    let relinked = hub.seated_stream(p).expect("still seated");
    assert!(Arc::ptr_eq(&seated, &relinked), "the same client");
    // The clock is paused: the sleep ends once every task here is idle.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(lock(&hub.warms).iter().any(|(q, _)| *q == p), "still filed");
    assert!(!timer.is_finished(), "still warming");
}

/// IBKR's bars client asked from a thread no runtime drives, as a door's
/// read is: the hub enters its own runtime for the source's dial.
async fn bars_client_off_runtime(hub: &Arc<Hub>) -> Result<Arc<dyn HistoricalData>, TradingError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let hub = hub.clone();
    let asking = std::thread::spawn(move || {
        let _ = tx.send(hub.bars_client(taji_ibkr::provider()));
    });
    let answer = rx.await.expect("the asking thread answered");
    asking.join().expect("the asking thread");
    answer
}

/// IBKR's real history dial, off the record and a linking row with nothing
/// latched: a Gateway gone answers its refusal, then the latch's words
/// without a second dial.
async fn a_gone_gateways_history_dial() {
    let dir = tempfile::tempdir().expect("a state dir");
    let ibkr: Arc<dyn plugin::Source> = Arc::new(taji_ibkr::source::Ibkr::default());
    let (hub, pass, _store) = gateway_hub(dir.path(), ibkr, "127.0.0.1:1");
    ibkr_row(dir.path());
    hub.unlocked(Some(&pass));
    let refused = bars_client_off_runtime(&hub)
        .await
        .err()
        .expect("nothing listens");
    assert!(refused.to_string().contains("refused"), "{refused}");
    assert!(!refused.to_string().contains("redialled"), "{refused}");
    let latched = bars_client_off_runtime(&hub).await.err().expect("latched");
    assert!(latched.to_string().contains("redialled after"), "{latched}");
}

#[tokio::test]
async fn a_history_dial_on_a_gone_gateway_refuses_and_latches() {
    a_gone_gateways_history_dial().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_history_dial_on_a_gone_gateway_refuses_and_latches_on_many_threads() {
    a_gone_gateways_history_dial().await;
}

/// An IBKR future's settlement read twice keeps one pull: a span asks no
/// Gateway, and nothing here dials.
#[test]
fn an_ibkr_futures_settlement_read_twice_keeps_one_pull() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let _entered = rt.enter();
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [], None);
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        crate::config::key_record(Env::Paper, taji_ibkr::venue()).expect("a record"),
        "127.0.0.1:1",
        "12345",
    ));
    hub.unlocked(Some(&pass));
    let now = taji_types::clock::now().as_second();
    for to in [now - 2, now] {
        let ask = Unit {
            product: DataProduct::Statistics,
            class: InstrumentClass::Future,
            asked: Some(item("ESZ26")),
            from: Some(now - 86_400),
            to: Some(to),
            limit: None,
            words: std::collections::BTreeMap::new(),
            refresh: false,
        };
        hub.serve_product(taji_ibkr::provider(), &ask, &hub.store)
            .block()
            .expect("a read");
        hub.store.settled().expect("landed");
    }
    let rows = hub.store.pull_rows().expect("the log");
    let statuses: Vec<&str> = rows
        .iter()
        .filter(|r| r.product == "statistics")
        .map(|r| r.status.as_str())
        .collect();
    assert_eq!(statuses, ["empty"], "{rows:?}");
}

/// Massive over the fake vendor: equity, option and future entitled.
pub(crate) fn massive_products(line: &str) -> (u16, &'static str) {
    let path = line.split(' ').nth(1).unwrap_or_default();
    let plan =
        r#"{"status":"NOT_AUTHORIZED","message":"Your plan doesn't include this data timeframe."}"#;
    if path.starts_with("/v2/aggs/ticker/AAPL/range/1/day/") && path.contains("adjusted=true") {
        (
            200,
            r#"{"results":[{"t":1704171600000,"o":1.0,"h":2.0,"l":0.5,"c":1.5,"v":10}]}"#,
        )
    } else if path.starts_with("/v2/aggs/ticker/AAPL/range/1/minute/") {
        // 08:00 ET, pre-market, then 09:30 ET.
        (
            200,
            r#"{"results":[{"t":1704200400000,"o":1.0,"h":2.0,"l":0.5,"c":1.5,"v":10},{"t":1704205800000,"o":1.5,"h":2.0,"l":1.0,"c":1.8,"v":20}]}"#,
        )
    } else if path.starts_with("/v2/aggs/ticker/MSFT/") {
        (403, plan)
    } else if path.starts_with("/v2/aggs/ticker/TSLA/") {
        (403, r#"{"status":"ERROR","message":"Unknown API Key"}"#)
    } else if path.starts_with("/v3/trades/AAPL?") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205801000000000,"price":1.5,"size":2}]}"#,
        )
    } else if path.starts_with("/v3/quotes/AAPL?") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205802000000000,"bid_price":1.4,"ask_price":1.6,"bid_size":3,"ask_size":4}]}"#,
        )
    } else if path.starts_with("/v2/last/nbbo/AAPL") {
        (
            200,
            r#"{"results":{"t":1704205800000000000,"p":1.0,"P":1.1}}"#,
        )
    } else if path.starts_with("/futures/v1/market-status?") && path.contains("product_code=MNQ") {
        (
            200,
            r#"{"results":[{"market_event":"open","product_code":"MNQ","timestamp":"2024-01-02T14:30:00Z"}]}"#,
        )
    } else if path.starts_with("/v3/snapshot/options/SPY?")
        && path.contains("contract_type=put")
        && path.contains("expiration_date.gte=2026-12-18")
    {
        (
            200,
            r#"{"results":[{"details":{"ticker":"O:SPY261218P00650000"},"open_interest":7}]}"#,
        )
    } else if path.starts_with("/v1/marketstatus/upcoming") {
        (
            200,
            r#"[{"date":"2099-01-01","exchange":"NYSE","name":"New Year","status":"closed"}]"#,
        )
    } else if path.starts_with("/v3/reference/tickers?") && path.contains("market=stocks") {
        (
            200,
            r#"{"results":[{"ticker":"AAPL","name":"Apple Inc."}]}"#,
        )
    } else if path.starts_with("/v3/reference/tickers/AAPL") {
        (
            200,
            r#"{"results":{"ticker":"AAPL","active":true,"round_lot":100,"name":"Apple Inc.","type":"CS","primary_exchange":"XNAS","currency_name":"usd","locale":"us","sic_description":"ELECTRONIC COMPUTERS","market_cap":3000000000000,"weighted_shares_outstanding":15000000000}}"#,
        )
    } else if path.starts_with("/futures/v1/aggs/MNQZ6?") && path.contains("resolution=1session") {
        (
            200,
            r#"{"results":[{"session_end_date":"2024-01-02","settlement_price":16800.25}]}"#,
        )
    } else if path.starts_with("/futures/v1/snapshot?") && path.contains("ticker=MNQZ6") {
        (
            200,
            r#"{"results":[{"session":{"settlement_price":16800.25},"last_quote":{"last_updated":1704205800000000000}}]}"#,
        )
    } else if path.starts_with("/futures/v1/snapshot?") {
        (
            200,
            r#"{"results":[{"details":{"ticker":"MNQZ6"},"last_trade":{"last_updated":1704205800000000000}}]}"#,
        )
    } else if path.starts_with("/v3/snapshot/options/SPY/O:SPY251219C00650000") {
        (
            200,
            r#"{"results":{"open_interest":1234,"last_quote":{"last_updated":1704205800000000000}}}"#,
        )
    } else if path.starts_with("/stocks/v1/dividends?") && path.contains("ticker=MSFT") {
        // One declared weeks before its ex date, one on it.
        (
            200,
            r#"{"results":[{"id":"early","ticker":"MSFT","declaration_date":"2023-12-01","ex_dividend_date":"2024-01-05","cash_amount":0.75},{"id":"late","ticker":"MSFT","declaration_date":"2024-01-10","ex_dividend_date":"2024-01-10","cash_amount":0.75}]}"#,
        )
    } else if path.starts_with("/stocks/v1/dividends?") {
        (
            200,
            r#"{"results":[{"id":"d1","ticker":"AAPL","ex_dividend_date":"2024-01-10","cash_amount":0.24}]}"#,
        )
    } else if path.starts_with("/stocks/v1/splits?") || path.starts_with("/vX/reference/ipos?") {
        (200, r#"{"results":[]}"#)
    } else if path.starts_with("/vX/reference/tickers/AAPL/events")
        || path.starts_with("/vX/reference/tickers/MSFT/events")
    {
        (200, r#"{"results":{"events":[]}}"#)
    } else if path.starts_with("/v2/reference/news?") && path.contains("ticker=AAPL") {
        (
            200,
            r#"{"results":[{"id":"n1","tickers":["AAPL"],"title":"t","published_utc":"2024-01-02T14:30:00Z","insights":[{"ticker":"AAPL","sentiment":"positive"}]}]}"#,
        )
    } else if path.starts_with("/v2/reference/news?") && !path.contains("ticker=") {
        (
            200,
            r#"{"results":[{"id":"m1","tickers":["AAPL"],"title":"a","published_utc":"2024-01-02T14:30:00Z"},{"id":"m2","tickers":["MSFT"],"title":"b","published_utc":"2024-01-02T15:30:00Z"}]}"#,
        )
    } else if path.starts_with("/stocks/financials/v1/balance-sheets?")
        && path.contains("tickers=AAPL")
    {
        (
            200,
            r#"{"results":[{"tickers":["AAPL"],"period_end":"2024-01-02","total_equity":2.0}]}"#,
        )
    } else if path.starts_with("/stocks/financials/v1/cash-flow-statements?")
        && path.contains("tickers=AAPL")
    {
        (
            200,
            r#"{"results":[{"tickers":["AAPL"],"period_end":"2024-01-02","net_cash_from_operating_activities":3.0}]}"#,
        )
    } else if path.starts_with("/stocks/financials/v1/income-statements?")
        && path.contains("tickers=MSFT")
    {
        (
            200,
            r#"{"results":[{"tickers":["MSFT"],"timeframe":"quarterly","period_end":"2022-09-30","filing_date":"2022-10-25","revenue":50000000000},{"tickers":["MSFT"],"timeframe":"quarterly","period_end":"2022-09-30","filing_date":"2024-01-30","revenue":55000000000},{"tickers":["MSFT"],"timeframe":"quarterly","period_end":"2023-09-30","filing_date":"2023-10-24","revenue":56517000000,"consolidated_net_income_loss":22291000000},{"tickers":["MSFT"],"timeframe":"quarterly","period_end":"2023-12-31","filing_date":"2024-01-30","revenue":62020000000}]}"#,
        )
    } else if path.starts_with("/stocks/financials/v1/income-statements?")
        && path.contains("tickers=AAPL")
    {
        (
            200,
            r#"{"results":[{"tickers":["AAPL"],"period_end":"2024-01-02","revenue":1.0}]}"#,
        )
    } else if path.starts_with("/benzinga/v1/earnings?") && path.contains("ticker=AAPL") {
        (
            200,
            r#"{"results":[{"ticker":"AAPL","date":"2024-02-01","actual_eps":2.18}]}"#,
        )
    } else if path.starts_with("/benzinga/v1/earnings?") {
        (
            403,
            r#"{"status":"NOT_AUTHORIZED","message":"You are not entitled to this data."}"#,
        )
    } else if path.starts_with("/v2/snapshot/locale/us/markets/stocks/gainers")
        || path.starts_with("/v2/snapshot/locale/us/markets/stocks/tickers")
        || path.starts_with("/v2/snapshot/locale/global/markets/crypto/tickers")
    {
        (
            200,
            r#"{"tickers":[{"ticker":"X","updated":1704205800000000000},{"ticker":"Y","updated":1704205800000000000}]}"#,
        )
    } else if path.starts_with("/v3/snapshot/indices?") {
        (
            200,
            r#"{"results":[{"ticker":"I:SPX","last_updated":1704205800000000000}]}"#,
        )
    } else {
        (404, r#"{"status":"NOT_FOUND","message":"no such path"}"#)
    }
}

/// A hub whose Massive key the vault holds, linked with every class entitled,
/// its client on the fake vendor.
fn massive_hub(rt: &tokio::runtime::Runtime, dir: &Path) -> Arc<Hub> {
    massive_hub_seen(rt, dir).0
}

/// A Massive hub on the fake, and what the fake was asked.
fn massive_hub_seen(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
) -> (Arc<Hub>, std::sync::mpsc::Receiver<String>) {
    massive_hub_on(rt, dir, massive_products)
}

/// [`massive_hub_seen`] on the fake answering `answer`.
pub(crate) fn massive_hub_on(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    answer: fn(&str) -> (u16, &'static str),
) -> (Arc<Hub>, std::sync::mpsc::Receiver<String>) {
    massive_hub_beside(rt, dir, answer, Vec::new())
}

/// [`massive_hub_on`], registering `more` too.
fn massive_hub_beside(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    answer: fn(&str) -> (u16, &'static str),
    more: Vec<Arc<dyn plugin::Source>>,
) -> (Arc<Hub>, std::sync::mpsc::Receiver<String>) {
    let (base, seen) = fake_vendor(128, answer);
    let (hub, pass, _) = locked_hub_with_a_massive_key_beside(rt, dir, (base, None), more);
    hub.link(
        taji_massive::provider(),
        Some(&pass),
        taji_massive::CLASSES
            .into_iter()
            .map(|class| (class, granted(Access::History)))
            .collect(),
    );
    (hub, seen)
}

fn massive_ask(
    product: DataProduct,
    class: InstrumentClass,
    symbol: Option<&str>,
    range: Option<(i64, i64)>,
    words: &[(&str, &str)],
) -> products::Unit {
    products::Unit {
        product,
        class,
        asked: symbol.map(item),
        from: range.map(|(from, _)| from),
        to: range.map(|(_, to)| to),
        limit: None,
        words: words
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

/// An index chain asked `$SPX` asks Massive for
/// `SPX`'s options snapshot.
#[test]
fn a_massive_chain_asked_dollar_spx_asks_for_spx() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, seen) = massive_hub_on(&rt, dir.path(), |_| (200, r#"{"results":[]}"#));
    let policy = Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    };
    let read = hub.fetch_cut(&chain_ask(&["index:SPX"]), &policy).block();
    let asked: Vec<String> = seen.try_iter().collect();
    assert!(
        asked
            .iter()
            .any(|l| l.contains("/v3/snapshot/options/SPX?")),
        "{read:?} {asked:?}"
    );
}

/// With Massive the only linked provider, an unnamed AAPL daily split ask is
/// its, read `adjusted=true` and stated `split`.
#[test]
fn massive_alone_answers_a_daily_ask_at_split() {
    const JAN_2: i64 = 1_704_153_600;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let ask = massive_ask(
        DataProduct::Bars,
        InstrumentClass::Equity,
        Some("AAPL"),
        Some((JAN_2, JAN_2 + 86_400)),
        &[("timeframe", "D"), ("adjustment", "split")],
    );
    let part = wire_bars(&*hub, &ask, None).block().expect("a daily bar");
    assert_eq!(
        (part.provider, stated(&part).1, part.count),
        (Some(taji_massive::provider()), Some("split"), 1),
        "{part:?}"
    );
}

/// An extended-session minute ask is Massive's: its aggregates carry the
/// pre-market rows.
#[test]
fn massive_answers_an_extended_session_minute_ask() {
    const JAN_2: i64 = 1_704_153_600;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let ask = massive_ask(
        DataProduct::Bars,
        InstrumentClass::Equity,
        Some("AAPL"),
        Some((JAN_2, JAN_2 + 86_400)),
        &[
            ("timeframe", "1m"),
            ("session", "extended"),
            ("adjustment", "split"),
        ],
    );
    let part = wire_bars(&*hub, &ask, None)
        .block()
        .expect("extended minute bars");
    assert_eq!(
        (part.provider, part.count),
        (Some(taji_massive::provider()), 2),
        "{part:?}"
    );
}

/// The plan's refusal of a read skips Massive, naming it; any other refusal
/// is the vendor's.
#[test]
fn a_massive_plan_refusal_is_skipped_and_a_key_refusal_is_not() {
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let bars = |symbol| {
        massive_ask(
            DataProduct::Bars,
            InstrumentClass::Equity,
            Some(symbol),
            Some((OPEN, OPEN + 3_600)),
            &[("timeframe", "1m"), ("adjustment", "split")],
        )
    };
    let refused = wire_bars(&*hub, &bars("MSFT"), None).block();
    assert!(
        matches!(&refused, Err(ReadError::NotServed { skipped, .. }) if skipped.iter().map(|s| s.provider).eq([taji_massive::provider()])),
        "{refused:?}"
    );
    let refused = wire_bars(&*hub, &bars("TSLA"), None).block();
    assert!(
        matches!(&refused, Err(ReadError::Vendor { .. })),
        "{refused:?}"
    );
}

/// A 403 "doesn't include this data timeframe" is a depth, not the product's:
/// it falls through and the next read asks Massive again.
#[test]
fn a_massive_timeframe_refusal_learns_nothing() {
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, seen) = massive_hub_seen(&rt, dir.path());
    let bars = massive_ask(
        DataProduct::Bars,
        InstrumentClass::Equity,
        Some("MSFT"),
        Some((OPEN, OPEN + 3_600)),
        &[("timeframe", "1m"), ("adjustment", "split")],
    );
    for _ in 0..2 {
        let refused = wire_bars(&*hub, &bars, None).block();
        assert!(
            matches!(&refused, Err(ReadError::NotServed { .. })),
            "{refused:?}"
        );
    }
    let asked = seen.try_iter().filter(|l| l.contains("/MSFT/")).count();
    assert_eq!(asked, 2, "each read asked Massive");
    assert_eq!(
        hub.grants().access(
            taji_massive::provider(),
            InstrumentClass::Equity,
            Some(DataProduct::Bars)
        ),
        Some(Access::History)
    );
}

/// Massive's income statements, refused by the plan.
fn massive_without_financials(line: &str) -> (u16, &'static str) {
    if line.contains("/stocks/financials/") {
        return (
            403,
            r#"{"status":"NOT_AUTHORIZED","message":"You are not entitled to this data."}"#,
        );
    }
    massive_products(line)
}

/// A plan's 403 `NOT_AUTHORIZED` of a product is learned: the read falls
/// through, and the next skips Massive in the plan's words without a request.
#[test]
fn a_massive_plan_refusal_is_learned_and_asks_nothing_again() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, seen) = massive_hub_on(&rt, dir.path(), massive_without_financials);
    let ask = massive_ask(
        DataProduct::Fundamentals,
        InstrumentClass::Equity,
        Some("AAPL"),
        None,
        &[("kind", "income")],
    );
    let financials = || {
        seen.try_iter()
            .filter(|l| l.contains("/stocks/financials/"))
            .count()
    };
    let reason = |refused: Result<Value, ReadError>| match refused {
        Err(ReadError::NotServed { reason, .. }) => reason,
        other => panic!("not served: {other:?}"),
    };
    reason(read_body(&hub, &ask, None).block());
    assert_eq!(financials(), 1, "the first read asked");
    assert_eq!(
        reason(read_body(&hub, &ask, None).block()),
        "massive: your plan refuses equity fundamentals"
    );
    assert_eq!(financials(), 0, "the second asked nothing");
    let grants = hub.grants();
    let access = |p| grants.access(taji_massive::provider(), InstrumentClass::Equity, Some(p));
    assert_eq!(access(DataProduct::Fundamentals), Some(Access::Refused));
    assert_eq!(
        access(DataProduct::Bars),
        Some(Access::History),
        "bars still route"
    );
}

/// No linked source ranks for the class: the refusal names each one that
/// would, in words, never a blank 501.
#[test]
fn details_with_no_ranked_source_linked_names_the_ones_to_link() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    let ask = massive_ask(
        DataProduct::Details,
        InstrumentClass::Index,
        Some("$SPX"),
        None,
        &[],
    );
    match read_body(&hub, &ask, None).block() {
        Err(ReadError::NotServed { skipped, .. }) => assert_eq!(
            skipped,
            [
                taji_tradestation::provider(),
                taji_ibkr::provider(),
                taji_massive::provider(),
                taji_yahoo::provider()
            ]
            .map(|provider| taji_brokerage::Skipped {
                provider,
                reason: "not linked (states index details)".to_string(),
                continuous: false,
            })
        ),
        other => panic!("{other:?}"),
    }
}

/// `get/details` off Massive alone: one row on the details schema, its venue
/// in the common word, each stated column sourced.
#[test]
fn details_answer_one_typed_row() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let g = reference_get(
        DataProduct::Details,
        InstrumentClass::Equity,
        &["AAPL"],
        &[],
        None,
    );
    let rows = got_rows(hub.got(&g, &Policy::default()).block().expect("details"));
    assert_eq!(rows.schema(), taji_brokerage::reference::details::schema());
    assert_eq!(rows.num_rows(), 1);
    assert_eq!(text_column(&rows, "symbol"), [Some("AAPL".into())]);
    assert_eq!(text_column(&rows, "exchange"), [Some("NASDAQ".into())]);
    assert_eq!(text_column(&rows, "kind"), [Some("stock".into())]);
    assert_eq!(text_column(&rows, "sector"), [None]);
    let cap = rows
        .column_by_name("market_cap")
        .unwrap()
        .as_any()
        .downcast_ref::<arrow::array::Decimal128Array>()
        .unwrap();
    assert_eq!(
        taji_brokerage::read::dec_at(cap, 0),
        Some("3000000000000".parse().unwrap())
    );
    assert!(
        super::details::sources_of(&rows).contains(&("name".to_string(), "massive".to_string()))
    );
}

/// Yahoo answers details now alone: a past `to` is refused in the now-only
/// words before Python is asked, and switched off it is not linked.
#[test]
fn yahoo_states_no_past_details_and_off_is_not_asked() {
    const AT: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = yahoo_hub(
        unasked_yahoo(),
        rt.handle().clone(),
        Store::new(dir.path().to_path_buf()),
    );
    assert!(hub.linked().contains(&taji_yahoo::provider()));
    let past = reference_get(
        DataProduct::Details,
        InstrumentClass::Equity,
        &["AAPL"],
        &[],
        Some(AT),
    );
    let why = format!("details is now-only on yahoo; nothing stored at {AT}");
    match hub.got(&past, &Policy::default()).block() {
        Err(ReadError::NotServed { reason, .. }) => assert!(reason.contains(&why), "{reason}"),
        other => panic!("details: {other:?}"),
    }
    hub.data_off(vec![taji_yahoo::provider()]);
    assert!(!hub.linked().contains(&taji_yahoo::provider()));
    match hub.got(&past, &Policy::default()).block() {
        Err(ReadError::NotServed { reason, .. }) => {
            assert!(reason.contains("yahoo: not linked"), "{reason}");
        }
        other => panic!("details: {other:?}"),
    }
}

/// A past `at` never answers a row fetched after it. A search, read
/// through, is refused at judgement in the now-only words; Massive's details,
/// with nothing stored by then, are refused naming why, asking no vendor.
#[test]
fn a_past_at_answers_no_row_fetched_after_it() {
    const AT: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, seen) = massive_hub_seen(&rt, dir.path());
    let g = reference_get(
        DataProduct::Search,
        InstrumentClass::Equity,
        &[],
        &[("search", "AAPL")],
        Some(AT),
    );
    let why = format!("search is now-only on massive; nothing stored at {AT}");
    match hub.got(&g, &Policy::default()).block() {
        Err(ReadError::NotServed { reason, .. }) => assert!(reason.contains(&why), "{reason}"),
        other => panic!("search: {other:?}"),
    }
    let g = reference_get(
        DataProduct::Details,
        InstrumentClass::Equity,
        &["AAPL"],
        &[],
        Some(AT),
    );
    let why = format!("details is now-only on massive; nothing stored at {AT}");
    match hub.got(&g, &Policy::default()).block() {
        Err(ReadError::NotServed { reason, .. }) => assert!(reason.contains(&why), "{reason}"),
        other => panic!("details: {other:?}"),
    }
    assert!(
        !seen
            .try_iter()
            .any(|line| line.contains("/v3/reference/tickers")),
        "a past details read asks no vendor"
    );
}

/// A past `at` on a now-only provider answers the newest answer stored at or
/// before it, never asking the vendor; with none stored it is refused in the
/// now-only words.
#[test]
fn a_past_at_on_a_now_only_provider_answers_the_newest_stored_by_then() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = alpaca_store_hub(&rt, &store);
    let why = products::now_only_why(DataProduct::Instrument, taji_alpaca::provider(), T2);
    let refused = read_body(&hub, &instrument_at(T2), Some(taji_alpaca::provider())).block();
    assert!(
        matches!(&refused, Err(ReadError::NotServed { .. }))
            && format!("{refused:?}").contains(&why),
        "{refused:?}"
    );
    let key = instrument_key(T2);
    store.append(&key, T1, &asset("one")).expect("t1");
    store.append(&key, T3, &asset("three")).expect("t3");
    store.settled().expect("landed");
    let body = read_body(&hub, &instrument_at(T2), Some(taji_alpaca::provider()))
        .block()
        .expect("t1's answer");
    assert_eq!(body["rows"][0]["name"], "one", "{body}");
    assert_eq!(
        (body["source"].clone(), body["fetched_at_utc"].clone()),
        (json!("cache"), json!(T1))
    );
}

/// The lookahead guard: an answer stored after `at` never answers it.
#[test]
fn a_past_at_reads_no_answer_stored_after_it() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = alpaca_store_hub(&rt, &store);
    let key = instrument_key(T2);
    store.append(&key, T3, &asset("three")).expect("t3");
    store.settled().expect("landed");
    let refused = read_body(&hub, &instrument_at(T2), Some(taji_alpaca::provider())).block();
    assert!(
        format!("{refused:?}").contains(&products::now_only_why(
            DataProduct::Instrument,
            taji_alpaca::provider(),
            T2
        )),
        "{refused:?}"
    );
}

/// A past `details` read composes off each source's sub-answers stored by
/// then: the row knowable no later than `at`.
#[test]
fn a_past_details_read_composes_off_stored_sub_answers() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = alpaca_store_hub(&rt, &store);
    let key = instrument_key(T2);
    store.append(&key, T1, &asset("Apple")).expect("t1");
    store.append(&key, T3, &asset("later")).expect("t3");
    store.settled().expect("landed");
    let g = reference_get(
        DataProduct::Details,
        InstrumentClass::Equity,
        &["AAPL"],
        &[],
        Some(T2),
    );
    let rows = got_rows(hub.got(&g, &Policy::default()).block().expect("details"));
    assert_eq!(rows.num_rows(), 1);
    assert_eq!(text_column(&rows, "name"), [Some("Apple".into())]);
    let knowable = rows
        .column_by_name("knowable_utc")
        .unwrap()
        .as_any()
        .downcast_ref::<arrow::array::Int64Array>()
        .unwrap();
    assert_eq!(knowable.value(0), T1);
}

/// A store-only (replay) screener read at `at` answers the newest stored by
/// then, from the store.
#[test]
fn a_store_only_screener_read_answers_what_was_stored_at() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&rt, &store);
    let ask = Unit {
        product: DataProduct::Screener,
        asked: None,
        words: std::collections::BTreeMap::from([("scan".to_string(), "gainers".to_string())]),
        ..instrument_at(T2)
    };
    let key = products::key(&ask, taji_alpaca::provider());
    store
        .append(&key, T1, &json!({"rows": [{"symbol": "X"}]}))
        .expect("t1");
    store
        .append(&key, T3, &json!({"rows": [{"symbol": "Y"}]}))
        .expect("t3");
    store.settled().expect("landed");
    let replay = Policy {
        store_only: true,
        ..Policy::default()
    };
    let part = sole_part(hub.fetch_cut(&as_get(&ask), &replay).block()).expect("stored");
    assert_eq!(
        (part.source, part.fetched_at_utc),
        (Source::Store, Some(T1))
    );
    let Rows::Native(bodies) = &part.rows else {
        panic!("a native body");
    };
    assert_eq!(bodies[0]["rows"][0]["symbol"], "X", "{bodies:?}");
}

/// A row a source dates past `at` is cut; one knowable by then stays. A
/// statement is knowable the day after its filing.
#[test]
fn a_row_knowable_past_at_is_cut() {
    // 2024-01-15, between MSFT's two filings in the fake.
    const AT: i64 = 1_705_276_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let g = reference_get(
        DataProduct::Fundamentals,
        InstrumentClass::Equity,
        &["MSFT"],
        &[("kind", "income")],
        Some(AT),
    );
    let rows = got_rows(
        hub.got(&g, &Policy::default())
            .block()
            .expect("fundamentals"),
    );
    assert_eq!(
        rows.schema(),
        taji_brokerage::reference::fundamentals::schema()
    );
    let knowable = rows
        .column_by_name("knowable_utc")
        .unwrap()
        .as_any()
        .downcast_ref::<arrow::array::Int64Array>()
        .unwrap();
    assert!(!knowable.is_empty(), "the 2023-10-24 filing stays");
    assert!(
        knowable.iter().all(|k| k.is_some_and(|k| k <= AT)),
        "{knowable:?}"
    );
    let now = reference_get(
        DataProduct::Fundamentals,
        InstrumentClass::Equity,
        &["MSFT"],
        &[("kind", "income")],
        None,
    );
    let all = got_rows(
        hub.got(&now, &Policy::default())
            .block()
            .expect("fundamentals"),
    );
    assert!(
        all.num_rows() > rows.num_rows(),
        "the 2024-01-30 filing is cut at AT"
    );
}

/// A derived figure never reads a row the `at` cut removed: the fake's
/// 2022-09-30 revenue is 50B as first filed and 55B restated on 2024-01-30,
/// so MSFT's 2023-09-30 quarter grows 13.034% at 2024-01-15, 2.7582% after.
#[test]
fn a_derived_figure_never_reads_a_cut_row() {
    use arrow::array::{Array, AsArray, Decimal128Array};
    use arrow::datatypes::Date32Type;
    const AT: i64 = 1_705_276_800;
    // 2023-09-30 in days past 1970.
    const Q3_2023: i32 = 19_630;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let read = |at| {
        let g = reference_get(
            DataProduct::Fundamentals,
            InstrumentClass::Equity,
            &["MSFT"],
            &[("kind", "income")],
            at,
        );
        let rows = got_rows(
            hub.got(&g, &Policy::default())
                .block()
                .expect("fundamentals"),
        );
        let lines = rows.column_by_name("line").expect("line");
        let ends = rows.column_by_name("period_end_date").expect("end");
        let growth = rows.column_by_name("growth_pct").expect("growth_pct");
        let values = rows.column_by_name("value").expect("value");
        let dec =
            |c: &Decimal128Array, i| taji_brokerage::read::dec_at(c, i).map(|d| d.to_string());
        let revenue_q3 = (0..rows.num_rows())
            .find(|&i| {
                lines.as_string::<i32>().value(i) == "revenue"
                    && !ends.is_null(i)
                    && ends.as_primitive::<Date32Type>().value(i) == Q3_2023
            })
            .expect("MSFT 2023-09-30 revenue");
        let margin =
            (0..rows.num_rows()).find(|&i| lines.as_string::<i32>().value(i) == "net_margin");
        (
            dec(growth.as_primitive(), revenue_q3),
            margin.and_then(|i| dec(values.as_primitive(), i)),
        )
    };
    assert_eq!(read(Some(AT)).0.as_deref(), Some("13.034"));
    let (growth, margin) = read(None);
    assert_eq!(growth.as_deref(), Some("2.7582"));
    assert_eq!(margin.as_deref(), Some("39.4412"));
}

/// EDGAR over `answer(name, args)`, edgartools' functions stood in for, on a
/// budget of its own.
pub(crate) fn edgar_fake(
    answer: impl Fn(&str, &Value) -> Result<Value, taji_python::CallError> + Send + Sync + 'static,
) -> taji_edgar::Edgar {
    taji_edgar::Edgar::standin(
        taji_python::Worker::fake(move |_, name, args| answer(name, args)),
        None,
        (),
    )
}

/// What a stand-in answers a function it lacks.
pub(crate) fn no_function(name: &str) -> taji_python::CallError {
    taji_python::CallError::Python(format!("AttributeError: no {name}"))
}

/// The first-party sources with `edgar` in EDGAR's place.
fn builtin_with(edgar: Arc<taji_edgar::source::Edgar>) -> Vec<Arc<dyn plugin::Source>> {
    (Vendors::builtin().seat().0.into_iter())
        .map(|source| match source.facts().id {
            "edgar" => edgar.clone(),
            _ => source,
        })
        .collect()
}

/// A reference `Get` over `[from, to)` at `at`.
fn reference_span(
    product: DataProduct,
    symbols: &[&str],
    (from, to): (i64, i64),
    at: Option<i64>,
    words: &[(&str, &str)],
) -> Get {
    Get {
        from: Some(from),
        to,
        ..reference_get(product, InstrumentClass::Equity, symbols, words, at)
    }
}

/// `get/news`, `get/corporate_actions` and `get/screener` off Massive answer
/// rows on their schemas; news without symbols is the market's feed, newest
/// first.
#[test]
fn news_corporate_actions_and_screener_answer_typed_rows() {
    use taji_brokerage::reference::{corporate_actions, news, screener};
    const JAN_2: i64 = 1_704_153_600;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let day = (JAN_2, JAN_2 + 86_400);
    let get = |g: Get| got_rows(hub.got(&g, &Policy::default()).block().expect("rows"));
    let stories = get(reference_span(DataProduct::News, &["AAPL"], day, None, &[]));
    assert_eq!(stories.schema(), news::schema());
    assert_eq!(text_column(&stories, "id"), [Some("n1".into())]);
    let feed = get(reference_span(DataProduct::News, &[], day, None, &[]));
    assert_eq!(
        text_column(&feed, "id"),
        [Some("m2".into()), Some("m1".into())]
    );
    let actions = get(reference_span(
        DataProduct::CorporateActions,
        &["AAPL"],
        (JAN_2, JAN_2 + 30 * 86_400),
        None,
        &[],
    ));
    assert_eq!(actions.schema(), corporate_actions::schema());
    assert_eq!(text_column(&actions, "caev"), [Some("DVCA".into())]);
    let movers = get(reference_get(
        DataProduct::Screener,
        InstrumentClass::Equity,
        &[],
        &[("scan", "gainers")],
        None,
    ));
    assert_eq!(movers.schema(), screener::schema());
    assert_eq!(
        text_column(&movers, "symbol"),
        [Some("X".into()), Some("Y".into())]
    );
}

/// A dividend declared past `at` is cut, one declared before stays; a
/// screener asked at a past `at` refuses, now-only on Massive.
#[test]
fn a_corporate_action_declared_past_at_is_cut() {
    // 2024-01-10 10:00 New York: the late dividend is declared that day.
    const AT: i64 = 1_704_898_800;
    const JAN_1: i64 = 1_704_067_200;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let get = |at| {
        let g = reference_span(
            DataProduct::CorporateActions,
            &["MSFT"],
            (JAN_1, AT),
            at,
            &[],
        );
        got_rows(hub.got(&g, &Policy::default()).block().expect("actions"))
    };
    assert_eq!(text_column(&get(Some(AT)), "id"), [Some("early".into())]);
    assert_eq!(
        text_column(&get(None), "id"),
        [Some("early".into()), Some("late".into())]
    );
    let g = reference_get(
        DataProduct::Screener,
        InstrumentClass::Equity,
        &[],
        &[("scan", "gainers")],
        Some(AT),
    );
    match hub.got(&g, &Policy::default()).block() {
        Err(ReadError::NotServed { reason, .. }) => assert!(
            reason.contains(&format!(
                "screener is now-only on massive; nothing stored at {AT}"
            )),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
}

/// A clamped corporate actions page mints a cursor whose page is the rest.
#[test]
fn a_clamped_corporate_actions_page_pages_on() {
    const JAN_1: i64 = 1_704_067_200;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let g = Get {
        limit: Some(1),
        ..reference_span(
            DataProduct::CorporateActions,
            &["MSFT"],
            (JAN_1, JAN_1 + 30 * 86_400),
            None,
            &[],
        )
    };
    let now = taji_types::clock::now().as_second();
    let page = super::page(&*hub, &g, &Policy::default(), now)
        .block()
        .expect("a page")
        .expect("rows");
    let ids = |answer: &Answer| match &answer.parts[0].rows {
        Rows::Batch(batch) => text_column(batch, "id"),
        other => panic!("{other:?}"),
    };
    assert_eq!(ids(&page.answer), [Some("early".into())]);
    let cursor = page.cursor.expect("a clamped page's cursor");
    let next = super::next_page(&*hub, &cursor)
        .block()
        .expect("a live cursor")
        .expect("a page")
        .expect("rows");
    assert_eq!(ids(&next.answer), [Some("late".into())]);
    assert_eq!(next.cursor, None);
}

/// Massive's own 404 `NOT_FOUND` for an instrument is `not_listed`, not the
/// vendor's error and not a source that passes to the next provider.
#[test]
fn massive_refuses_an_unlisted_instrument() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let ask = massive_ask(
        DataProduct::Instrument,
        InstrumentClass::Equity,
        Some("ZZZZZ"),
        None,
        &[],
    );
    let refused = read_body(&hub, &ask, Some(taji_massive::provider())).block();
    assert!(
        matches!(&refused, Err(ReadError::NotListed { symbol, .. }) if symbol == "ZZZZZ"),
        "{refused:?}"
    );
}

/// Each product past bars answers `source: massive`, a trades span on the
/// repeat too; a past calendar `from` skips Massive.
#[test]
fn massive_serves_each_product_past_bars() {
    use InstrumentClass::{Equity, Future, Option as Opt};
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let trades = massive_ask(
        DataProduct::Trades,
        Equity,
        Some("AAPL"),
        Some((OPEN, OPEN + 60)),
        &[],
    );
    for _ in 0..2 {
        let part =
            sole_part(hub.fetch_cut(&as_get(&trades), &Policy::default()).block()).expect("trades");
        assert_eq!(part.source, Source::Vendor, "{part:?}");
        let events = arrow::array::AsArray::as_primitive::<arrow::datatypes::Int64Type>(
            &part.rows.batch().expect("a trades batch")["ts_event"],
        )
        .value(0);
        assert_eq!(events, (OPEN + 1) * 1_000_000_000);
    }
    let chain = massive_ask(
        DataProduct::Chains,
        Opt,
        Some("SPY"),
        None,
        &[("right", "put"), ("expiry", "2026-12-18")],
    );
    let part = sole_part(hub.fetch_cut(&as_get(&chain), &Policy::default()).block())
        .expect("massive's chain");
    let Some(Ok(rows)) = part.rows.batch().map(taji_brokerage::read::chain_rows) else {
        panic!("{part:?}");
    };
    assert_eq!(part.provider, Some(taji_massive::provider()));
    assert!(rows[0].open_interest.is_some(), "{rows:?}");
    let nbbo = massive_ask(DataProduct::Quotes, Equity, Some("AAPL"), None, &[]);
    let part = sole_part(hub.fetch_cut(&as_get(&nbbo), &Policy::default()).block())
        .expect("massive's quote");
    assert_eq!(part.provider, Some(taji_massive::provider()));
    // `p` is the bid and `P` the ask (`api.massive.com/openapi`).
    let batch = part.rows.batch().expect("a quotes batch");
    let side = |name: &str| {
        arrow::array::AsArray::as_primitive::<arrow::datatypes::Decimal128Type>(&batch[name])
            .value(0)
    };
    assert_eq!((side("bid"), side("ask")), (10_000_000_000, 11_000_000_000));
    for (ask, row) in [
        (
            massive_ask(DataProduct::Status, Future, Some("MNQZ26"), None, &[]),
            "/rows/0/market_event",
        ),
        (
            massive_ask(
                DataProduct::Search,
                Equity,
                None,
                None,
                &[("search", "apple")],
            ),
            "/rows/0/ticker",
        ),
        (
            massive_ask(DataProduct::Instrument, Equity, Some("AAPL"), None, &[]),
            "/rows/0/tradable",
        ),
    ] {
        let body = read_body(&hub, &ask, None)
            .block()
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", ask.product));
        assert_eq!(body["source"], "massive", "{:?}: {body}", ask.product);
        assert!(
            !body.pointer(row).unwrap_or(&Value::Null).is_null(),
            "{:?}: {body}",
            ask.product
        );
    }
}

/// Each reference product named on Massive answers `source: massive`, a range
/// product then `cache`; Benzinga without the add-on skips Massive, and a
/// `kind` or `scan` it has none of is the ask's 400.
#[test]
fn massive_serves_each_reference_product() {
    use InstrumentClass::{Crypto, Equity, Future, Index, Option as Opt};
    const JAN_2: i64 = 1_704_153_600;
    let month = Some((JAN_2, JAN_2 + 30 * 86_400));
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let named = Some(taji_massive::provider());
    for (ask, row) in [
        (
            massive_ask(DataProduct::Statistics, Future, Some("MNQZ26"), month, &[]),
            "/rows/0/settlement_price",
        ),
        (
            massive_ask(
                DataProduct::CorporateActions,
                Equity,
                Some("AAPL"),
                month,
                &[],
            ),
            "/rows/0/kind",
        ),
        (
            massive_ask(DataProduct::News, Equity, Some("AAPL"), month, &[]),
            "/rows/0/insights/0/sentiment",
        ),
    ] {
        for source in ["massive", "cache"] {
            let body = read_body(&hub, &ask, named)
                .block()
                .unwrap_or_else(|e| panic!("{:?}: {e:?}", ask.product));
            assert_eq!(body["source"], source, "{:?}: {body}", ask.product);
            assert!(
                !body.pointer(row).unwrap_or(&Value::Null).is_null(),
                "{:?}: {body}",
                ask.product
            );
        }
    }
    for (ask, row) in [
        (
            massive_ask(DataProduct::Statistics, Future, Some("MNQZ26"), None, &[]),
            "/rows/0/session/settlement_price",
        ),
        (
            massive_ask(
                DataProduct::Statistics,
                Opt,
                Some("SPY251219C00650000"),
                None,
                &[],
            ),
            "/rows/0/open_interest",
        ),
        (
            massive_ask(
                DataProduct::Fundamentals,
                Equity,
                Some("AAPL"),
                None,
                &[("kind", "ratios")],
            ),
            // The three statements in one body, the kernel's ratios off them.
            "/rows/2/net_cash_from_operating_activities",
        ),
        (
            massive_ask(DataProduct::Earnings, Equity, Some("AAPL"), None, &[]),
            "/rows/0/actual_eps",
        ),
        (
            massive_ask(
                DataProduct::Screener,
                Equity,
                None,
                None,
                &[("scan", "gainers")],
            ),
            "/rows/0/ts_utc",
        ),
        (
            massive_ask(
                DataProduct::Screener,
                Crypto,
                None,
                None,
                &[("scan", "all")],
            ),
            "/rows/0/ts_utc",
        ),
        (
            massive_ask(DataProduct::Screener, Index, None, None, &[]),
            "/rows/0/ts_utc",
        ),
        (
            massive_ask(
                DataProduct::Screener,
                Future,
                None,
                None,
                &[("scan", "all")],
            ),
            "/rows/0/ts_utc",
        ),
    ] {
        let body = read_body(&hub, &ask, named)
            .block()
            .unwrap_or_else(|e| panic!("{:?} {:?}: {e:?}", ask.product, ask.class));
        assert_eq!(body["source"], "massive", "{:?}: {body}", ask.product);
        assert!(
            !body.pointer(row).unwrap_or(&Value::Null).is_null(),
            "{:?} {:?}: {body}",
            ask.product,
            ask.class
        );
    }
    let refused = read_body(
        &hub,
        &massive_ask(DataProduct::Earnings, Equity, Some("MSFT"), None, &[]),
        named,
    )
    .block();
    assert!(
        matches!(&refused, Err(ReadError::NotServed { skipped, .. }) if skipped.iter().map(|s| s.provider).eq([taji_massive::provider()])),
        "Benzinga without the add-on: {refused:?}"
    );
    for ask in [
        massive_ask(
            DataProduct::Fundamentals,
            Equity,
            Some("AAPL"),
            None,
            &[("kind", "ratings")],
        ),
        massive_ask(
            DataProduct::Screener,
            Equity,
            None,
            None,
            &[("scan", "hot")],
        ),
        massive_ask(
            DataProduct::Screener,
            Index,
            None,
            None,
            &[("scan", "gainers")],
        ),
    ] {
        let refused = read_body(&hub, &ask, named).block();
        assert!(
            matches!(&refused, Err(ReadError::BadAsk { .. })),
            "{:?}: {refused:?}",
            ask.words
        );
    }
}

/// A native read is one part, its provider the server's and its one row the
/// body the product door answers.
#[test]
fn a_native_read_answers_the_doors_body_with_its_provider() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let ask = massive_ask(
        DataProduct::Earnings,
        InstrumentClass::Equity,
        Some("AAPL"),
        None,
        &[],
    );
    let named = Some(taji_massive::provider());
    let (_tmp, apart) = self::store();
    let mut door = hub
        .answered(
            &as_get(&ask),
            &ask,
            named,
            None,
            &apart,
            (&Paid::default(), false),
        )
        .block()
        .map_err(|(_, refused)| refused)
        .expect("the door's body");
    let pinned = Policy {
        provider: named,
        ..Policy::default()
    };
    let mut part = sole_part(hub.fetch_cut(&as_get(&ask), &pinned).block()).expect("the read");
    assert_eq!(part.provider, named);
    // The two reads may straddle a second.
    door["fetched_at_utc"] = Value::Null;
    if let Rows::Native(bodies) = &mut part.rows {
        bodies[0]["fetched_at_utc"] = Value::Null;
    }
    assert_eq!(part.rows, Rows::Native(vec![door]));
}

/// A `trades` span is read through: two identical reads
/// are two fetches, and the store holds nothing of either.
#[test]
fn a_trades_span_is_read_through_and_never_stored() {
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, seen) = massive_hub_seen(&rt, dir.path());
    let ask = as_get(&massive_ask(
        DataProduct::Trades,
        InstrumentClass::Equity,
        Some("AAPL"),
        Some((OPEN, OPEN + 60)),
        &[],
    ));
    let pinned = Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    };
    for _ in 0..2 {
        let part = sole_part(hub.fetch_cut(&ask, &pinned).block()).expect("the read");
        assert_eq!(part.source, Source::Vendor);
    }
    let fetches = seen
        .try_iter()
        .filter(|line| line.contains("/v3/trades/AAPL"))
        .count();
    assert_eq!(fetches, 2);
    let held: Vec<String> = std::fs::read_dir(dir.path().join("store/products"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("_trades_"))
        .collect();
    assert!(held.is_empty(), "{held:?}");
}

/// An unpinned tick span over New York days goes down the stitch: its part
/// names the run holding rows, and pinned the same span names none.
#[test]
fn an_unpinned_tick_span_over_days_names_its_segments() {
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let g = Get {
        from: Some(OPEN),
        to: OPEN + 2 * DAY,
        ..reference_get(
            DataProduct::Trades,
            InstrumentClass::Equity,
            &["AAPL"],
            &[],
            None,
        )
    };
    let part = |policy: &Policy| {
        let answer = hub.get(&g, policy, OPEN + 7 * DAY).block();
        let answer = answer.expect("an answer").expect("no miss");
        answer.parts.into_iter().next().expect("a part")
    };
    let stitched = part(&Policy::default());
    assert!(stitched.count > 0, "{stitched:?}");
    assert_eq!(stitched.provider, Some(taji_massive::provider()));
    let run: Vec<_> = stitched
        .segments
        .iter()
        .map(|s| (s.provider, s.from_utc))
        .collect();
    assert_eq!(run, [(taji_massive::provider(), OPEN)]);
    assert_eq!(part(&massive()).segments, []);
}

/// `get/trades` and `get/quotes` over a span answer their ticks' rows, each
/// at the vendor's instant, and take an `at`.
#[test]
fn a_tick_span_gets_typed_rows() {
    use arrow::array::{AsArray, Decimal128Array};
    use arrow::datatypes::Int64Type;
    use taji_brokerage::read::{dec_at, quotes_schema, trades_schema};
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let pinned = Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    };
    let get = |product, to, at| {
        let g = Get {
            from: Some(OPEN),
            to,
            ..reference_get(product, InstrumentClass::Equity, &["AAPL"], &[], at)
        };
        got_rows(hub.got(&g, &pinned).block().expect("ticks"))
    };
    let dec = |batch: &arrow::array::RecordBatch, column: &str| {
        dec_at(
            batch[column]
                .as_any()
                .downcast_ref::<Decimal128Array>()
                .unwrap(),
            0,
        )
    };
    let trades = get(DataProduct::Trades, OPEN + 60, None);
    assert_eq!(trades.schema(), trades_schema());
    assert_eq!(
        (
            trades.num_rows(),
            dec(&trades, "price"),
            dec(&trades, "size")
        ),
        (1, Some("1.5".parse().unwrap()), Some("2".parse().unwrap()))
    );
    assert_eq!(
        trades["ts_event"].as_primitive::<Int64Type>().value(0),
        1_704_205_801_000_000_000
    );
    assert_eq!(trades["symbol"].as_string::<i32>().value(0), "AAPL");
    let quotes = get(DataProduct::Quotes, OPEN + 60, None);
    assert_eq!(quotes.schema(), quotes_schema());
    assert_eq!(
        (
            quotes.num_rows(),
            dec(&quotes, "bid"),
            dec(&quotes, "ask_size")
        ),
        (1, Some("1.4".parse().unwrap()), Some("4".parse().unwrap()))
    );
    let micros = quotes["ts"]
        .as_any()
        .downcast_ref::<arrow::array::TimestampMicrosecondArray>()
        .unwrap();
    assert_eq!(micros.value(0), 1_704_205_802_000_000);
    // Received at its own second, the print is known at a span's `at`.
    let at = OPEN + 60;
    assert_eq!(get(DataProduct::Trades, at, Some(at)).num_rows(), 1);
}

/// Massive over the fake vendor for a `trades` read with `quotes`: AAPL's
/// quotes one page, MSFT's clamped at four pages (its last second, 6, then
/// dropped), TSLA's refused; each the trades of its comment.
fn massive_quoted(line: &str) -> (u16, &'static str) {
    let path = line.split(' ').nth(1).unwrap_or_default();
    let page = |cursor: &str| path.contains(&format!("cursor={cursor}"));
    if path.starts_with("/v3/trades/AAPL?") {
        // 1.50 @1, 1.52 @2, 1.58 @4, 1.52 @5, 1.55 @6 seconds past 09:30.
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205801000000000,"price":1.5,"size":1},{"sip_timestamp":1704205802000000000,"price":1.52,"size":1},{"sip_timestamp":1704205804000000000,"price":1.58,"size":1},{"sip_timestamp":1704205805000000000,"price":1.52,"size":1},{"sip_timestamp":1704205806000000000,"price":1.55,"size":1}]}"#,
        )
    } else if path.starts_with("/v3/quotes/AAPL?") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205803000000000,"bid_price":1.5,"ask_price":1.6,"bid_size":1,"ask_size":1}]}"#,
        )
    } else if path.starts_with("/v3/trades/MSFT?") {
        // @1, @3, @5, @7.
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205801000000000,"price":1.5,"size":1},{"sip_timestamp":1704205803000000000,"price":1.52,"size":1},{"sip_timestamp":1704205805000000000,"price":1.58,"size":1},{"sip_timestamp":1704205807000000000,"price":1.6,"size":1}]}"#,
        )
    } else if path.starts_with("/v3/quotes/MSFT?") && page("3") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205806000000000,"bid_price":1.5,"ask_price":1.6}],"next_url":"https://api.massive.com/v3/quotes/MSFT?cursor=4"}"#,
        )
    } else if path.starts_with("/v3/quotes/MSFT?") && page("2") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205804000000000,"bid_price":1.5,"ask_price":1.6}],"next_url":"https://api.massive.com/v3/quotes/MSFT?cursor=3"}"#,
        )
    } else if path.starts_with("/v3/quotes/MSFT?") && page("1") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205803000000000,"bid_price":1.5,"ask_price":1.6}],"next_url":"https://api.massive.com/v3/quotes/MSFT?cursor=2"}"#,
        )
    } else if path.starts_with("/v3/quotes/MSFT?") {
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205802000000000,"bid_price":1.5,"ask_price":1.6}],"next_url":"https://api.massive.com/v3/quotes/MSFT?cursor=1"}"#,
        )
    } else if path.starts_with("/v3/trades/TSLA?") {
        // 1.50 @1, 1.52 @2.
        (
            200,
            r#"{"results":[{"sip_timestamp":1704205801000000000,"price":1.5,"size":1},{"sip_timestamp":1704205802000000000,"price":1.52,"size":1}]}"#,
        )
    } else if path.starts_with("/v3/quotes/TSLA?") {
        (500, r#"{"status":"ERROR","message":"quotes are down"}"#)
    } else {
        massive_products(line)
    }
}

/// Each row's `(side, side_by)`.
type Sides = Vec<(Option<i64>, Option<String>)>;

/// `symbol`'s `trades` over a minute from 09:30 with `quotes=true`, through
/// the hub on [`massive_quoted`]: its part and its [`Sides`].
fn quoted_trades(symbol: &str) -> (Part, Sides) {
    use arrow::array::AsArray;
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, _) = massive_hub_on(&rt, dir.path(), massive_quoted);
    let g = Get {
        from: Some(OPEN),
        to: OPEN + 60,
        ..reference_get(
            DataProduct::Trades,
            InstrumentClass::Equity,
            &[symbol],
            &[("quotes", "true")],
            None,
        )
    };
    let answer = hub.get(&g, &Policy::default(), OPEN + 7 * DAY).block();
    let answer = answer.expect("an answer").expect("no miss");
    let part = answer.parts.into_iter().next().expect("a part");
    let batch = part.rows.batch().expect("a batch");
    let side = batch["side"].as_primitive::<arrow::datatypes::Int64Type>();
    let by = batch["side_by"].as_string::<i32>();
    let sides = side
        .iter()
        .zip(by.iter())
        .map(|(side, by)| (side, by.map(str::to_string)))
        .collect();
    (part, sides)
}

/// A `trades` span with `quotes` sides each print by the quote standing at
/// it off the same span's quotes: the tick rule before the first quote and
/// at its mid.
#[test]
fn a_trades_span_with_quotes_sides_each_print_by_the_standing_quote() {
    let (part, sides) = quoted_trades("AAPL");
    let by = |side: i64, by: &str| (Some(side), Some(by.to_string()));
    assert_eq!(
        sides,
        [
            (None, None),
            by(1, "tick"),
            by(1, "quote"),
            by(-1, "quote"),
            by(1, "tick"),
        ],
        "{part:?}"
    );
    assert!(!part.clamped, "{part:?}");
}

/// A clamped quotes page cuts the trades after its last whole second, and
/// the part is `clamped`, paging on from the last print kept.
#[test]
fn a_clamped_quotes_page_cuts_the_trades() {
    const OPEN: i64 = 1_704_205_800;
    let (part, sides) = quoted_trades("MSFT");
    assert_eq!(sides.len(), 2, "{part:?}");
    assert!(part.clamped, "{part:?}");
    assert_eq!(part.through_utc, Some(OPEN + 4), "{part:?}");
}

/// A quotes read refused leaves the span stated-else-tick, its `summary`
/// `warnings` saying why.
#[test]
fn a_refused_quotes_read_is_a_warning_beside_tick_sides() {
    let (part, sides) = quoted_trades("TSLA");
    assert_eq!(
        sides,
        [(None, None), (Some(1), Some("tick".to_string()))],
        "{part:?}"
    );
    let batch = part.rows.batch().expect("a batch");
    let said = taji_brokerage::read::meta::of(batch, taji_brokerage::read::meta::SUMMARY);
    let said: Value = serde_json::from_str(said.expect("a summary")).expect("JSON");
    let warning = said["warnings"][0].as_str().unwrap_or_default();
    assert!(warning.starts_with("quotes not read"), "{said}");
}

/// A native read the store answers is `Store`: a reused now answer and a
/// held span alike.
#[test]
fn a_cached_native_read_names_the_store() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let pinned = Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    };
    const OPEN: i64 = 1_704_205_800;
    for (ask, cached) in [
        (
            massive_ask(
                DataProduct::Earnings,
                InstrumentClass::Equity,
                Some("AAPL"),
                None,
                &[],
            ),
            Source::Store,
        ),
        (
            massive_ask(
                DataProduct::News,
                InstrumentClass::Equity,
                Some("AAPL"),
                Some((OPEN, OPEN + 60)),
                &[],
            ),
            Source::Store,
        ),
    ] {
        let sources: Vec<Source> = (0..2)
            .map(|_| {
                let source = sole_part(hub.fetch_cut(&as_get(&ask), &pinned).block())
                    .expect("the read")
                    .source;
                hub.store.settled().expect("landed");
                source
            })
            .collect();
        assert_eq!(sources, [Source::Vendor, cached], "{:?}", ask.product);
    }
}

/// An earnings span is a stored range of typed rows: asked again it is the
/// store's, and a store-only read inside it answers its rows, as only a held
/// range does. A symbol the vendor refuses is in `missing`.
#[test]
fn an_earnings_span_is_a_typed_stored_range() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let now = taji_types::clock::now().as_second();
    let span = |from: i64, to: i64| {
        span_get(
            DataProduct::Earnings,
            InstrumentClass::Equity,
            &[SYMBOL, "MSFT"],
            (from, to),
        )
    };
    const JAN_1: i64 = 1_704_067_200;
    const MAR_1: i64 = 1_709_251_200;
    let asked = span(JAN_1, MAR_1);
    let read = |g: &Get, policy: &Policy| {
        let answer = hub.get(g, policy, now).block();
        hub.store.settled().expect("landed");
        answer.expect("an answer").expect("rows")
    };
    for source in [Source::Vendor, Source::Store] {
        let answer = read(&asked, &Policy::default());
        assert_eq!(answer.parts.len(), 1, "{answer:?}");
        let part = &answer.parts[0];
        assert_eq!(
            (part.symbol.clone(), part.source, part.count),
            (Some(item(SYMBOL)), source, 1),
            "{part:?}"
        );
        assert!(part.rows.batch().is_some(), "Arrow: {part:?}");
        let missing: Vec<String> = answer
            .missing
            .iter()
            .map(|m| m.symbol.to_string())
            .collect();
        assert_eq!(missing, ["equity:MSFT"]);
    }
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    let inside = read(&span(JAN_1 + 14 * 86_400, JAN_1 + 45 * 86_400), &held);
    let part = &inside.parts[0];
    assert_eq!((part.symbol.clone(), part.count), (Some(item(SYMBOL)), 1));
    let batch = part.rows.batch().expect("rows");
    assert_eq!(text_column(batch, "symbol"), [Some(SYMBOL.to_string())]);
}

/// A `dry_run` native read names where it would answer from, as the read
/// does: the vendor for a range not held, the store once it is. A
/// `store_only` read of the held range answers unpinned or pinned to its
/// provider; pinned to another, it is a miss.
#[test]
fn a_held_range_is_priced_and_read_from_the_store_on_its_provider_alone() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    const OPEN: i64 = 1_704_205_800;
    let ask = as_get(&massive_ask(
        DataProduct::News,
        InstrumentClass::Equity,
        Some("AAPL"),
        Some((OPEN, OPEN + 60)),
        &[],
    ));
    let massive = Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    };
    let dry = Policy {
        dry_run: true,
        ..massive
    };
    let source = |policy: &Policy| {
        let source = sole_part(hub.fetch_cut(&ask, policy).block()).map(|part| part.source);
        hub.store.settled().expect("landed");
        source
    };
    assert_eq!(source(&dry), Ok(Source::Vendor));
    assert_eq!(source(&massive), Ok(Source::Vendor));
    assert_eq!(source(&dry), Ok(Source::Store));

    let held = |provider| {
        source(&Policy {
            provider,
            store_only: true,
            ..Policy::default()
        })
    };
    assert_eq!(held(None), Ok(Source::Store));
    assert_eq!(held(Some(taji_massive::provider())), Ok(Source::Store));
    let elsewhere = held(Some(taji_alpaca::provider()));
    assert!(
        matches!(elsewhere, Err(ReadError::NotServed { .. })),
        "{elsewhere:?}"
    );
}

/// A hotlist's `dry_run` names the store once the provider's scan answered
/// it, as the read does: priced in the scan's words, the key it is held by.
#[test]
fn a_held_hotlist_is_priced_from_the_store() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let ask = as_get(&massive_ask(
        DataProduct::Screener,
        InstrumentClass::Equity,
        None,
        None,
        &[("list", "percent_change_gainers")],
    ));
    let massive = Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    };
    let dry = Policy {
        dry_run: true,
        ..massive
    };
    let source = |policy: &Policy| {
        let source = sole_part(hub.fetch_cut(&ask, policy).block()).map(|part| part.source);
        hub.store.settled().expect("landed");
        source
    };
    assert_eq!(source(&dry), Ok(Source::Vendor));
    assert_eq!(source(&massive), Ok(Source::Vendor));
    assert_eq!(source(&massive), Ok(Source::Store));
    assert_eq!(source(&dry), Ok(Source::Store));
}

/// A `dry_run` native read prices the ask, rows none: a free provider's
/// quote is 0.
#[test]
fn a_dry_run_native_read_answers_its_cost_and_no_rows() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let ask = massive_ask(
        DataProduct::Earnings,
        InstrumentClass::Equity,
        Some("AAPL"),
        None,
        &[],
    );
    let priced = Policy {
        provider: Some(taji_massive::provider()),
        dry_run: true,
        ..Policy::default()
    };
    let part = sole_part(hub.fetch_cut(&as_get(&ask), &priced).block()).expect("the price");
    assert_eq!(
        (part.provider, part.cost_usd, part.count, part.rows),
        (
            Some(taji_massive::provider()),
            Some(Decimal::ZERO),
            0,
            Rows::Native(Vec::new())
        )
    );
}

/// A price the vendor refuses is that provider's refusal (the wire's 502), not
/// a symbol no source lists.
#[test]
fn a_dry_run_the_vendor_refuses_names_the_provider() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = databento_unlinked(&rt, dir.path());
    hub.link_probed(taji_databento::provider(), Some(&pass));
    let ask = Get {
        class: Some(InstrumentClass::Option),
        ..Get::new(
            DataProduct::Chains,
            Vec::new(),
            taji_types::clock::now().as_second(),
        )
    };
    let priced = Policy {
        provider: Some(taji_databento::provider()),
        dry_run: true,
        ..Policy::default()
    };
    let refused = hub.fetch_cut(&ask, &priced).block();
    assert!(
        matches!(
            &refused,
            Err(ReadError::Vendor {
                provider: p,
                ..
            }) if *p == taji_databento::provider()
        ),
        "{refused:?}"
    );
}

/// An unpinned `dry_run` of a root's listing `contracts` holds is free off the
/// store, as the read answers it, though Databento is linked first.
#[test]
fn a_dry_run_of_a_held_listing_is_free() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, pass) = databento_unlinked(&rt, dir.path());
    hub.link_probed(taji_databento::provider(), Some(&pass));
    let now = taji_types::clock::now().as_second();
    let ask = Get {
        class: Some(InstrumentClass::Future),
        words: [("contracts".to_string(), "MNQ".to_string())].into(),
        ..Get::new(DataProduct::Search, Vec::new(), now)
    };
    let unit = Unit {
        product: DataProduct::Search,
        class: InstrumentClass::Future,
        asked: None,
        from: None,
        to: Some(now),
        limit: None,
        words: ask.words.clone(),
        refresh: false,
    };
    super::contracts::through(&hub.store, &unit, true, now, || async {
        Ok(
            json!({"provider": "databento", "source": "databento", "rows": [
                {"symbol": "MNQZ6", "expiry": "2099-12-18", "facts": {"multiplier": "2"}},
            ]}),
        )
    })
    .block()
    .expect("the listing kept");
    hub.store.settled().expect("landed");
    let dry = Policy {
        dry_run: true,
        ..Policy::default()
    };
    let part = sole_part(hub.fetch_cut(&ask, &dry).block()).expect("the price");
    assert_eq!(
        (part.cost_usd, part.source),
        (Some(Decimal::ZERO), Source::Store)
    );
}

/// A `kind` Massive has none of, unnamed, skips it for the next provider that
/// takes it; named on Massive, or with nothing else linked, it is the ask's 400.
#[test]
fn a_kind_massive_lacks_falls_through_to_robinhood() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let store = hub.store.clone();
    let ask = massive_ask(
        DataProduct::Fundamentals,
        InstrumentClass::Equity,
        Some("AAPL"),
        None,
        &[("kind", "financials")],
    );
    let refused = read_body(&hub, &ask, None).block();
    assert!(
        matches!(&refused, Err(ReadError::BadAsk { .. })),
        "no linked provider takes it: {refused:?}"
    );
    lock(&hub.wanted).push(taji_robinhood::provider());
    assert_eq!(
        hub.linked(),
        [taji_massive::provider(), taji_robinhood::provider()]
    );
    // Robinhood's answer stored and reusable, so the read asks no grant.
    let now = taji_types::clock::now().as_second();
    store
        .append(
            &products::key(&ask, taji_robinhood::provider()),
            now,
            &json!({"rows": [{"ts_utc": now, "revenue": 1.0}]}),
        )
        .expect("a stored answer");
    store.settled().expect("landed");
    let body = read_body(&hub, &ask, None)
        .block()
        .expect("robinhood answers");
    assert_eq!(body["provider"], "robinhood-agentic", "{body}");
    let refused = read_body(&hub, &ask, Some(taji_massive::provider())).block();
    assert!(
        matches!(&refused, Err(ReadError::BadAsk { .. })),
        "named on massive: {refused:?}"
    );
}

/// Robinhood first, a `kind` or a `scan` it has none of is skipped for Massive:
/// `income` is no Robinhood kind, and `gainers` no scan id of the user's.
#[test]
fn robinhood_first_passes_a_kind_or_scan_it_lacks_to_massive() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    lock(&hub.wanted).insert(0, taji_robinhood::provider());
    for (product, symbol, word) in [
        (DataProduct::Fundamentals, Some("AAPL"), ("kind", "income")),
        (DataProduct::Screener, None, ("scan", "gainers")),
    ] {
        let ask = massive_ask(product, InstrumentClass::Equity, symbol, None, &[word]);
        let lifted = Policy {
            prefer: Some(taji_robinhood::provider()),
            ..Policy::default()
        };
        let body = sole_body(hub.fetch_cut(&as_get(&ask), &lifted).block())
            .unwrap_or_else(|e| panic!("{word:?}: {e:?}"));
        assert_eq!(body["provider"], "massive", "{word:?}: {body}");
    }
}

/// A screener answer is held whole and served cut to each ask's `limit`.
#[test]
fn a_screener_is_held_whole_and_served_to_its_limit() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let scan = |limit| products::Unit {
        limit: Some(limit),
        ..massive_ask(
            DataProduct::Screener,
            InstrumentClass::Equity,
            None,
            None,
            &[("scan", "gainers")],
        )
    };
    for (limit, source, rows) in [(1, "massive", 1), (2, "cache", 2), (1, "cache", 1)] {
        let body = read_body(&hub, &scan(limit), Some(taji_massive::provider()))
            .block()
            .expect("a screener");
        assert_eq!(body["source"], source, "{body}");
        assert_eq!(
            body["rows"].as_array().map(Vec::len),
            Some(rows),
            "limit {limit}: {body}"
        );
    }
}

/// A point cut to `limit` is a top-N: equity `scan=all` answers `limit` rows,
/// and no cursor follows, so it is never `clamped`.
#[test]
fn a_point_cut_to_its_limit_is_never_clamped() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    for limit in [1, 2] {
        let ask = products::Unit {
            limit: Some(limit),
            ..massive_ask(
                DataProduct::Screener,
                InstrumentClass::Equity,
                None,
                None,
                &[("scan", "all")],
            )
        };
        let body = read_body(&hub, &ask, Some(taji_massive::provider()))
            .block()
            .expect("the market");
        assert_eq!(body["rows"].as_array().map(Vec::len), Some(limit), "{body}");
        assert_ne!(body["clamped"], true, "limit {limit}: {body}");
    }
}

/// The router's `instrument` read (a `future:` item, no span) is a dated contract's:
/// Databento named for it answers `not_served` before any key or vendor, so
/// the read stays TradeStation's.
#[test]
fn the_routers_instrument_read_never_reaches_symbology() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    lock(&hub.wanted).push(taji_databento::provider());
    let ask = Unit {
        product: DataProduct::Instrument,
        class: InstrumentClass::Future,
        asked: Some("future:ESZ26".parse().unwrap()),
        from: None,
        to: None,
        limit: None,
        words: std::collections::BTreeMap::new(),
        refresh: false,
    };
    let answered = read_body(&hub, &ask, Some(taji_databento::provider())).block();
    assert!(
        matches!(answered, Err(ReadError::NotServed { .. })),
        "{answered:?}"
    );
    assert_eq!(
        instrument(
            &*hub,
            taji_databento::provider(),
            InstrumentClass::Future,
            "ESZ26"
        )
        .block(),
        None
    );
}

/// A now read never waits on the store's one writer: a history fetch held it
/// across its vendor call, so the router's cold `instrument` ran past its bound
/// behind a chart's history.
#[test]
fn an_instrument_read_does_not_wait_on_a_history_fetch() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = Hub::stored(
        vec![(
            taji_alpaca::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        runtime.handle().clone(),
        store,
    );
    super::assets::keep(
        &hub.store,
        taji_alpaca::provider(),
        &[json!({"symbol": SYMBOL, "tradable": true})],
        taji_types::clock::now().as_second(),
    )
    .expect("the roster is held");
    hub.store.settled().expect("landed");
    // What a chart's history now holds across its vendor call.
    let writer = hub
        .store
        .fetching(&Series {
            symbol: SYMBOL.to_string(),
            class: InstrumentClass::Equity,
            interval: Interval::Daily,
            adjustment: Adjustment::SplitSpinoff,
            provider: taji_alpaca::provider(),
            session: EquitySession::Regular,
        })
        .claim(&[(i64::MIN, i64::MAX)])
        .expect("an unclaimed series");
    let (sent, answer) = std::sync::mpsc::channel();
    let reader = Arc::clone(&hub);
    let reading = std::thread::spawn(move || {
        let _ = sent.send(
            instrument(
                &*reader,
                taji_alpaca::provider(),
                InstrumentClass::Equity,
                SYMBOL,
            )
            .block(),
        );
    });
    let answered = answer.recv_timeout(fake::HANG);
    drop(writer);
    reading.join().expect("the reader");
    assert_eq!(
        answered
            .expect("answered while a history held the writer")
            .map(|row| row["tradable"].clone()),
        Some(json!(true))
    );
}

/// A Schwab candle answer for `[from, from + n minutes)`.
fn schwab_candles(from: i64, n: i64) -> serde_json::Value {
    serde_json::json!({
        "symbol": SYMBOL,
        "empty": false,
        "candles": (0..n).map(|i| serde_json::json!({
            "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 100,
            "datetime": (from + i * 60) * 1000,
        })).collect::<Vec<_>>(),
    })
}

/// 1m AAPL off Schwab's `pricehistory` (wiremock, never the vendor): bought
/// once and stored under `schwab`, then the store's alone.
#[test]
fn schwab_minute_bars_are_bought_once_then_cached() {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    // 2024-01-02 14:30 UTC, the open.
    let from = 1_704_205_800;
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .and(query_param("symbol", SYMBOL))
            .and(query_param("frequencyType", "minute"))
            .respond_with(ResponseTemplate::new(200).set_body_json(schwab_candles(from, 60)))
            .expect(1)
            .mount(&server)
            .await;
        server
    });
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(
        taji_schwab::provider(),
        Arc::new(taji_schwab::SchwabBars::new(taji_schwab::fake::loopback(
            &server.uri(),
        ))),
    );
    let ask = HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::OneMinute,
        from,
        to: from + 3_600,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    };
    let bought = read_one(&hub, &ask, Some(taji_schwab::provider())).expect("schwab answers");
    assert_eq!(
        (bought.source, bought.provider, bars_of(&bought).len()),
        (Source::Vendor, Some(taji_schwab::provider()), 60)
    );
    store.settled().expect("landed");
    let held = read_one(&hub, &ask, Some(taji_schwab::provider())).expect("the store answers");
    assert_eq!((held.source, bars_of(&held).len()), (Source::Store, 60));
    drop(hub);
    runtime.block_on(server.verify());
}

/// Index, future (dated and continuous) and option 1m bars off Schwab's
/// `pricehistory` (wiremock, never the vendor), each in Schwab's spelling:
/// bought once and stored under `schwab`, then the store's alone.
#[test]
fn schwab_index_future_and_option_bars_are_bought_once_then_cached() {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    // 2024-01-02 14:30 UTC, the open.
    let from = 1_704_205_800;
    let asks = [
        ("index:$SPX", "$SPX"),
        ("future:ESZ26", "/ESZ26"),
        ("continuous:@ES", "/ES"),
        ("option:AAPL261218C00250000", "AAPL  261218C00250000"),
    ];
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .and(query_param("symbols", "/ESZ26"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "/ESZ26": {"reference": {"futureIsActive": true}},
            })))
            .mount(&server)
            .await;
        for (_, spelled) in asks {
            let mut answer = schwab_candles(from, 60);
            answer["symbol"] = spelled.into();
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/pricehistory"))
                .and(query_param("symbol", spelled))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .expect(1)
                .mount(&server)
                .await;
        }
        server
    });
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(
        taji_schwab::provider(),
        Arc::new(taji_schwab::SchwabBars::new(schwab_on(&server))),
    );
    for (item, _) in asks {
        let ask = HistoryAsk {
            item: it(item),
            timeframe: Timeframe::OneMinute,
            from,
            to: from + 3_600,
            adjustment: Adjustment::SplitSpinoff,
            session: EquitySession::Regular,
            limit: None,
        };
        let bought = read_one(&hub, &ask, Some(taji_schwab::provider())).expect("schwab answers");
        assert_eq!(
            (bought.source, bought.provider, bars_of(&bought).len()),
            (Source::Vendor, Some(taji_schwab::provider()), 60),
            "{item}"
        );
        store.settled().expect("landed");
        let held = read_one(&hub, &ask, Some(taji_schwab::provider())).expect("the store answers");
        assert_eq!(
            (held.source, bars_of(&held).len()),
            (Source::Store, 60),
            "{item}"
        );
    }
    drop(hub);
    runtime.block_on(server.verify());
}

/// A join's candidate read behind is a read at the instant it runs, never at
/// its asking read's: a spine slower than a minute left a now-only provider's
/// candidate a past read, refused, so the store held nothing to fill from.
#[test]
fn a_read_behind_is_at_its_own_now() {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/instruments"))
            .and(query_param("projection", "symbol-search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "instruments": [{"symbol": "AAPL", "assetType": "EQUITY"}],
            })))
            .mount(&server)
            .await;
        server
    });
    let client = taji_schwab::fake::loopback(&server.uri());
    let (_tmp, store) = store();
    let hub = Hub::sourced(
        vec![(
            taji_schwab::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        taji_schwab::fake::over(Vendors::builtin().seat().0, client),
        runtime.handle().clone(),
        store,
    );
    let now = taji_types::clock::now().as_second();
    let ask = |to| Get {
        class: Some(InstrumentClass::Equity),
        ..Get::new(
            DataProduct::Instrument,
            vec!["equity:AAPL".parse().unwrap()],
            to,
        )
    };
    let pinned = Policy {
        provider: Some(taji_schwab::provider()),
        ..Policy::default()
    };
    let mut landed = hub.landed();
    // The asking read began ten minutes before its candidate runs.
    assert_eq!(
        hub.behind(DataProduct::Earnings, &ask(now - 600), &pinned),
        Behind::Running
    );
    runtime
        .block_on(async { tokio::time::timeout(fake::HANG, landed.recv()).await })
        .expect("a landing")
        .expect("a product");
    assert_eq!(
        hub.behind(DataProduct::Earnings, &ask(now - 600), &pinned),
        Behind::Done
    );
    hub.store.settled().expect("landed");
    let held = Policy {
        store_only: true,
        ..pinned
    };
    let part = sole_part(hub.fetch_cut(&ask(now), &held).block()).expect("the store holds it");
    assert_eq!(part.source, Source::Store);
}

/// Each REST product in Schwab's `READS` answers through the hub off
/// wiremock (never the vendor), its live quotes route to Schwab, and its live
/// 1m bars open on Schwab's stream client for an equity, never an index.
#[test]
fn schwab_reads_answer_through_the_hub_off_wiremock() {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        let answer = |at: &str, body: serde_json::Value| {
            Mock::given(method("GET"))
                .and(path(at.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
        };
        answer(
            "/marketdata/v1/quotes",
            serde_json::json!({"AAPL": {"assetMainType": "EQUITY", "realtime": true,
                "quote": {"lastPrice": 190.5, "bidPrice": 190.4, "askPrice": 190.6}}}),
        )
        .mount(&server)
        .await;
        answer(
            "/marketdata/v1/chains",
            serde_json::json!({"underlyingPrice": 190.5, "callExpDateMap": {"2026-12-18:78": {
                "200.0": [{"symbol": "AAPL  261218C00200000", "bidPrice": 4.0}]}}, "putExpDateMap": {}}),
        )
        .mount(&server)
        .await;
        answer(
            "/marketdata/v1/movers/EQUITY_ALL",
            serde_json::json!({"screeners": [{"symbol": "NVDA", "description": "Nvidia", "last": 120.0,
                "change": 2.5, "direction": "up", "totalVolume": 9000}]}),
        )
        .mount(&server)
        .await;
        for projection in ["symbol-search", "desc-search"] {
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/instruments"))
                .and(query_param("projection", projection))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "instruments": [{"symbol": "AAPL", "description": "Apple Inc", "cusip": "000000AA0",
                        "exchange": "NASDAQ", "assetType": "EQUITY", "fundamental": {"peRatio": 30.1}}],
                })))
                .mount(&server)
                .await;
        }
        server
    });
    let client = taji_schwab::fake::loopback(&server.uri());
    let hub = Hub::sourced(
        vec![(
            taji_schwab::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        taji_schwab::fake::over(Vendors::builtin().seat().0, client),
        runtime.handle().clone(),
        Store::temp(),
    );
    let ask = |product, class, symbol: Option<&str>, words: &[(&str, &str)]| Unit {
        product,
        class,
        asked: symbol.map(item),
        from: None,
        to: None,
        limit: None,
        words: words
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        refresh: false,
    };
    let read = |ask: &Unit| {
        let named = Some(taji_schwab::provider());
        let policy = Policy {
            provider: named,
            ..Policy::default()
        };
        let part = sole_part(hub.fetch_cut(&as_get(ask), &policy).block())
            .unwrap_or_else(|e| panic!("{:?} {:?}: {e:?}", ask.product, ask.class));
        match ask.product {
            DataProduct::Quotes => {
                let row = quoted(&part);
                json!({ "last": row.last })
            }
            DataProduct::Chains if part.rows.batch().is_some() => chain_json(&part),
            _ => match part.rows {
                Rows::Native(mut rows) if !rows.is_empty() => rows.swap_remove(0),
                rows => panic!("{:?}: {rows:?}", ask.product),
            },
        }
    };
    let quote = read(&ask(
        DataProduct::Quotes,
        InstrumentClass::Equity,
        Some("AAPL"),
        &[],
    ));
    assert_eq!(quote["last"], "190.5", "{quote}");
    let chain = read(&ask(
        DataProduct::Chains,
        InstrumentClass::Option,
        Some("AAPL"),
        &[("expiry", "2026-12-18")],
    ));
    assert_eq!(
        chain["rows"][0]["contract"], "AAPL261218C00200000",
        "{chain}"
    );
    assert_eq!(chain["spot"], 190.5, "{chain}");
    let movers = read(&ask(
        DataProduct::Screener,
        InstrumentClass::Equity,
        None,
        &[],
    ));
    assert_eq!(movers["rows"][0]["symbol"], "NVDA", "{movers}");
    let found = read(&ask(
        DataProduct::Search,
        InstrumentClass::Equity,
        None,
        &[("search", "apple")],
    ));
    assert_eq!(found["rows"][0]["cusip"], "000000AA0", "{found}");
    let listed = read(&ask(
        DataProduct::Instrument,
        InstrumentClass::Equity,
        Some("AAPL"),
        &[],
    ));
    assert_eq!(listed["rows"][0]["exchange"], "NASDAQ", "{listed}");

    let handle = runtime.handle().clone();
    *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, _, tx| {
        Ok(handle
            .spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            })
            .abort_handle())
    }));
    for (class, product, symbol) in [
        (InstrumentClass::Equity, DataProduct::Quotes, "AAPL"),
        (InstrumentClass::Index, DataProduct::Quotes, "$SPX"),
        (InstrumentClass::Future, DataProduct::Quotes, "ESZ26"),
        (
            InstrumentClass::Option,
            DataProduct::Depth,
            "AAPL261218C00200000",
        ),
    ] {
        let ticks = hub
            .stream(
                &StreamAsk {
                    product,
                    ..quote_ask(class, symbol)
                },
                &lagged(),
            )
            .expect("served");
        assert_eq!(ticks.provider(), taji_schwab::provider());
    }
    let Err(ReadError::NotServed { skipped, .. }) = attach(&hub, "AAPL", Policy::default()) else {
        panic!("no probe, no bars");
    };
    assert_eq!(
        skipped
            .iter()
            .map(|s| (s.provider, s.reason.as_str()))
            .collect::<Vec<_>>(),
        [(
            taji_schwab::provider(),
            "your plan for equity is unknown, so it does not stream"
        )]
    );
    hub.seat_grants(
        taji_schwab::provider(),
        taji_databento::source::plan(&[(InstrumentClass::Equity, Access::Realtime)]),
    );
    assert!(attach(&hub, "AAPL", Policy::default()).is_ok());
    let refused = attach(&hub, "$SPX", Policy::default()).err();
    assert!(
        refused
            .as_ref()
            .is_some_and(|e| reason(e).starts_with("no linked provider streams index bars")),
        "{refused:?}"
    );
}

/// A seated Schwab client over `server`, its token already held.
fn schwab_on(server: &wiremock::MockServer) -> taji_schwab::SchwabClient {
    taji_schwab::fake::loopback(&server.uri())
}

/// A `first` search answers off the first vendor to
/// answer, the next's rows in its 50 ms, while the first-ranked one's ask is
/// still open, never answered.
#[test]
fn a_first_search_answers_off_the_first_vendor_to_answer() {
    use std::io::BufRead;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    // The first-ranked vendor: each ask read whole, held open and never answered.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let silent = format!("http://{}", listener.local_addr().expect("its address"));
    let (held, holding) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = std::io::BufReader::new(&mut stream);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                line.clear();
            }
            if held.send(stream).is_err() {
                break;
            }
        }
    });
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let answering = runtime.block_on(async {
        let answering = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/instruments"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(50))
                    .set_body_json(serde_json::json!({"instruments": [
                        {"symbol": "AAPL", "description": "Apple Inc", "assetType": "EQUITY"}
                    ]})),
            )
            .mount(&answering)
            .await;
        answering
    });
    let client = schwab_on(&answering);
    let hub = Hub::sourced(
        vec![
            (
                taji_schwab::provider(),
                FakeStream::new() as Arc<dyn LiveStream>,
            ),
            (
                taji_tradestation::provider(),
                FakeStream::new() as Arc<dyn LiveStream>,
            ),
        ],
        taji_schwab::fake::over(tradestation_on(&silent), client),
        runtime.handle().clone(),
        Store::temp(),
    );
    let g = Get {
        class: Some(InstrumentClass::Equity),
        words: [("search".to_string(), "AAP".to_string())].into(),
        ..Get::new(
            DataProduct::Search,
            Vec::new(),
            taji_types::clock::now().as_second(),
        )
    };
    let ranked = hub.source(
        &g,
        products::Span::History,
        InstrumentClass::Equity,
        &Policy::default(),
    );
    assert_eq!(
        ranked.ok().and_then(|order| order.first().copied()),
        Some(taji_tradestation::provider())
    );
    // An exact read asks no vendor: it takes the store's first-open cost off the clock.
    let exact = Get {
        words: [
            ("search".to_string(), "AAP".to_string()),
            ("exact".to_string(), "1".to_string()),
        ]
        .into(),
        ..g.clone()
    };
    runtime
        .block_on(hub.fetch_cut(&exact, &Policy::default()))
        .expect("the exact read");
    let first = Policy {
        first: true,
        ..Policy::default()
    };
    let read = runtime.block_on(hub.fetch_cut(&g, &first));
    let part = sole_part(read).expect("an answer");
    let Rows::Native(bodies) = &part.rows else {
        panic!("{part:?}")
    };
    assert_eq!(bodies[0]["provider"], "schwab", "{}", bodies[0]);
    assert_eq!(bodies[0]["rows"][0]["symbol"], "AAPL", "{}", bodies[0]);
    // A hang guard on an ask the walk always sends.
    let asked = holding
        .recv_timeout(Duration::from_secs(60))
        .expect("the first-ranked was asked");
    asked.set_nonblocking(true).expect("nonblocking");
    let open = asked.peek(&mut [0u8; 1]);
    assert!(
        open.as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock),
        "answered only once the first-ranked ask closed: {open:?}"
    );
}

/// A typing pause's full read after its `first` read asks no vendor again:
/// each answer the first read's asks landed, the late one's too, is the store's.
#[test]
fn a_full_search_after_its_first_reuses_every_answer_the_first_landed() {
    use arrow::array::AsArray;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (schwab, tradestation) = runtime.block_on(async {
        let schwab = MockServer::start().await;
        // Its symbol search and its description search.
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/instruments"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(50))
                    .set_body_json(serde_json::json!({"instruments": [
                        {"symbol": "AAPL", "description": "Apple Inc", "assetType": "EQUITY"}
                    ]})),
            )
            .expect(2)
            .mount(&schwab)
            .await;
        let tradestation = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v2/data/symbols/suggest/AAP"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(150))
                    .set_body_json(serde_json::json!([
                        {"Name": "AAPU", "Category": "Stock", "Description": "Direxion AAPL Bull"}
                    ])),
            )
            .expect(1)
            .mount(&tradestation)
            .await;
        (schwab, tradestation)
    });
    let client = schwab_on(&schwab);
    let hub = Hub::sourced(
        vec![
            (
                taji_schwab::provider(),
                FakeStream::new() as Arc<dyn LiveStream>,
            ),
            (
                taji_tradestation::provider(),
                FakeStream::new() as Arc<dyn LiveStream>,
            ),
        ],
        taji_schwab::fake::over(tradestation_on(&tradestation.uri()), client),
        runtime.handle().clone(),
        Store::temp(),
    );
    // The candidates are store reads: a loaded machine must not make one late.
    *lock(&hub.search_candidates) = fake::HANG;
    // Each read at its own now: one cut at the first's would drop rows landing after it.
    let read = |policy: &Policy| {
        let now = taji_types::clock::now().as_second();
        let g = Get {
            class: Some(InstrumentClass::Equity),
            words: [("search".to_string(), "AAP".to_string())].into(),
            ..Get::new(DataProduct::Search, Vec::new(), now)
        };
        runtime.block_on(super::reference::answer(&*hub, &g, policy, now))
    };
    let first = Policy {
        first: true,
        ..Policy::default()
    };
    read(&first).expect("the first read");
    // The first read answers before each vendor has: wait for both landings,
    // the first-ranked one's pull pending until its second ask answers.
    runtime.block_on(settle("each vendor's answer landed", || {
        hub.store.pull_rows().is_ok_and(|rows| {
            [taji_schwab::provider(), taji_tradestation::provider()]
                .iter()
                .all(|p| (rows.iter()).any(|row| row.provider == p.wire() && row.status == "ok"))
        })
    }));
    // A pull row is logged before its rows' queued write lands.
    hub.store
        .settled()
        .expect("the late answers' writes landed");
    let full = read(&Policy::default()).expect("the full read");
    let batch = full.parts[0].rows.batch().expect("rows");
    let symbols = batch
        .column_by_name("symbol")
        .expect("symbols")
        .as_string::<i32>();
    let mut found: Vec<&str> = (0..batch.num_rows()).map(|i| symbols.value(i)).collect();
    found.sort_unstable();
    assert_eq!(found, ["AAPL", "AAPU"], "{full:?}");
    runtime.block_on(async {
        schwab.verify().await;
        tradestation.verify().await;
    });
}

/// The bind probe seats each answered class's flag as its grant, and a probe
/// that fails seats nothing and keeps the last.
#[tokio::test]
async fn the_schwab_probe_seats_the_flags_and_a_failure_keeps_the_last() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/marketdata/v1/quotes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "AAPL": {"assetMainType": "EQUITY", "realtime": false},
            "/ES": {"assetMainType": "FUTURE", "realtime": true},
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_schwab::provider()], None);
    let (client, cx) = (schwab_on(&server), hub.cx(taji_schwab::provider()));
    taji_schwab::source::probe_tier(&cx, &client)
        .await
        .expect("answered");
    let access = |class| hub.grants().access(taji_schwab::provider(), class, None);
    assert_eq!(
        access(InstrumentClass::Equity),
        Some(Access::Delayed { late_s: 900 })
    );
    assert_eq!(access(InstrumentClass::Future), Some(Access::Realtime));
    assert_eq!(access(InstrumentClass::Index), None);
    assert!(taji_schwab::source::probe_tier(&cx, &client).await.is_err());
    assert_eq!(
        access(InstrumentClass::Equity),
        Some(Access::Delayed { late_s: 900 })
    );
}

/// A Schwab quote now through `Hub::fetch` is a quote and a trade: the last
/// trade at `tradeTime` (ms) in ns, a `-999` side no side.
#[test]
fn a_schwab_quote_now_is_a_quote_and_a_trade() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "AAPL": {"assetMainType": "EQUITY", "realtime": true, "quote": {
                    "lastPrice": 190.5, "lastSize": 100, "tradeTime": 1_790_000_000_123_i64,
                    "bidPrice": -999.0, "askPrice": 190.6, "askSize": 4,
                    "quoteTime": 1_790_000_001_000_i64}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        server
    });
    let client = schwab_on(&server);
    let hub = Hub::sourced(
        vec![(
            taji_schwab::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        taji_schwab::fake::over(Vendors::builtin().seat().0, client),
        runtime.handle().clone(),
        Store::temp(),
    );
    let ask = Get::new(
        DataProduct::Quotes,
        vec!["equity:AAPL".parse().unwrap()],
        taji_types::clock::now().as_second(),
    );
    let policy = Policy {
        provider: Some(taji_schwab::provider()),
        ..Policy::default()
    };
    let part = sole_part(hub.fetch_cut(&ask, &policy).block()).expect("a quote");
    let row = quoted(&part);
    // The book at 1_790_000_001 s, the print 877 ms before it.
    assert_eq!(
        (row.last, row.last_ts),
        (
            Some(rust_decimal::Decimal::new(1905, 1)),
            Some(1_790_000_000_123_000)
        ),
        "{row:?}"
    );
    assert_eq!(
        (row.bid, row.ask, row.ts),
        (
            None,
            Some(rust_decimal::Decimal::new(1906, 1)),
            1_790_000_001_000_000
        ),
        "{row:?}"
    );
    assert_eq!(row.delayed, Some(false));
    drop(hub);
    runtime.block_on(server.verify());
}

/// Schwab's own words ride their parameters through the hub (wiremock,
/// never the vendor): the movers' sort and frequency, one instruments
/// projection, an instrument by CUSIP, the option and future calendars, and
/// `configurations`; the chain words it once had alone are no word of its.
#[test]
fn schwab_words_ride_their_parameters_through_the_hub() {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        let ok = |body: serde_json::Value| ResponseTemplate::new(200).set_body_json(body);
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .and(query_param("symbols", "SPY"))
            .respond_with(ok(serde_json::json!({
                "SPY": {"assetMainType": "EQUITY", "realtime": true,
                    "quote": {"lastPrice": 500.0}, "fundamental": {"peRatio": 25.0}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/movers/$SPX"))
            .and(query_param("sort", "PERCENT_CHANGE_UP"))
            .and(query_param("frequency", "5"))
            .respond_with(ok(serde_json::json!({"screeners": [{"symbol": "NVDA"}]})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/instruments"))
            .and(query_param("projection", "symbol-regex"))
            .respond_with(ok(serde_json::json!({"instruments": [{"symbol": "AAPL"}]})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/instruments/000000AA0"))
            .respond_with(ok(serde_json::json!({"instruments": [
                {"symbol": "AAPL", "cusip": "000000AA0", "exchange": "NASDAQ"}]})))
            .expect(1)
            .mount(&server)
            .await;
        server
    });
    let client = schwab_on(&server);
    let hub = Hub::sourced(
        vec![(
            taji_schwab::provider(),
            FakeStream::new() as Arc<dyn LiveStream>,
        )],
        taji_schwab::fake::over(Vendors::builtin().seat().0, client),
        runtime.handle().clone(),
        Store::temp(),
    );
    let ask = |product, class, symbol: Option<&str>, words: &[(&str, &str)]| Unit {
        product,
        class,
        asked: symbol.map(item),
        from: None,
        to: None,
        limit: None,
        words: words
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        refresh: false,
    };
    let read = |ask: &Unit| {
        let named = Some(taji_schwab::provider());
        let policy = Policy {
            provider: named,
            ..Policy::default()
        };
        let part = sole_part(hub.fetch_cut(&as_get(ask), &policy).block())
            .unwrap_or_else(|e| panic!("{:?} {:?}: {e:?}", ask.product, ask.class));
        match ask.product {
            DataProduct::Quotes => {
                let row = quoted(&part);
                json!({ "last": row.last })
            }
            _ => match part.rows {
                Rows::Native(mut rows) if !rows.is_empty() => rows.swap_remove(0),
                rows => panic!("{:?}: {rows:?}", ask.product),
            },
        }
    };
    let quote = read(&ask(
        DataProduct::Quotes,
        InstrumentClass::Equity,
        Some("SPY"),
        &[],
    ));
    assert_eq!(quote["last"], "500", "{quote}");
    let movers = read(&ask(
        DataProduct::Screener,
        InstrumentClass::Equity,
        None,
        &[
            ("scan", "$SPX"),
            ("sort", "percent_change_up"),
            ("frequency", "5"),
        ],
    ));
    assert_eq!(movers["rows"][0]["symbol"], "NVDA", "{movers}");
    let found = read(&ask(
        DataProduct::Search,
        InstrumentClass::Equity,
        None,
        &[("search", "AA.*"), ("projection", "symbol_regex")],
    ));
    assert_eq!(found["rows"][0]["symbol"], "AAPL", "{found}");
    let listed = read(&ask(
        DataProduct::Instrument,
        InstrumentClass::Equity,
        Some("AAPL"),
        &[("cusip", "000000AA0")],
    ));
    assert_eq!(listed["rows"][0]["cusip"], "000000AA0", "{listed}");
    drop(hub);
    runtime.block_on(server.verify());
}

/// Tradovate's reference data off its REST bodies (the pinned OpenAPI's
/// `Contract`, `ContractMaturity`, `Product`, `ProductSession`,
/// `ProductMargin`, `ProductFeeParamsResponse`, `Exchange`, `Currency`), on
/// the seated session: the search rows, the instrument row, and the repeat
/// read off the store.
#[test]
fn tradovate_serves_a_futures_search_and_instrument_on_the_seated_session() {
    use products::Unit;
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let (front, next, later) = (
        crate::quarterly::quarterly(0),
        crate::quarterly::quarterly(1),
        crate::quarterly::quarterly(2),
    );
    let (id, expiry) = (front.id("MNQ"), front.expiry().to_string());
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let server = runtime.block_on(MockServer::start());
    let answer = |verb: &str, at: &str, query: &[(&str, &str)], body: Value| {
        let mut mock = Mock::given(method(verb)).and(path(format!("/v1{at}")));
        for (key, value) in query {
            mock = mock.and(query_param(*key, *value));
        }
        runtime.block_on(
            mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server),
        );
    };
    answer(
        "POST",
        "/auth/accesstokenrequest",
        &[],
        json!({"accessToken": "t1", "expirationTime": "2099-01-01T00:00:00Z", "userId": 7, "name": "u"}),
    );
    answer(
        "GET",
        "/contract/suggest",
        &[("t", "MNQ"), ("l", "25")],
        json!([
            {"id": 3570, "name": front.local("MNQ"), "contractMaturityId": 52_000},
            {"id": 3571, "name": next.local("MNQ"), "contractMaturityId": 52_001},
        ]),
    );
    let product = json!({
        "id": 1500, "name": "MNQ", "currencyId": 1, "productType": "Futures",
        "description": "Micro E-mini NASDAQ-100", "exchangeId": 2, "contractGroupId": 3,
        "status": "ReadyToTrade", "valuePerPoint": 2, "priceFormatType": "Decimal",
        "priceFormat": -2, "tickSize": 0.25,
    });
    runtime.block_on(
        Mock::given(method("GET"))
            .and(path("/v1/product/find"))
            .and(query_param("name", "MNQ"))
            .respond_with(ResponseTemplate::new(200).set_body_json(product.clone()))
            .expect(1)
            .mount(&server),
    );
    answer(
        "GET",
        "/exchange/item",
        &[("id", "2")],
        json!({"id": 2, "name": "CME"}),
    );
    answer(
        "GET",
        "/contract/find",
        &[("name", &front.local("MNQ"))],
        json!({"id": 3570, "name": front.local("MNQ"), "contractMaturityId": 52_000}),
    );
    answer(
        "GET",
        "/contractMaturity/item",
        &[("id", "52000")],
        json!({
            "id": 52_000, "productId": 1500, "expirationMonth": front.ym().parse::<u32>().unwrap(),
            "expirationDate": format!("{expiry}T14:30:00Z"),
            "firstIntentDate": format!("{expiry}T14:30:00Z"),
            "isFront": true,
        }),
    );
    answer("GET", "/product/item", &[("id", "1500")], product);
    answer(
        "GET",
        "/productSession/deps",
        &[("masterid", "1500")],
        json!([{
            "id": 1500, "openTime": {"hour": 16, "minute": 30}, "startTime": {"hour": 17, "minute": 0},
            "stopTime": {"hour": 16, "minute": 0}, "closeTime": {"hour": 16, "minute": 29},
            "sundayOpenTime": {"hour": 17, "minute": 0},
        }]),
    );
    answer(
        "GET",
        "/contractMargin/deps",
        &[("masterid", "3570")],
        json!([]),
    );
    answer(
        "GET",
        "/productMargin/ldeps",
        &[("masterids", "1500")],
        json!([
            {"id": 1, "initialMargin": 3000, "maintenanceMargin": 2700, "timestamp": "2026-09-01T00:00:00Z"},
            {"id": 2, "initialMargin": 3500.5, "maintenanceMargin": 3182, "timestamp": "2026-10-01T00:00:00Z"},
        ]),
    );
    runtime.block_on(
        Mock::given(method("POST"))
            .and(path("/v1/contract/getproductfeeparams"))
            .and(body_json(json!({"productIds": [1500]})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"params": [{
                "productId": 1500, "clearingFee": 0.19, "clearingCurrencyId": 1,
                "exchangeFee": 0.35, "exchangeCurrencyId": 1, "nfaFee": 0.02, "nfaCurrencyId": 1,
                "brokerageFee": 0, "ipFee": 0, "commission": 0.39, "orderRoutingFee": 0,
                "dayMargin": 100, "nightMargin": 3500.5,
            }]})))
            .mount(&server),
    );
    answer(
        "GET",
        "/currency/item",
        &[("id", "1")],
        json!({"id": 1, "name": "USD"}),
    );
    runtime.block_on(
        Mock::given(method("GET"))
            .and(path("/v1/contract/find"))
            .and(query_param("name", "MNQM7"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server),
    );

    // `facts` reads `hub`'s own store, apart from the one `reads` answers off.
    let base = format!("{}/v1", server.uri());
    let (_held, held) = self::store();
    let hub = Hub::stored(Vec::new(), runtime.handle().clone(), held);
    let _seated = tradovate_seated(&hub, &base, "p");
    assert!(hub.linked().contains(&taji_tradovate::provider()));
    let (_tmp, store) = self::store();
    let reads = Hub::stored(Vec::new(), runtime.handle().clone(), store);
    let _reading = tradovate_seated(&reads, &base, "p");
    let ask = |product, symbol: Option<&str>, words: &[(&str, &str)]| Unit {
        product,
        class: InstrumentClass::Future,
        asked: symbol.map(item),
        from: None,
        to: None,
        limit: None,
        words: words
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    };
    let named = Some(taji_tradovate::provider());
    let found = read_body(
        &reads,
        &ask(DataProduct::Search, None, &[("search", "MNQ")]),
        named,
    )
    .block()
    .expect("the search");
    assert_eq!(
        found["rows"],
        json!([
            {"symbol": id, "class": "future", "exchange": "CME", "description": "Micro E-mini NASDAQ-100", "product": "MNQ"},
            {"symbol": next.id("MNQ"), "class": "future", "exchange": "CME", "description": "Micro E-mini NASDAQ-100", "product": "MNQ"},
        ]),
        "{found}"
    );
    let instrument = ask(DataProduct::Instrument, Some(&id), &[]);
    for source in ["tradovate", "cache"] {
        let body = read_body(&reads, &instrument, named)
            .block()
            .expect("the instrument");
        assert_eq!(body["source"], source, "{body}");
        let mut row = body["rows"][0].clone();
        row["ts_utc"] = Value::Null;
        assert_eq!(
            row,
            json!({
                "ts_utc": null, "symbol": id, "exchange": "CME", "currency": "USD",
                "expiry": expiry, "contract_month": front.ym(),
                "facts": {"multiplier": "2", "ticks": [{"from": "0", "increment": "0.25"}],
                          "first_notice": expiry},
                "is_front": true,
                "tradable": null, "trading_hours": "17:00-16:00", "sunday_open": "17:00",
                "liquid_hours": null, "time_zone": "America/Chicago",
                "initial_margin": 3500.5, "maintenance_margin": 3182, "day_margin": 100,
                "night_margin": 3500.5,
                "fees": {"clearing": 0.19, "exchange": 0.35, "nfa": 0.02, "brokerage": 0,
                         "ip": 0, "commission": 0.39, "order_routing": 0},
                "trades_as": format!("future:{id}"), "until": expiry,
            }),
            "{body}"
        );
    }
    let unlisted = read_body(
        &reads,
        &ask(DataProduct::Instrument, Some(&later.id("MNQ")), &[]),
        named,
    )
    .block();
    assert!(unlisted.is_err(), "{unlisted:?}");

    // `facts` reads the row its own store files: one vendor read a session.
    let finds = || {
        runtime
            .block_on(server.received_requests())
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == "/v1/contract/find")
            .count()
    };
    let before = finds();
    let mnq = taji_brokerage::Instrument::of_symbol(&id).expect("a dated future");
    for _ in 0..2 {
        let facts = facts(&*hub, &mnq, named).block();
        assert_eq!(facts.multiplier, Some(Decimal::TWO));
        assert_eq!(facts.first_notice, Some(front.expiry()), "{facts:?}");
        hub.store.settled().expect("landed");
    }
    assert_eq!(finds() - before, 1, "one contract/find for two reads");
}

/// An unseated hub reads nothing off Tradovate and never logs in: the
/// session is the bound row's, never the hub's own.
#[test]
fn an_unseated_hub_reads_no_tradovate_and_never_logs_in() {
    use products::Unit;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let server = runtime.block_on(MockServer::start());
    runtime.block_on(
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server),
    );
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    let ask = Unit {
        product: DataProduct::Instrument,
        class: InstrumentClass::Future,
        asked: Some("future:MNQZ26".parse().unwrap()),
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    };
    let source = hub.plugin(taji_tradovate::provider()).expect("registered");
    let cx = hub.cx(taji_tradovate::provider());
    assert!(matches!(
        plugin::Source::raw_read(&*source, &cx, &ask).block(),
        Some(Err(VendorError::NoStoredCredentials))
    ));
    assert!(matches!(
        read_body(&hub, &ask, Some(taji_tradovate::provider())).block(),
        Err(ReadError::NotLinked {
            provider: p,
            ..
        }) if p == taji_tradovate::provider()
    ));
    assert!(matches!(
        read_body(&hub, &ask, None).block(),
        Err(ReadError::NotServed { .. })
    ));
    runtime.block_on(server.verify());
}

/// A Tradovate session on `base`, as a bound row's arm holds one: its login
/// of `password` admitted under the paper record into `hub`'s table toward
/// `base`'s host. The hub reads on it while it is held.
fn tradovate_seated(hub: &Hub, base: &str, password: &str) -> Arc<taji_tradovate::Session> {
    let typed = [
        ("name", "u"),
        ("password", password),
        ("cid", "7"),
        ("sec", "s"),
    ];
    let record = crate::creds::login_record(&typed, None);
    tradovate_admitted(hub, Env::Paper, base, &record)
}

/// [`tradovate_seated`] on `record`, under `env`'s record.
fn tradovate_admitted(
    hub: &Hub,
    env: Env,
    base: &str,
    record: &str,
) -> Arc<taji_tradovate::Session> {
    let hosts = [crate::creds::url_host(base)];
    crate::creds::admit_login_link(hub.egress(), taji_tradovate::venue(), env, record, &hosts);
    let name = crate::config::key_record(env, taji_tradovate::venue()).expect("a record");
    let login = hub
        .egress()
        .login(taji_tradovate::venue().wire(), name)
        .expect("admitted");
    taji_tradovate::Session::shared(base, login, None)
}

/// As today's Taji (`seated`): a held Tradovate session links
/// after the rows' venues and before EDGAR, Yahoo last; with none held it
/// is not linked. A row of every venue, booted on the open vault or unlocked
/// after a locked boot, alike: a Tradovate row wants nothing. A Tradovate
/// relink on the login sealed moves neither the order nor the session held.
#[test]
fn a_tradovate_session_links_after_the_rows_venues_and_before_edgar() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let rows = [
        (Brokerage::of(taji_tradovate::venue()), false),
        (Brokerage::of(taji_schwab::venue()), true),
        (Brokerage::of(taji_ibkr::venue()), false),
        (Brokerage::of(taji_robinhood::venue()), true),
        (Brokerage::of(taji_tradestation::venue()), false),
        (Brokerage::of(taji_alpaca::venue()), false),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (brokerage, live))| {
        crate::accounts::mint(
            dir.path(),
            None,
            brokerage,
            live,
            &format!("R{n}"),
            "",
            "row",
        )
        .expect("the row")
    })
    .collect::<Vec<_>>();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let typed = [("name", "u"), ("password", "p"), ("cid", "7"), ("sec", "s")];
    let sealed = crate::creds::login_record(&typed, None);
    let id = taji_secrets::ProviderId::new(taji_tradovate::venue().wire()).expect("an id");
    pass.store(&id, &SecretBytes::from_slice(sealed.as_bytes()))
        .expect("the login sealed");
    let base = "http://127.0.0.1:9/v1/linked-order";
    let library = Arc::new(edgar_fake(|name, _| Err(no_function(name))));
    let seats = || {
        let edgar = Arc::new(taji_edgar::source::Edgar::over(library.clone()));
        let mut sources = yahoo_over(builtin_with(edgar), unasked_yahoo());
        sources.push(keyless_tail());
        (sources, Vendors::builtin().seat().1)
    };
    let keyless = |hub: &Hub| hub.seat_asked();
    let order = |hub: &Hub, held: bool| {
        let mut order = vec![
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_robinhood::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
        ];
        if held {
            order.push(taji_tradovate::provider());
        }
        order.extend([
            taji_edgar::provider(),
            cboe_daily::provider(),
            taji_yahoo::provider(),
        ]);
        assert_eq!(hub.seated(), order, "held {held}");
        assert_eq!(hub.linked(), order, "held {held}");
    };

    let hub = booted_over(&rt, dir.path(), Some(&pass), &rows, seats());
    keyless(&hub);
    order(&hub, false);
    let session = tradovate_admitted(&hub, Env::Paper, base, &sealed);
    order(&hub, true);
    hub.relink_venue(taji_tradovate::venue(), Some(&pass));
    order(&hub, true);
    let login = (hub.egress().login(
        taji_tradovate::venue().wire(),
        taji_tradovate::venue().wire(),
    ))
    .expect("the sealed login");
    let held = taji_tradovate::Session::of(&login).expect("held");
    assert!(Arc::ptr_eq(&held, &session));

    for held in [false, true] {
        let hub = booted_over(&rt, dir.path(), None, &[], seats());
        keyless(&hub);
        let _session = held.then(|| tradovate_admitted(&hub, Env::Paper, base, &sealed));
        hub.unlocked(Some(&pass));
        order(&hub, held);
    }
}

/// One session per login: the hub's Tradovate reads ride the session a
/// bound row's arm holds, the paper login's first, on its user budget; with
/// it gone, the live login's.
#[test]
fn tradovate_reads_ride_the_paper_session_first() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let vendor = || {
        let server = rt.block_on(MockServer::start());
        for (verb, at, body) in [
            (
                "POST",
                "/v1/auth/accesstokenrequest",
                json!({"accessToken": "t1", "expirationTime": "2099-01-01T00:00:00Z", "userId": 7, "name": "u"}),
            ),
            ("GET", "/v1/contract/suggest", json!([])),
        ] {
            rt.block_on(
                Mock::given(method(verb))
                    .and(path(at))
                    .respond_with(ResponseTemplate::new(200).set_body_json(body))
                    .mount(&server),
            );
        }
        server
    };
    let (demo, live) = (vendor(), vendor());
    let typed = [("name", "u"), ("password", "p"), ("cid", "7"), ("sec", "s")];
    let record = crate::creds::login_record(&typed, None);
    let base = |server: &MockServer| format!("{}/v1", server.uri());
    let paper = tradovate_admitted(&hub, Env::Paper, &base(&demo), &record);
    let _live = tradovate_admitted(&hub, Env::Live, &base(&live), &record);
    let ask = Unit {
        product: DataProduct::Search,
        class: InstrumentClass::Future,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::from([("search".to_string(), "MNQ".to_string())]),
        refresh: true,
    };
    let source = hub
        .plugin(taji_tradovate::provider())
        .expect("registered")
        .clone();
    let cx = hub.cx(taji_tradovate::provider());
    let heard = |server: &MockServer| {
        (rt.block_on(server.received_requests())
            .expect("recorded")
            .iter())
        .filter(|r| r.url.path() == "/v1/contract/suggest")
        .count()
    };
    let read = || {
        let raw = rt.block_on(plugin::Source::raw_read(&*source, &cx, &ask));
        assert!(matches!(raw, Some(Ok(_))), "{raw:?}");
    };
    read();
    assert_eq!(
        (heard(&demo), heard(&live)),
        (1, 0),
        "the paper session first"
    );
    drop(paper);
    read();
    assert_eq!((heard(&demo), heard(&live)), (1, 1), "then the live one");
}

/// Tradovate's source is registered, but boot and an unlock seat it no more
/// than Yahoo: its session is its arm's to seat.
#[test]
fn tradovate_is_registered_but_left_to_its_arm() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    assert!(hub.plugin(taji_tradovate::provider()).is_ok());
    let registered = hub.registered();
    assert!(
        !registered.contains(&taji_tradovate::provider()),
        "{registered:?}"
    );
    assert!(
        !registered.contains(&taji_yahoo::provider()),
        "{registered:?}"
    );
}

/// As today's Taji: no hub read touches the vault, so with it
/// locked in place a held Tradovate session reads on; with none held a read
/// refuses as before and the vendor hears nothing.
#[test]
fn a_vault_locked_in_place_leaves_tradovate_reading_on_its_held_session() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(MockServer::start());
    for (verb, at, body) in [
        (
            "POST",
            "/v1/auth/accesstokenrequest",
            json!({"accessToken": "t1", "expirationTime": "2099-01-01T00:00:00Z", "userId": 7, "name": "u"}),
        ),
        ("GET", "/v1/contract/suggest", json!([])),
    ] {
        rt.block_on(
            Mock::given(method(verb))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server),
        );
    }
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass) = locked_hub(&rt, dir.path(), Vendors::builtin().seat().0);
    hub.unlocked(Some(&pass));
    pass.lock();
    let tradovate = taji_tradovate::provider();
    let source = hub.plugin(tradovate).expect("registered").clone();
    let cx = hub.cx(tradovate);
    let ask = Unit {
        product: DataProduct::Search,
        class: InstrumentClass::Future,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::from([("search".to_string(), "MNQ".to_string())]),
        refresh: false,
    };
    let raw = rt.block_on(plugin::Source::raw_read(&*source, &cx, &ask));
    assert!(
        matches!(raw, Some(Err(VendorError::NoStoredCredentials))),
        "{raw:?}"
    );
    let heard = rt.block_on(server.received_requests()).expect("recorded");
    assert!(heard.is_empty(), "the vendor heard {}", heard.len());

    let _seated = tradovate_seated(&hub, &format!("{}/v1", server.uri()), "p");
    let found = read_body(&hub, &ask, Some(tradovate))
        .block()
        .expect("read on the held session");
    assert_eq!(found["rows"], json!([]), "{found}");
    assert!(pass.is_locked(), "still locked");
}

/// A hub over `dir` on `rt`, its registered sources and arms the built-in
/// ones, nothing seated yet.
fn alpaca_hub(rt: &tokio::runtime::Runtime, dir: &Path) -> Arc<Hub> {
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    })
}

/// A paper pair sealed under `pass`.
fn seal_alpaca(pass: &UnlockedVault, key: &str) {
    assert!(taji_secrets::pair::store(
        Some(pass),
        taji_alpaca::venue().wire(),
        key,
        "not-a-secret",
    ));
}

/// What `login` sends `host` as its key, `host`'s name resolved to a loopback
/// vendor here so nothing reaches Alpaca; the login's refusal otherwise.
fn alpaca_key_sent(
    rt: &tokio::runtime::Runtime,
    login: &taji_brokerage::egress::Login,
    host: &str,
) -> Result<String, String> {
    field_sent(rt, login, taji_alpaca::KEY, host)
}

/// What `login` sends `host` as its `field`, `host`'s name resolved to a
/// loopback vendor here so nothing reaches the venue; the login's refusal
/// otherwise.
fn field_sent(
    rt: &tokio::runtime::Runtime,
    login: &taji_brokerage::egress::Login,
    field: &str,
    host: &str,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let cert = rcgen::generate_simple_self_signed(vec![host.to_owned()]).expect("a leaf");
    let cert_der = cert.cert.der().clone();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
        cert.signing_key.serialize_der(),
    ));
    let server_config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("tls versions")
    .with_no_client_auth()
    .with_single_cert(vec![cert_der.clone()], key)
    .expect("server config");
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_config));
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("bind");
    let at = listener.local_addr().expect("addr");
    let server = rt.spawn(async move {
        let (tcp, _) = listener.accept().await.expect("accept");
        let mut tls = acceptor.accept(tcp).await.expect("tls");
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = tls.read(&mut buf).await.expect("read");
            assert!(n > 0, "eof before request head");
            head.extend_from_slice(&buf[..n]);
        }
        tls.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await
            .expect("write");
        let _ = tls.shutdown().await;
        String::from_utf8(head)
            .expect("utf8")
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("x-field")
                    .then(|| value.trim().to_owned())
            })
            .expect("the field")
    });
    let root = reqwest::Certificate::from_der(&cert_der).expect("a cert");
    let client = reqwest::Client::builder()
        .resolve(host, at)
        .add_root_certificate(root)
        .http1_only()
        .build()
        .expect("a client");
    let get = client
        .get(format!("https://{host}:{}/", at.port()))
        .header("x-field", login.secret(field).to_string());
    if let Err(err) = rt.block_on(login.send(get)) {
        server.abort();
        return Err(err.to_string());
    }
    Ok(rt.block_on(server).expect("recorded"))
}

/// The data half's login and a paper row's are one login with one budget
/// set, and the hub's data client holds that set.
#[test]
fn the_arm_and_the_hub_share_one_login() {
    let dir = tempfile::tempdir().expect("a state dir");
    std::fs::write(
        dir.path().join(".env"),
        "ALPACA_API_KEY=PA0000000001\nALPACA_API_SECRET=not-a-secret\n",
    )
    .expect("the fallback pair");
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let hub = alpaca_hub(&rt, dir.path());
    hub.reseat(taji_alpaca::provider());
    let data = (hub.cx(taji_alpaca::provider()).login(Some(Env::Paper))).expect("the data half's");
    let arm = hub
        .admit_pair(taji_alpaca::venue(), Env::Paper, &row.id, dir.path(), None)
        .expect("the row's");
    assert_eq!(data.id(), arm.id());
    let limits = taji_alpaca::ratelimit::limits(&arm);
    assert!(Arc::ptr_eq(&limits, &taji_alpaca::ratelimit::limits(&data)));
    let held = Arc::strong_count(&limits);
    hub.file(taji_alpaca::provider(), None);
    assert_eq!(
        Arc::strong_count(&limits),
        held - 1,
        "the hub's client held the login's budgets"
    );
}

/// One key sealed under both envs is two logins, and neither sends to the
/// other env's trading host.
#[test]
fn a_paper_login_never_reaches_the_live_host() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    for record in [taji_alpaca::venue().wire(), "alpaca-live"] {
        assert!(taji_secrets::pair::store(
            Some(&pass),
            record,
            "PKBOTH00000001",
            "not-a-secret",
        ));
    }
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = alpaca_hub(&rt, dir.path());
    hub.unlocked(Some(&pass));
    let cx = hub.cx(taji_alpaca::provider());
    let paper = cx.login(Some(Env::Paper)).expect("the paper login");
    let live = cx.login(Some(Env::Live)).expect("the live login");
    assert_ne!(paper.id(), live.id());
    let host = taji_alpaca::venue::trading_host;
    for (login, other) in [(&paper, host(Env::Live)), (&live, host(Env::Paper))] {
        let sent = alpaca_key_sent(&rt, login, other);
        assert!(
            sent.as_ref().is_err_and(|why| why.starts_with("refused:")),
            "{sent:?}"
        );
    }
}

/// A relink re-points the env's record at once and the row's only at its
/// rebind; the login a bound arm holds sends on its pair throughout.
#[test]
fn a_bound_row_keeps_its_login_across_a_relink_until_it_rebinds() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_alpaca(&pass, "PKPAIR00000001");
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = alpaca_hub(&rt, dir.path());
    hub.unlocked(Some(&pass));
    let rebind = || {
        hub.admit_pair(
            taji_alpaca::venue(),
            Env::Paper,
            &row.id,
            dir.path(),
            Some(&pass),
        )
    };
    let bound = rebind().expect("pair A");

    seal_alpaca(&pass, "PKPAIR00000002");
    hub.relink_venue(taji_alpaca::venue(), Some(&pass));
    let named = || {
        hub.egress()
            .login("alpaca", &row.id)
            .expect("the row's record")
    };
    assert_eq!(named().id(), bound.id(), "the row's record names A");
    let env = (hub.cx(taji_alpaca::provider()).login(Some(Env::Paper))).expect("the env's record");
    assert_ne!(env.id(), bound.id(), "the env's record names B");

    assert_eq!(rebind().expect("pair B").id(), env.id());
    assert_eq!(named().id(), env.id(), "the rebound row names B");
    assert_eq!(
        alpaca_key_sent(&rt, &bound, "paper-api.alpaca.markets").as_deref(),
        Ok("PKPAIR00000001"),
        "the bound arm's login sends on A"
    );
}

/// An unlinked pair leaves the table: the env's record at the relink, the
/// row's at its rebind.
#[test]
fn an_unlinked_alpaca_pair_leaves_the_table() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_alpaca(&pass, "PKUNLI00000001");
    let row = crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = alpaca_hub(&rt, dir.path());
    hub.unlocked(Some(&pass));
    let rebind = || {
        hub.admit_pair(
            taji_alpaca::venue(),
            Env::Paper,
            &row.id,
            dir.path(),
            Some(&pass),
        )
    };
    rebind().expect("the row's login");
    assert!(hub.egress().login("alpaca", "alpaca").is_some(), "seated");

    let id = taji_secrets::ProviderId::new(taji_alpaca::venue().wire()).expect("an id");
    pass.delete(&id).expect("the pair deleted");
    hub.relink_venue(taji_alpaca::venue(), Some(&pass));
    assert!(hub.egress().login("alpaca", "alpaca").is_none());
    assert!(matches!(rebind(), Err(TradingError::NoStoredCredentials)));
    assert!(hub.egress().login("alpaca", &row.id).is_none());
}

/// A relink with a new pair: the data login a read in flight holds still
/// sends on the old pair; a fresh lookup is the new one.
#[test]
fn an_alpaca_read_in_flight_across_a_new_pair_answers_on_the_pair_it_holds() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    seal_alpaca(&pass, "PKINFL00000001");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = alpaca_hub(&rt, dir.path());
    hub.unlocked(Some(&pass));
    let cx = hub.cx(taji_alpaca::provider());
    let old = cx.login(Some(Env::Paper)).expect("the old pair");

    seal_alpaca(&pass, "PKINFL00000002");
    hub.relink_venue(taji_alpaca::venue(), Some(&pass));
    let data = taji_alpaca::HOSTS[0];
    assert_eq!(
        alpaca_key_sent(&rt, &old, data).as_deref(),
        Ok("PKINFL00000001")
    );
    let new = cx.login(Some(Env::Paper)).expect("the new pair");
    assert_eq!(
        alpaca_key_sent(&rt, &new, data).as_deref(),
        Ok("PKINFL00000002")
    );
}

/// Alpaca's source with its logins granted 127.0.0.1.
struct Looped(taji_alpaca::source::Alpaca);

#[async_trait::async_trait]
impl plugin::Source for Looped {
    fn facts(&self) -> &'static plugin::Facts {
        self.0.facts()
    }

    fn seat(&self, cx: &plugin::Cx) -> Option<plugin::Seated> {
        self.0.seat(cx)
    }

    async fn probe(&self, cx: &plugin::Cx) -> Option<plugin::Plan> {
        self.0.probe(cx).await
    }

    fn hosts(&self) -> Vec<String> {
        vec!["127.0.0.1".into()]
    }

    async fn read(&self, cx: &plugin::Cx, ask: &Unit) -> Result<Value, VendorError> {
        self.0.read(cx, ask).await
    }
}

/// Booted locked on `.env`'s paper pair beside a paper row and a live row,
/// then unlocked over a sealed live pair: the seated source's live login is
/// admitted at the unlock.
#[test]
fn an_unlock_admits_the_live_pair_of_a_source_seated_locked() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let dir = tempfile::tempdir().expect("a state dir");
    std::fs::write(
        dir.path().join(".env"),
        "ALPACA_API_KEY=PKENVP00000001\nALPACA_API_SECRET=not-a-secret\n",
    )
    .expect("the paper pair");
    let mint = |live, number| {
        crate::accounts::mint(
            dir.path(),
            None,
            Brokerage::of(taji_alpaca::venue()),
            live,
            number,
            "",
            "alpaca",
        )
        .expect("a row")
    };
    mint(false, "PA1");
    mint(true, "LV1");
    let pass = vault_at(dir.path());
    assert!(taji_secrets::pair::store(
        Some(&pass),
        "alpaca-live",
        "AKL2EXAMPLE02",
        "not-a-secret",
    ));
    let source = Looped(taji_alpaca::source::Alpaca::new(|_| "http://127.0.0.1:1"));
    let hub = Hub::sourced(
        Vec::new(),
        vec![Arc::new(source)],
        rt.handle().clone(),
        Store::temp(),
    );
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.path().to_path_buf(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    hub.want_rows();
    hub.probe_source(taji_alpaca::provider());
    let cx = hub.cx(taji_alpaca::provider());
    assert!(
        cx.login(Some(Env::Paper)).is_some(),
        "seated on .env's pair"
    );
    assert!(cx.login(Some(Env::Live)).is_none(), "locked");

    hub.unlocked(Some(&pass));
    assert!(cx.login(Some(Env::Live)).is_some(), "unlocked");
}

/// A read off an unseated Alpaca source refuses as an unlinked one always did
/// and builds no client, though a pair is on disk and admitted: only its seat
/// and its history build one.
#[test]
fn an_unseated_alpaca_read_refuses_and_builds_nothing() {
    let dir = tempfile::tempdir().expect("a state dir");
    std::fs::write(
        dir.path().join(".env"),
        "ALPACA_API_KEY=fake-unseated-key\nALPACA_API_SECRET=not-a-secret\n",
    )
    .expect("the fallback pair");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = alpaca_hub(&rt, dir.path());
    hub.reseat(taji_alpaca::provider());
    let login = (hub.cx(taji_alpaca::provider()).login(Some(Env::Paper))).expect("admitted");
    let limits = taji_alpaca::ratelimit::limits(&login);
    let before = Arc::strong_count(&limits);
    let (source, cx) = (
        hub.plugin(taji_alpaca::provider()).expect("registered"),
        hub.cx(taji_alpaca::provider()),
    );
    let item = "equity:AAPL".parse().expect("an item");
    assert!(matches!(
        rt.block_on(source.quote(&cx, &item, &plugin::Words::new(), 0)),
        Err(VendorError::NoStoredCredentials)
    ));
    assert!(matches!(
        rt.block_on(source.forming_day(&cx, &item, 0)),
        Err(VendorError::NoStoredCredentials)
    ));
    assert_eq!(Arc::strong_count(&limits), before, "no client was built");
}

/// A source whose plan is known off the disk is granted it as its seat is
/// filed, before the spawned probe runs: a pane's live ask right after a link
/// finds the marker's plan, never an unknown one.
#[test]
fn a_linked_source_with_a_known_plan_is_granted_before_its_probe_lands() {
    let dir = tempfile::tempdir().expect("a state dir");
    std::fs::write(
        dir.path().join(".env"),
        "ALPACA_API_KEY=fake-key\nALPACA_API_SECRET=not-a-secret\n",
    )
    .expect("the fallback pair");
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1",
        "",
        "alpaca",
    )
    .expect("the paper row");
    std::fs::create_dir_all(dir.path().join("sources")).expect("sources");
    std::fs::write(
        dir.path().join("sources/alpaca.json"),
        json!({"linked": true, "tier": "atp"}).to_string(),
    )
    .expect("the marker");
    // One thread the test never yields to: no spawned task runs.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let hub = Hub::new(Vec::new(), rt.handle().clone());
    let hub = Arc::new_cyclic(|me| Hub {
        me: me.clone(),
        door: Arc::new(super::plugin::Door(me.clone())),
        workers: None,
        state_dir: dir.path().to_path_buf(),
        grants: Arc::default(),
        ..Arc::into_inner(hub).expect("the one hub")
    });
    hub.probe_source(taji_alpaca::provider());
    assert!(
        hub.seated_stream(taji_alpaca::provider()).is_some(),
        "seated"
    );
    assert_eq!(
        hub.grants()
            .access(taji_alpaca::provider(), InstrumentClass::Equity, None),
        Some(Access::Realtime)
    );
}

/// The hub's TradeStation bars client draws on the sign-in's own budgets, the
/// set every arm off the record holds.
#[test]
fn the_hub_client_shares_the_arms_budgets() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let record = taji_secrets::oauth::OAuthRecord {
        env: "paper".to_string(),
        client_id: "declaration-only".to_string(),
        client_secret: "declaration-only".to_string(),
        refresh_token: "the-hub-shares-the-arms-budgets".to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: "SIM1234567M".to_string(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    };
    let id = taji_secrets::ProviderId::new(taji_tradestation::venue().wire()).unwrap();
    assert!(taji_secrets::oauth::store(Some(&pass), &id, &record));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (hub, _) = locked_hub(&rt, dir.path(), Vendors::builtin().seat().0);
    *lock(&hub.vault) = Some(pass);
    hub.admit(taji_tradestation::provider());
    let login =
        (hub.cx(taji_tradestation::provider()).login(Some(Env::Live))).expect("the sign-in's");
    let limits = taji_tradestation::auth::limits(&login);
    let before = Arc::strong_count(&limits);
    let bars = hub.bars_client(taji_tradestation::provider()).unwrap();
    assert_eq!(
        Arc::strong_count(&limits),
        before + 1,
        "the bars client holds the sign-in's budgets"
    );
    drop(bars);
}

/// TradeStation's sign-in, `refresh` its refresh token, sealed in `pass`.
fn seal_ts(pass: &UnlockedVault, refresh: &str) {
    let record = taji_secrets::oauth::OAuthRecord {
        env: "paper".to_string(),
        client_id: "CID-TEST".to_string(),
        client_secret: "CS-TEST".to_string(),
        refresh_token: refresh.to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: "SIM-TEST".to_string(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    };
    let id = taji_secrets::ProviderId::new(taji_tradestation::venue().wire()).expect("an id");
    assert!(taji_secrets::oauth::store(Some(pass), &id, &record));
}

/// A locked hub over `dir` whose TradeStation reads go to `server`, the
/// sign-in `RT-TEST` sealed and a SIM row minted.
fn ts_hub(
    rt: &tokio::runtime::Runtime,
    dir: &Path,
    server: &wiremock::MockServer,
) -> (Arc<Hub>, Arc<UnlockedVault>, crate::accounts::Account) {
    let (hub, pass) = locked_hub(
        rt,
        dir,
        vec![Arc::new(taji_tradestation::source::TradeStation::at(
            &server.uri(),
        ))],
    );
    seal_ts(&pass, "RT-TEST");
    let row = crate::accounts::mint(
        dir,
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM-TEST",
        "",
        "ts",
    )
    .expect("the row");
    (hub, pass, row)
}

/// A token endpoint at `server` minting `AT-TEST-MINTED`, its refresh token
/// rotated to `RT-TEST-ROTATED`.
fn ts_mints(rt: &tokio::runtime::Runtime, server: &wiremock::MockServer) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};
    rt.block_on(
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "AT-TEST-MINTED", "refresh_token": "RT-TEST-ROTATED", "expires_in": 1200,
            })))
            .mount(server),
    );
}

/// A mint on `login` against the token endpoint at `server`.
fn ts_mint(
    rt: &tokio::runtime::Runtime,
    login: &taji_brokerage::egress::Login,
    server: &wiremock::MockServer,
) -> Result<u64, taji_tradestation::TsError> {
    let tokens = taji_tradestation::auth::TokenStore::new(login.clone(), reqwest::Client::new());
    rt.block_on(tokens.with_signin_base(server.uri()).token())
}

/// The token mints `server` heard.
fn ts_mints_heard(rt: &tokio::runtime::Runtime, server: &wiremock::MockServer) -> usize {
    (rt.block_on(server.received_requests())
        .expect("recorded")
        .iter())
    .filter(|heard| heard.url.path() == "/oauth/token")
    .count()
}

/// A link seats TradeStation on the login its sign-in is admitted as, one
/// login for both envs.
#[test]
fn a_linked_tradestation_sign_in_seats_on_its_login() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, _) = ts_hub(&rt, dir.path(), &server);
    let ts = taji_tradestation::provider();
    assert!(
        hub.cx(ts).login(Some(Env::Live)).is_none(),
        "not linked yet"
    );

    hub.relink_venue(taji_tradestation::venue(), Some(&pass));
    assert!(hub.seated_stream(ts).is_some(), "seated");
    let login = (hub.egress().login("tradestation", "tradestation")).expect("admitted");
    for env in [Env::Paper, Env::Live] {
        let seated = hub.cx(ts).login(Some(env)).expect("the sign-in's");
        assert_eq!(seated.id(), login.id(), "{env:?}");
    }
    assert_eq!(
        field_sent(
            &rt,
            &login,
            taji_tradestation::auth::REFRESH_TOKEN,
            "api.tradestation.com"
        )
        .as_deref(),
        Ok("RT-TEST")
    );
}

/// A relink to another sign-in re-points the hub's record at once and the
/// row's only at its rebind; the login a bound arm holds sends on its own
/// sign-in throughout.
#[test]
fn a_relinked_tradestation_sign_in_is_another_login_and_the_bound_arm_keeps_its_own() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, row) = ts_hub(&rt, dir.path(), &server);
    hub.unlocked(Some(&pass));
    let rebind = || {
        hub.admit_oauth(
            taji_tradestation::venue(),
            Some(Env::Paper),
            &row.id,
            dir.path(),
            Some(&pass),
        )
    };
    let bound = rebind().expect("sign-in A");

    seal_ts(&pass, "RT-TEST-B");
    hub.relink_venue(taji_tradestation::venue(), Some(&pass));
    let named = || {
        hub.egress()
            .login("tradestation", &row.id)
            .expect("the row's record")
    };
    assert_eq!(named().id(), bound.id(), "the row's record names A");
    let ts = taji_tradestation::provider();
    let hubs = hub.cx(ts).login(Some(Env::Live)).expect("the hub's record");
    assert_ne!(hubs.id(), bound.id(), "the hub's record names B");

    assert_eq!(rebind().expect("sign-in B").id(), hubs.id());
    assert_eq!(named().id(), hubs.id(), "the rebound row names B");
    let refresh = taji_tradestation::auth::REFRESH_TOKEN;
    assert_eq!(
        field_sent(&rt, &bound, refresh, "api.tradestation.com").as_deref(),
        Ok("RT-TEST"),
        "the bound arm's login sends on A"
    );
}

/// An unlinked sign-in leaves the table: the hub's record at the relink, the
/// row's at its rebind; a login still held sends until it drops.
#[test]
fn an_unlinked_tradestation_sign_in_leaves_the_table() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, row) = ts_hub(&rt, dir.path(), &server);
    hub.unlocked(Some(&pass));
    let rebind = || {
        hub.admit_oauth(
            taji_tradestation::venue(),
            Some(Env::Paper),
            &row.id,
            dir.path(),
            Some(&pass),
        )
    };
    let bound = rebind().expect("the row's login");
    assert!(
        hub.egress().login("tradestation", "tradestation").is_some(),
        "seated"
    );

    let id = taji_secrets::ProviderId::new(taji_tradestation::venue().wire()).expect("an id");
    pass.delete(&id).expect("the sign-in deleted");
    hub.relink_venue(taji_tradestation::venue(), Some(&pass));
    assert!(hub.egress().login("tradestation", "tradestation").is_none());
    assert!(matches!(rebind(), Err(TradingError::NoStoredCredentials)));
    assert!(hub.egress().login("tradestation", &row.id).is_none());
    assert_eq!(
        field_sent(
            &rt,
            &bound,
            taji_tradestation::auth::REFRESH_TOKEN,
            "api.tradestation.com"
        )
        .as_deref(),
        Ok("RT-TEST"),
        "the holder sends until it drops"
    );
}

/// Schwab's sign-in, `refresh` its refresh token.
fn schwab_sign_in(refresh: &str) -> taji_secrets::oauth::OAuthRecord {
    taji_secrets::oauth::OAuthRecord {
        env: "live".to_string(),
        client_id: "CID-TEST".to_string(),
        client_secret: "CS-TEST".to_string(),
        refresh_token: refresh.to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: String::new(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    }
}

/// An unlinked Schwab sign-in leaves the table though its streamer was
/// built: nothing the streamer holds keeps the login, and a relink seats a
/// fresh streamer on a fresh login.
#[test]
fn an_unlinked_schwab_sign_in_leaves_the_table() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let schwab = Arc::new(taji_schwab::source::Schwab::at(&server.uri()));
    let (hub, pass) = locked_hub(&rt, dir.path(), vec![schwab]);
    let id = taji_secrets::ProviderId::new(taji_schwab::venue().wire()).expect("an id");
    let seal = |refresh: &str| {
        assert!(taji_secrets::oauth::store(
            Some(&pass),
            &id,
            &schwab_sign_in(refresh)
        ));
    };
    seal("RT-TEST");
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_schwab::venue()),
        true,
        "00001234",
        "",
        "schwab",
    )
    .expect("the row");
    hub.unlocked(Some(&pass));
    let p = taji_schwab::provider();
    let first = hub
        .cx(p)
        .login(Some(Env::Live))
        .expect("seated")
        .id()
        .clone();
    assert!(hub.seated_stream(p).is_some(), "the streamer built");

    pass.delete(&id).expect("the sign-in deleted");
    hub.relink_venue(taji_schwab::venue(), Some(&pass));
    let again = crate::creds::admit_oauth(
        hub.egress(),
        "schwab",
        "probe",
        &schwab_sign_in("RT-TEST"),
        &[],
    );
    assert_ne!(again.id(), &first, "no holder kept the unlinked login");
    drop(again);

    seal("RT-TEST-B");
    hub.relink_venue(taji_schwab::venue(), Some(&pass));
    let second = hub
        .cx(p)
        .login(Some(Env::Live))
        .expect("reseated")
        .id()
        .clone();
    assert_ne!(second, first);
    assert!(hub.seated_stream(p).is_some(), "a fresh streamer seated");
}

/// The vault locks in place: a new bind refuses, while the seated stream and
/// a bound arm keep the login they hold, minting and sending on it.
#[test]
fn a_tradestation_stream_and_arm_outlive_a_lock_in_place() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    ts_mints(&rt, &server);
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, row) = ts_hub(&rt, dir.path(), &server);
    hub.unlocked(Some(&pass));
    let ts = taji_tradestation::provider();
    let rebind = || {
        hub.admit_oauth(
            taji_tradestation::venue(),
            Some(Env::Paper),
            &row.id,
            dir.path(),
            Some(&pass),
        )
    };
    let bound = rebind().expect("the row's login");
    let seated = hub.cx(ts).login(Some(Env::Live)).expect("the hub's login");

    pass.lock();
    assert!(matches!(rebind(), Err(TradingError::NoStoredCredentials)));
    assert!(hub.seated_stream(ts).is_some(), "the stream stays seated");
    for login in [&seated, &bound] {
        assert!(ts_mint(&rt, login, &server).is_ok(), "minted");
        let access = taji_tradestation::auth::ACCESS_TOKEN;
        assert_eq!(
            field_sent(&rt, login, access, "api.tradestation.com").as_deref(),
            Ok("AT-TEST-MINTED")
        );
    }
}

/// A row's arm and the hub's clients off one sign-in are one login: one
/// budget set, and one mint between them.
#[test]
fn the_tradestation_arm_and_the_hub_share_one_login() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    ts_mints(&rt, &server);
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, row) = ts_hub(&rt, dir.path(), &server);
    hub.unlocked(Some(&pass));
    let hubs = (hub.cx(taji_tradestation::provider()).login(Some(Env::Live))).expect("the hub's");
    let arm = (hub.admit_oauth(
        taji_tradestation::venue(),
        Some(Env::Paper),
        &row.id,
        dir.path(),
        Some(&pass),
    ))
    .expect("the row's");
    assert_eq!(hubs.id(), arm.id());
    let limits = taji_tradestation::auth::limits;
    assert!(Arc::ptr_eq(&limits(&hubs), &limits(&arm)));
    for login in [&hubs, &arm] {
        ts_mint(&rt, login, &server).expect("a token");
    }
    assert_eq!(ts_mints_heard(&rt, &server), 1);
}

/// One sign-in serves both envs: the seat grants its login the token and
/// data hosts, and a row's bind adds its env's order host alone. A live row
/// grants no SIM host; a SIM-only row set adds the SIM host, and the live
/// order host it holds is the data host.
#[test]
fn a_tradestation_login_holds_an_env_order_host_once_a_row_of_that_env_binds() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, pass, row) = ts_hub(&rt, dir.path(), &server);
    hub.unlocked(Some(&pass));
    let (sim, data) = ("sim-api.tradestation.com", "api.tradestation.com");
    let refresh = taji_tradestation::auth::REFRESH_TOKEN;
    let sent = |login, host| field_sent(&rt, login, refresh, host);
    let refused = |login, host| sent(login, host).is_err_and(|why| why.starts_with("refused:"));
    let bind = |env, record| {
        (hub.admit_oauth(
            taji_tradestation::venue(),
            Some(env),
            record,
            dir.path(),
            Some(&pass),
        ))
        .expect("the row's login")
    };
    let seated = (hub.egress().login("tradestation", "tradestation")).expect("seated");
    assert!(refused(&seated, sim), "the seat grants no SIM host");

    let live = bind(Env::Live, "tradestation_live_test");
    assert_eq!(live.id(), seated.id(), "one sign-in, one login");
    assert!(refused(&live, sim), "a live row grants no SIM host");

    let paper = bind(Env::Paper, &row.id);
    assert_eq!(sent(&paper, sim).as_deref(), Ok("RT-TEST"));
    let arm = plugin::VenueArm::hosts(&taji_tradestation::venue::Arm, Env::Live);
    assert_eq!(arm, [data], "the live order host is the data host");
    let source = hub
        .plugin(taji_tradestation::provider())
        .expect("registered");
    assert!(source.hosts().contains(&data.to_owned()));
}

/// A vault whose OAuth record `record` takes a sealed refresh token while
/// `open` holds it, as the host's `Keep` does.
struct HeldVault(Mutex<Option<Arc<UnlockedVault>>>, std::path::PathBuf);

impl taji_brokerage::egress::Keep for HeldVault {
    fn keep(
        &self,
        _: &str,
        record: &str,
        fields: &[(String, zeroize::Zeroizing<String>)],
        _: &[(String, zeroize::Zeroizing<String>)],
    ) -> bool {
        let Some(vault) = lock(&self.0).clone() else {
            return false;
        };
        let refresh = taji_tradestation::auth::REFRESH_TOKEN;
        let Some((_, rotated)) = fields.iter().find(|(name, _)| name == refresh) else {
            return true;
        };
        let Ok(id) = taji_secrets::ProviderId::new(record) else {
            return true;
        };
        let Some(mut sign_in) = taji_secrets::oauth::read(&self.1, &id, Some(&vault)) else {
            return true;
        };
        sign_in.refresh_token = rotated.to_string();
        taji_secrets::oauth::store(Some(&vault), &id, &sign_in)
    }
}

/// A mint while locked rotates another sign-in's refresh token; every admit
/// that reads the vault after the unlock flushes it first, so the vault holds
/// the rotation. No door admits that sign-in, so only its flush writes it.
#[test]
fn every_admit_that_reads_the_vault_flushes_a_locked_seal_first() {
    type Door = fn(&Hub, &Path, &Arc<UnlockedVault>);
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(wiremock::MockServer::start());
    ts_mints(&rt, &server);
    let doors: [(&str, Door); 3] = [
        ("Hub::admit", |hub, _, _| {
            hub.admit(taji_massive::provider())
        }),
        ("Hub::admit_pair", |hub, dir, pass| {
            let _ = hub.admit_pair(taji_alpaca::venue(), Env::Paper, "alpaca", dir, Some(pass));
        }),
        ("Hub::admit_oauth", |hub, dir, pass| {
            let _ = hub.admit_oauth(
                taji_tradestation::venue(),
                Some(Env::Paper),
                "row",
                dir,
                Some(pass),
            );
        }),
    ];
    let other = taji_schwab::venue().wire();
    let id = taji_secrets::ProviderId::new(other).expect("an id");
    let sign_in = || taji_secrets::oauth::OAuthRecord {
        env: "paper".to_string(),
        client_id: "CID-OTHER".to_string(),
        client_secret: "CS-OTHER".to_string(),
        refresh_token: "RT-OTHER".to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: String::new(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    };
    let held = |dir: &Path, pass: &UnlockedVault| {
        taji_secrets::oauth::read(dir, &id, Some(pass)).map(|record| record.refresh_token)
    };
    for (door, admit) in doors {
        let dir = tempfile::tempdir().expect("a state dir");
        let (hub, pass) = locked_hub(
            &rt,
            dir.path(),
            vec![
                Arc::new(taji_tradestation::source::TradeStation::at(&server.uri())),
                Arc::new(taji_massive::source::Massive::at(server.uri(), None)),
            ],
        );
        seal_ts(&pass, "RT-TEST");
        assert!(taji_secrets::oauth::store(Some(&pass), &id, &sign_in()));
        let keep = Arc::new(HeldVault(
            Mutex::new(Some(pass.clone())),
            dir.path().to_path_buf(),
        ));
        let hub = Arc::new_cyclic(|me| Hub {
            me: me.clone(),
            door: Arc::new(super::plugin::Door(me.clone())),
            workers: None,
            egress: Egress::keeping(keep.clone()),
            ..Arc::into_inner(hub).expect("the one hub")
        });
        let loopback = ["127.0.0.1".to_string()];
        let login = crate::creds::admit_oauth(hub.egress(), other, other, &sign_in(), &loopback);
        *lock(&keep.0) = None;
        ts_mint(&rt, &login, &server).expect("minted while locked");
        let pass = vault_at(dir.path());
        *lock(&keep.0) = Some(pass.clone());
        assert_eq!(held(dir.path(), &pass).as_deref(), Some("RT-OTHER"));
        admit(&hub, dir.path(), &pass);
        assert_eq!(
            held(dir.path(), &pass).as_deref(),
            Some("RT-TEST-ROTATED"),
            "{door}"
        );
    }
}

/// A chain stream asked past the sign-in's cap is answered `Refused` by
/// `open_ticks` itself, before anything is opened; the places taken stay taken.
#[tokio::test]
async fn an_option_chain_stream_past_the_cap_is_refused_before_it_opens() {
    let dir = tempfile::tempdir().expect("a state dir");
    let pass = vault_at(dir.path());
    let record = taji_secrets::oauth::OAuthRecord {
        env: "paper".to_string(),
        client_id: "declaration-only".to_string(),
        client_secret: "declaration-only".to_string(),
        refresh_token: "the-chain-cap-is-the-sign-ins".to_string(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: "SIM1234567M".to_string(),
        redirect_uri: String::new(),
        issued_at_unix: 0,
    };
    let id = taji_secrets::ProviderId::new(taji_tradestation::venue().wire()).unwrap();
    assert!(taji_secrets::oauth::store(Some(&pass), &id, &record));
    crate::accounts::mint(
        dir.path(),
        None,
        Brokerage::of(taji_tradestation::venue()),
        false,
        "SIM1",
        "",
        "ts",
    )
    .expect("the row");
    let hub = tiered(dir.path(), [], None);
    hub.unlocked(Some(&pass));
    let login =
        (hub.cx(taji_tradestation::provider()).login(Some(Env::Live))).expect("the sign-in's");
    let limits = taji_tradestation::auth::limits(&login);
    let cap = limits.cap_for("stream-option-chains").expect("capped");
    let open: Vec<_> = (0..taji_tradestation::quotes::MAX_CONCURRENT_SPREAD_STREAMS)
        .map(|_| cap.open().unwrap())
        .collect();

    let ask = stream::TickAsk {
        class: InstrumentClass::Option,
        product: DataProduct::Chains,
        asked: "equity:SPY".parse().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    let (tx, mut rx) = crate::hub::tick_channel(2);
    let ts = taji_tradestation::provider();
    (hub.plugin(ts).expect("registered"))
        .open_ticks(&hub.cx(ts), &ask, tx)
        .expect("answered");
    let Ok(TickEvent::Refused { status, why }) = rx.recv().await else {
        panic!("the stream past the cap is refused");
    };
    assert_eq!(status, 400);
    assert!(why.contains("10 option-chains streams are open"), "{why}");
    assert_eq!(open.len(), 10, "the open streams keep their places");
}

/// A vault opened over `dir`, as the session holds it.
fn vault_at(dir: &Path) -> Arc<UnlockedVault> {
    Arc::new(
        VaultHandle::open(dir)
            .and_then(|handle| handle.unlock(&SecretBytes::from_slice(b"a vault password")))
            .expect("the vault opens"),
    )
}

/// The chart's delay is the figure `data/freshness` reports as `lag_s`.
#[test]
fn delay_s_matches_freshness() {
    let tier = |atp| Grants::tier(taji_alpaca::provider(), if atp { "atp" } else { "basic" });
    let delay = |p, class, atp| delay_s(p, class, None, &tier(atp));
    assert_eq!(
        delay(taji_alpaca::provider(), InstrumentClass::Equity, false),
        Some(900)
    );
    assert_eq!(
        delay(taji_alpaca::provider(), InstrumentClass::Option, false),
        Some(900)
    );
    assert_eq!(
        delay(taji_alpaca::provider(), InstrumentClass::Crypto, false),
        None
    );
    assert_eq!(
        delay(taji_alpaca::provider(), InstrumentClass::Equity, true),
        None
    );
    assert_eq!(
        delay(
            taji_tradestation::provider(),
            InstrumentClass::Equity,
            false
        ),
        None
    );
}

/// Keyless Yahoo's futures quotes and prints are CME's, 10 min late as its facts declare, and
/// its equities' real time: what a tick stream's status and each delayed row's `delay_s` say.
#[test]
fn keyless_yahoo_futures_are_ten_minutes_late() {
    let grants = Grants::default();
    let late = |class, product| delay_s(taji_yahoo::provider(), class, Some(product), &grants);
    assert_eq!(
        late(InstrumentClass::Future, DataProduct::Quotes),
        Some(600)
    );
    assert_eq!(
        late(InstrumentClass::Future, DataProduct::Trades),
        Some(600)
    );
    assert_eq!(late(InstrumentClass::Equity, DataProduct::Quotes), None);
}

/// A plan whose class is delayed but whose bars are history only still says
/// how late the class's other products run: its bars' own word names none.
#[test]
fn a_delayed_class_with_history_bars_is_still_late() {
    let grants = Grants::default().with(
        taji_alpaca::provider(),
        InstrumentClass::Equity,
        super::grants::ClassGrant {
            access: Some(Access::Delayed { late_s: 900 }),
            products: [(DataProduct::Bars, Access::History)].into(),
            ..Default::default()
        },
    );
    let late = |product| {
        delay_s(
            taji_alpaca::provider(),
            InstrumentClass::Equity,
            product,
            &grants,
        )
    };
    assert_eq!(late(Some(DataProduct::Bars)), Some(900));
    assert_eq!(late(Some(DataProduct::Quotes)), Some(900));
    assert_eq!(late(None), Some(900));
}

/// A paper seat's pick admits Alpaca Basic and says how late it is; the
/// chart's and every other caller's still passes it over, and both refuse an
/// IBKR delayed plan.
#[tokio::test]
async fn a_lagged_pick_admits_a_delayed_streamer() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    // What a dry run would open, and how late.
    let pick = |symbol: &str, policy: Policy| {
        attach(&hub, symbol, probe(policy))
            .map(|feed| (feed.provider(), feed.delay_s()))
            .map_err(|e| reason(&e).to_string())
    };
    let refused = attach(&hub, SYMBOL, probe(Policy::default())).err();
    assert_eq!(
        refused.as_ref().map(skipped_words),
        Some(vec![
            "alpaca: your plan streams equity bars 15 min late; pass lagged".to_string()
        ])
    );
    assert_eq!(
        pick(SYMBOL, lagged()).ok(),
        Some((taji_alpaca::provider(), Some(900)))
    );
    let bars = attach(&hub, SYMBOL, lagged()).expect("a delayed seat opens");
    assert_eq!(
        (bars.provider(), bars.delay_s()),
        (taji_alpaca::provider(), Some(900))
    );
    assert_eq!(
        pick("BTC/USD", Policy::default()).ok().map(|(p, _)| p),
        Some(taji_alpaca::provider())
    );
    assert_eq!(
        pick("BTC/USD", lagged()).ok(),
        Some((taji_alpaca::provider(), None))
    );
    alpaca_tier(&hub, "atp");
    assert_eq!(
        pick(SYMBOL, lagged()).ok(),
        Some((taji_alpaca::provider(), None))
    );

    let hub = tiered(dir.path(), [taji_ibkr::provider()], None);
    ibkr_plan(
        &hub,
        &[(
            InstrumentClass::Equity,
            Some(Access::Delayed { late_s: 900 }),
        )],
    );
    let refused = attach(&hub, SYMBOL, probe(Policy::default()))
        .err()
        .map(|e| skipped_words(&e));
    let lagged = attach(&hub, SYMBOL, probe(lagged()))
        .err()
        .map(|e| skipped_words(&e));
    // Unmeasured whether `realtime_bars` streams on a delayed plan, so a seat
    // never reads `delayed` on a feed that may stream nothing.
    assert_eq!(refused, lagged);
    assert_eq!(
        lagged,
        Some(vec![
            "ibkr: your plan streams equity 15 min late, and no bars".to_string()
        ])
    );
}

/// Tuesday 2026-11-03 11:00 ET, and 22:00 ET, overnight.
const TUE_1100: i64 = 1_793_721_600;
const TUE_2200: i64 = 1_793_761_200;

/// The provider a `session` ask of live minutes opens on at `now`, TradeStation
/// ranked first (the history's provider), a delayed plan admitted.
fn picked(hub: &Arc<Hub>, session: EquitySession, now: i64) -> Result<ProviderId, String> {
    hub.clock_at(now);
    let first = Policy {
        lagged: true,
        ..prefer(taji_tradestation::provider())
    };
    (hub.stream(&minutes(&item(SYMBOL), session), &probe(first)))
        .map(|feed| feed.provider())
        .map_err(|e| reason(&e).to_string())
}

/// By day a `24h` pane's minutes open on live TradeStation over delayed
/// Alpaca Basic, though Alpaca streams the night.
#[tokio::test]
async fn a_24h_ask_by_day_opens_on_the_live_provider_over_a_delayed_one() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [taji_tradestation::provider(), taji_alpaca::provider()],
        None,
    );
    alpaca_tier(&hub, "basic");
    assert_eq!(
        picked(&hub, EquitySession::H24, TUE_1100),
        Ok(taji_tradestation::provider())
    );
}

/// Overnight a `24h` pane's minutes open on delayed Alpaca Basic, whose
/// `overnight` tape streams the night, over TradeStation, which has none; an
/// `extended` pane stays on TradeStation.
#[tokio::test]
async fn a_24h_ask_overnight_opens_on_a_delayed_provider_with_the_night() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(
        dir.path(),
        [taji_tradestation::provider(), taji_alpaca::provider()],
        None,
    );
    alpaca_tier(&hub, "basic");
    assert_eq!(
        picked(&hub, EquitySession::H24, TUE_2200),
        Ok(taji_alpaca::provider())
    );
    assert_eq!(
        picked(&hub, EquitySession::Extended, TUE_2200),
        Ok(taji_tradestation::provider())
    );
}

/// Overnight a `24h` pane's minutes open on Robinhood, which polls `24_5`,
/// over TradeStation; with no provider streaming the night linked, on the
/// ranking's choice.
#[tokio::test]
async fn a_24h_ask_overnight_opens_on_robinhood_over_tradestation() {
    let dir = tempfile::tempdir().expect("a state dir");
    let both = [taji_tradestation::provider(), taji_robinhood::provider()];
    let hub = tiered(dir.path(), both, None);
    assert_eq!(
        picked(&hub, EquitySession::H24, TUE_2200),
        Ok(taji_robinhood::provider())
    );
    let hub = tiered(dir.path(), [taji_tradestation::provider()], None);
    assert_eq!(
        picked(&hub, EquitySession::H24, TUE_2200),
        Ok(taji_tradestation::provider())
    );
}

/// A live-only stream refuses a delayed plan's bars, `lagged` or not, naming
/// the symbol; a real-time class still opens.
#[tokio::test]
async fn a_bar_stream_never_delayed_refuses_a_delayed_plan() {
    let dir = tempfile::tempdir().expect("a state dir");
    let hub = tiered(dir.path(), [taji_alpaca::provider()], None);
    alpaca_tier(&hub, "basic");
    let live_only = Policy {
        live_only: true,
        ..lagged()
    };
    let refused = attach(&hub, SYMBOL, live_only).expect_err("only a delayed source");
    assert_eq!(
        reason(&refused),
        "equity:AAPL: only a delayed source streams it; live only"
    );
    assert_eq!(
        skipped_words(&refused),
        ["alpaca: your plan streams equity bars 15 min late; live only"]
    );
    let coin = attach(&hub, "BTC/USD", live_only).expect("crypto streams as it happens");
    assert_eq!(
        (coin.provider(), coin.delay_s()),
        (taji_alpaca::provider(), None)
    );
}

/// `link.prefer.data` lists data providers, keyed or not, in order; a bare
/// word, as an older file wrote it, reads as none.
#[test]
fn a_data_preference_names_a_provider() {
    let [d, m] = [taji_databento::provider(), taji_massive::provider()];
    let dir = tempfile::tempdir().expect("a state dir");
    for (equity, listed) in [
        (json!([m.wire(), d.wire()]), vec![m, d]),
        (json!([]), vec![]),
        (json!(d.wire()), vec![]),
        (json!("intelligent"), vec![]),
    ] {
        std::fs::write(
            dir.path().join(PREFER_FILE),
            json!({"data": {"equity": equity}}).to_string(),
        )
        .expect("prefer");
        assert_eq!(preferred(dir.path(), InstrumentClass::Equity), listed);
        assert_eq!(preferred(dir.path(), InstrumentClass::Index), vec![]);
    }
}

/// A consumer that awaits hears each bar as the relay forwards it, no drain
/// between.
#[tokio::test]
async fn a_consumer_awaits_each_bar_as_the_relay_forwards_it() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let mut bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    for i in 0..3 {
        let time = MINUTE + 60 * i;
        vendor.publish(FakeStream::closed_bar(time, 12.5));
        let got = tokio::time::timeout(fake::HANG, bars.recv())
            .await
            .expect("the bar arrived in time");
        assert!(
            matches!(&got, Some(Update::Closed { bar, .. }) if bar.t == time),
            "{got:?}"
        );
    }
}

/// A reader `DEPTH` behind resumes at the oldest kept bar, untold.
#[tokio::test]
async fn a_lagged_reader_resumes_at_the_oldest_kept_bar() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let mut bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    let total = DEPTH + 8;
    // In steps of 8: the fake's own channel is 16 deep.
    for i in 0..total {
        vendor.publish(FakeStream::closed_bar(MINUTE + 60 * i as i64, 12.5));
        if i % 8 == 7 {
            settle("the relay forwarded", || hub.rows()[0].bars == i as u64 + 1).await;
        }
    }
    settle("every bar forwarded", || hub.rows()[0].bars == total as u64).await;

    let first = bars.recv().await;
    assert!(
        matches!(&first, Some(Update::Closed { bar, .. }) if bar.t >= MINUTE + 60 * 8),
        "{first:?}"
    );
}

/// `events` hands over what arrived before the call, not only what follows.
#[tokio::test]
async fn events_carries_what_arrived_before_the_call() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let mut bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    vendor.publish(FakeStream::closed_bar(MINUTE + 60, 12.75));
    settle("both forwarded", || hub.rows()[0].bars == 2).await;

    let mut rx = bars.events();
    for time in [MINUTE, MINUTE + 60] {
        let got = rx.try_recv();
        assert!(
            matches!(&got, Ok(FeedEvent::Closed { bar, .. }) if bar.time == time),
            "{got:?}"
        );
    }
}

/// The row's tick is the relay's arrival, whether or not anyone has read.
#[tokio::test]
async fn the_tick_is_the_relays_arrival() {
    let vendor = FakeStream::new();
    let hub = hub_over(vendor.clone());
    let _bars = attach(&hub, SYMBOL, Policy::default()).expect("linked");
    settle("the relay subscribed", || !vendor.asked().is_empty()).await;

    vendor.publish(FakeStream::closed_bar(MINUTE, 12.5));
    settle("the bar forwarded", || hub.rows()[0].bars == 1).await;
    let rows = hub.rows();
    assert!(rows[0].last_tick_utc.is_some(), "{rows:?}");
}

/// A word is a provider or a handle whose venue serves data.
#[test]
fn a_word_is_a_provider_or_a_handle_whose_venue_serves_data() {
    crate::hub::plugin::seeded();
    let dir = tempfile::tempdir().expect("tempdir");
    let row = crate::accounts::mint(
        dir.path(),
        None,
        crate::accounts::Brokerage::of(taji_alpaca::venue()),
        false,
        "PA1234",
        "margin",
        "alpaca",
    )
    .expect("a row");
    let sim = crate::accounts::ensure_sim(dir.path()).expect("the sim row");
    assert_eq!(
        provider_of_word(dir.path(), "databento"),
        Some(taji_databento::provider())
    );
    assert_eq!(
        provider_of_word(dir.path(), &row.id),
        Some(taji_alpaca::provider())
    );
    assert_eq!(provider_of_word(dir.path(), &sim.id), None);
    assert_eq!(provider_of_word(dir.path(), "bogus_paper_0000"), None);
}

/// Alpaca's daily bars: stamped at ET midnight (05:00Z in January), the
/// window's `end` inclusive.
struct EtMidnightDaily;

impl HistoricalData for EtMidnightDaily {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        Box::pin(async move {
            Ok(days(start - DAY, end + DAY)
                .into_iter()
                .map(|bar| daily(bar.time + 5 * HOUR, 1.5))
                .filter(|bar| (start..=end).contains(&bar.time))
                .collect())
        })
    }
}

/// A daily tail after Tuesday's close off a vendor that stamps at ET midnight
/// ends on Tuesday, and what it stores answers the re-read alike.
#[test]
fn an_et_midnight_daily_tail_ends_on_the_last_closed_session() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(EtMidnightDaily));
    let tuesday = D0 + 7 * DAY; // 2024-01-09
    let ask = tail_now("AAPL", Timeframe::Daily, 5, Some(tuesday + 22 * HOUR));
    let read = || {
        let answer = hub
            .fetch_cut(&ask, &pinned(Some(taji_alpaca::provider())))
            .block()
            .expect("an answer");
        bars_of(&answer.parts[0])
            .iter()
            .map(|bar| bar.time)
            .collect::<Vec<_>>()
    };
    let first = read();
    assert_eq!(
        first,
        [D0 + DAY, D0 + 2 * DAY, D0 + 3 * DAY, D0 + 6 * DAY, tuesday]
    );
    assert_eq!(read(), first, "the re-read off the store");
}

/// A vendor whose `end` is inclusive answers the bar AT a piece's end: it is
/// not the piece's, and its month, held outside the write, keeps its rows.
#[test]
fn a_bar_at_the_pieces_end_does_not_rewrite_the_next_month() {
    let (_tmp, store) = store();
    let (jan_31, feb_1, feb_3, feb_28) =
        (1_706_659_200, 1_706_745_600, 1_706_918_400, 1_709_078_400);
    let hourly = |from: i64, to: i64| -> Vec<OHLCV> {
        (from..=to).step_by(3_600).map(|t| daily(t, 1.5)).collect()
    };
    let february = hourly(feb_3, feb_28 - 3_600);
    seed_symbol(
        &store,
        ("BTC/USD", InstrumentClass::Crypto),
        Interval::OneMinute,
        &february,
        feb_28,
    );
    let ask = HistoryAsk {
        item: it("crypto:BTC/USD"),
        timeframe: Timeframe::OneMinute,
        ..daily_ask(jan_31, feb_1)
    };
    let answer = serve(
        &ask,
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        feb_28 + DAY,
        (None, None),
        false,
        &|_, from, to| Ok(hourly(from, to)),
    )
    .expect("the read");
    assert_eq!(answer.rows.len(), 24);
    let series = store
        .find(
            "BTC/USD",
            Interval::OneMinute,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
        .expect("the series");
    let held = store
        .read(&series, Timeframe::OneMinute, feb_1, feb_28)
        .expect("February reads");
    assert_eq!(held, february, "February was rewritten");
    assert_eq!(series.rows, february.len() + 24);
}

/// A month that does not read fails the read: no vendor is asked and no
/// other month is rewritten.
#[test]
fn an_unreadable_month_is_an_error_not_a_rewrite() {
    let (_tmp, store) = store();
    let day = |month: i8, d: i8| {
        jiff::civil::date(2024, month, d)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("a UTC day")
            .timestamp()
            .as_second()
    };
    let times: Vec<i64> = (1..=6).map(|month| day(month, 15) + 15 * HOUR).collect();
    stored_minutes(&store, SYMBOL, &times);
    let series = store
        .find(
            SYMBOL,
            Interval::OneMinute,
            Adjustment::SplitSpinoff,
            None,
            EquitySession::Regular,
        )
        .expect("the series");
    let others = || {
        [1, 2, 4, 5, 6].map(|month| {
            store
                .read(&series, Timeframe::OneMinute, day(month, 1), day(month, 28))
                .expect("a month")
        })
    };
    let before = others();
    // A volume DECIMAL(38,10) holds and a `Decimal` does not.
    super::store::execute(
        &store.root,
        &format!(
            "UPDATE bars_1m SET volume = 1e27 WHERE dataset = {} AND t = {}",
            super::store::layout::dataset_id(&series.id),
            times[2]
        ),
    )
    .expect("March unreadable");
    let vendor = Vendor::new(Vec::new());
    let ask = HistoryAsk {
        timeframe: Timeframe::OneMinute,
        ..daily_ask(day(3, 15), day(3, 16))
    };
    let read = serve_over(&vendor, &store, &ask, day(7, 1));
    assert!(read.is_err(), "{read:?}");
    let refreshed = serve(
        &ask,
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        day(7, 1),
        (None, None),
        true,
        &|timeframe, from, to| vendor.serve(timeframe, from, to),
    );
    assert!(refreshed.is_err(), "{refreshed:?}");
    assert_eq!(vendor.asked(), []);
    assert_eq!(others(), before);
}

/// At 16:05 ET Alpaca's ceiling, 16 minutes back, is still inside the
/// session: an empty answer holds nothing of the day it could not ask for,
/// and the read past the ceiling asks for it.
#[test]
fn a_read_inside_the_ceiling_lag_holds_no_just_closed_day() {
    let (_tmp, store) = store();
    let oct14 = 1_791_936_000;
    let rows: Vec<OHLCV> = calendar::sessions(
        SessionCalendar::UsEquities,
        jiff::civil::date(2026, 9, 1),
        jiff::civil::date(2026, 10, 13),
    )
    .iter()
    .filter_map(|s| s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
    .map(|z| daily(z.timestamp().as_second(), 1.5))
    .collect();
    seed_alpaca(&store, Interval::Daily, &rows, oct14);
    let vendor = Vendor::new(Vec::new());
    let ask = daily_ask(oct14, oct14 + DAY);
    serve_over(&vendor, &store, &ask, oct14 + 20 * HOUR + 300).expect("the first read");
    assert_eq!(
        held_series(&store).held().last().map(|&(_, end)| end),
        Some(oct14)
    );
    let asked = vendor.asked().len();
    serve_over(&vendor, &store, &ask, oct14 + 20 * HOUR + 1_800).expect("the second read");
    assert!(
        vendor.asked()[asked..]
            .iter()
            .any(|&(from, to)| (from..to).contains(&oct14)),
        "{:?}",
        vendor.asked()
    );
}

/// A chain asked by its underlying with no class, an index's or an equity's
/// spelling, is the underlying's options, and reaches a source declaring
/// `chains` for class `option` alone.
#[test]
fn a_chain_asked_by_its_underlying_reads_its_options() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let (hub, _server) = schwab_chain_hub(&runtime, &store, [4.0, 4.0]);
    let answer = hub
        .fetch_cut(&chain_ask(&["index:SPX", "equity:SPX"]), &Policy::default())
        .block()
        .expect("both answered");
    assert!(answer.missing.is_empty(), "{:?}", answer.missing);
    for part in &answer.parts {
        assert_eq!(
            (part.class, part.provider),
            (Some(InstrumentClass::Option), Some(taji_schwab::provider())),
            "{part:?}"
        );
    }
    assert_eq!(answer.parts.len(), 2);
}

/// `Hub::fetch` answers a chain typed, a chain batch with the source's spot.
#[test]
fn a_chain_read_is_typed_with_its_spot() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let (hub, _server) = schwab_chain_hub(&runtime, &store, [4.0, 4.0]);
    let part = sole_part(
        hub.fetch_cut(&chain_ask(&["index:SPX"]), &Policy::default())
            .block(),
    )
    .expect("a chain");
    assert!(part.rows.batch().is_some(), "{:?}", part.rows);
    assert_eq!(chain_seen(&part)["spot"], 5_801.5);
    assert_eq!(part.count, 2);
}

// ── get ────────────────────────────────────────────────────────────────

/// A bars client that records each window it was asked for and serves a
/// daily bar per session day inside it, priced as [`seed_aapl`] holds them.
struct Windows(Mutex<Vec<(i64, i64)>>);

impl HistoricalData for Windows {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.0.lock().expect("the windows").push((start, end));
        let bars = days(start, end)
            .into_iter()
            .map(|bar| daily(bar.time, 10.0 + ((bar.time - D0) / DAY) as f64))
            .collect();
        Box::pin(async move { Ok(bars) })
    }
}

fn massive() -> Policy {
    Policy {
        provider: Some(taji_massive::provider()),
        ..Policy::default()
    }
}

/// A span the store holds whole is its rows as the store reads them, and no
/// vendor is asked.
#[test]
fn a_held_span_gets_the_stores_rows() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    let rows = got_rows(
        hub.got(&daily_get(D0, D0 + 20 * DAY), &alpaca())
            .block()
            .expect("rows"),
    );
    let held = store
        .read(&held_series(&store), Timeframe::Daily, D0, D0 + 20 * DAY)
        .expect("the store's rows");
    assert_eq!(
        micros(&rows, "start_dt"),
        held.iter().map(|b| b.time * 1_000_000).collect::<Vec<_>>()
    );
    let closes = rows
        .column_by_name("close")
        .and_then(|c| c.as_any().downcast_ref::<arrow::array::Decimal128Array>())
        .expect("closes");
    assert_eq!(
        (0..closes.len())
            .map(|i| taji_brokerage::read::dec_at(closes, i))
            .collect::<Vec<_>>(),
        held.iter().map(|b| Some(b.close)).collect::<Vec<_>>()
    );
    assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
}

/// `store_only` over a half-held span is a miss of exactly the unheld half,
/// priced by the vendor's dry run, and fetches nothing.
#[test]
fn a_half_held_store_only_get_is_a_priced_miss_of_the_gap() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    *lock(&hub.wanted) = vec![taji_alpaca::provider()];
    let policy = Policy {
        store_only: true,
        ..alpaca()
    };
    let got = hub
        .got(&daily_get(D0, D0 + 30 * DAY), &policy)
        .block()
        .expect("an answer");
    assert_eq!(
        got,
        Got::Miss(Miss {
            gaps: vec![taji_brokerage::Gap {
                product: DataProduct::Bars,
                provider: taji_alpaca::provider(),
                symbol: item(SYMBOL),
                timeframe: Some(Timeframe::Daily),
                from: D0 + 20 * DAY,
                to: D0 + 30 * DAY,
                adjustment: Some(Adjustment::SplitSpinoff),
                session: EquitySession::Regular,
            }],
            quote_usd: Some(FAKE_COST),
            reason: None,
        })
    );
    assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
}

/// A free provider is asked for the gap alone, reaching back only the week
/// [`overlap`] proves a restatement with.
#[test]
fn a_free_get_fetches_only_the_gap() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(Windows(Mutex::new(Vec::new())));
    hub.seat(taji_alpaca::provider(), vendor.clone());
    let rows = got_rows(
        hub.got(&daily_get(D0, D0 + 30 * DAY), &alpaca())
            .block()
            .expect("rows"),
    );
    let asked = vendor.0.lock().expect("the windows").clone();
    assert_eq!(
        asked,
        [(D0 + 20 * DAY - overlap(Interval::Daily), D0 + 30 * DAY)]
    );
    assert!(rows.num_rows() > 20, "{}", rows.num_rows());
}

/// `at` refuses a `to` past it, and inside a held span answers no row that
/// ends after it.
#[test]
fn at_refuses_lookahead_and_cuts_at_knowable() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    let hub = stored_hub(&runtime, &store);
    let past = Get {
        at: Some(D0 + 5 * DAY),
        ..daily_get(D0, D0 + 10 * DAY)
    };
    assert!(matches!(
        hub.got(&past, &alpaca()).block(),
        Err(ReadError::Lookahead { .. })
    ));
    assert_eq!(
        ReadError::Lookahead {
            at: 0,
            to: 1,
            reason: String::new()
        }
        .status(),
        400
    );
    // Noon UTC on 2024-01-11: that session's bar has begun, not closed.
    let at = D0 + 9 * DAY + 12 * 3_600;
    hub.seat(taji_alpaca::provider(), Arc::new(FakeHistory::new()));
    let rows = got_rows(
        hub.got(
            &Get {
                at: Some(at),
                adjustment: Some(Adjustment::Raw),
                ..daily_get(D0, at)
            },
            &alpaca(),
        )
        .block()
        .expect("rows"),
    );
    let ends = micros(&rows, "knowable");
    assert!(!ends.is_empty());
    assert!(ends.iter().all(|&end| end <= at * 1_000_000), "{ends:?}");
    assert!(
        micros(&rows, "start_dt")
            .iter()
            .all(|&start| start < (D0 + 9 * DAY) * 1_000_000),
        "the 01-11 bar is not knowable at noon"
    );
}

/// `earn` registered twice, released 08:00 UTC on its row's date, columns
/// `eps` (v1 `1, 2, 3, 4`, v2 doubled) and `date`; rows on D0, D0+1d twice
/// and D0+2d.
fn series_store() -> (tempfile::TempDir, Store) {
    use super::store::{Available, Custom, Kind, Origin, Provenance, Table};
    let (tmp, store) = store();
    for version in [1_u32, 2] {
        let k = f64::from(version);
        let table = Table {
            columns: vec!["eps".into(), "date".into()],
            rows: [D0, D0 + DAY, D0 + DAY + 3_600, D0 + 2 * DAY]
                .into_iter()
                .zip([1.0, 2.0, 3.0, 4.0])
                .map(|(ts, eps)| (ts, vec![k * eps, ts as f64]))
                .collect(),
        };
        let custom = Provenance {
            id: format!("series:earn@{version}"),
            origin: Origin::Custom(Custom {
                name: "earn".into(),
                version,
                sha256: "0".repeat(64),
                kind: Kind::Series,
                columns: table.columns.clone(),
                source: "a test".into(),
                url: None,
                how: None,
                available: Some(Available::LocalTime {
                    local_time: "08:00".into(),
                    zone: "UTC".into(),
                }),
                from_utc: Some(D0),
                to_utc: Some(D0 + 2 * DAY),
                arrived: Vec::new(),
            }),
            fetched_at_utc: 0,
            cost_usd: Decimal::ZERO,
            rows: 4,
            desk_id: "d".into(),
        };
        super::store::write_table(&store.root, &custom, &table).expect("the series");
    }
    (tmp, store)
}

/// A series `get` at `at`: no row knowable past it, the rows knowable before
/// it kept, one knowable at `to` not, `limit` the last rows by (knowable,
/// timestamp), `@1` pinned, an unregistered name `missing`, a `to` past `at`'s
/// second `lookahead`, a span over its `limit` a page ending on a whole second.
#[test]
fn a_series_get_is_cut_where_each_row_is_knowable() {
    let (_tmp, store) = series_store();
    let known = D0 + DAY + 8 * 3_600;
    let at = known + 1;
    let ask = |symbols: &[&str], limit: Option<usize>, from: Option<i64>, to: i64| Get {
        product: DataProduct::Series,
        provider: None,
        class: None,
        symbols: (symbols.iter())
            .map(|s| format!("series:{s}").parse().expect(s))
            .collect(),
        timeframe: None,
        adjustment: None,
        session: Some(EquitySession::Regular),
        words: Default::default(),
        limit,
        from,
        to,
        at: Some(at),
    };
    let read = |g: &Get| {
        super::get::answer(&super::Local, &store, g, &Policy::default(), at + DAY)
            .block()
            .map(|a| a.expect("a series never misses"))
    };
    let rows = |answer: &Answer, i: usize| match &answer.parts[i].rows {
        Rows::Series {
            columns,
            t,
            knowable_utc,
            values,
        } => (
            columns.clone(),
            t.clone(),
            knowable_utc.clone(),
            values.clone(),
        ),
        other => panic!("not series rows: {other:?}"),
    };
    let all = read(&ask(&["earn", "nope"], None, None, at)).expect("rows");
    let (columns, t, knowable, values) = rows(&all, 0);
    assert_eq!(columns, ["eps", "date"]);
    assert_eq!(t, [D0, D0 + DAY, D0 + DAY + 3_600]);
    assert_eq!(knowable, [D0 + 8 * 3_600, known, known]);
    assert_eq!(values[0], [2.0, 4.0, 6.0], "the newest version");
    assert!(!all.parts[0].clamped);
    assert_eq!(all.missing.len(), 1);
    assert_eq!(all.missing[0].symbol.to_string(), "series:nope");
    assert_eq!(
        all.missing[0].error,
        ReadError::BadAsk {
            reason: "data_register nope first".into()
        }
    );
    let last = read(&ask(&["earn@1"], Some(2), None, at)).expect("rows");
    let (_, t, _, values) = rows(&last, 0);
    assert_eq!(t, [D0 + DAY, D0 + DAY + 3_600]);
    assert_eq!(values[0], [2.0, 3.0], "version 1");
    assert_eq!(last.parts[0].symbol, Some("series:earn@1".parse().unwrap()));
    let span = read(&ask(&["earn"], None, Some(known), at)).expect("rows");
    assert_eq!(rows(&span, 0).1, [D0 + DAY, D0 + DAY + 3_600]);
    let before = read(&ask(&["earn"], None, None, known)).expect("rows");
    assert_eq!(rows(&before, 0).1, [D0], "knowable at to");
    let page = read(&ask(&["earn"], Some(1), Some(D0), at)).expect("a page");
    assert_eq!(rows(&page, 0).1, [D0]);
    assert!(page.parts[0].clamped);
    assert_eq!(page.parts[0].through_utc, Some(D0 + 8 * 3_600 + 1));
    assert!(matches!(
        read(&ask(
            &["earn"],
            None,
            None,
            taji_brokerage::read::open_end(at) + 1
        )),
        Err(ReadError::Lookahead { .. })
    ));
}

/// A series `get` reads its named table's own versions, never the store's
/// listing: beside another registered table and stored bars, it lists
/// nothing, and still answers the newest version and an unknown name.
#[test]
fn a_series_get_reads_only_its_named_table() {
    let (_tmp, store) = series_store();
    stored_minutes(&store, "SPY", &[D0 + 14 * 3_600 + 1_800]);
    let other = super::store::Table {
        columns: vec!["value".into()],
        rows: vec![(D0, vec![1.0])],
    };
    let mut registered = super::store::list(&store.root)
        .into_iter()
        .find(|p| p.id == "series:earn@1")
        .expect("earn v1");
    registered.id = "series:other@1".into();
    if let super::store::Origin::Custom(c) = &mut registered.origin {
        c.name = "other".into();
        c.columns = other.columns.clone();
    }
    super::store::write_table(&store.root, &registered, &other).expect("other");
    // Past the 08:00 rows: a row knowable at `to` is out.
    let at = D0 + DAY + 8 * 3_600 + 1;
    let g = Get {
        product: DataProduct::Series,
        provider: None,
        class: None,
        symbols: vec![
            "series:earn".parse().unwrap(),
            "series:nope".parse().unwrap(),
        ],
        timeframe: None,
        adjustment: None,
        session: Some(EquitySession::Regular),
        words: Default::default(),
        limit: None,
        from: None,
        to: at,
        at: Some(at),
    };
    let answer = super::get::answer(&super::Local, &store, &g, &Policy::default(), at)
        .block()
        .expect("a read")
        .expect("no miss");
    let Rows::Series { values, .. } = &answer.parts[0].rows else {
        panic!("not series rows");
    };
    assert_eq!(values[0], [2.0, 4.0, 6.0], "the newest version");
    assert_eq!(answer.missing[0].symbol.to_string(), "series:nope");
}

/// A vendor answering every span empty, listing every symbol but `ZZQXJ`.
struct Lists;

impl HistoricalData for Lists {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn listed(
        &self,
        item: &Subject,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<bool>> + Send + '_>> {
        let listed = item.key() != "ZZQXJ";
        Box::pin(async move { Some(listed) })
    }
}

/// An empty answer for a symbol the vendor lists no such thing as is
/// `not_listed`: nothing stored, `held` unchanged. A listed symbol's empty
/// span is held as answered. Alpaca answers an unknown symbol's bars 200 and
/// empty, its asset 404 (probed 2026-10-21); TradeStation refuses it 400
/// `Invalid Symbol` (`plugins/tradestation/README.md`); Databento answers 200
/// with it under `not_found` (`plugins/databento/README.md`); Robinhood,
/// Schwab and Massive are unmeasured here. Taji refuses, as
/// TradeStation does and Databento's `not_found` says.
#[test]
fn an_unlisted_symbols_empty_bars_are_refused_and_store_nothing() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(Lists));
    let read = |symbol: &str| {
        let ask = HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
            ..daily_ask(D0, D0 + 5 * DAY)
        };
        read_one(&hub, &ask, Some(taji_alpaca::provider()))
    };
    let held = |symbol: &str| {
        store.settled().expect("landed");
        get::held_spans(&store.root, None, &[item(symbol)])
    };
    assert!(
        matches!(read("ZZQXJ"), Err(ReadError::NotListed { .. })),
        "{:?}",
        read("ZZQXJ")
    );
    assert_eq!(held("ZZQXJ"), Vec::new());
    let empty = read("MSFT").expect("an empty span");
    assert_eq!(empty.count, 0);
    assert_eq!(held("MSFT").len(), 1);
}

/// Databento's bars client, refusing the symbol with its 422 at the price or
/// at the read.
struct Unresolved {
    priced: bool,
}

const UNRESOLVED: &str = "symbology_invalid_request: None of the symbols could be resolved";

impl HistoricalData for Unresolved {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        Box::pin(async {
            Err(BrokerageError::Refused {
                status: 422,
                body: UNRESOLVED.into(),
            })
        })
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        self.get_bars(item, timeframe, start, end)
    }

    fn fetch_cost(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Decimal, BrokerageError>> + Send + '_>,
    > {
        let priced = self.priced;
        Box::pin(async move {
            if priced {
                Ok(FAKE_COST)
            } else {
                Err(BrokerageError::Refused {
                    status: 422,
                    body: UNRESOLVED.into(),
                })
            }
        })
    }
}

/// Databento's 422 "None of the symbols could be resolved" (measured,
/// `plugins/databento/README.md`), at the price or at the read, is `not_listed`
/// as every other bars vendor's unknown symbol is, and stores nothing.
#[test]
fn databentos_unresolved_symbol_is_not_listed_at_the_price_and_at_the_read() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    for (priced, dry_run) in [(false, true), (true, false)] {
        let (_tmp, store) = store();
        let hub = stored_hub(&runtime, &store);
        hub.seat(taji_databento::provider(), Arc::new(Unresolved { priced }));
        let ask = HistoryAsk {
            item: it("future:ESZ99"),
            timeframe: Timeframe::OneMinute,
            from: MINUTE,
            to: MINUTE + 3_600,
            adjustment: Adjustment::Raw,
            session: EquitySession::Regular,
            limit: None,
        };
        let policy = Policy {
            buy: true,
            dry_run,
            ..pinned(Some(taji_databento::provider()))
        };
        let refused = sole_part(
            hub.fetch_cut(&bars_get(std::slice::from_ref(&ask)), &policy)
                .block(),
        );
        assert!(
            matches!(&refused, Err(ReadError::NotListed { symbol, .. }) if symbol == "ESZ99"),
            "dry_run {dry_run}: {refused:?}"
        );
        assert_eq!(
            get::held_spans(&store.root, None, &[item("ESZ99")]),
            Vec::new()
        );
    }
}

/// `held_spans` lists a span the vendor answered empty: held, no rows.
#[test]
fn held_spans_list_a_vendor_empty_day() {
    let (_tmp, store) = store();
    let series = Series {
        symbol: "MSFT".into(),
        class: InstrumentClass::Equity,
        interval: Interval::Daily,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: EquitySession::Regular,
    };
    let day = (D0 + 5 * DAY, D0 + 6 * DAY);
    store
        .seed(
            &series,
            &[],
            day,
            false,
            Fetch {
                at_utc: AFTER_CLOSE,
                from: day.0,
                to: day.1,
                rows: 0,
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the empty day");
    seed_aapl(&store);
    let held = get::held_spans(&store.root, Some(DataProduct::Bars), &[item("MSFT")]);
    assert_eq!(
        held,
        vec![HeldSpan {
            product: DataProduct::Bars,
            provider: taji_alpaca::provider(),
            symbol: item("MSFT"),
            timeframe: Some(Timeframe::Daily),
            adjustment: Adjustment::SplitSpinoff,
            spans: vec![SessionSpan {
                from: day.0,
                to: day.1,
                session: Some(EquitySession::Regular),
            }],
            rows: 0,
        }]
    );
    assert_eq!(
        get::held_spans(&store.root, None, &[]).len(),
        2,
        "MSFT and AAPL"
    );
}

/// A series held in two sessions is one `held` entry: its rows counted once.
#[test]
fn a_series_held_in_two_sessions_is_one_held_entry() {
    let premarket = MINUTE - 31 * 60;
    let vendor = Vendor::new((0..60).map(|i| daily(premarket + i * 60, 1.0)).collect());
    let ask = |session| HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::OneMinute,
        from: premarket,
        to: premarket + 3_600,
        adjustment: Adjustment::SplitSpinoff,
        session,
        limit: None,
    };
    let (_tmp, store) = store();
    for session in [EquitySession::Regular, EquitySession::Extended] {
        serve_over(&vendor, &store, &ask(session), AFTER_CLOSE).expect("the vendor answers");
    }
    let held = get::held_spans(&store.root, Some(DataProduct::Bars), &[]);
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].rows, 60);
    let span = |session| SessionSpan {
        from: premarket,
        to: premarket + 3_600,
        session: Some(session),
    };
    let premarket_and_settle = SessionSpan {
        to: MINUTE - 60 + 3_600,
        ..span(EquitySession::Extended)
    };
    assert_eq!(
        held[0].spans,
        [span(EquitySession::Regular), premarket_and_settle]
    );
}

/// A bars client serving a 1m bar for every minute of `[start, end)`, the
/// running one included.
struct Minutes;

impl HistoricalData for Minutes {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        let first = start - start.rem_euclid(60);
        let bars = (first..end)
            .step_by(60)
            .filter(|t| *t >= start)
            .map(|t| daily(t, 1.5))
            .collect();
        Box::pin(async move { Ok(bars) })
    }
}

/// An `at` past now cuts at now: the running minute ends past it, so it is
/// not answered as closed.
#[test]
fn an_at_past_now_answers_no_running_bar() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(Minutes));
    // Whenever in its minute this runs, the range holds the running bar.
    let now = taji_types::clock::now().as_second();
    let open = now - now % 60;
    let g = Get {
        class: Some(InstrumentClass::Crypto),
        symbols: vec!["crypto:BTC/USD".parse().unwrap()],
        timeframe: Some(Timeframe::OneMinute),
        adjustment: None,
        at: Some(open + 3_600),
        ..daily_get(open - 600, open + 120)
    };
    let rows = got_rows(hub.got(&g, &alpaca()).block().expect("rows"));
    let now = taji_types::clock::now().as_second();
    let ends = micros(&rows, "knowable");
    assert!(!ends.is_empty());
    assert!(
        ends.iter().all(|&end| end <= now * 1_000_000),
        "a bar ending past now {now}: {ends:?}"
    );
}

/// An `at` read of an equity's split-spinoff bars answers the provider's
/// adjusted rows knowable at `at`, on the basis asked and
/// from the store alone.
#[test]
fn an_at_read_of_split_spinoff_equity_bars_answers() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    seed_aapl(&store);
    // Raw is held for the first three days only: a read that looks up the
    // wrong basis finds it lacking the fifth.
    seed_aapl_on(&store, Adjustment::Raw, 100.0, 3);
    let hub = stored_hub(&runtime, &store);
    let vendor = Arc::new(FakeHistory::new());
    hub.seat(taji_alpaca::provider(), vendor.clone());
    // Thu 01-04's bar starts before `at` but is knowable only at its 21:00Z
    // close, so the cut alone leaves it out until then.
    let close = D0 + 2 * DAY + 21 * 3_600;
    let read = |adjustment: Option<Adjustment>, at: i64, policy: &Policy| {
        let g = Get {
            adjustment,
            at: Some(at),
            ..daily_get(D0, at)
        };
        let now = taji_types::clock::now().as_second();
        let answer = hub
            .get(&g, policy, now)
            .block()
            .expect("an answer")
            .expect("rows");
        let [part] = answer.parts.as_slice() else {
            panic!("one symbol, one part: {:?}", answer.parts.len());
        };
        let rows = part.rows.batch().expect("rows");
        let closes = rows
            .column_by_name("close")
            .and_then(|c| c.as_any().downcast_ref::<arrow::array::Decimal128Array>())
            .expect("closes");
        let closes: Vec<_> = (0..closes.len())
            .map(|i| taji_brokerage::read::dec_at(closes, i))
            .collect();
        (closes, stated(part).1.map(str::to_string))
    };
    let closes = |base: f64, n: usize| (0..n).map(|i| Some(d(base + i as f64))).collect::<Vec<_>>();
    let split = || Some("split-spinoff".to_string());
    // `store_only` reads the held series alone, by the basis the read names.
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    for policy in [alpaca(), held] {
        assert_eq!(read(None, close, &policy), (closes(10.0, 3), split()));
        assert_eq!(read(None, close - 1, &policy), (closes(10.0, 2), split()));
        // Sat 01-06's bar is knowable at Sun's midnight, `at` itself.
        assert_eq!(
            read(None, D0 + 5 * DAY, &policy),
            (closes(10.0, 5), split())
        );
        assert_eq!(
            read(Some(Adjustment::Raw), close, &policy),
            (closes(100.0, 3), Some("raw".to_string()))
        );
    }
    assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
}

/// A tail (no `from`) answers each symbol's last `limit` rows knowable at
/// `at`; a symbol holding fewer answers all it holds, from its series' start.
#[test]
fn a_tail_answers_its_limit_a_symbol_a_short_one_from_its_start() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let held = (D0 - 30 * DAY, D0 + 20 * DAY);
    hold_daily(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        held,
    );
    let early: Vec<OHLCV> = (25..28).map(|i| daily(D0 - i * DAY, 10.0)).rev().collect();
    hold_daily_rows(
        &store,
        "MSFT",
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        held,
        early,
    );
    let hub = stored_hub(&runtime, &store);
    let at = D0 + 20 * DAY;
    let tail = Get {
        symbols: vec![item(SYMBOL), "equity:MSFT".parse().unwrap()],
        from: None,
        limit: Some(5),
        at: Some(at),
        ..daily_get(D0, at)
    };
    let policy = Policy {
        store_only: true,
        ..alpaca()
    };
    let answer = hub
        .get(&tail, &policy, at)
        .block()
        .expect("an answer")
        .expect("no miss");
    let stamps: Vec<Vec<i64>> = answer
        .parts
        .iter()
        .map(|part| bars_of(part).iter().map(|b| b.time).collect())
        .collect();
    assert_eq!(
        stamps,
        [
            (15..20).map(|i| D0 + i * DAY).collect::<Vec<_>>(),
            vec![D0 - 27 * DAY, D0 - 26 * DAY, D0 - 25 * DAY],
        ]
    );
}

/// A tail cut at an `at` inside a session counts back from the newest bar
/// knowable then: two daily bars at Thu 2024-01-04 12:00 ET are Tue's and
/// Wed's, so its gap starts Tue, not Wed.
#[test]
fn a_tail_at_an_instant_between_bars_counts_from_the_newest_knowable() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let at = D0 + 2 * DAY + 17 * 3_600;
    let tail = Get {
        from: None,
        limit: Some(2),
        at: Some(at),
        ..daily_get(D0, at)
    };
    let policy = Policy {
        store_only: true,
        ..alpaca()
    };
    let miss = hub
        .get(&tail, &policy, at + 7 * DAY)
        .block()
        .expect("an answer")
        .expect_err("a miss");
    assert_eq!(
        miss.gaps.iter().map(|gap| gap.from).min(),
        Some(D0),
        "{miss:?}"
    );
}

/// A tail whose span holds fewer than its limit is read again from its
/// series' first held instant; a hole there is the tail's miss, never a
/// short answer.
#[test]
fn a_tail_whose_second_read_misses_is_a_miss() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_daily(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0 - 60 * DAY, D0 - 50 * DAY),
    );
    hold_daily_rows(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0 - 10 * DAY, D0 + 20 * DAY),
        vec![daily(D0 + 17 * DAY, 10.0), daily(D0 + 18 * DAY, 10.0)],
    );
    let hub = stored_hub(&runtime, &store);
    let at = D0 + 20 * DAY;
    let tail = Get {
        from: None,
        limit: Some(5),
        at: Some(at),
        ..daily_get(D0, at)
    };
    let policy = Policy {
        store_only: true,
        ..alpaca()
    };
    let miss = hub
        .get(&tail, &policy, at)
        .block()
        .expect("an answer")
        .expect_err("a miss");
    assert!(
        miss.gaps
            .iter()
            .any(|gap| gap.from == D0 - 50 * DAY && gap.to == D0 - 10 * DAY),
        "{miss:?}"
    );
}

/// Unpinned `store_only` takes any provider's series on the read's basis that
/// covers the span: TradeStation's daily bars answer where Alpaca's reach
/// further back but not to the end.
#[test]
fn an_unpinned_store_only_get_reads_whichever_series_covers_it() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_daily(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0 - 30 * DAY, D0 + 5 * DAY),
    );
    hold_daily(
        &store,
        SYMBOL,
        taji_tradestation::provider(),
        Adjustment::SplitSpinoff,
        (D0, D0 + 20 * DAY),
    );
    let hub = stored_hub(&runtime, &store);
    let got = hub
        .got(
            &unpinned(&[SYMBOL]),
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let rows = got_rows(got);
    assert_eq!(rows.num_rows(), 20);
}

/// A quotes get is now: one naming an `at` is `bad_ask`, never a
/// quote read as of then.
#[test]
fn a_quotes_get_naming_at_is_refused() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let at = D0 + 10 * DAY;
    let quotes = Get {
        product: DataProduct::Quotes,
        timeframe: None,
        from: None,
        at: Some(at),
        ..daily_get(D0, at)
    };
    let refused = hub.get(&quotes, &alpaca(), at + DAY).block();
    assert!(
        matches!(&refused, Err(ReadError::BadAsk { reason }) if reason.contains("at")),
        "{refused:?}"
    );
}

/// A quotes tail's `limit` reaches the plane.
#[test]
fn a_quotes_get_carries_its_limit_to_the_plane() {
    struct Asked(std::sync::Mutex<Vec<Get>>);
    #[async_trait::async_trait]
    impl HistoryPlane for Asked {
        async fn fetch(&self, g: &Get, _: &Policy, _: &Paid) -> Result<Answer, ReadError> {
            lock(&self.0).push(g.clone());
            Err(ReadError::BadAsk {
                reason: "recorded".into(),
            })
        }
    }
    let (_tmp, store) = store();
    let plane = Asked(Default::default());
    let tail = Get {
        product: DataProduct::Quotes,
        timeframe: None,
        from: None,
        at: None,
        limit: Some(3),
        ..daily_get(D0, D0 + DAY)
    };
    let _ = super::get::answer(&plane, &store, &tail, &alpaca(), D0 + DAY).block();
    assert_eq!(
        lock(&plane.0).iter().map(|g| g.limit).collect::<Vec<_>>(),
        [Some(3)]
    );
}

/// `symbols`' daily bars over `[D0, D0 + 20d)`, no provider or basis named.
fn unpinned(symbols: &[&str]) -> Get {
    Get {
        provider: None,
        adjustment: None,
        symbols: symbols.iter().map(|s| item(s)).collect(),
        ..daily_get(D0, D0 + 20 * DAY)
    }
}

/// An unpinned `store_only` read is on one basis: split-spinoff unworded,
/// else the asked one. A symbol held only on another is a gap.
#[test]
fn an_unpinned_store_only_get_reads_one_basis() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let span = (D0, D0 + 20 * DAY);
    hold_daily(
        &store,
        "AAPL",
        taji_databento::provider(),
        Adjustment::Raw,
        span,
    );
    hold_daily(
        &store,
        "MSFT",
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        span,
    );
    let hub = stored_hub(&runtime, &store);
    let gaps = |adjustment| {
        let got = hub
            .got(
                &Get {
                    adjustment,
                    ..unpinned(&["AAPL", "MSFT"])
                },
                &Policy {
                    store_only: true,
                    ..Policy::default()
                },
            )
            .block()
            .expect("an answer");
        let Got::Miss(miss) = got else {
            panic!("rows over a symbol held on another basis");
        };
        miss.gaps
            .iter()
            .map(|gap| gap.symbol.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(gaps(None), ["equity:AAPL"]);
    assert_eq!(gaps(Some(Adjustment::Raw)), ["equity:MSFT"]);
}

/// One SPY chain snapshot at `at_us`, two puts quoted, held off Alpaca.
fn hold_snapshot(store: &Store, at_us: i64) {
    hold_snapshot_of(store, taji_alpaca::provider(), at_us);
}

/// [`hold_snapshot`] held off `provider`.
pub(crate) fn hold_snapshot_of(store: &Store, provider: ProviderId, at_us: i64) {
    hold_snapshot_quoted(store, provider, at_us, None);
}

/// [`hold_snapshot_of`] with each row quoted at the vendor time `quoted_us`.
fn hold_snapshot_quoted(store: &Store, provider: ProviderId, at_us: i64, quoted_us: Option<i64>) {
    let rows = ["SPY261120P00495000", "SPY261120P00500000"]
        .iter()
        .map(|contract| {
            let mut row =
                taji_brokerage::chain::ChainRow::listing("SPY", contract).expect("an option");
            row.ts = quoted_us.map(|us| jiff::Timestamp::from_microsecond(us).expect("an instant"));
            row.bid = Some(rust_decimal::Decimal::new(11, 1));
            row.ask = Some(rust_decimal::Decimal::new(12, 1));
            row
        })
        .collect();
    store
        .put_chain(
            &taji_brokerage::chain::Chain {
                underlying: "SPY".into(),
                provider,
                spot: Some(rust_decimal::Decimal::new(500, 0)),
                ts: jiff::Timestamp::from_microsecond(at_us).expect("an instant"),
                expiries: Vec::new(),
                rows,
                warnings: Vec::new(),
                feed: None,
            },
            &"equity:SPY".parse().unwrap(),
        )
        .expect("the snapshot");
    store.settled().expect("landed");
}

/// 2026-10-08 14:30 UTC.
const OCT_8_1430: i64 = 1_791_469_800;

/// SPY's held chains over `[from, to]`, `at` and `limit` as given.
fn chain_get(from: i64, to: i64, at: Option<i64>, limit: Option<usize>) -> Get {
    Get {
        product: DataProduct::Chains,
        provider: Some(taji_alpaca::provider()),
        class: None,
        symbols: vec!["equity:SPY".parse().unwrap()],
        timeframe: None,
        adjustment: None,
        session: Some(EquitySession::Regular),
        words: BTreeMap::new(),
        limit,
        from: Some(from),
        to,
        at,
    }
}

fn snapshots(answer: &Answer) -> Vec<(Option<i64>, usize)> {
    answer
        .parts
        .iter()
        .map(|part| (part.through_utc, part.count))
        .collect()
}

/// A held chain read: every snapshot in `[from, to]`, one part each; `at`
/// cuts a later one; a New York day with no file is a gap.
#[test]
fn held_chain_snapshots_read_cut_and_miss() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_snapshot(&store, OCT_8_1430 * 1_000_000);
    hold_snapshot(&store, (OCT_8_1430 + 60) * 1_000_000);
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let read = |g: &Get| {
        hub.get(g, &held, OCT_8_1430 + 7 * DAY)
            .block()
            .expect("an answer")
    };

    let both = read(&chain_get(OCT_8_1430 - 10, OCT_8_1430 + 60, None, None)).expect("rows");
    assert_eq!(
        snapshots(&both),
        [(Some(OCT_8_1430 + 1), 2), (Some(OCT_8_1430 + 61), 2)]
    );
    let stamped: Vec<i64> = (both.parts.iter())
        .map(|part| {
            let Rows::Batch(batch) = &part.rows else {
                panic!("a batch");
            };
            (batch.column_by_name("snapshot_dt").expect("snapshot_dt"))
                .as_any()
                .downcast_ref::<arrow::array::TimestampMicrosecondArray>()
                .expect("an instant")
                .value(0)
        })
        .collect();
    assert_eq!(
        stamped,
        [OCT_8_1430 * 1_000_000, (OCT_8_1430 + 60) * 1_000_000],
        "rows quoting no instant are stamped their own snapshot's, not the chain's last fetch"
    );

    let at = OCT_8_1430 + 30;
    let cut = read(&chain_get(OCT_8_1430 - 10, at, Some(at), None)).expect("rows");
    assert_eq!(snapshots(&cut), [(Some(OCT_8_1430 + 1), 2)]);

    let next_day = OCT_8_1430 + DAY;
    let miss = read(&chain_get(OCT_8_1430, next_day, None, None)).expect_err("a miss");
    assert_eq!(miss.gaps.len(), 1, "{miss:?}");
    assert_eq!(
        (miss.gaps[0].from, miss.gaps[0].to),
        (1_791_518_400, 1_791_604_800),
        "2026-10-09 in New York"
    );
}

/// Two held snapshots whose rows quote a vendor time an hour before each: a
/// part's `snapshot_dt` is its held instant, the rows' `ts` the vendor's.
#[test]
fn held_chain_snapshot_dt_is_its_held_instant() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let held_at = [OCT_8_1430 * 1_000_000, (OCT_8_1430 + 60) * 1_000_000];
    for at_us in held_at {
        hold_snapshot_quoted(
            &store,
            taji_alpaca::provider(),
            at_us,
            Some(at_us - 3_600_000_000),
        );
    }
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let answer = hub
        .get(
            &chain_get(OCT_8_1430 - 10, OCT_8_1430 + 60, None, None),
            &held,
            OCT_8_1430 + 7 * DAY,
        )
        .block()
        .expect("an answer")
        .expect("rows");
    let stamped: Vec<i64> = (answer.parts.iter())
        .map(|part| {
            let Rows::Batch(batch) = &part.rows else {
                panic!("a batch");
            };
            (batch.column_by_name("snapshot_dt").expect("snapshot_dt"))
                .as_any()
                .downcast_ref::<arrow::array::TimestampMicrosecondArray>()
                .expect("an instant")
                .value(0)
        })
        .collect();
    assert_eq!(stamped, held_at);
}

/// A held day clamped at its limit continues from the second after the last
/// answered snapshot's; a `from` past the day answers no part.
#[test]
fn a_held_chain_day_pages_from_the_last_answered_second() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    for n in 0..3 {
        hold_snapshot(&store, (OCT_8_1430 + 60 * n) * 1_000_000);
    }
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let at = OCT_8_1430 + 600;
    let page = |from: i64| {
        let g = chain_get(from, at, Some(at), Some(2));
        hub.get(&g, &held, OCT_8_1430 + 7 * DAY)
            .block()
            .expect("an answer")
            .expect("rows")
    };
    let first = page(OCT_8_1430 - 10);
    assert_eq!(snapshots(&first), [(Some(OCT_8_1430 + 1), 2)]);
    assert!(first.parts[0].clamped);
    let second = page(OCT_8_1430 + 1);
    assert_eq!(snapshots(&second), [(Some(OCT_8_1430 + 61), 2)]);
    assert!(second.parts[0].clamped);
    let third = page(OCT_8_1430 + 61);
    assert_eq!(snapshots(&third), [(Some(OCT_8_1430 + 121), 2)]);
    assert!(!third.parts[0].clamped);
    assert!(page(OCT_8_1430 + 121).parts.is_empty());
    assert!(page(at + 1).parts.is_empty());
}

/// A held chain snapshot holding an unfit row (a fractional open interest,
/// written by hand) refuses its symbol alone, a `missing` entry, while
/// another symbol's chain serves.
#[test]
fn an_unfit_held_chain_row_refuses_its_symbol_alone() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let at_us = OCT_8_1430 * 1_000_000;
    hold_snapshot(&store, at_us);
    store
        .put_chain(
            &taji_brokerage::chain::Chain {
                underlying: "QQQ".into(),
                provider: taji_alpaca::provider(),
                spot: Some(rust_decimal::Decimal::new(400, 0)),
                ts: jiff::Timestamp::from_microsecond(at_us).expect("an instant"),
                expiries: Vec::new(),
                rows: vec![taji_brokerage::chain::ChainRow {
                    bid: Some(rust_decimal::Decimal::new(11, 1)),
                    ask: Some(rust_decimal::Decimal::new(12, 1)),
                    ..taji_brokerage::chain::ChainRow::listing("QQQ", "QQQ261120P00400000")
                        .expect("an option")
                }],
                warnings: Vec::new(),
                feed: None,
            },
            &"equity:QQQ".parse().unwrap(),
        )
        .expect("the snapshot");
    let qqq = store::chain_id(&item("QQQ"), taji_alpaca::provider());
    store::execute(
        &store.root,
        &format!(
            "UPDATE chains SET open_interest = 1.5 WHERE dataset = {}",
            store::layout::dataset_id(&qqq)
        ),
    )
    .expect("the corrupt row");
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        symbols: vec!["equity:SPY".parse().unwrap(), "equity:QQQ".parse().unwrap()],
        ..chain_get(OCT_8_1430 - 10, OCT_8_1430 + 60, None, None)
    };
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let answer = hub
        .get(&g, &held, OCT_8_1430 + 7 * DAY)
        .block()
        .expect("an answer")
        .expect("rows");
    let symbols = |parts: Vec<Option<Subject>>| parts.into_iter().flatten().collect::<Vec<_>>();
    assert_eq!(
        symbols(answer.parts.iter().map(|p| p.symbol.clone()).collect()),
        [item("SPY")]
    );
    assert_eq!(answer.missing.len(), 1, "{:?}", answer.missing);
    assert_eq!(answer.missing[0].symbol.to_string(), "equity:QQQ");
    assert!(
        format!("{:?}", answer.missing[0].error).contains(&qqq),
        "{:?}",
        answer.missing[0].error
    );
}

/// Every symbol of a held chain read failing, one for an unfit held row and
/// one for holding nothing, refuses with the unfit row's error.
#[test]
fn an_unfit_held_chain_row_is_the_refusal_over_an_unheld_symbol() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let at_us = OCT_8_1430 * 1_000_000;
    hold_snapshot(&store, at_us);
    let spy = store::chain_id(&item("SPY"), taji_alpaca::provider());
    store::execute(
        &store.root,
        &format!(
            "UPDATE chains SET open_interest = 1.5 WHERE dataset = {}",
            store::layout::dataset_id(&spy)
        ),
    )
    .expect("the corrupt row");
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        symbols: vec!["equity:IWM".parse().unwrap(), "equity:SPY".parse().unwrap()],
        ..chain_get(OCT_8_1430 - 10, OCT_8_1430 + 60, None, None)
    };
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let refused = super::get::got(
        DataProduct::Chains,
        hub.get(&g, &held, OCT_8_1430 + 7 * DAY).block(),
    )
    .map(|_| ())
    .expect_err("refused");
    assert!(
        matches!(&refused, ReadError::Vendor { reason, .. } if reason.contains(&spy)),
        "{refused:?}"
    );
}

/// A cursor's later page reads its first page's provider: IBKR's series
/// answers the first page from D0, and the second stays on it where
/// TradeStation's, from D0 + 3d and ranked first, would cover the rest. IBKR
/// does not state split-spinoff, so the two do not compose.
#[test]
fn a_cursor_page_stays_on_its_first_pages_provider() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let rows = |from: i64, close: f64| -> Vec<OHLCV> {
        (0..(D0 + 20 * DAY - from) / DAY)
            .map(|i| daily(from + i * DAY, close))
            .collect()
    };
    hold_daily_rows(
        &store,
        SYMBOL,
        taji_ibkr::provider(),
        Adjustment::SplitSpinoff,
        (D0, D0 + 20 * DAY),
        rows(D0, 20.0),
    );
    hold_daily_rows(
        &store,
        SYMBOL,
        taji_tradestation::provider(),
        Adjustment::SplitSpinoff,
        (D0 + 3 * DAY, D0 + 20 * DAY),
        rows(D0 + 3 * DAY, 10.0),
    );
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        limit: Some(5),
        ..unpinned(&[SYMBOL])
    };
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    let now = D0 + 30 * DAY;
    let mut page = super::page(&*hub, &g, &held, now)
        .block()
        .expect("a page")
        .expect("rows");
    let mut providers = Vec::new();
    loop {
        for part in &page.answer.parts {
            let closes: Vec<rust_decimal::Decimal> =
                bars_of(part).iter().map(|bar| bar.close).collect();
            providers.push((part.provider, closes.iter().all(|c| *c == d(20.0))));
        }
        let Some(cursor) = page.cursor else { break };
        page = super::next_page(&*hub, &cursor)
            .block()
            .expect("a live cursor")
            .expect("a page")
            .expect("rows");
    }
    assert!(providers.len() > 1, "{providers:?}");
    assert!(
        providers
            .iter()
            .all(|p| *p == (Some(taji_ibkr::provider()), true)),
        "{providers:?}"
    );
}

const NS: i64 = 1_000_000_000;

/// Every page of `g` off `plane` at `now`, each cursor followed: the parts in
/// order, and how many pages.
fn paged_whole(plane: &dyn HistoryPlane, g: &Get, policy: &Policy, now: i64) -> (Vec<Part>, usize) {
    let mut page = super::page(plane, g, policy, now)
        .block()
        .expect("a page")
        .expect("rows");
    let (mut parts, mut pages) = (Vec::new(), 1);
    while let Some(cursor) = page.cursor {
        parts.extend(page.answer.parts);
        page = super::next_page(plane, &cursor)
            .block()
            .expect("a live cursor")
            .expect("a page")
            .expect("rows");
        pages += 1;
    }
    parts.extend(page.answer.parts);
    (parts, pages)
}

/// Each row of `parts` in words, in order.
fn rows_in(parts: &[Part]) -> Vec<String> {
    parts
        .iter()
        .flat_map(|part| match &part.rows {
            Rows::Batch(batch) => {
                // A history page starts its tapes afresh (side-spec), so the side of a page's first prints is the page's own.
                let kept: Vec<usize> = (0..batch.num_columns())
                    .filter(|&c| {
                        !matches!(batch.schema().field(c).name().as_str(), "side" | "side_by")
                    })
                    .collect();
                let batch = batch.project(&kept).expect("a projection");
                (0..batch.num_rows())
                    .map(|i| format!("{:?}", batch.slice(i, 1).columns()))
                    .collect::<Vec<_>>()
            }
            Rows::Series {
                t,
                knowable_utc,
                values,
                ..
            } => (0..t.len())
                .map(|i| {
                    let row: Vec<f64> = values.iter().map(|column| column[i]).collect();
                    format!("{} {} {row:?}", knowable_utc[i], t[i])
                })
                .collect(),
            other => panic!("untyped rows: {other:?}"),
        })
        .collect()
}

/// `g` paged by `PAGE` at `now` is its unpaged read: more than two pages,
/// nothing lost or doubled, in order.
fn assert_pages_whole(plane: &dyn HistoryPlane, g: &Get, policy: &Policy, now: i64) {
    let product = g.product;
    let whole = plane
        .get(
            &Get {
                limit: None,
                ..g.clone()
            },
            policy,
            now,
        )
        .block()
        .expect("an answer")
        .expect("rows");
    assert!(whole.missing.is_empty(), "{product:?}: {:?}", whole.missing);
    let whole = rows_in(&whole.parts);
    assert!(whole.len() >= 3 * PAGE, "{product:?}: {} rows", whole.len());
    let (parts, pages) = paged_whole(
        plane,
        &Get {
            limit: Some(PAGE),
            ..g.clone()
        },
        policy,
        now,
    );
    assert!(pages > 2, "{product:?}: {pages} pages");
    assert_eq!(rows_in(&parts), whole, "{product:?}");
}

/// A Databento record received at second `s`, the `i`th of its second's
/// series: `fields` stamped.
fn record(s: i64, i: i64, fields: Value) -> Value {
    let mut row = fields;
    row["ts_utc"] = s.into();
    row["ts_recv_ns"] = (s * NS + i).into();
    row["ts_event_ns"] = (s * NS + i - 5).into();
    row
}

/// Every stored span product, bars and chains among them, pages through its
/// cursor to its unpaged read across a second two rows share at a page
/// edge (bars hold one bar a second, so theirs is a plain edge).
#[test]
fn held_spans_page_whole_by_cursor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let fetched = D0 + 30 * DAY;
    let now = taji_types::clock::now().as_second();
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    hold_daily(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0, D0 + 12 * DAY),
    );
    for (i, s) in edge_seconds(OCT_8_1430, 60).into_iter().enumerate() {
        hold_snapshot(
            &store,
            s * 1_000_000 + if i == PAGE { 500_000 } else { 100 },
        );
    }
    let seconds = edge_seconds(D0, 60);
    let ticks = (D0, D0 + DAY);
    let tick_rows = |fields: Value| -> Vec<Value> {
        seconds
            .iter()
            .zip(0..)
            .map(|(s, i)| {
                let mut fields = fields.clone();
                fields["sequence"] = i.into();
                record(*s, i, fields)
            })
            .collect()
    };
    let cases = [
        (
            (DataProduct::Statistics, InstrumentClass::Future, "ESZ6"),
            tick_rows(json!({"dataset": "GLBX.MDP3", "stat_type": 3, "price": "5000.25"})),
        ),
        (
            (DataProduct::Imbalance, InstrumentClass::Equity, SYMBOL),
            tick_rows(json!({"ref_price": "10.5", "side": "B", "auction_type": "C"})),
        ),
        (
            (DataProduct::Status, InstrumentClass::Future, "ESZ6"),
            tick_rows(json!({"action": 7, "is_trading": "Y"})),
        ),
    ];
    for ((product, class, symbol), rows) in &cases {
        hold_product(
            &store,
            (*product, *class, Some(symbol)),
            taji_databento::provider(),
            ticks,
            rows,
            fetched,
        );
    }
    let news = (D0, D0 + DAY);
    hold_product(
        &store,
        (DataProduct::News, InstrumentClass::Equity, Some(SYMBOL)),
        taji_alpaca::provider(),
        news,
        &stories(&seconds, &[SYMBOL]),
        fetched,
    );
    let actions = (D0, D0 + 20 * DAY);
    let dividends: Vec<Value> = edge_seconds(D0, DAY)
        .into_iter()
        .zip(1..)
        .map(|(s, i)| {
            let ex = jiff::Timestamp::from_second(s).expect("an instant");
            json!({"ts_utc": s, "type": "cash_dividend", "symbol": SYMBOL, "rate": i,
                "ex_date": ex.to_zoned_datetime(jiff::tz::TimeZone::UTC).date().to_string()})
        })
        .collect();
    hold_product(
        &store,
        (
            DataProduct::CorporateActions,
            InstrumentClass::Equity,
            Some(SYMBOL),
        ),
        taji_alpaca::provider(),
        actions,
        &dividends,
        fetched,
    );
    let hub = stored_hub(&runtime, &store);
    let bars = Policy {
        store_only: true,
        ..alpaca()
    };
    assert_pages_whole(&*hub, &daily_get(D0, D0 + 12 * DAY), &bars, now);
    assert_pages_whole(
        &*hub,
        &chain_get(OCT_8_1430 - 10, OCT_8_1430 + 3_600, None, None),
        &bars,
        now,
    );
    for ((product, class, symbol), _) in &cases {
        assert_pages_whole(
            &*hub,
            &span_get(*product, *class, &[symbol], ticks),
            &held,
            now,
        );
    }
    assert_pages_whole(
        &*hub,
        &span_get(DataProduct::News, InstrumentClass::Equity, &[SYMBOL], news),
        &held,
        now,
    );
    assert_pages_whole(
        &*hub,
        &span_get(
            DataProduct::CorporateActions,
            InstrumentClass::Equity,
            &[SYMBOL],
            actions,
        ),
        &held,
        now,
    );
}

/// The market's news feed, no `symbols`, pages through its cursor.
#[test]
fn a_market_wide_news_feed_pages_by_cursor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let news = (D0, D0 + DAY);
    hold_product(
        &store,
        (DataProduct::News, InstrumentClass::Equity, None),
        taji_alpaca::provider(),
        news,
        &stories(&edge_seconds(D0, 60), &["AAPL", "MSFT"]),
        D0 + 30 * DAY,
    );
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    assert_pages_whole(
        &*hub,
        &span_get(DataProduct::News, InstrumentClass::Equity, &[], news),
        &held,
        taji_types::clock::now().as_second(),
    );
}

/// Massive holds the market's news from `D0`, Alpaca, first in rank, from
/// a minute on: page 2 reads Massive's, as page 1 did.
#[test]
fn market_news_next_page_stays_on_its_provider() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let (news, seconds) = ((D0, D0 + DAY), edge_seconds(D0, 60));
    let market = (DataProduct::News, InstrumentClass::Equity, None);
    let fetched = D0 + 30 * DAY;
    let held = |provider, from, symbol| {
        let rows = stories(&seconds[from..], &[symbol]);
        hold_product(
            &store,
            market,
            provider,
            (seconds[from], news.1),
            &rows,
            fetched,
        );
    };
    held(taji_massive::provider(), 0, "AAPL");
    held(taji_alpaca::provider(), 1, "MSFT");
    let hub = stored_hub(&runtime, &store);
    let policy = Policy {
        store_only: true,
        ..Policy::default()
    };
    let g = Get {
        limit: Some(PAGE),
        ..span_get(DataProduct::News, InstrumentClass::Equity, &[], news)
    };
    let now = taji_types::clock::now().as_second();
    let providers = |parts: &[Part]| parts.iter().map(|p| p.provider).collect::<Vec<_>>();
    let first = super::page(&*hub, &g, &policy, now)
        .block()
        .expect("a page")
        .expect("rows");
    assert_eq!(
        providers(&first.answer.parts),
        [Some(taji_massive::provider())]
    );
    let second = super::next_page(&*hub, &first.cursor.expect("a cursor"))
        .block()
        .expect("a live cursor")
        .expect("a page")
        .expect("rows");
    assert_eq!(
        providers(&second.answer.parts),
        [Some(taji_massive::provider())]
    );
}

/// Massive's AAPL prints and quotes at [`edge_seconds`] off `D0`, a second
/// apart; any other path 404.
fn edge_massive(line: &str) -> (u16, &'static str) {
    static TRADES: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let prints: Vec<Value> = edge_seconds(D0, 1)
            .into_iter()
            .zip(0..)
            .map(|(s, i)| json!({"sip_timestamp": s * NS + i, "price": 10 + i, "size": 1}))
            .collect();
        json!({ "results": prints }).to_string()
    });
    static QUOTES: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let quotes: Vec<Value> = edge_seconds(D0, 1)
            .into_iter()
            .zip(0..)
            .map(|(s, i)| {
                json!({"sip_timestamp": s * NS + i, "bid_price": 10 + i, "ask_price": 11 + i,
                    "bid_size": 1, "ask_size": 1})
            })
            .collect();
        json!({ "results": quotes }).to_string()
    });
    let path = line.split(' ').nth(1).unwrap_or_default();
    if path.starts_with("/v3/trades/AAPL?") {
        (200, TRADES.as_str())
    } else if path.starts_with("/v3/quotes/AAPL?") {
        (200, QUOTES.as_str())
    } else {
        (404, r#"{"status":"NOT_FOUND","message":"no such path"}"#)
    }
}

/// A `trades` and a `quotes` span off the vendor page through their cursor
/// across a second two ticks share at a page edge.
#[test]
fn trades_and_quotes_spans_page_whole_by_cursor() {
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, _) = massive_hub_on(&rt, dir.path(), edge_massive);
    let span = (D0, D0 + 3_600);
    let now = taji_types::clock::now().as_second();
    for product in [DataProduct::Trades, DataProduct::Quotes] {
        assert_pages_whole(
            &*hub,
            &span_get(product, InstrumentClass::Equity, &[SYMBOL], span),
            &Policy::default(),
            now,
        );
    }
}

/// Databento's book records, read through on every ask as the hub serves a
/// depth span ([`products::serve_read`]), nothing stored.
struct Booked(Store, Vec<Value>);

#[async_trait::async_trait]
impl HistoryPlane for Booked {
    async fn fetch(&self, g: &Get, _: &Policy, _: &Paid) -> Result<Answer, ReadError> {
        let Some(from) = g.from else {
            panic!("a span: {g:?}");
        };
        let asked = Unit {
            product: g.product,
            class: read::class_of(g).expect("a span names its class"),
            asked: g.symbols.first().cloned(),
            from: Some(from),
            to: Some(g.to),
            limit: g.limit,
            words: g.words.clone(),
            refresh: false,
        };
        let vendor = |asked: Unit| {
            let span = asked.from.expect("a from")..asked.to.expect("a to");
            let rows: Vec<Value> = self
                .1
                .iter()
                .filter(|row| span.contains(&row["ts_utc"].as_i64().expect("a stamp")))
                .cloned()
                .collect();
            async move { Ok(json!({ "rows": rows })) }
        };
        let mut body = products::serve_read(
            &asked,
            taji_databento::provider(),
            &self.0,
            D0 + 30 * DAY,
            vendor,
        )
        .await
        .map_err(|e| ReadError::BadAsk {
            reason: e.to_string(),
        })?;
        body["provider"] = "databento".into();
        Ok(super::native_answer(g, &body))
    }

    async fn get(
        &self,
        g: &Get,
        policy: &Policy,
        now: i64,
    ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
        super::answer(self, &self.0, g, policy, now).await
    }
}

/// A `depth` span pages through its cursor across a second two book records
/// share at a page edge.
#[test]
fn a_depth_span_pages_whole_by_cursor() {
    let (_tmp, store) = store();
    let book = json!({"levels": [{"bid_px": "10.1", "ask_px": "10.2", "bid_sz": 3,
        "ask_sz": 4, "bid_ct": 1, "ask_ct": 2}]});
    let rows = edge_seconds(D0, 1)
        .into_iter()
        .zip(0..)
        .map(|(s, i)| {
            let mut book = book.clone();
            book["sequence"] = i.into();
            record(s, i, book)
        })
        .collect();
    assert_pages_whole(
        &Booked(store, rows),
        &span_get(
            DataProduct::Depth,
            InstrumentClass::Equity,
            &[SYMBOL],
            (D0, D0 + 3_600),
        ),
        &Policy::default(),
        taji_types::clock::now().as_second(),
    );
}

/// A `series` span pages through its cursor across a second two rows are
/// knowable at, each page's `through_utc` past its last row.
#[test]
fn a_series_span_pages_by_cursor() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    edge_series(&store);
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        product: DataProduct::Series,
        provider: None,
        class: None,
        symbols: vec!["series:edge".parse().unwrap()],
        timeframe: None,
        adjustment: None,
        session: Some(EquitySession::Regular),
        words: BTreeMap::new(),
        limit: None,
        from: Some(D0),
        to: D0 + 20 * DAY,
        at: None,
    };
    let now = D0 + 30 * DAY;
    assert_pages_whole(&*hub, &g, &Policy::default(), now);
    let (parts, _) = paged_whole(
        &*hub,
        &Get {
            limit: Some(PAGE),
            ..g
        },
        &Policy::default(),
        now,
    );
    for part in &parts {
        let Rows::Series { knowable_utc, .. } = &part.rows else {
            panic!("series rows");
        };
        assert_eq!(
            part.through_utc,
            knowable_utc.last().map(|k| k + 1),
            "{part:?}"
        );
    }
}

/// A cursor's page is cut at its first page's clock: a story knowable a
/// second past it, held between the pages, is not on the cursor's page; a
/// fresh read has it.
#[test]
fn a_cursor_page_is_cut_at_its_first_pages_clock() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let news = (D0, D0 + DAY);
    let key = (DataProduct::News, InstrumentClass::Equity, Some(SYMBOL));
    let now = D0 + 2 * 3_600;
    hold_product(
        &store,
        key,
        taji_alpaca::provider(),
        news,
        &stories(&edge_seconds(D0, 60), &[SYMBOL]),
        now,
    );
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    let g = Get {
        limit: Some(PAGE),
        ..span_get(DataProduct::News, InstrumentClass::Equity, &[SYMBOL], news)
    };
    let mut page = super::page(&*hub, &g, &held, now)
        .block()
        .expect("a page")
        .expect("rows");
    let mut late = stories(&[now + 1], &[SYMBOL]).remove(0);
    late["id"] = "late".into();
    hold_product(&store, key, taji_alpaca::provider(), news, &[late], now + 1);
    let ids = |answer: &Answer| -> Vec<Option<String>> {
        answer
            .parts
            .iter()
            .flat_map(|part| text_column(part.rows.batch().expect("rows"), "id"))
            .collect()
    };
    let mut paged = Vec::new();
    loop {
        paged.extend(ids(&page.answer));
        let Some(cursor) = page.cursor else { break };
        page = super::next_page(&*hub, &cursor)
            .block()
            .expect("a live cursor")
            .expect("a page")
            .expect("rows");
    }
    assert_eq!(paged.len(), 3 * PAGE, "{paged:?}");
    assert!(!paged.contains(&Some("late".into())), "{paged:?}");
    let fresh = hub
        .get(&Get { limit: None, ..g }, &held, now + 1)
        .block()
        .expect("an answer")
        .expect("rows");
    let fresh_ids = ids(&fresh);
    assert!(fresh_ids.contains(&Some("late".into())), "{fresh_ids:?}");
}

/// A `series` `to` is exclusive on when a row is knowable, its clock cut
/// inclusive: a row knowable at `to` is out, one knowable at the read's
/// `now` (or `at`) in, one knowable past `at` out.
#[test]
fn a_series_to_is_exclusive_and_its_cut_inclusive() {
    let (_tmp, store) = store();
    edge_series(&store);
    let first = D0 + 8 * 3_600;
    let second = first + DAY;
    let read = |to: i64, at: Option<i64>, now: i64| -> Vec<i64> {
        let g = Get {
            product: DataProduct::Series,
            provider: None,
            class: None,
            symbols: vec!["series:edge".parse().unwrap()],
            timeframe: None,
            adjustment: None,
            session: Some(EquitySession::Regular),
            words: BTreeMap::new(),
            limit: None,
            from: Some(D0),
            to,
            at,
        };
        let answer = super::get::answer(&super::Local, &store, &g, &Policy::default(), now)
            .block()
            .expect("an answer")
            .expect("a series never misses");
        match &answer.parts[0].rows {
            Rows::Series { knowable_utc, .. } => knowable_utc.clone(),
            other => panic!("{other:?}"),
        }
    };
    let late = D0 + 30 * DAY;
    assert_eq!(read(second, None, late), [first], "knowable at to");
    assert_eq!(read(second + 1, None, late), [first, second]);
    assert_eq!(read(late, None, second), [first, second], "knowable at now");
    assert_eq!(read(second - 1, Some(second - 1), late), [first], "past at");
}

/// A `store_only` 4m read to now over minutes held to 13:47: the 13:46 bucket
/// is the forming bar while it runs, and no bar once now is past it (its
/// held reach ends inside it).
#[test]
fn a_store_only_tail_to_nows_partial_bucket_forms_only_while_it_runs() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let open = 1_791_898_200; // Tue 2026-10-13 13:30 UTC
    let reach = open + 17 * 60;
    let rows: Vec<OHLCV> = (open..reach)
        .step_by(60)
        .map(|t| minute_at(t, 1.5))
        .collect();
    store
        .seed(
            &Series {
                symbol: SYMBOL.into(),
                class: InstrumentClass::Equity,
                interval: Interval::OneMinute,
                adjustment: Adjustment::SplitSpinoff,
                provider: taji_tradestation::provider(),
                session: EquitySession::Regular,
            },
            &rows,
            (open, reach),
            false,
            Fetch {
                at_utc: reach + 30,
                from: open,
                to: reach,
                rows: rows.len(),
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the series");
    let hub = stored_hub(&runtime, &store);
    let starts = |now: i64| {
        let g = Get {
            timeframe: Some(Timeframe::multi(4, taji_types::BaseUnit::Minute)),
            from: Some(open),
            to: now,
            ..unpinned(&[SYMBOL])
        };
        let answer = hub
            .get(&g, &store_only(), now)
            .block()
            .expect("an answer")
            .expect("rows");
        assert_eq!(answer.missing.len(), 1, "{answer:?}");
        bars_of(&answer.parts[0])
            .iter()
            .map(|bar| (bar.time - open) / 60)
            .collect::<Vec<_>>()
    };
    assert_eq!(starts(reach + 60), [0, 4, 8, 12, 16], "13:46 runs");
    assert_eq!(starts(open + 3_600), [0, 4, 8, 12], "13:46 is past");
}

/// A `store_only` read ending now answers what is held; the unheld live tail
/// is its symbol's `missing` entry, a `fetch_first` over the tail, not a
/// whole-read 409. Databento refuses an `end` past its available range 422
/// `dataset_unavailable_range` (`plugins/databento/README.md`), Alpaca's SIP an
/// end inside 15 minutes of now (`ceiling`); Robinhood, Schwab
/// and Massive are unmeasured here. Taji keeps the vendors' refusal for the
/// tail alone and answers the held part beside it.
#[test]
fn a_store_only_read_to_now_answers_the_held_part_and_names_the_tail() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let rows: Vec<OHLCV> = (0..10).map(|i| daily(D0 + i * DAY, 10.0)).collect();
    // Fetched in D0 + 10d's session: all there was.
    store
        .seed(
            &Series {
                symbol: SYMBOL.into(),
                class: InstrumentClass::Equity,
                interval: Interval::Daily,
                adjustment: Adjustment::SplitSpinoff,
                provider: taji_alpaca::provider(),
                session: EquitySession::Regular,
            },
            &rows,
            (D0, D0 + 10 * DAY),
            false,
            Fetch {
                at_utc: D0 + 10 * DAY + 15 * 3_600,
                from: D0,
                to: D0 + 10 * DAY,
                rows: rows.len(),
                cost_usd: Decimal::ZERO,
            },
            None,
            None,
        )
        .expect("the series");
    let hub = stored_hub(&runtime, &store);
    let now = D0 + 20 * DAY;
    let g = Get {
        to: now,
        ..unpinned(&[SYMBOL])
    };
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    let answer = hub
        .get(&g, &held, now)
        .block()
        .expect("an answer")
        .expect("the held rows, not a miss");
    let counts: Vec<usize> = answer.parts.iter().map(|part| part.count).collect();
    assert_eq!(counts, [10], "{answer:?}");
    match answer.missing.as_slice() {
        [
            taji_brokerage::Missing {
                symbol,
                error: ReadError::FetchFirst { from, to, .. },
                ..
            },
        ] => assert_eq!(
            (symbol.to_string().as_str(), *from, *to),
            (SHOWN, D0 + 10 * DAY, now)
        ),
        other => panic!("one fetch_first tail: {other:?}"),
    }
    // A span ending before now with the same hole is still the whole miss.
    assert!(
        hub.get(&g, &held, now + DAY)
            .block()
            .expect("an answer")
            .is_err(),
        "a past span's hole is a 409"
    );
}

/// A keyless read the store answered pages on through its cursor off the
/// store: no page asks a provider that is not linked.
#[test]
fn a_keyless_store_answered_read_pages_off_the_store() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_daily(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0, D0 + 20 * DAY),
    );
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        limit: Some(5),
        ..unpinned(&[SYMBOL])
    };
    let mut page = super::page(&*hub, &g, &Policy::default(), D0 + 30 * DAY)
        .block()
        .expect("a page")
        .expect("rows");
    let mut rows = 0;
    loop {
        rows += page
            .answer
            .parts
            .iter()
            .map(|part| part.count)
            .sum::<usize>();
        let Some(cursor) = page.cursor else { break };
        page = super::next_page(&*hub, &cursor)
            .block()
            .expect("a live cursor")
            .expect("a page off the store")
            .expect("rows");
    }
    assert_eq!(rows, 20);
}

/// Two snapshots inside one second straddling a page edge both arrive: a
/// page never splits a second.
#[test]
fn chain_pages_lose_no_snapshot_inside_a_second() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let second = OCT_8_1430 * 1_000_000;
    hold_snapshot(&store, second + 100);
    hold_snapshot(&store, second + 500_000);
    hold_snapshot(&store, second + 60_000_000);
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let g = chain_get(OCT_8_1430 - 10, OCT_8_1430 + 60, None, Some(1));
    let mut seen = 0;
    let now = OCT_8_1430 + 7 * DAY;
    let mut page = super::page(&*hub, &g, &held, now)
        .block()
        .expect("a page")
        .expect("rows");
    loop {
        seen += page.answer.parts.len();
        let Some(cursor) = page.cursor else { break };
        page = super::next_page(&*hub, &cursor)
            .block()
            .expect("a live cursor")
            .expect("a page")
            .expect("rows");
    }
    assert_eq!(seen, 3);
}

/// A chain cursor's page whose `from` reaches `to` reads the held snapshot at
/// `to` (a chain span is closed at `to`), never the chain now.
#[test]
fn a_chain_page_from_its_to_reads_the_held_instant() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_snapshot(&store, OCT_8_1430 * 1_000_000);
    hold_snapshot(&store, (OCT_8_1430 + 1) * 1_000_000);
    let hub = stored_hub(&runtime, &store);
    let g = chain_get(OCT_8_1430 - 10, OCT_8_1430 + 1, None, Some(1));
    let now = OCT_8_1430 + 7 * DAY;
    let page = super::page(&*hub, &g, &alpaca(), now)
        .block()
        .expect("a page")
        .expect("rows");
    assert_eq!(snapshots(&page.answer), [(Some(OCT_8_1430 + 1), 2)]);
    let cursor = page.cursor.expect("a clamped page's cursor");
    let next = super::next_page(&*hub, &cursor)
        .block()
        .expect("a live cursor")
        .expect("a page")
        .expect("rows");
    assert_eq!(snapshots(&next.answer), [(Some(OCT_8_1430 + 2), 2)]);
    assert_eq!(next.cursor, None);
}

/// A chain page mid-span reads on the caller's policy; only the page whose
/// `from` reached `to` reads held alone.
#[test]
fn a_mid_span_chain_page_keeps_the_callers_policy() {
    struct Asked<'a>(&'a Hub, Mutex<Vec<(Option<i64>, bool)>>);
    #[async_trait::async_trait]
    impl HistoryPlane for Asked<'_> {
        async fn get(
            &self,
            g: &Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            lock(&self.1).push((g.from, policy.store_only));
            self.0.get(g, policy, now).await
        }
    }
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    for second in [OCT_8_1430, OCT_8_1430 + 60, OCT_8_1430 + 61] {
        hold_snapshot(&store, second * 1_000_000);
    }
    let hub = stored_hub(&runtime, &store);
    let asked = Asked(&hub, Mutex::default());
    let g = chain_get(OCT_8_1430 - 10, OCT_8_1430 + 61, None, Some(1));
    let mut page = super::page(&asked, &g, &alpaca(), OCT_8_1430 + 7 * DAY)
        .block()
        .expect("a page")
        .expect("rows");
    while let Some(cursor) = page.cursor {
        page = super::next_page(&asked, &cursor)
            .block()
            .expect("a live cursor")
            .expect("a page")
            .expect("rows");
    }
    assert_eq!(
        *lock(&asked.1),
        [
            (Some(OCT_8_1430 - 10), false),
            (Some(OCT_8_1430 + 1), false),
            (Some(OCT_8_1430 + 61), true)
        ]
    );
}

/// An unpinned fetch with no basis named reads every equity on split-spinoff:
/// Databento, preferred and holding AAPL raw, is passed over for Alpaca.
#[test]
fn an_unpinned_fetch_reads_one_basis() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    // 2025-01-02, inside Databento's daily range.
    let from = 1_735_776_000;
    hold_daily(
        &store,
        "AAPL",
        taji_databento::provider(),
        Adjustment::Raw,
        (from, from + 20 * DAY),
    );
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(FakeHistory::new()));
    hub.seat(taji_databento::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_databento::provider()];
    let aapl = daily_ask(from, from + 10 * DAY);
    let msft = HistoryAsk {
        item: it("equity:MSFT"),
        ..aapl.clone()
    };
    let mut ask = bars_get(&[aapl, msft]);
    ask.words.remove("adjustment");
    let answer = hub
        .fetch_cut(
            &ask,
            &Policy {
                prefer: Some(taji_databento::provider()),
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let bases: Vec<_> = answer
        .parts
        .iter()
        .map(|p| (p.symbol.clone(), p.provider, stated(p).1))
        .collect();
    assert_eq!(
        bases,
        [
            (
                Some("equity:AAPL".parse().unwrap()),
                Some(taji_alpaca::provider()),
                Some("split-spinoff")
            ),
            (
                Some("equity:MSFT".parse().unwrap()),
                Some(taji_alpaca::provider()),
                Some("split-spinoff")
            ),
        ]
    );
}

/// A provider answers only the bases it states, pinned or not: Massive
/// (split) refuses split-spinoff named or unnamed and reads split; Databento
/// (raw) refuses split.
#[test]
fn a_provider_answers_only_the_bases_it_states() {
    /// 2024-01-02 09:30 ET.
    const OPEN: i64 = 1_704_205_800;
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    linked_on(
        &hub,
        taji_massive::provider(),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::History))]),
    );
    hub.seat(taji_massive::provider(), Arc::new(FakeHistory::new()));
    hub.seat(taji_databento::provider(), Arc::new(FakeHistory::new()));
    let ask = |symbol: &str, adjustment| HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
        timeframe: Timeframe::OneMinute,
        from: OPEN,
        to: OPEN + 3_600,
        adjustment,
        session: EquitySession::Regular,
        limit: None,
    };
    let read = |provider, adjustment| {
        hub.fetch_cut(
            &bars_get(&[ask("AAPL", adjustment), ask("MSFT", adjustment)]),
            &Policy {
                provider,
                buy: true,
                ..Policy::default()
            },
        )
        .block()
    };
    let refused_by = |answer: &Result<Answer, ReadError>, provider: ProviderId| match answer {
        Err(ReadError::NotServed { skipped, .. }) => {
            skipped.iter().map(|s| s.provider).eq([provider])
        }
        Ok(answer) => {
            answer.parts.is_empty()
                && answer.missing.iter().all(|m| {
                    matches!(&m.error, ReadError::NotServed { skipped, .. }
                        if skipped.iter().map(|s| s.provider).eq([provider]))
                })
        }
        Err(_) => false,
    };
    for pin in [None, Some(taji_massive::provider())] {
        let refused = read(pin, Adjustment::SplitSpinoff);
        assert!(
            refused_by(&refused, taji_massive::provider()),
            "{pin:?}: {refused:?}"
        );
    }
    let split = read(Some(taji_massive::provider()), Adjustment::Split).expect("split reads");
    let served: Vec<_> = split
        .parts
        .iter()
        .map(|p| (p.symbol.clone(), stated(p).1))
        .collect();
    assert_eq!(
        served,
        [
            (Some("equity:AAPL".parse().unwrap()), Some("split")),
            (Some("equity:MSFT".parse().unwrap()), Some("split"))
        ]
    );
    let refused = read(Some(taji_databento::provider()), Adjustment::Split);
    assert!(
        refused_by(&refused, taji_databento::provider()),
        "{refused:?}"
    );
}

/// A tail is judged on the basis like a span: unpinned with no basis named,
/// Databento, preferred and holding AAPL raw, is passed over for Alpaca.
#[test]
fn an_unpinned_tail_reads_one_basis() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    // 2025-01-02, inside Databento's daily range.
    let from = 1_735_776_000;
    hold_daily(
        &store,
        "AAPL",
        taji_databento::provider(),
        Adjustment::Raw,
        (from, from + 20 * DAY),
    );
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(FakeHistory::new()));
    hub.seat(taji_databento::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_alpaca::provider(), taji_databento::provider()];
    let aapl = daily_ask(from, from + 10 * DAY);
    let msft = HistoryAsk {
        item: it("equity:MSFT"),
        ..aapl.clone()
    };
    let mut ask = bars_get(&[aapl, msft]);
    ask.adjustment = None;
    ask.from = None;
    ask.to = from + 10 * DAY;
    ask.limit = Some(5);
    let answer = hub
        .fetch_cut(
            &ask,
            &Policy {
                prefer: Some(taji_databento::provider()),
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let bases: Vec<_> = answer
        .parts
        .iter()
        .map(|p| (p.symbol.clone(), p.provider, stated(p).1))
        .collect();
    assert_eq!(
        bases,
        [
            (
                Some("equity:AAPL".parse().unwrap()),
                Some(taji_alpaca::provider()),
                Some("split-spinoff")
            ),
            (
                Some("equity:MSFT".parse().unwrap()),
                Some(taji_alpaca::provider()),
                Some("split-spinoff")
            ),
        ]
    );
}

/// A gap names a provider that serves the read's basis: with only Databento
/// linked, an unworded equity read is on its raw, read through or off the
/// store alone, each gap Databento's.
#[test]
fn a_gap_names_a_provider_on_the_reads_basis() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_databento::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_databento::provider()];
    // 2025-01-02, inside Databento's daily range.
    let from = 1_735_776_000;
    let g = Get {
        from: Some(from),
        to: from + 10 * DAY,
        ..unpinned(&["AAPL"])
    };
    for store_only in [true, false] {
        let policy = Policy {
            store_only,
            ..Policy::default()
        };
        let Ok(Err(miss)) = hub.get(&g, &policy, from + 30 * DAY).block() else {
            panic!("rows unfetched (store_only {store_only})");
        };
        assert!(
            !miss.gaps.is_empty()
                && miss
                    .gaps
                    .iter()
                    .all(|gap| gap.provider == taji_databento::provider()
                        && gap.adjustment == Some(Adjustment::Raw)),
            "{miss:?}"
        );
    }
}

/// An unlinked miss's gaps and reason name the provider to link, never an
/// unlinked held series' provider, whose fetch refuses.
#[test]
fn an_unlinked_miss_names_only_the_unlinked_provider() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_daily(
        &store,
        "AAPL",
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0, D0 + 10 * DAY),
    );
    let hub = stored_hub(&runtime, &store);
    let got = hub
        .got(
            &unpinned(&["AAPL", "MSFT"]),
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let Got::Miss(miss) = got else {
        panic!("rows over two gaps");
    };
    let providers: Vec<_> = miss.gaps.iter().map(|gap| gap.provider).collect();
    assert_eq!(
        providers,
        [taji_robinhood::provider(), taji_robinhood::provider()],
        "{miss:?}"
    );
    assert_eq!(
        miss.reason.as_deref(),
        Some(
            "robinhood-agentic serves this read and is not linked: taji link it, then fetch the span"
        )
    );
}

/// Schwab linked alone, a 1m read reaching past its ~48-day depth is
/// `not_served`, and says why Schwab passed it over.
#[test]
fn a_read_past_schwabs_depth_is_not_served_naming_its_reach() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_schwab::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_schwab::provider()];
    let now = taji_types::clock::now().as_second();
    for from in [now - 60 * DAY, now - 50 * DAY] {
        let g = Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(from),
            to: now - 40 * DAY,
            ..unpinned(&["QQQ"])
        };
        let got = hub.get(&g, &Policy::default(), now).block();
        let Err(ReadError::NotServed {
            skipped, reason, ..
        }) = got
        else {
            panic!("not_served: {got:?}");
        };
        assert_eq!(
            (skipped.len(), reason.as_str()),
            (1, "schwab: serves 1-minute bars for the last 48 days")
        );
    }
}

/// A miss's reason says why each linked provider that reads the class passed
/// its gap over: Schwab's depth, never Tradovate's serving no equity bars.
#[test]
fn an_unlinked_miss_says_why_only_of_providers_serving_the_class() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_schwab::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_schwab::provider(), taji_tradovate::provider()];
    let now = taji_types::clock::now().as_second();
    let g = Get {
        timeframe: Some(Timeframe::OneMinute),
        from: Some(now - 60 * DAY),
        to: now - 40 * DAY,
        ..unpinned(&["QQQ"])
    };
    let policy = Policy {
        store_only: true,
        ..Policy::default()
    };
    let got = hub.get(&g, &policy, now).block();
    let Ok(Err(miss)) = got else {
        panic!("a miss: {got:?}");
    };
    let reason = miss.reason.unwrap_or_default();
    assert!(
        reason.starts_with("schwab: serves 1-minute bars for the last 48 days; ")
            && !reason.contains("tradovate"),
        "{reason}"
    );
}

/// With nothing linked, an unworded equity read is `not_served`; with
/// `store_only` it is the 409 naming a provider to link.
#[test]
fn a_read_with_nothing_linked_is_not_served() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let g = unpinned(&["AAPL"]);
    let answer = |store_only| {
        let policy = Policy {
            store_only,
            ..Policy::default()
        };
        match hub.get(&g, &policy, D0 + 30 * DAY).block() {
            Err(e) => (e.status(), None),
            Ok(Err(miss)) => (409, miss.reason),
            Ok(Ok(answer)) => (
                answer.missing.first().map_or(200, |m| m.error.status()),
                None,
            ),
        }
    };
    let (held, plain) = (answer(true), answer(false));
    assert_eq!(held.0, 409, "{held:?}");
    assert_eq!(plain, (501, None));
    assert!(held.1.unwrap_or_default().contains("taji link"));
}

/// With nothing linked, the chain now is one answer with or without
/// `store_only`: the chain now's refusal, never a 409 naming a day to fetch.
#[test]
fn a_chain_now_with_nothing_linked_is_one_refusal() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        provider: None,
        ..chain_get(OCT_8_1430, OCT_8_1430, None, None)
    };
    let answer = |store_only| {
        let policy = Policy {
            store_only,
            ..Policy::default()
        };
        match hub.get(&g, &policy, OCT_8_1430 + 60).block() {
            Err(e) => (e.status(), format!("{e:?}")),
            Ok(Err(miss)) => (409, format!("{miss:?}")),
            Ok(Ok(answer)) => (200, format!("{answer:?}")),
        }
    };
    let (held, plain) = (answer(true), answer(false));
    assert_eq!(plain.0, 501, "{plain:?}");
    assert_eq!(held, plain);
}

/// A 409's gap names a provider whose fetch accepts that span: not the held
/// series' Alpaca for days before Alpaca's first.
#[test]
fn a_miss_names_a_provider_that_would_fetch_its_gap() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_daily(
        &store,
        "AAPL",
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0, D0 + 20 * DAY),
    );
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_alpaca::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_alpaca::provider()];
    // 2015-06-01, before Alpaca's first bar.
    let early = 1_433_116_800;
    let got = hub
        .got(
            &Get {
                from: Some(early),
                ..unpinned(&["AAPL"])
            },
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let Got::Miss(miss) = got else {
        panic!("rows over a gap");
    };
    assert!(!miss.gaps.is_empty(), "{miss:?}");
    for gap in &miss.gaps {
        let asked = &gap.symbol;
        let request = taji_brokerage::data_request::DataRequest::new(
            asked,
            Interval::Daily,
            gap.from,
            gap.to,
            Adjustment::SplitSpinoff,
        )
        .expect("a request");
        let fetched = hub.source(
            &source::bars_span(asked, &request),
            products::Span::History,
            InstrumentClass::Equity,
            &Policy {
                provider: Some(gap.provider),
                ..Policy::default()
            },
        );
        assert!(
            matches!(fetched, Ok(_) | Err(ReadError::NotLinked { .. })),
            "{gap:?}: {fetched:?}"
        );
    }
}

/// The `first_source` fallback does not call a linked Massive whose plan
/// lacks the class unlinked.
#[test]
fn an_unentitled_linked_massive_is_not_named_unlinked() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_massive::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_massive::provider()];
    hub.seat_grants(
        taji_massive::provider(),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::Refused))]),
    );
    let got = hub
        .got(
            &unpinned(&["AAPL"]),
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let Got::Miss(miss) = got else {
        panic!("rows from an empty store");
    };
    let reason = miss.reason.unwrap_or_default();
    // Its plan's refusal leads the reason; the clause naming who to link last.
    let named = reason.rsplit("; ").next().unwrap_or_default();
    assert!(
        !(named.contains("massive") && named.contains("not linked")),
        "{reason}"
    );
}

/// A linked Massive whose plan does not serve the class is no gap's
/// provider: its fetch would refuse at serve.
#[test]
fn an_unentitled_linked_massive_names_no_gap() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_massive::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_massive::provider()];
    hub.seat_grants(
        taji_massive::provider(),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::Refused))]),
    );
    let Got::Miss(miss) = hub
        .got(
            &Get {
                adjustment: Some(Adjustment::Split),
                ..unpinned(&["AAPL"])
            },
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer")
    else {
        panic!("rows from an empty store");
    };
    assert!(
        miss.gaps
            .iter()
            .all(|gap| gap.provider != taji_massive::provider()),
        "{miss:?}"
    );
}

/// A chain day the store lacks is named off the same rule as a bars gap:
/// never the held day's provider when its plan no longer serves options.
#[test]
fn a_chain_gap_names_no_provider_that_would_refuse_its_fetch() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let at_us = OCT_8_1430 * 1_000_000;
    store
        .put_chain(
            &taji_brokerage::chain::Chain {
                underlying: "SPY".into(),
                provider: taji_massive::provider(),
                spot: Some(rust_decimal::Decimal::new(500, 0)),
                ts: jiff::Timestamp::from_microsecond(at_us).expect("an instant"),
                expiries: Vec::new(),
                rows: vec![taji_brokerage::chain::ChainRow {
                    bid: Some(rust_decimal::Decimal::new(11, 1)),
                    ask: Some(rust_decimal::Decimal::new(12, 1)),
                    ..taji_brokerage::chain::ChainRow::listing("SPY", "SPY261120P00495000")
                        .expect("an option")
                }],
                warnings: Vec::new(),
                feed: None,
            },
            &"equity:SPY".parse().unwrap(),
        )
        .expect("the snapshot");
    store.settled().expect("landed");
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_massive::provider(), Arc::new(FakeHistory::new()));
    *lock(&hub.wanted) = vec![taji_massive::provider()];
    hub.seat_grants(
        taji_massive::provider(),
        BTreeMap::from([(InstrumentClass::Option, granted(Access::Refused))]),
    );
    let g = Get {
        provider: None,
        ..chain_get(OCT_8_1430, OCT_8_1430 + DAY, None, None)
    };
    let held = Policy {
        store_only: true,
        ..Policy::default()
    };
    let miss = hub
        .get(&g, &held, OCT_8_1430 + 7 * DAY)
        .block()
        .expect("an answer")
        .expect_err("a miss");
    assert!(!miss.gaps.is_empty(), "{miss:?}");
    assert!(
        miss.gaps
            .iter()
            .all(|gap| gap.provider != taji_massive::provider()),
        "{miss:?}"
    );
}

/// The basis gate is an equity's: a future pinned to IBKR on raw reaches its
/// client, which judges the basis itself.
#[test]
fn a_future_basis_is_its_vendor_clients_to_judge() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    let ibkr = Arc::new(FakeHistory::new());
    hub.seat(taji_ibkr::provider(), ibkr.clone());
    // 2018-03-01 00:00 UTC, an hour of a closed month.
    let from = 1_519_862_400;
    let ask = HistoryAsk {
        item: it("future:NQH18"),
        timeframe: Timeframe::OneMinute,
        from,
        to: from + 3_600,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    };
    let read = hub
        .fetch_cut(&bars_get(&[ask]), &pinned(Some(taji_ibkr::provider())))
        .block();
    assert!(
        !format!("{read:?}").contains("serves adjustment"),
        "{read:?}"
    );
    assert_eq!(ibkr.asked().len(), 1, "{read:?}");
}

/// A bar whose close is past `DEC`, or whose volume is negative, refuses its
/// symbol, naming it and its minute: never a panic, a dropped row or a 0.
#[test]
fn an_unpriced_close_refuses_the_read_naming_its_bar() {
    // 2024-01-03 14:30 UTC.
    const AT: i64 = 1_704_292_200;
    let read = |close: f64, volume: f64| {
        let (_tmp, store) = store();
        let ask = Get {
            timeframe: Some(Timeframe::OneMinute),
            from: Some(AT),
            ..Get::new(
                DataProduct::Bars,
                vec!["equity:AAPL".parse().unwrap()],
                AT + 60,
            )
        };
        let bar = OHLCV {
            time: AT,
            open: d(186.0),
            high: d(187.0),
            low: d(185.0),
            close: d(close),
            volume: d(volume),
            vwap: None,
            ..OHLCV::default()
        };
        super::read_over(
            &ask,
            &Policy {
                provider: Some(taji_alpaca::provider()),
                ..Policy::default()
            },
            &Paid::default(),
            &store,
            AT + 86_400,
            (None, Decimal::ZERO),
            &|_| {},
            &|_, _, _| Ok(vec![bar]),
        )
        .block()
    };
    let answer = read(186.5, 100.0).expect("an answer");
    assert_eq!(bars_of(&answer.parts[0]).len(), 1);
    for (close, volume, reason) in [
        (
            186.5,
            -1.0,
            "AAPL's bar at 2024-01-03T14:30:00Z: its volume is no volume",
        ),
        (
            1e19,
            100.0,
            "AAPL's bar at 2024-01-03T14:30:00Z: its close is no price",
        ),
    ] {
        let refused = ReadError::Vendor {
            tried: Vec::new(),
            provider: taji_alpaca::provider(),
            reason: reason.into(),
        };
        let answer = read(close, volume).expect("an answer");
        assert_eq!(answer.missing[0].error, refused, "{answer:?}");
        assert_eq!(
            super::get::got(DataProduct::Bars, Ok(Ok(answer))),
            Err(refused)
        );
    }
}

/// Every symbol of a held read failing, one for an unfit held bar and one
/// for holding nothing, refuses with the unfit bar's error, never the other's
/// `not_served`.
#[test]
fn an_unfit_held_bar_is_the_refusal_over_an_unheld_symbol() {
    let (_tmp, store) = store();
    let span = (D0, D0 + 2 * DAY);
    hold_daily_rows(
        &store,
        "AAPL",
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        span,
        vec![daily(D0, 10.0), daily(D0 + DAY, 10.0)],
    );
    // A volume DECIMAL(38,10) holds and a `Decimal` does not.
    super::store::execute(
        &store.root,
        &format!("UPDATE bars_d SET volume = 1e27 WHERE t = {}", D0 + DAY),
    )
    .expect("an unfit held bar");
    let ask = Get {
        timeframe: Some(Timeframe::Daily),
        from: Some(span.0),
        ..Get::new(
            DataProduct::Bars,
            vec![
                "equity:MSFT".parse().unwrap(),
                "equity:AAPL".parse().unwrap(),
            ],
            span.1,
        )
    };
    let refused = super::read::held_bars(&store, &ask, &alpaca(), false).expect_err("refused");
    assert!(matches!(refused, ReadError::Vendor { .. }), "{refused:?}");
}

/// A share trades whole: an equity bar's volume of 10.5 is stored as 10
/// (half to even). A coin trades fractions.
#[test]
fn a_non_integral_equity_volume_is_rounded() {
    let open = D0 + 14 * 3_600 + 1_800;
    let (_tmp, store) = store();
    let bars = (0..3)
        .map(|i| OHLCV {
            volume: d(10.5),
            ..daily(open + i * 60, 1.0)
        })
        .collect();
    let vendor = Vendor::new(bars);
    let ask = HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, SYMBOL).unwrap(),
        timeframe: Timeframe::OneMinute,
        from: open,
        to: open + 180,
        adjustment: Adjustment::SplitSpinoff,
        session: EquitySession::Regular,
        limit: None,
    };
    let served = serve_over(&vendor, &store, &ask, AFTER_CLOSE).expect("rounded, not refused");
    assert_eq!(served.rows.len(), 3, "{served:?}");
    assert!(
        served.rows.iter().all(|bar| bar.volume == d(10.0)),
        "{served:?}"
    );
}

/// A coin's 0.5 volume reads back 0.5 exactly in the bars column.
#[test]
fn a_crypto_half_volume_reads_back_exactly() {
    use arrow::array::AsArray;
    use arrow::datatypes::Decimal128Type;
    let answer = Answer {
        product: DataProduct::Bars,
        parts: vec![Part {
            tried: Vec::new(),
            symbol: Some(item("BTC/USD")),
            class: Some(InstrumentClass::Crypto),
            provider: Some(taji_alpaca::provider()),
            source: Source::Store,
            fetched_at_utc: None,
            through_utc: None,
            count: 1,
            clamped: false,
            rows: Rows::Batch(
                taji_brokerage::read::bars_part_batch(
                    &taji_brokerage::read::BarsMeta {
                        symbol: "BTC/USD".into(),
                        provider: Some(taji_alpaca::provider()),
                        timeframe: Timeframe::OneMinute,
                        adjustment: None,
                        dataset_id: None,
                    },
                    &[OHLCV {
                        time: 1_704_292_200,
                        open: d(42_000.0),
                        high: d(42_010.0),
                        low: d(41_990.0),
                        close: d(42_005.0),
                        volume: d(0.5),
                        vwap: None,
                        ..OHLCV::default()
                    }],
                    &[1_704_292_260],
                )
                .expect("the bars"),
            ),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        }],
        missing: Vec::new(),
    };
    let batch = super::get::batch(DataProduct::Bars, &answer);
    let volume = batch
        .column_by_name("volume")
        .expect("a volume")
        .as_primitive::<Decimal128Type>();
    assert_eq!(
        taji_brokerage::read::dec_at(volume, 0),
        Some(rust_decimal::Decimal::new(5, 1))
    );
}
/// A miss's gap carries the read's basis, so a `fetch` built from its body
/// buys the rows the read lacks: a raw read missing at Massive (split by
/// default) names `adjustment: raw`.
#[test]
fn a_gap_carries_the_reads_basis() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_massive::provider(), Arc::new(FakeHistory::new()));
    hub.seat_grants(
        taji_massive::provider(),
        BTreeMap::from([(InstrumentClass::Equity, granted(Access::Realtime))]),
    );
    *lock(&hub.wanted) = vec![taji_massive::provider()];
    let got = hub
        .got(
            &Get {
                adjustment: Some(Adjustment::Raw),
                ..unpinned(&["AAPL"])
            },
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let Got::Miss(miss) = got else {
        panic!("rows from an empty store");
    };
    assert_eq!(miss.gaps[0].provider, taji_massive::provider(), "{miss:?}");
    assert_eq!(
        products::basis(Some(taji_massive::provider())),
        Adjustment::Split
    );
    let body = serde_json::to_value(&miss.gaps[0]).expect("a gap body");
    assert_eq!(body["adjustment"], "raw", "{body}");
}

/// An unlinked read's minute gap, as its `fetch` body says it.
fn minute_gap_body(timeframe: Timeframe, session: EquitySession) -> serde_json::Value {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let open = D0 + DAY + 14 * 3_600 + 1_800;
    let got = hub
        .got(
            &Get {
                timeframe: Some(timeframe),
                session: Some(session),
                from: Some(open),
                to: open + 3_600,
                ..unpinned(&["AAPL"])
            },
            &Policy {
                store_only: true,
                ..Policy::default()
            },
        )
        .block()
        .expect("an answer");
    let Got::Miss(miss) = got else {
        panic!("rows from an empty store");
    };
    serde_json::to_value(&miss.gaps[0]).expect("a gap body")
}

/// A read's gap says its session, so its `fetch` buys that tape.
#[test]
fn a_gap_carries_the_reads_session() {
    let body = minute_gap_body(Timeframe::OneMinute, EquitySession::Extended);
    assert_eq!(body["session"], "extended", "{body}");
    let body = minute_gap_body(Timeframe::OneMinute, EquitySession::Regular);
    assert_eq!(body["session"], "regular", "{body}");
}

/// A 15m read's gap names the tier `fetch` buys, `5m`.
#[test]
fn a_gap_names_the_tier() {
    let body = minute_gap_body(Timeframe::FifteenMinute, EquitySession::Regular);
    assert_eq!(body["timeframe"], "5m", "{body}");
}

/// Each word of a gap body reads back through the word functions `fetch`'s
/// parser (`taji` `wire/data.rs` `parse_fetch`) calls on the same key.
#[test]
fn a_gap_body_reads_as_fetch_reads_it() {
    let body = minute_gap_body(Timeframe::FiveMinute, EquitySession::Extended);
    let word = |key: &str| body[key].as_str().unwrap_or_default();
    assert_eq!(
        DataProduct::of_wire(word("product")),
        Some(DataProduct::Bars)
    );
    assert!(super::provider_of_word(std::path::Path::new(""), word("provider")).is_some());
    assert!(!word("symbol").is_empty());
    assert_eq!(
        Interval::from_wire(word("timeframe")),
        Some(Interval::FiveMinute)
    );
    assert!(body["from"].as_i64() < body["to"].as_i64(), "{body}");
    assert!(taji_brokerage::adjustment_of_word(word("adjustment")).is_some());
    assert_eq!(
        EquitySession::of_wire(word("session")),
        Some(EquitySession::Extended)
    );
}

/// A 2h bar above a tape holding minutes outside the chart's session (an
/// option's 16:00–16:15 prints, an index's 16:10–16:15 past its 16:00–16:10
/// ones; a `24h` equity's 20:00 ET, in the epoch bucket from 19:00 EST) is
/// knowable no sooner than the close of the last minute it holds, and the
/// bars run in time order; the 1m read keeps every minute.
#[test]
fn a_bar_is_knowable_after_every_minute_it_holds() {
    let two_hours = Timeframe::Multi {
        count: 2,
        unit: taji_types::BaseUnit::Hour,
    };
    let jan2_1330 = 1_704_220_200; // 2024-01-02 13:30 EST
    let jan2_2000 = 1_704_243_600; // 20:00 EST
    let cases = [
        (
            ("AAPL240119C00190000", InstrumentClass::Option),
            EquitySession::Regular,
            jan2_1330,
            165,
        ),
        (
            ("$SPX", InstrumentClass::Index),
            EquitySession::Regular,
            jan2_1330,
            165,
        ),
        (
            ("SPY", InstrumentClass::Equity),
            EquitySession::H24,
            jan2_2000,
            60,
        ),
    ];
    let mut wrong = Vec::new();
    for ((symbol, class), session, first, count) in cases {
        let (_tmp, store) = store();
        // Each minute's close is its own time in thousands (a price column
        // holds under 1e9): a bar's close names the last minute it holds.
        let minutes: Vec<OHLCV> = (0..count)
            .map(|m| first + m * 60)
            .map(|t| minute_at(t, t as f64 / 1000.0))
            .collect();
        // Held from four hours before the first minute, as a longer fetch
        // holds it: an epoch bucket opening before it is read.
        let (from, to) = (first - 4 * 3600, first + count * 60);
        let series = super::Series {
            symbol: symbol.into(),
            class,
            interval: Interval::OneMinute,
            adjustment: Adjustment::SplitSpinoff,
            provider: taji_alpaca::provider(),
            session,
        };
        let fetch = Fetch {
            at_utc: to,
            from,
            to,
            rows: minutes.len(),
            cost_usd: Decimal::ZERO,
        };
        let span = (from, to);
        store
            .seed(&series, &minutes, span, false, fetch, None, None)
            .expect("the series");
        let held = store
            .find(
                symbol,
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                None,
                session,
            )
            .expect("a stored series");
        let ones = store
            .read(&held, Timeframe::OneMinute, from, to)
            .expect("the 1m rows");
        assert_eq!(ones, minutes, "{symbol}: the 1m read lost a minute");
        let bars = store.read(&held, two_hours, from, to).expect("the 2h rows");
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        if !times.is_sorted_by(|a, b| a < b) {
            wrong.push(format!("{symbol}: out of order {times:?}"));
        }
        for bar in &bars {
            let known = super::store::knowable::bar(two_hours, symbol, class, session, bar.time);
            if known < (taji_types::px::to_f64(bar.close) * 1000.0).round() as i64 + 60 {
                wrong.push(format!(
                    "{symbol}: the {} bar is knowable at {known}, before its {} minute closes",
                    bar.time, bar.close,
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A seeded xorshift: the bounded reads' properties draw their spans off it.
struct Draw(u64);

impl Draw {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i64::try_from(self.0 % u64::try_from(n.max(1)).unwrap_or(1)).unwrap_or(0)
    }
}

/// `symbol`'s sparse 1m bars over Jan 2-12 2024's regular sessions, held in
/// two pieces with Jan 5 between them, and its sparse daily bars over 2023.
fn hold_bounded_fixture(store: &Store, symbol: &str) -> (super::Provenance, super::Provenance) {
    let mut draw = Draw(0x9e37_79b9_7f4a_7c15);
    let open = D0 + 14 * 3_600 + 1_800;
    let minutes = |days: std::ops::Range<i64>, draw: &mut Draw| -> Vec<OHLCV> {
        days.flat_map(|day| (0..390).map(move |m| open + day * DAY + m * 60))
            .filter(|t| super::session_bounds(*t).is_some_and(|(o, c)| (o..c).contains(t)))
            .filter(|_| draw.below(3) != 0)
            .map(|t| minute_at(t, 100.0 + (t % 7) as f64))
            .collect()
    };
    let series = |interval| Series {
        symbol: symbol.into(),
        class: InstrumentClass::Equity,
        interval,
        adjustment: Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: EquitySession::Regular,
    };
    let fetch = |from, to, rows| Fetch {
        at_utc: AFTER_CLOSE,
        from,
        to,
        rows,
        cost_usd: Decimal::ZERO,
    };
    let put = |interval, rows: Vec<OHLCV>, piece: (i64, i64)| {
        store
            .seed(
                &series(interval),
                &rows,
                piece,
                false,
                fetch(piece.0, piece.1, rows.len()),
                None,
                None,
            )
            .expect("the series")
    };
    put(
        Interval::OneMinute,
        minutes(0..3, &mut draw),
        (D0, D0 + 3 * DAY),
    );
    let minute = put(
        Interval::OneMinute,
        minutes(4..11, &mut draw),
        (D0 + 4 * DAY, D0 + 11 * DAY),
    );
    let year = D0 - 366 * DAY;
    let days: Vec<OHLCV> = (0..365)
        .map(|i| year + i * DAY)
        .filter(|_| draw.below(4) != 0)
        .map(|t| daily(t, 50.0 + (t / DAY % 11) as f64))
        .collect();
    let daily = put(Interval::Daily, days, (year, D0 - DAY));
    (minute, daily)
}

/// `read_page` is the full read's first `limit + 1` rows and `read_tail` its
/// last `n`, at every timeframe over random spans of a sparse fixture.
#[test]
fn bounded_reads_equal_the_full_read() {
    let (_tmp, store) = store();
    let (minute, day) = hold_bounded_fixture(&store, SYMBOL);
    let mut draw = Draw(7);
    let cases = [
        (&minute, Timeframe::OneMinute),
        (&minute, Timeframe::FiveMinute),
        (&minute, Timeframe::OneHour),
        (&day, Timeframe::Daily),
        (&day, Timeframe::Weekly),
        (&day, Timeframe::Monthly),
    ];
    for (p, tf) in cases {
        let (start, end) = p.hull().expect("held");
        for _ in 0..60 {
            let from = start - DAY + draw.below(end - start + 2 * DAY);
            let to = from + draw.below(end + DAY - from);
            let limit = usize::try_from(1 + draw.below(60)).unwrap_or(1);
            let full = store.read(p, tf, from, to).expect("full");
            let page = store.read_page(p, tf, from, to, limit).expect("a page");
            assert_eq!(
                page,
                full[..full.len().min(limit + 1)],
                "{tf} [{from}, {to}) {limit}"
            );
            let all = store.read(p, tf, i64::MIN, to).expect("all");
            let tail = store.read_tail(p, tf, to, limit).expect("a tail");
            assert_eq!(
                tail,
                all[all.len().saturating_sub(limit)..],
                "{tf} to {to} {limit}"
            );
        }
    }
}

/// A page off a long held span reads one bar past its limit off the store,
/// never the span.
#[test]
fn a_page_reads_no_row_past_its_clamp() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    hold_daily(
        &store,
        SYMBOL,
        taji_alpaca::provider(),
        Adjustment::SplitSpinoff,
        (D0 - 1_000 * DAY, D0),
    );
    let hub = stored_hub(&runtime, &store);
    let g = Get {
        limit: Some(10),
        ..daily_get(D0 - 1_000 * DAY, D0)
    };
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    super::store::bars::ROWS_READ.with(|n| n.set(0));
    // On this thread, so its counter sees the store read.
    let page = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(super::gate::within(
            Lane::Interactive,
            super::page(&*hub, &g, &held, D0 + DAY),
        ))
        .expect("a page")
        .expect("rows");
    let read = super::store::bars::ROWS_READ.with(std::cell::Cell::get);
    assert_eq!(page.answer.parts[0].count, 10);
    assert!(page.cursor.is_some());
    assert!(read > 0, "the counter saw the read");
    assert!(read <= 12, "{read} rows read for a page of 10");
}

/// Paging a held span with any limit answers the rows one read of it does,
/// and a tail cut at any `at` the last rows of the span from the series'
/// start.
#[test]
fn pages_and_tails_equal_the_whole_read() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let (_, day) = hold_bounded_fixture(&store, SYMBOL);
    let (start, end) = day.hull().expect("held");
    let hub = stored_hub(&runtime, &store);
    let held = Policy {
        store_only: true,
        ..alpaca()
    };
    let now = D0 + 30 * DAY;
    let times = |answer: &Answer| -> Vec<i64> {
        answer
            .parts
            .iter()
            .flat_map(|part| bars_of(part).into_iter().map(|bar| bar.time))
            .collect()
    };
    let mut draw = Draw(11);
    for _ in 0..25 {
        // Past the first 80 days, so every tail lies inside what is held.
        let from = start + 80 * DAY + draw.below(end - start - 80 * DAY);
        let to = from + 1 + draw.below(end - from);
        let limit = usize::try_from(1 + draw.below(40)).unwrap_or(1);
        let g = daily_get(from, to);
        let whole = hub
            .get(&g, &held, now)
            .block()
            .expect("an answer")
            .expect("rows");
        let mut paged = Vec::new();
        let mut page = super::page(
            &*hub,
            &Get {
                limit: Some(limit),
                ..g.clone()
            },
            &held,
            now,
        )
        .block()
        .expect("a page")
        .expect("rows");
        loop {
            paged.extend(times(&page.answer));
            let Some(cursor) = page.cursor else { break };
            page = super::next_page(&*hub, &cursor)
                .block()
                .expect("a live cursor")
                .expect("a page")
                .expect("rows");
        }
        assert_eq!(paged, times(&whole), "[{from}, {to}) by {limit}");

        let at = to;
        let tail = Get {
            from: None,
            limit: Some(limit),
            at: Some(at),
            ..daily_get(from, at)
        };
        let all = Get {
            at: Some(at),
            ..daily_get(start, at)
        };
        let tail = hub
            .get(&tail, &held, now)
            .block()
            .expect("a tail")
            .expect("rows");
        let mut all = hub
            .get(&all, &held, now)
            .block()
            .expect("all")
            .expect("rows");
        for part in &mut all.parts {
            super::get::keep_last(part, limit);
        }
        assert_eq!(times(&tail), times(&all), "tail {limit} at {at}");
    }
}

/// Alpaca's daily bars over each ask, answered `delay` of tokio time after
/// the call; every call counted with the lane it was made on.
pub(crate) struct Slow {
    delay: Duration,
    lanes: Mutex<Vec<Option<Lane>>>,
}

impl Slow {
    pub(crate) fn new(delay: Duration) -> Self {
        Self {
            delay,
            lanes: Mutex::default(),
        }
    }

    pub(crate) fn lanes(&self) -> Vec<Option<Lane>> {
        lock(&self.lanes).clone()
    }
}

impl HistoricalData for Slow {
    fn get_bars(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
    > {
        lock(&self.lanes).push(super::gate::READ.try_with(|read| read.lane).ok());
        let delay = self.delay;
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            let first = start.div_euclid(DAY) * DAY;
            Ok((first..end)
                .step_by(86_400)
                .filter(|&t| t >= start)
                .map(|t| daily(t, 10.0))
                .collect())
        })
    }
}

/// A hub over `store` on this runtime, Alpaca linked as `vendor`.
pub(crate) fn slow_hub(store: &Store, vendor: Arc<Slow>) -> Arc<Hub> {
    let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store.clone());
    hub.seat(taji_alpaca::provider(), vendor);
    *lock(&hub.wanted) = vec![taji_alpaca::provider()];
    hub
}

/// A `get` dropped while its vendor is answering still lands the fetch: the
/// store holds the bars, off one call.
#[tokio::test(start_paused = true)]
async fn dropped_waiter_fetch_lands() {
    let (_tmp, store) = store();
    let vendor = Arc::new(Slow::new(Duration::from_secs(5)));
    let hub = slow_hub(&store, vendor.clone());
    let g = daily_get(D0, D0 + 10 * DAY);
    let waited = tokio::time::timeout(Duration::from_secs(1), hub.got(&g, &alpaca())).await;
    assert!(waited.is_err(), "the vendor was still answering");
    tokio::time::sleep(Duration::from_secs(10)).await;
    store.settled().expect("landed");
    let held = hub.held_spans(Some(DataProduct::Bars), &[item(SYMBOL)]);
    assert_eq!(held.iter().map(|h| h.rows).sum::<usize>(), 10, "{held:?}");
    assert_eq!(vendor.lanes().len(), 1);
}

/// Two identical `get`s at once beside a queued write: the second misses the
/// first's queued write and calls the vendor again; both answer.
#[tokio::test(start_paused = true)]
async fn identical_gets_beside_a_queued_write_fetch_twice() {
    let (_tmp, store) = store();
    let vendor = Arc::new(Slow::new(Duration::from_secs(5)));
    let hub = slow_hub(&store, vendor.clone());
    let release = super::fake::hold_writer(&store);
    let g = daily_get(D0, D0 + 10 * DAY);
    let policy = alpaca();
    let (a, b) = tokio::join!(hub.got(&g, &policy), hub.got(&g, &policy));
    drop(release);
    for got in [a, b] {
        assert_eq!(got_rows(got.expect("an answer")).num_rows(), 10);
    }
    assert_eq!(vendor.lanes().len(), 2);
}

/// 2026-09-15's regular open, 09:30 ET.
const TIER_OPEN: i64 = MINUTE - 60;

/// A vendor's `timeframe` bars of AAPL from 04:00 to 20:00 ET on
/// 2026-09-15 inside `[from, to)`, each closing at its start's minute count,
/// what was asked logged.
fn tier_vendor(
    asked: &Mutex<Vec<(Timeframe, i64, i64)>>,
    timeframe: Timeframe,
    from: i64,
    to: i64,
) -> Vec<OHLCV> {
    asked
        .lock()
        .expect("the asked log")
        .push((timeframe, from, to));
    let step = usize::try_from(timeframe.seconds()).expect("a step");
    (TIER_OPEN - 5 * 3_600 - 1_800..TIER_OPEN + 10 * 3_600 + 1_800)
        .step_by(step)
        .filter(|t| (from..to).contains(t))
        .map(|t| daily(t, ((t - TIER_OPEN) / 60) as f64))
        .collect()
}

/// AAPL at `timeframe` over 2026-09-15's extended day, read in `session`.
fn tier_ask(timeframe: Timeframe, session: EquitySession) -> HistoryAsk {
    HistoryAsk {
        item: it("equity:AAPL"),
        timeframe,
        from: TIER_OPEN - 5 * 3_600 - 1_800,
        to: TIER_OPEN + 10 * 3_600 + 1_800,
        adjustment: Adjustment::SplitSpinoff,
        session,
        limit: None,
    }
}

/// `provider`'s AAPL series at `interval`.
fn tier_of(store: &Store, provider: ProviderId, interval: Interval) -> Option<Provenance> {
    store.find(
        "AAPL",
        interval,
        Adjustment::SplitSpinoff,
        Some(provider),
        EquitySession::Regular,
    )
}

/// The intervals the store holds an AAPL series at off `provider`.
fn tiers_held(store: &Store, provider: ProviderId) -> Vec<Interval> {
    Interval::ALL
        .into_iter()
        .filter(|&i| tier_of(store, provider, i).is_some())
        .collect()
}

/// A regular 1h read where no vendor's hours are Taji's: off Alpaca and IBKR it
/// asks 30m, off Databento, which folds from minutes, 1m; each answers the
/// hours from 09:30 to 15:30 and stores them as the 1h tier alone. A second
/// read asks the vendor nothing and reads the seven stored hours, folding
/// nothing.
#[test]
fn a_folded_hour_read_is_stored_as_its_tier() {
    for (provider, asked_at) in [
        (taji_alpaca::provider(), Timeframe::ThirtyMinute),
        (taji_databento::provider(), Timeframe::OneMinute),
        (taji_ibkr::provider(), Timeframe::ThirtyMinute),
    ] {
        let (_tmp, store) = store();
        let asked = Mutex::new(Vec::new());
        let read = || {
            serve(
                &tier_ask(Timeframe::OneHour, EquitySession::Regular),
                provider,
                &store,
                &Paid::default(),
                AFTER_CLOSE,
                (None, None),
                false,
                &|tf, from, to| Ok(tier_vendor(&asked, tf, from, to)),
            )
            .expect("the hours")
        };
        let answer = read();
        let times: Vec<i64> = answer.rows.iter().map(|bar| bar.time).collect();
        let hours: Vec<i64> = (0..7).map(|h| TIER_OPEN + h * 3_600).collect();
        assert_eq!(times, hours, "{provider:?}");
        let calls = {
            let asked = asked.lock().expect("the asked log");
            assert!(
                !asked.is_empty() && asked.iter().all(|a| a.0 == asked_at),
                "{provider:?}: {asked:?}"
            );
            asked.len()
        };
        assert_eq!(
            tiers_held(&store, provider),
            [Interval::Hour],
            "{provider:?}"
        );
        store.settled().expect("landed");
        super::store::bars::ROWS_READ.with(|n| n.set(0));
        let again = read();
        assert_eq!(again.rows, answer.rows, "{provider:?}");
        assert_eq!(
            asked.lock().expect("the asked log").len(),
            calls,
            "{provider:?}: asked again"
        );
        let rows_read = super::store::bars::ROWS_READ.with(std::cell::Cell::get);
        assert!(
            rows_read > 0 && rows_read.is_multiple_of(7),
            "{provider:?}: {rows_read} rows read, not the seven stored hours"
        );
    }
}

/// A 5 s read asks the vendor 1 s bars, holds them as the 1 s tier and
/// answers their fold; a 1m read of the same minute asks the vendor its
/// minute, never folding the held seconds.
#[test]
fn a_seconds_read_folds_the_one_second_tier_and_a_minute_read_never_does() {
    let (_tmp, store) = store();
    let asked = Mutex::new(Vec::new());
    let read = |timeframe| {
        let ask = HistoryAsk {
            from: TIER_OPEN,
            to: TIER_OPEN + 60,
            ..tier_ask(timeframe, EquitySession::Regular)
        };
        serve(
            &ask,
            taji_massive::provider(),
            &store,
            &Paid::default(),
            AFTER_CLOSE,
            (None, None),
            false,
            &|tf, from, to| Ok(tier_vendor(&asked, tf, from.max(TIER_OPEN), to)),
        )
        .expect("the bars")
    };
    let five = read(Timeframe::from_word("5s").expect("a seconds word"));
    let times: Vec<i64> = five.rows.iter().map(|bar| bar.time).collect();
    assert_eq!(
        times,
        (0..12).map(|k| TIER_OPEN + 5 * k).collect::<Vec<_>>()
    );
    assert!(
        five.rows.iter().all(|bar| bar.volume == Decimal::from(500)),
        "{five:?}"
    );
    assert_eq!(
        tiers_held(&store, taji_massive::provider()),
        [Interval::OneSecond]
    );
    let minute = read(Timeframe::OneMinute);
    assert_eq!(minute.rows.len(), 1);
    let asked: Vec<Timeframe> = asked
        .lock()
        .expect("the asked log")
        .iter()
        .map(|a| a.0)
        .collect();
    assert_eq!(asked, [Timeframe::OneSecond, Timeframe::OneMinute]);
}

/// A bar a native vendor answers off the tier's grid or outside every
/// session is not the tier's: of TradeStation's regular 1h answered at 09:00,
/// 09:30 and 10:00 the 09:30 bar alone is kept, and Yahoo's `ES` 1h drops a
/// week-end hour.
#[test]
fn a_native_hour_bar_off_its_grid_or_session_is_not_stored() {
    let (_tmp, store) = store();
    let answer = serve(
        &tier_ask(Timeframe::OneHour, EquitySession::Regular),
        taji_tradestation::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|tf, from, to| {
            assert_eq!(tf, Timeframe::OneHour);
            Ok([TIER_OPEN - 1_800, TIER_OPEN, TIER_OPEN + 1_800]
                .into_iter()
                .filter(|t| (from..to).contains(t))
                .map(|t| daily(t, 1.0))
                .collect())
        },
    )
    .expect("the hours");
    let times: Vec<i64> = answer.rows.iter().map(|bar| bar.time).collect();
    assert_eq!(times, [TIER_OPEN]);

    // Sat 2026-09-19 12:00 ET, and the Globex open Sun 18:00 ET.
    let (saturday, open) = (
        TIER_OPEN + 4 * 86_400 + 9_000,
        TIER_OPEN + 5 * 86_400 + 30_600,
    );
    let (_tmp, es) = self::store();
    let ask = HistoryAsk {
        item: it("future:ESZ26"),
        from: saturday - 3_600,
        to: open + 3 * 3_600,
        ..tier_ask(Timeframe::OneHour, EquitySession::Regular)
    };
    let answer = serve(
        &ask,
        taji_yahoo::provider(),
        &es,
        &Paid::default(),
        open + 5 * 3_600,
        (None, None),
        false,
        &|tf, _, _| {
            assert_eq!(tf, Timeframe::OneHour);
            Ok(vec![
                daily(saturday, 1.0),
                daily(open, 1.0),
                daily(open + 3_600, 1.0),
            ])
        },
    )
    .expect("the hours");
    let times: Vec<i64> = answer.rows.iter().map(|bar| bar.time).collect();
    assert_eq!(times, [open, open + 3_600]);
}

/// A regular 1h read to now off Alpaca at 11:03:20 ET: its ceiling, 10:48:20,
/// floors to the 10:30 hour's start, and no piece, stored row or answered bar
/// reaches it; the 30m asked end at 10:30, so the 09:30 hour folds whole.
#[test]
fn no_hour_row_at_or_past_its_session_floored_ceiling() {
    let now = TIER_OPEN + 93 * 60 + 20;
    let floored = TIER_OPEN + 3_600;
    let (_tmp, store) = store();
    let asked = Mutex::new(Vec::new());
    let ask = HistoryAsk {
        from: TIER_OPEN,
        to: now,
        ..tier_ask(Timeframe::OneHour, EquitySession::Regular)
    };
    let answer = serve(
        &ask,
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        now,
        (None, None),
        false,
        &|tf, from, to| Ok(tier_vendor(&asked, tf, from, to)),
    )
    .expect("the bars");
    let times: Vec<i64> = answer.rows.iter().map(|bar| bar.time).collect();
    assert_eq!(times, [TIER_OPEN]);
    let asked = asked.lock().expect("the asked log");
    assert!(asked.iter().all(|a| a.2 <= floored), "{asked:?}");
    let held = tier_of(&store, taji_alpaca::provider(), Interval::Hour).expect("the tier");
    assert_eq!(held.held().last().map(|span| span.1), Some(floored));
}

/// Every provider and class: 1m and D are asked at their own size, 5m and 30m
/// at theirs only where a vendor's probe passed, else at 1m.
#[test]
fn the_fetched_size_is_native_where_the_probe_passed() {
    use InstrumentClass as C;
    let providers = [
        taji_alpaca::provider(),
        taji_tradestation::provider(),
        taji_databento::provider(),
        taji_robinhood::provider(),
        taji_massive::provider(),
        taji_ibkr::provider(),
        taji_schwab::provider(),
        taji_tradovate::provider(),
        taji_edgar::provider(),
        taji_fred::provider(),
        taji_yahoo::provider(),
        ProviderId::SYNTHETIC,
    ];
    for p in providers {
        for c in C::ALL {
            let native = match p {
                p if p == taji_alpaca::provider() || p == taji_tradestation::provider() => true,
                p if p == taji_ibkr::provider() => {
                    matches!(c, C::Equity | C::Option | C::Index | C::Future)
                }
                p if p == taji_massive::provider() => {
                    matches!(c, C::Equity | C::Option | C::Future | C::Crypto | C::Forex)
                }
                p if p == taji_schwab::provider() => {
                    matches!(c, C::Equity | C::Index | C::Future | C::Option)
                }
                p if p == taji_robinhood::provider() => {
                    matches!(c, C::Equity | C::Option | C::Index | C::Future | C::Crypto)
                }
                p if p == taji_yahoo::provider() => matches!(
                    c,
                    C::Equity | C::Index | C::Crypto | C::Forex | C::Future | C::Option
                ),
                _ => false,
            };
            for i in [Interval::OneMinute, Interval::Daily] {
                assert_eq!(
                    fetched(p, c, EquitySession::Regular, i),
                    i.timeframe(),
                    "{p:?} {c:?} {i:?}"
                );
            }
            for i in [Interval::FiveMinute, Interval::HalfHour] {
                let size = if native {
                    i.timeframe()
                } else {
                    Timeframe::OneMinute
                };
                assert_eq!(
                    fetched(p, c, EquitySession::Regular, i),
                    size,
                    "{p:?} {c:?} {i:?}"
                );
            }
        }
    }
}

/// The vendor table (each bars row's `native`), one row a cell whose starts are Taji's:
/// the hour tiers asked native, every other (provider, class, session) folded
/// from the vendor's 30m size, Databento's equity extended and futures 4h,
/// Massive's and Yahoo's futures and forex 4h, Alpaca's and IBKR's equity
/// extended 4h and Robinhood's 4h from their native 1h.
#[test]
fn an_hour_tier_is_native_exactly_in_the_vendor_tables_cells() {
    use EquitySession as S;
    use InstrumentClass as C;
    use Interval::{FourHour as H4, Hour as H1};
    let _table = crate::hub::plugin::TABLE.blocking_read();
    let native: &[(ProviderId, C, S, Interval)] = &[
        (taji_alpaca::provider(), C::Equity, S::Extended, H1),
        (taji_alpaca::provider(), C::Equity, S::H24, H1),
        (taji_alpaca::provider(), C::Crypto, S::Regular, H1),
        (taji_alpaca::provider(), C::Crypto, S::Regular, H4),
        (taji_tradestation::provider(), C::Equity, S::Regular, H1),
        (taji_tradestation::provider(), C::Equity, S::Regular, H4),
        (taji_tradestation::provider(), C::Equity, S::Extended, H1),
        (taji_tradestation::provider(), C::Equity, S::Extended, H4),
        (taji_tradestation::provider(), C::Future, S::Regular, H1),
        (taji_tradestation::provider(), C::Future, S::Regular, H4),
        (taji_robinhood::provider(), C::Equity, S::Extended, H1),
        (taji_robinhood::provider(), C::Equity, S::H24, H1),
        (taji_massive::provider(), C::Equity, S::Extended, H1),
        (taji_massive::provider(), C::Equity, S::Extended, H4),
        (taji_massive::provider(), C::Future, S::Regular, H1),
        (taji_massive::provider(), C::Crypto, S::Regular, H1),
        (taji_massive::provider(), C::Crypto, S::Regular, H4),
        (taji_massive::provider(), C::Forex, S::Regular, H1),
        (taji_yahoo::provider(), C::Equity, S::Regular, H1),
        (taji_yahoo::provider(), C::Equity, S::Regular, H4),
        (taji_yahoo::provider(), C::Future, S::Regular, H1),
        (taji_yahoo::provider(), C::Crypto, S::Regular, H1),
        (taji_yahoo::provider(), C::Crypto, S::Regular, H4),
        (taji_yahoo::provider(), C::Index, S::Regular, H1),
        (taji_yahoo::provider(), C::Index, S::Regular, H4),
        (taji_yahoo::provider(), C::Forex, S::Regular, H1),
        (taji_ibkr::provider(), C::Equity, S::Extended, H1),
        (taji_ibkr::provider(), C::Future, S::Regular, H1),
        (taji_databento::provider(), C::Equity, S::Extended, H1),
        (taji_databento::provider(), C::Future, S::Regular, H1),
    ];
    // A coin's, an index's and a pair's cells, and a future's (Databento's in
    // its regular and extended asks), hold in every session.
    let held = |p, c, s, i| {
        let s = match (p, c, s) {
            (p, C::Future, S::Extended) if p == taji_databento::provider() => S::Regular,
            (_, C::Crypto | C::Index | C::Forex, _) => S::Regular,
            (p, C::Future, s) if p == taji_databento::provider() => s,
            (_, C::Future, _) => S::Regular,
            (_, _, s) => s,
        };
        native.contains(&(p, c, s, i))
    };
    for (p, _) in crate::hub::capped() {
        for c in C::ALL {
            for s in S::ALL {
                for i in [H1, H4] {
                    let want = if held(p, c, s, i) {
                        i.timeframe()
                    } else if i == H4 && held(p, c, s, H1) {
                        Timeframe::OneHour
                    } else {
                        fetched(p, c, s, Interval::HalfHour)
                    };
                    assert_eq!(fetched(p, c, s, i), want, "{p:?} {c:?} {s:?} {i:?}");
                }
            }
        }
    }
}

/// IBKR's equity 5m and 30m are asked native in the regular and extended
/// sessions alone; its 24h ones, unmeasured, fold from 1m.
#[test]
fn ibkr_equity_5m_and_30m_are_native_but_in_24h() {
    use EquitySession::{Extended, H24, Regular};
    for i in [Interval::FiveMinute, Interval::HalfHour] {
        for (s, want) in [
            (Regular, i.timeframe()),
            (Extended, i.timeframe()),
            (H24, Timeframe::OneMinute),
        ] {
            let got = fetched(taji_ibkr::provider(), InstrumentClass::Equity, s, i);
            assert_eq!(got, want, "{s:?} {i:?}");
        }
    }
}

/// A single-stock option's native 5m keeps the bars its fold from 1m keeps:
/// IBKR's from 08:40 and to 16:10 ET are outside the regular session either way.
#[test]
fn a_native_option_tier_drops_the_bars_its_fold_drops() {
    let ask = HistoryAsk {
        item: it("option:AAPL261016P00200000"),
        timeframe: Timeframe::FiveMinute,
        from: TIER_OPEN - 3_600,
        to: TIER_OPEN + 7 * 3_600,
        adjustment: Adjustment::Split,
        session: EquitySession::Regular,
        limit: None,
    };
    // 08:40 to 16:15 ET.
    let tape = |step: usize| -> Vec<OHLCV> {
        (TIER_OPEN - 50 * 60..TIER_OPEN + 6 * 3_600 + 45 * 60)
            .step_by(step)
            .map(|t| daily(t, 1.0))
            .collect()
    };
    let starts = |bars: Vec<OHLCV>| bars.iter().map(|bar| bar.time).collect::<Vec<_>>();
    let option = InstrumentClass::Option;
    let native = starts(shaped(
        &ask,
        taji_ibkr::provider(),
        option,
        tape(300),
        Timeframe::FiveMinute,
    ));
    let folded = starts(shaped(
        &ask,
        taji_databento::provider(),
        option,
        tape(60),
        Timeframe::OneMinute,
    ));
    assert_eq!(native, folded);
    assert_eq!(
        (native.first(), native.last()),
        (Some(&TIER_OPEN), Some(&(TIER_OPEN + 6 * 3_600 + 25 * 60)))
    );
}

/// An index's session runs to 16:10 ET, as SPX's does: its 5m bars
/// folded from 1m hold 16:00 and 16:05, its 30m 16:00 bar 16:00–16:10, and a
/// 16:12 minute is no bar's; an index or ETF option's run to 16:15, a
/// single-stock option's 16:00–16:15 stays dropped.
#[test]
fn an_index_session_runs_to_1610() {
    let close = TIER_OPEN + 6 * 3_600 + 30 * 60;
    // 15:30 to 16:15 ET, a minute each.
    let tape: Vec<OHLCV> = (close - 1_800..close + 900)
        .step_by(60)
        .map(|t| daily(t, 1.0))
        .collect();
    let fold = |item: &str, class, timeframe| {
        let ask = HistoryAsk {
            item: it(item),
            timeframe,
            from: TIER_OPEN,
            to: close + 3_600,
            adjustment: Adjustment::Split,
            session: EquitySession::Regular,
            limit: None,
        };
        shaped(
            &ask,
            taji_databento::provider(),
            class,
            tape.clone(),
            Timeframe::OneMinute,
        )
    };
    let index = InstrumentClass::Index;
    let five: Vec<i64> = fold("index:$SPX", index, Timeframe::FiveMinute)
        .iter()
        .map(|bar| bar.time - close)
        .collect();
    assert_eq!(five, [-1_800, -1_500, -1_200, -900, -600, -300, 0, 300]);
    let half = fold("index:$SPX", index, Timeframe::ThirtyMinute);
    assert_eq!(
        half.last().map(|bar| (bar.time, bar.volume)),
        Some((close, d(1_000.0)))
    );
    let option = fold(
        "option:AAPL261016P00200000",
        InstrumentClass::Option,
        Timeframe::FiveMinute,
    );
    assert_eq!(option.last().map(|bar| bar.time), Some(close - 300));
    for item in [
        "option:SPXW261016P05000000",
        "option:SPY261016P00500000",
        "option:DIA261016P00450000",
    ] {
        let late = fold(item, InstrumentClass::Option, Timeframe::FiveMinute);
        assert_eq!(late.last().map(|bar| bar.time), Some(close + 600), "{item}");
    }
}

/// An index's 1m read holds no bar at or after its 16:10 close though the
/// vendor answers minutes to 16:37, and its 5m read is the same either way.
#[test]
fn an_index_1m_read_ends_at_its_1610_close() {
    let close = TIER_OPEN + 6 * 3_600 + 40 * 60;
    // 15:30 to 16:37 ET, a minute each.
    let tape: Vec<OHLCV> = (close - 2_400..close + 28 * 60)
        .step_by(60)
        .map(|t| daily(t, 1.0))
        .collect();
    let read = |timeframe| {
        let ask = HistoryAsk {
            item: it("index:$SPX"),
            timeframe,
            from: TIER_OPEN,
            to: close + 3_600,
            adjustment: Adjustment::Split,
            session: EquitySession::Regular,
            limit: None,
        };
        let bars = shaped(
            &ask,
            taji_ibkr::provider(),
            InstrumentClass::Index,
            tape.clone(),
            Timeframe::OneMinute,
        );
        bars.iter().map(|bar| bar.time - close).collect::<Vec<_>>()
    };
    let ones = read(Timeframe::OneMinute);
    assert_eq!((ones.first(), ones.last()), (Some(&-2_400), Some(&-60)));
    assert_eq!(
        read(Timeframe::FiveMinute),
        (-8..0).map(|k| k * 300).collect::<Vec<_>>()
    );
}

/// An option's 1m read ends at its root's and expiry's close though the
/// vendor answers minutes to 16:37: an SPXW or SPY put's last minute 16:14,
/// a single-stock put's and an SPXW put's on its expiry day 15:59.
#[test]
fn an_option_1m_read_ends_at_its_close() {
    // 15:30 to 16:37 ET on 2026-09-15, a minute each.
    let tape: Vec<OHLCV> = (sep15(15, 30)..sep15(16, 38))
        .step_by(60)
        .map(|t| daily(t, 1.0))
        .collect();
    for (item, last) in [
        ("option:SPXW261016P05000000", sep15(16, 14)),
        ("option:SPY261016P00500000", sep15(16, 14)),
        ("option:SPXW260915P05000000", sep15(15, 59)),
        ("option:AAPL261016P00200000", sep15(15, 59)),
    ] {
        let ask = HistoryAsk {
            item: it(item),
            timeframe: Timeframe::OneMinute,
            from: TIER_OPEN,
            to: sep15(17, 0),
            adjustment: Adjustment::Split,
            session: EquitySession::Regular,
            limit: None,
        };
        let bars = shaped(
            &ask,
            taji_ibkr::provider(),
            InstrumentClass::Option,
            tape.clone(),
            Timeframe::OneMinute,
        );
        assert_eq!(bars.last().map(|bar| bar.time), Some(last), "{item}");
    }
}

/// A pair's 4h bars folded from the vendor's 1h start at 17:00, 21:00, 01:00,
/// 05:00, 09:00 and 13:00 New York in winter and in summer, none from Friday
/// 17:00 to Sunday 17:00 though the vendor serves those hours; its daily bars
/// stay the vendor's UTC days.
#[test]
fn a_pairs_4h_bars_count_from_17_00_new_york() {
    let et = |date: &str, hour| {
        calendar::et_wall_instant(date.parse().expect("a date"), hour, 0)
            .expect("a wall time")
            .as_second()
    };
    let wall = |t: i64| {
        let at = jiff::Timestamp::from_second(t)
            .expect("an instant")
            .in_tz("America/New_York")
            .expect("a zone");
        (at.date().to_string(), at.hour())
    };
    let ask = |timeframe| HistoryAsk {
        item: it("forex:EUR/USD"),
        timeframe,
        from: 0,
        to: i64::MAX,
        adjustment: Adjustment::Split,
        session: EquitySession::Regular,
        limit: None,
    };
    let forex = InstrumentClass::Forex;
    // Wednesday 17:00 to Monday 17:00 New York, every hour.
    for (thursday, friday, sunday) in [
        ("2026-11-05", "2026-11-06", "2026-11-08"),
        ("2026-07-09", "2026-07-10", "2026-07-12"),
    ] {
        let from = et(thursday, 17) - DAY;
        let hours: Vec<OHLCV> = (from..from + 5 * DAY)
            .step_by(3_600)
            .map(|t| daily(t, 1.0))
            .collect();
        let four = shaped(
            &ask(Timeframe::FourHour),
            taji_massive::provider(),
            forex,
            hours,
            Timeframe::OneHour,
        );
        let weekend = et(friday, 17)..et(sunday, 17);
        let wrong: Vec<_> = four
            .iter()
            .filter(|bar| {
                weekend.contains(&bar.time)
                    || ![17, 21, 1, 5, 9, 13].contains(&wall(bar.time).1)
                    || bar.volume != d(400.0)
            })
            .map(|bar| (wall(bar.time), bar.volume))
            .collect();
        assert!(wrong.is_empty(), "{thursday}: {wrong:?}");
        let starts: Vec<i64> = four.iter().map(|bar| bar.time).collect();
        for want in [et(thursday, 1), et(friday, 13), et(sunday, 17)] {
            assert!(starts.contains(&want), "{thursday}: no {:?}", wall(want));
        }
        let midnights: Vec<OHLCV> = (0..5)
            .map(|k| daily(from - from.rem_euclid(DAY) + k * DAY, 1.0))
            .collect();
        let days = shaped(
            &ask(Timeframe::Daily),
            taji_massive::provider(),
            forex,
            midnights.clone(),
            Timeframe::Daily,
        );
        assert_eq!(days, midnights, "{thursday}");
        assert_eq!(
            feed::session_end("EUR/USD", forex, midnights[0].time),
            midnights[1].time
        );
    }
}

/// A 15m read off Alpaca asks 5m and stores the 5m tier alone.
#[test]
fn a_fifteen_minute_read_is_stored_at_five_minutes() {
    let (_tmp, store) = store();
    let asked = Mutex::new(Vec::new());
    let answer = serve(
        &tier_ask(Timeframe::FifteenMinute, EquitySession::Regular),
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|tf, from, to| Ok(tier_vendor(&asked, tf, from, to)),
    )
    .expect("the bars");
    assert_eq!(answer.rows.len(), 26);
    assert_eq!(answer.rows[1].time, TIER_OPEN + 900);
    let asked = asked.lock().expect("the asked log");
    assert!(
        asked.iter().all(|a| a.0 == Timeframe::FiveMinute),
        "{asked:?}"
    );
    assert_eq!(
        tiers_held(&store, taji_alpaca::provider()),
        [Interval::FiveMinute]
    );
}

/// A folding vendor's pages refused part way, the minutes landed from 10:07:
/// the tier holds from its first whole bar, 30m from 10:30 and 5m from 10:10,
/// none folded from part of its minutes.
#[test]
fn a_folding_provider_stores_whole_tier_bars_only() {
    let landed = TIER_OPEN + 37 * 60;
    for (timeframe, interval, whole) in [
        (
            Timeframe::ThirtyMinute,
            Interval::HalfHour,
            TIER_OPEN + 3_600,
        ),
        (
            Timeframe::FiveMinute,
            Interval::FiveMinute,
            TIER_OPEN + 40 * 60,
        ),
    ] {
        let (_tmp, store) = store();
        let asked = Mutex::new(Vec::new());
        let answer = serve(
            &tier_ask(timeframe, EquitySession::Regular),
            taji_databento::provider(),
            &store,
            &Paid::default(),
            AFTER_CLOSE,
            (None, None),
            false,
            &|tf, _, to| {
                Err(TradingError::RateLimitedPart {
                    retry_after_ms: 1_000,
                    bars: tier_vendor(&asked, tf, landed, to),
                    from: landed,
                })
            },
        )
        .expect("the landed part");
        assert_eq!(
            answer.rows.first().map(|bar| bar.time),
            Some(whole),
            "{timeframe}"
        );
        let held = tier_of(&store, taji_databento::provider(), interval).expect("the tier");
        assert_eq!(
            held.held().first().map(|span| span.0),
            Some(whole),
            "{timeframe}"
        );
        let rows = store
            .read(&held, timeframe, i64::MIN, i64::MAX)
            .expect("its rows");
        let minutes = timeframe.seconds() / 60;
        assert!(
            rows.iter()
                .all(|bar| bar.volume == d(100.0 * minutes as f64)),
            "{timeframe}: {rows:?}"
        );
    }
}

/// A 5m read to now off Alpaca at 11:03:20 ET: its ceiling, 10:47:20, floors
/// to 10:45, and no piece, stored row or answered bar reaches it.
#[test]
fn no_coarse_row_at_or_past_the_floored_ceiling() {
    let now = TIER_OPEN + 93 * 60 + 20;
    let floored = TIER_OPEN + 75 * 60;
    let (_tmp, store) = store();
    let asked = Mutex::new(Vec::new());
    let ask = HistoryAsk {
        from: TIER_OPEN,
        to: now,
        ..tier_ask(Timeframe::FiveMinute, EquitySession::Regular)
    };
    let answer = serve(
        &ask,
        taji_alpaca::provider(),
        &store,
        &Paid::default(),
        now,
        (None, None),
        false,
        // A vendor whose `end` is inclusive, so the log holds `to + 1`.
        &|tf, from, to| Ok(tier_vendor(&asked, tf, from, to + 1)),
    )
    .expect("the bars");
    assert_eq!(answer.rows.last().map(|bar| bar.time), Some(floored - 300));
    let asked = asked.lock().expect("the asked log");
    assert!(asked.iter().all(|a| a.2 - 1 <= floored), "{asked:?}");
    let held = tier_of(&store, taji_alpaca::provider(), Interval::FiveMinute).expect("the tier");
    assert_eq!(held.held().last().map(|span| span.1), Some(floored));
    let rows = (store.read(&held, Timeframe::FiveMinute, i64::MIN, i64::MAX)).expect("its rows");
    assert!(rows.iter().all(|bar| bar.time < floored), "{rows:?}");
}

/// The 30m tier, extended hours and all, folds to the index's hours: a
/// regular read's from 09:30, an extended one's from 04:00, read at 20:30.
#[test]
fn regular_hours_count_from_0930_extended_from_the_clock() {
    let late = TIER_OPEN + 11 * 3_600;
    let et = |h: i64, m: i64| TIER_OPEN + (h - 9) * 3_600 + (m - 30) * 60;
    let regular: Vec<i64> = (0..7).map(|h| et(9 + h, 30)).collect();
    let extended: Vec<i64> = (4..20).map(|h| et(h, 0)).collect();
    for (timeframe, session, starts) in [
        (Timeframe::OneHour, EquitySession::Regular, regular),
        (
            Timeframe::FourHour,
            EquitySession::Regular,
            vec![et(9, 30), et(13, 30)],
        ),
        (Timeframe::OneHour, EquitySession::Extended, extended),
        (
            Timeframe::FourHour,
            EquitySession::Extended,
            vec![et(4, 0), et(8, 0), et(12, 0), et(16, 0)],
        ),
    ] {
        let (_tmp, store) = store();
        let asked = Mutex::new(Vec::new());
        let answer = serve(
            &tier_ask(timeframe, session),
            taji_alpaca::provider(),
            &store,
            &Paid::default(),
            late,
            (None, None),
            false,
            &|tf, from, to| Ok(tier_vendor(&asked, tf, from, to)),
        )
        .expect("the bars");
        let got: Vec<i64> = answer.rows.iter().map(|bar| bar.time).collect();
        assert_eq!(got, starts, "{timeframe} {session:?}");
    }
}

/// A CME bitcoin future's 1h read, its session opening at 17:02 ET, asks and
/// stores minutes: no 5m or 30m tier.
#[test]
fn a_cme_crypto_hour_read_is_stored_at_one_minute() {
    let (_tmp, store) = store();
    let asked = Mutex::new(Vec::new());
    let ask = HistoryAsk {
        item: it("future:BTCZ26"),
        ..tier_ask(Timeframe::OneHour, EquitySession::Regular)
    };
    serve(
        &ask,
        taji_tradestation::provider(),
        &store,
        &Paid::default(),
        AFTER_CLOSE,
        (None, None),
        false,
        &|tf, from, to| Ok(tier_vendor(&asked, tf, from, to)),
    )
    .expect("the hours");
    let asked = asked.lock().expect("the asked log");
    assert!(
        !asked.is_empty() && asked.iter().all(|a| a.0 == Timeframe::OneMinute),
        "{asked:?}"
    );
    let held: Vec<Interval> = (Interval::ALL.into_iter())
        .filter(|&i| {
            let found = store.find(
                "BTCZ26",
                i,
                ask.adjustment,
                Some(taji_tradestation::provider()),
                EquitySession::Regular,
            );
            found.is_some()
        })
        .collect();
    assert_eq!(held, [Interval::OneMinute]);
}

/// Every tiered chart session's open, 2024 to 2026: US equities' regular,
/// extended and 24h days and each Globex calendar's hours but CME crypto's,
/// which reads 1m ([`Interval::of`]). A bucket counted from an open off the
/// half hour would not tile the 5m and 30m tiers; a close off it (CME's 13:15,
/// grains' 14:20) only ends a short last bucket, the vendor's and the fold's
/// alike.
#[test]
fn every_tiered_session_open_is_half_hour_aligned() {
    use SessionCalendar as C;
    let mut off = std::collections::BTreeSet::new();
    let mut check = |name: &str, span: Option<(jiff::Timestamp, jiff::Timestamp)>| {
        let Some((open, _)) = span else { return };
        if open.as_second() % 1_800 != 0 {
            let wall = open.in_tz("America/New_York").expect("a zone").time();
            off.insert(format!("{name} open {wall} ET"));
        }
    };
    let days = jiff::civil::date(2024, 1, 1)
        .series(jiff::ToSpan::day(1))
        .take_while(|d| *d <= jiff::civil::date(2026, 12, 31));
    for day in days {
        let regular = C::UsEquities.session(day).map(|s| (s.open, s.close));
        check("UsEquities regular", regular);
        check(
            "UsEquities extended",
            calendar::extended(C::UsEquities, day),
        );
        check("UsEquities 24h", calendar::h24(day));
        for cal in [C::CmeEquityIndexFutures, C::CmeGlobex, C::CmeGrains] {
            check(&format!("{cal:?}"), calendar::hours(cal, day));
        }
    }
    assert!(off.is_empty(), "off the half hour: {off:#?}");
}

/// `bars` off a metered vendor: one pull, `ok`, its rows and the ask's price
/// on it, the series' fetch and the whole spend.
#[test]
fn a_bars_read_is_one_pull_at_its_price() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_databento::provider(), Arc::new(FakeHistory::new()));
    let ask = HistoryAsk {
        item: it("future:ESZ26"),
        timeframe: Timeframe::OneMinute,
        from: MINUTE,
        to: MINUTE + 3_600,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    };
    let policy = Policy {
        buy: true,
        ..pinned(Some(taji_databento::provider()))
    };
    let paid = Paid {
        cost_usd: Decimal::new(25, 2),
        ..Paid::default()
    };
    sole_part(
        HistoryPlane::fetch(&*hub, &bars_get(std::slice::from_ref(&ask)), &policy, &paid).block(),
    )
    .expect("the buy");
    let rows = store.pull_rows().expect("the log");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let pull = &rows[0];
    assert_eq!(
        (
            pull.status.as_str(),
            pull.provider.as_str(),
            pull.product.as_str()
        ),
        ("ok", "databento", "bars")
    );
    assert_eq!(pull.rows, Some(1));
    assert_eq!(pull.cost_usd, Decimal::new(25, 2));
    assert_eq!(
        pull.dataset,
        store::layout::dataset_id("bars:databento:ESZ26:1m:raw")
    );
    assert_eq!(pull.ask["symbol"], "ESZ26");
    assert_eq!(
        pull.request,
        serde_json::json!([{"op": "get_bars_session"}])
    );
    assert_eq!(store.spend(), Decimal::new(25, 2));
    store.settled().expect("landed");
    let held = store::find_id(&store.root, "bars:databento:ESZ26:1m:raw").expect("the series");
    assert_eq!(held.fetches().len(), 1);
    assert_eq!(held.cost_usd, Decimal::new(25, 2));
}

/// `plugin`'s buy inside a call on desk `D1`, under a $10 budget.
fn buyer(plugin: &str) -> store::Buyer {
    store::Buyer {
        plugin: plugin.into(),
        ceiling: Decimal::TEN,
        desk: "D1".into(),
    }
}

/// A plugin's bars buy: its pull names the plugin and the call's desk in
/// columns of their own, its ask the vendor's words alone, and its cost
/// counts in the plugin's spend.
#[test]
fn a_buys_pull_names_its_plugin_and_desk() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    hub.seat(taji_databento::provider(), Arc::new(FakeHistory::new()));
    let ask = HistoryAsk {
        item: it("future:ESZ26"),
        timeframe: Timeframe::OneMinute,
        from: MINUTE,
        to: MINUTE + 3_600,
        adjustment: Adjustment::Raw,
        session: EquitySession::Regular,
        limit: None,
    };
    let policy = Policy {
        buy: true,
        ..pinned(Some(taji_databento::provider()))
    };
    let paid = Paid {
        cost_usd: Decimal::new(25, 2),
        buyer: Some(buyer("gex")),
        ..Paid::default()
    };
    sole_part(
        HistoryPlane::fetch(&*hub, &bars_get(std::slice::from_ref(&ask)), &policy, &paid).block(),
    )
    .expect("the buy");
    let rows = store.pull_rows().expect("the log");
    let [pull] = rows.as_slice() else {
        panic!("one pull: {rows:?}")
    };
    assert_eq!(
        (pull.plugin.as_deref(), pull.desk.as_deref()),
        (Some("gex"), Some("D1"))
    );
    assert!(
        pull.ask.get("plugin").is_none() && pull.ask.get("desk").is_none(),
        "{}",
        pull.ask
    );
    assert_eq!(store.spend_of("gex"), Decimal::new(25, 2));
    assert_eq!(store.spend_of("another"), Decimal::ZERO);
}

/// A metered source of its own product at $0.50 a read, which notes the
/// device's spend and holds while its read runs.
struct Priced(
    &'static plugin::Facts,
    Store,
    Arc<std::sync::Mutex<Vec<Decimal>>>,
);

/// [`Priced`]'s facts and product, one for the process.
fn priced() -> (DataProduct, &'static plugin::Facts) {
    use arrow::datatypes::{DataType, Field, Schema};
    static PRICED: std::sync::OnceLock<(DataProduct, &'static plugin::Facts)> =
        std::sync::OnceLock::new();
    *PRICED.get_or_init(|| {
        let product = DataProduct::register(
            "toy-priced.levels",
            "A toy metered ladder",
            &[],
            Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("price", taji_brokerage::read::DEC, false),
                Field::new("knowable_utc", DataType::Int64, false),
            ])),
        )
        .expect("registered");
        let reads = [(InstrumentClass::Index, product, products::Span::History)];
        let facts = Box::leak(Box::new(plugin::Facts {
            id: "toy-priced",
            reads: Box::leak(Box::new(reads)),
            permits: 2,
            metered: true,
            ..plugin::Facts::NONE
        }));
        (product, &*facts)
    })
}

#[async_trait::async_trait]
impl plugin::Source for Priced {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn cost(&self, _: &plugin::Cx, _: &Unit) -> Result<Decimal, VendorError> {
        Ok(Decimal::new(50, 2))
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        let (held, _) = self
            .1
            .reserve(Decimal::ZERO, Decimal::MAX, true, None)
            .expect("a quote");
        self.2.lock().expect("the notes").push(held);
        Ok(json!({ "rows": [
            { "ts_utc": 1_704_153_600_i64, "price": "20.50", "knowable_utc": 1_704_153_600_i64 },
        ]}))
    }
}

/// A plugin's product buy hands its reservation to its pull: while the vendor
/// is read the spend counts the buy once, the pull names the plugin and the
/// call's desk, and what is left goes back when the buy ends.
#[test]
fn a_product_buys_pull_takes_its_reservation() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (product, facts) = priced();
    let store = Store::temp();
    let notes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let hub = Hub::sourced(
        Vec::new(),
        vec![Arc::new(Priced(facts, store.clone(), notes.clone()))],
        runtime.handle().clone(),
        store.clone(),
    );
    let toy = ProviderId::from_wire("toy-priced").expect("toy-priced");
    hub.reseat(toy);
    let price = Decimal::new(50, 2);
    let (_, held) = super::budget::gate(
        &store,
        Decimal::TEN,
        price,
        false,
        Some(toy),
        Some(("gex", Decimal::TEN)),
    )
    .expect("within both");
    let paid = Paid {
        cost_usd: price,
        reserved: held,
        buyer: Some(buyer("gex")),
        ..Paid::default()
    };
    let g = Get {
        from: Some(1_704_067_200),
        provider: Some(toy),
        ..Get::new(
            product,
            vec!["index:$TOY".parse().expect("an index")],
            1_706_745_600,
        )
    };
    let policy = Policy {
        provider: Some(toy),
        buy: true,
        ..Policy::default()
    };
    sole_part(HistoryPlane::fetch(&*hub, &g, &policy, &paid).block()).expect("the buy");
    assert_eq!(*notes.lock().expect("the notes"), [price], "counted once");
    let rows = store.pull_rows().expect("the log");
    let [pull] = rows.as_slice() else {
        panic!("one pull: {rows:?}")
    };
    assert_eq!(
        (pull.cost_usd, pull.plugin.as_deref(), pull.desk.as_deref()),
        (price, Some("gex"), Some("D1"))
    );
    drop(paid);
    let (spent, _) = (store.reserve(Decimal::ZERO, Decimal::MAX, true, None)).expect("a quote");
    assert_eq!((spent, store.spend_of("gex")), (price, price));
}

/// A plugin's `trades` buy that sides its prints by the span's quotes: the
/// quotes read it makes, never a buy of its own, is a pull naming the plugin
/// and the call's desk as the trades' pull is.
#[test]
fn a_trades_buys_quotes_pull_names_its_plugin_and_desk() {
    const OPEN: i64 = 1_704_205_800;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (hub, _) = massive_hub_on(&rt, dir.path(), massive_quoted);
    let g = Get {
        from: Some(OPEN),
        to: OPEN + 60,
        ..reference_get(
            DataProduct::Trades,
            InstrumentClass::Equity,
            &["AAPL"],
            &[("quotes", "1")],
            None,
        )
    };
    let policy = Policy {
        buy: true,
        ..Policy::default()
    };
    let paid = Paid {
        buyer: Some(buyer("gex")),
        ..Paid::default()
    };
    (hub.fetch_at(&g, &policy, &paid, OPEN + 7 * DAY).block()).expect("the buy");
    let rows = hub.store.pull_rows().expect("the log");
    let named: Vec<_> = (rows.iter())
        .map(|row| {
            let (plugin, desk) = (row.plugin.as_deref(), row.desk.as_deref());
            (row.product.as_str(), plugin, desk)
        })
        .collect();
    assert!(
        named.contains(&("quotes", Some("gex"), Some("D1"))),
        "{named:?}"
    );
    assert!(
        (named.iter()).all(|(_, plugin, desk)| (*plugin, *desk) == (Some("gex"), Some("D1"))),
        "{named:?}"
    );
}

/// A source's 13F sets on a plugin's buy (its door's `Cx` buying): each set's
/// pull names the plugin and the call's desk; on any other read, none.
#[test]
fn a_buys_13f_set_pulls_name_its_plugin_and_desk() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let edgar = taji_edgar::provider();
    for (name, buyer) in [("2024q1", Some(buyer("gex"))), ("2024q2", None)] {
        let sets = (hub.cx(edgar).buying(buyer).sets()).expect("the sets");
        sets.pull(name).expect("begun").ended(Ok(1));
    }
    let rows = store.pull_rows().expect("the log");
    let named: Vec<_> = (rows.iter())
        .map(|row| {
            (
                row.ask["name"].as_str(),
                row.plugin.as_deref(),
                row.desk.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            (Some("2024q1"), Some("gex"), Some("D1")),
            (Some("2024q2"), None, None)
        ]
    );
}

/// A vendor batch is one pull per name, each `ok` at the name's price, and
/// the serve that answers off it writes none of its own.
#[test]
fn a_batched_bars_buy_is_one_pull_per_name() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let client: Arc<dyn HistoricalData> = Arc::new(BatchHistory::new(2));
    let paid = Paid {
        cost_usd: Decimal::ONE,
        ..Paid::default()
    };
    let asks: Vec<HistoryAsk> = ["AAPL", "MSFT"]
        .into_iter()
        .map(|symbol| HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
            ..daily_ask(D0, D0 + DAY)
        })
        .collect();
    let served = hub
        .many_on(&asks, taji_alpaca::provider(), &client, &paid, false)
        .block();
    assert!(served.iter().all(Result::is_ok), "{served:?}");
    let rows = store.pull_rows().expect("the log");
    assert_eq!(rows.len(), 2, "{rows:?}");
    for pull in &rows {
        assert_eq!(pull.status, "ok", "{pull:?}");
        assert_eq!(pull.cost_usd, Decimal::ONE, "{pull:?}");
        assert_eq!(pull.request, serde_json::json!([{"op": "get_bars_many"}]));
    }
    assert_ne!(rows[0].dataset, rows[1].dataset);
    assert_eq!(store.spend(), Decimal::TWO);
}

/// What was paid goes on a serve's first pull alone; an empty answer and a
/// refusal are pulls at their cost, and a rate limit is `limited`, the words
/// in the request's last entry.
#[test]
fn a_pull_says_how_the_vendor_answered() {
    let (_tmp, store) = store();
    let paid = Paid {
        cost_usd: Decimal::ONE,
        ..Paid::default()
    };
    let read = |ask: &HistoryAsk, answer: Result<Vec<OHLCV>, TradingError>| {
        let answer = std::sync::Mutex::new(Some(answer));
        serve(
            ask,
            taji_databento::provider(),
            &store,
            &paid,
            AFTER_CLOSE,
            (None, None),
            false,
            &|_, _, _| answer.lock().expect("the answer").take().expect("one call"),
        )
    };
    let ask = |symbol: &str| HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
        ..daily_ask(D0, D0 + 10 * DAY)
    };
    let _ = read(&ask("AAPL"), Ok(Vec::new()));
    let _ = read(
        &ask("MSFT"),
        Err(TradingError::Vendor("apikey=SEKRET said no".into())),
    );
    let _ = read(
        &ask("NVDA"),
        Err(TradingError::RateLimited {
            retry_after_ms: 1_000,
        }),
    );
    let rows = store.pull_rows().expect("the log");
    let statuses: Vec<&str> = rows.iter().map(|pull| pull.status.as_str()).collect();
    assert_eq!(statuses, ["empty", "refused", "limited"], "{rows:?}");
    assert_eq!(
        store.spend(),
        Decimal::from(3),
        "each is a call at its price"
    );
    assert_eq!(rows[1].rows, Some(0));
    let words = rows[1].request[0]["error"].as_str().expect("the words");
    assert!(
        words.contains("said no") && !words.contains("SEKRET"),
        "{words}"
    );
    assert_eq!(rows[0].ask["from"], D0);
    assert_eq!(rows[0].ask["to"], D0 + 10 * DAY);
}

/// A vendor's `listed` probe is its own free pull, no fetch of the series.
#[test]
fn a_listed_probe_is_a_free_pull_and_no_fetch() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = store();
    let hub = stored_hub(&runtime, &store);
    let client: Arc<dyn HistoricalData> = Arc::new(Lists);
    let asks = [HistoryAsk {
        item: Subject::of_row(InstrumentClass::Equity, "ZZQXJ").unwrap(),
        ..daily_ask(D0, D0 + 10 * DAY)
    }];
    let paid = Paid {
        cost_usd: Decimal::ONE,
        ..Paid::default()
    };
    let served = hub
        .many_on(&asks, taji_alpaca::provider(), &client, &paid, false)
        .block();
    assert!(
        matches!(served[0], Err(TradingError::NotListed { .. })),
        "{served:?}"
    );
    let rows = store.pull_rows().expect("the log");
    let products: Vec<&str> = rows.iter().map(|pull| pull.product.as_str()).collect();
    assert_eq!(products, ["bars", "listed"], "{rows:?}");
    assert_eq!(rows[1].cost_usd, Decimal::ZERO);
    assert_eq!(rows[1].request[0]["op"], "listed");
    assert_eq!(store.spend(), Decimal::ONE, "the buy that never stored");
}

/// A range product's read and a now product's are each one pull through their
/// source: `ok`, the rows the vendor returned, a free vendor's cost 0, under
/// the dataset the store keeps them by.
#[test]
fn a_range_and_a_now_read_are_one_pull_each() {
    const JAN_2: i64 = 1_704_153_600;
    let dir = tempfile::tempdir().expect("a state dir");
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = massive_hub(&rt, dir.path());
    let get = |g: Get| {
        let rows = got_rows(hub.got(&g, &Policy::default()).block().expect("rows"));
        hub.store.settled().expect("landed");
        rows
    };
    let of = |product: &str| -> Vec<store::PullRow> {
        let rows = hub.store.pull_rows().expect("the log");
        rows.into_iter().filter(|p| p.product == product).collect()
    };

    let day = (JAN_2, JAN_2 + 86_400);
    let stories = get(reference_span(DataProduct::News, &["AAPL"], day, None, &[]));
    let news = of("news");
    assert_eq!(news.len(), 1, "{news:?}");
    assert_eq!(
        (news[0].status.as_str(), news[0].provider.as_str()),
        ("ok", "massive")
    );
    assert_eq!(
        news[0].rows,
        Some(i64::try_from(stories.num_rows()).expect("a count"))
    );
    assert_eq!(news[0].cost_usd, Decimal::ZERO);
    assert_eq!(
        news[0].dataset,
        store::layout::dataset_id("news:massive:equity:AAPL:regular")
    );
    assert_eq!(
        (news[0].ask["from"].as_i64(), news[0].ask["to"].as_i64()),
        (Some(day.0), Some(day.1))
    );
    let calls = news[0].request.as_array().expect("its calls");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0]["url"]
            .as_str()
            .is_some_and(|url| url.ends_with("/v2/reference/news"))
    );

    get(reference_span(DataProduct::News, &["AAPL"], day, None, &[]));
    assert_eq!(of("news").len(), 1, "a held span reaches no vendor");

    let movers = get(reference_get(
        DataProduct::Screener,
        InstrumentClass::Equity,
        &[],
        &[("scan", "gainers")],
        None,
    ));
    let screener = of("screener");
    assert_eq!(screener.len(), 1, "{screener:?}");
    assert_eq!(screener[0].status, "ok");
    assert_eq!(
        screener[0].rows,
        Some(i64::try_from(movers.num_rows()).expect("a count"))
    );
    assert_eq!(screener[0].cost_usd, Decimal::ZERO);
    assert_eq!(hub.store.spend(), Decimal::ZERO);
}

/// An Alpaca bars read over a local vendor, its pull's raw answer, and the replay
/// of that answer with no vendor at all.
mod raw {
    use std::sync::atomic::{AtomicI64, Ordering};

    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;

    const KEY: &str = "PKRAWTESTKEY";
    const SECRET: &str = "RAWTESTSECRET";
    /// 2024-01-02, a Tuesday, at UTC midnight.
    const JAN_2: i64 = 1_704_153_600;
    const DAY: i64 = 86_400;

    /// Answers any bars ask: a daily bar per UTC day stamped at ET midnight, else
    /// a bar per minute, at `price`, in two pages.
    struct Tape {
        price: Arc<AtomicI64>,
    }

    impl Respond for Tape {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
            let at = |name: &str| -> i64 {
                query[name]
                    .parse::<jiff::Timestamp>()
                    .expect("a time")
                    .as_second()
            };
            let (start, end) = (at("start"), at("end"));
            let daily = query["timeframe"] == "1Day";
            let step = if daily { DAY } else { 60 };
            let times: Vec<i64> = (start..end)
                .step_by(usize::try_from(step).unwrap())
                .collect();
            let later = query.contains_key("page_token");
            let half = times.len().div_ceil(2);
            let page = if later {
                &times[half..]
            } else {
                &times[..half]
            };
            let price = self.price.load(Ordering::Relaxed);
            let bars: Vec<String> = page
                .iter()
                .map(|t| {
                    let stamp = if daily { t + 5 * 3_600 } else { *t };
                    let stamp = jiff::Timestamp::from_second(stamp).expect("a time");
                    format!(
                        r#"{{"t":"{stamp}","o":{price}.50,"h":{price}.75,"l":{price}.25,"c":{price}.50,"v":100,"n":5,"vw":{price}.5}}"#
                    )
                })
                .collect();
            let names: Vec<String> = query["symbols"]
                .split(',')
                .map(|symbol| format!(r#""{symbol}":[{}]"#, bars.join(",")))
                .collect();
            let token = if later { "null" } else { r#""more""# };
            ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"bars":{{{}}},"next_page_token":{token}}}"#,
                names.join(",")
            ))
        }
    }

    /// A client of a vendor at `base`, on `rt`.
    fn client(rt: &tokio::runtime::Runtime, base: &str) -> Arc<dyn HistoricalData> {
        let _inside = rt.enter();
        Arc::new(
            taji_alpaca::AlpacaClient::new(
                super::alpaca_login(KEY, SECRET),
                taji_alpaca::PAPER_TRADING_URL,
                Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
            )
            .with_data_url(base),
        )
    }

    /// The tape on a local vendor, `price` its figures from then on.
    fn vendor(rt: &tokio::runtime::Runtime) -> (MockServer, Arc<AtomicI64>) {
        let price = Arc::new(AtomicI64::new(10));
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(header("APCA-API-KEY-ID", KEY))
                .respond_with(Tape {
                    price: price.clone(),
                })
                .mount(&server)
                .await;
            server
        });
        (server, price)
    }

    fn ask(
        symbol: &str,
        timeframe: Timeframe,
        session: EquitySession,
        span: (i64, i64),
    ) -> HistoryAsk {
        let class = if symbol.contains('/') {
            InstrumentClass::Crypto
        } else {
            InstrumentClass::Equity
        };
        HistoryAsk {
            item: Subject::of_row(class, symbol).unwrap(),
            timeframe,
            from: span.0,
            to: span.1,
            adjustment: Adjustment::SplitSpinoff,
            session,
            limit: None,
        }
    }

    fn week(symbol: &str) -> HistoryAsk {
        ask(
            symbol,
            Timeframe::Daily,
            EquitySession::Regular,
            (JAN_2, JAN_2 + 5 * DAY),
        )
    }

    /// What the store answers for `a`, read off nothing but the store.
    fn read_of(store: &Store, a: &HistoryAsk) -> String {
        read_from(store, a, taji_alpaca::provider())
    }

    fn read_from(store: &Store, a: &HistoryAsk, provider: ProviderId) -> String {
        let interval = Interval::of_item(a.timeframe, &a.item);
        let held = store
            .find(
                &a.item.key().to_uppercase(),
                interval,
                a.adjustment,
                Some(provider),
                a.session,
            )
            .expect("held");
        let rows = store.read(&held, a.timeframe, a.from, a.to).expect("rows");
        format!("{:?} {:?} {:?}", held.held(), held.sessions(), rows)
    }

    /// A batch stores each name its own slice, a lone read the vendor's bytes, and
    /// neither the key.
    #[test]
    fn an_alpaca_pull_keeps_its_raw_answer() {
        const FIRST: &str = r#"[{"t":"2024-01-02T05:00:00Z", "o":10.50,"h":11,"l":9,"c":10,"v":100,"n":5,"vw":10}]"#;
        const SECOND: &str =
            r#"[{"t":"2024-01-03T05:00:00Z","o":12,"h":13,"l":11,"c":12,"v":100,"n":5,"vw":12}]"#;
        let page =
            format!(r#"{{"bars":{{"AAPL":{FIRST},"MSFT":{SECOND}}},"next_page_token":"p2"}}"#);
        let last = format!(r#"{{"bars":{{"AAPL":{SECOND}}},"next_page_token":null}}"#);
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/v2/stocks/bars"))
                .and(query_param("page_token", "p2"))
                .and(header("APCA-API-KEY-ID", KEY))
                .respond_with(ResponseTemplate::new(200).set_body_string(last.clone()))
                .with_priority(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/v2/stocks/bars"))
                .and(header("APCA-API-KEY-ID", KEY))
                .respond_with(ResponseTemplate::new(200).set_body_string(page.clone()))
                .mount(&server)
                .await;
            server
        });
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = [week("AAPL"), week("MSFT")];
        let served = hub
            .many_on(
                &asks,
                taji_alpaca::provider(),
                &client,
                &Paid::default(),
                false,
            )
            .block();
        assert!(served.iter().all(Result::is_ok), "{served:?}");
        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows.len(), 2, "{rows:?}");
        let text = |row: &store::PullRow| {
            String::from_utf8(row.body.clone().expect("a body")).expect("text")
        };
        assert_eq!(
            text(&rows[0]),
            format!(r#"{{"bars":{{"AAPL":{FIRST}}}}}{{"bars":{{"AAPL":{SECOND}}}}}"#)
        );
        assert_eq!(text(&rows[1]), format!(r#"{{"bars":{{"MSFT":{SECOND}}}}}"#));
        for row in &rows {
            assert_eq!(row.status, "ok");
            assert_eq!(row.format.as_deref(), Some(taji_alpaca::BARS_FORMAT));
            assert_eq!(row.body_len, Some(i64::try_from(text(row).len()).unwrap()));
            assert_eq!(row.request[0]["method"], "GET");
            assert_eq!(row.request[0]["params"]["symbols"], "AAPL,MSFT");
            assert_eq!(row.request[0]["params"]["feed"], "sip");
            assert_eq!(row.request[1]["params"]["page_token"], "p2");
            let request = row.request.to_string();
            assert!(
                !request.contains(KEY) && !request.contains(SECRET),
                "{request}"
            );
            assert!(!request.to_uppercase().contains("APCA"), "{request}");
        }
        assert_eq!(rows[0].rows, Some(2));

        let lone = [ask(
            "AAPL",
            Timeframe::OneMinute,
            EquitySession::Extended,
            (JAN_2 + 13 * 3_600, JAN_2 + 13 * 3_600 + 120),
        )];
        let answered = hub
            .many_on(
                &lone,
                taji_alpaca::provider(),
                &client,
                &Paid::default(),
                false,
            )
            .block();
        assert!(answered[0].is_ok(), "{answered:?}");
        let rows = store.pull_rows().expect("the log");
        let lone = rows.last().expect("its pull");
        assert_eq!(text(lone), format!("{page}{last}"), "the vendor's bytes");
        assert_eq!(
            lone.body_len,
            Some(i64::try_from(page.len() + last.len()).unwrap())
        );
    }

    /// A pair is on no batch wire: its batched pull answers no coverage and costs
    /// what it was priced, its own read the bars.
    #[test]
    fn a_name_off_the_batch_wire_holds_nothing_on_that_pull() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (server, _price) = vendor(&rt);
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = [ask(
            "BTC/USD",
            Timeframe::OneMinute,
            EquitySession::Regular,
            (JAN_2, JAN_2 + 240),
        )];
        let paid = Paid {
            cost_usd: Decimal::ONE,
            ..Paid::default()
        };
        let served = hub
            .many_on(&asks, taji_alpaca::provider(), &client, &paid, false)
            .block();
        assert_eq!(served[0].as_ref().expect("answered").rows.len(), 4);
        let rows = store.pull_rows().expect("the log");
        let statuses: Vec<&str> = rows.iter().map(|row| row.status.as_str()).collect();
        assert_eq!(statuses, ["refused", "ok"], "{rows:?}");
        assert_eq!(store.spend(), Decimal::ONE);
    }

    /// The first life of [`a_dump_stays_dumped_through_a_replay_from_raw`]: AAPL's
    /// week, dumped, then a later week of it; MSFT's week beside it.
    #[test]
    #[ignore = "a dump test's first life"]
    fn dump_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (server, _price) = vendor(&rt);
        let store = Store::new(root.into());
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let read = |asks: &[HistoryAsk]| {
            let served = hub
                .many_on(
                    asks,
                    taji_alpaca::provider(),
                    &client,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served.iter().all(Result::is_ok), "{served:?}");
            store.settled().expect("landed");
        };
        read(&[week("AAPL"), week("MSFT")]);
        store
            .dump(store::layout::dataset_id(&daily_id("AAPL")))
            .expect("dumped");
        read(&[later_week()]);
    }

    fn daily_id(symbol: &str) -> String {
        store::layout::bars_id(
            taji_alpaca::provider(),
            symbol,
            Interval::Daily,
            Adjustment::SplitSpinoff,
        )
    }

    fn later_week() -> HistoryAsk {
        ask(
            "AAPL",
            Timeframe::Daily,
            EquitySession::Regular,
            (JAN_2 + 20 * DAY, JAN_2 + 25 * DAY),
        )
    }

    /// A rebuild replays no raw answer a dump covers: AAPL holds the week asked
    /// after its dump alone, MSFT what it held, and the dumped pull's body stays.
    #[test]
    fn a_dump_stays_dumped_through_a_replay_from_raw() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "hub::tests::raw::dump_child", "--ignored"])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        for file in ["catalog.db", "taji.duckdb"] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        let store = Store::new(root);
        let later = later_week();
        let aapl = store::find_id(&store.root, &daily_id("AAPL")).expect("held");
        assert_eq!(aapl.held(), [(later.from, later.to)]);
        let rows = store.read_all(&aapl, 0, later.to).expect("every row");
        assert_eq!(rows.len(), 5, "the dumped week's rows did not come back");
        assert!(rows.iter().all(|bar| bar.time >= later.from), "{rows:?}");
        let msft = store::find_id(&store.root, &daily_id("MSFT")).expect("held");
        assert_eq!(store.read_all(&msft, 0, later.to).expect("rows").len(), 5);
        let log = store.pull_rows().expect("the log");
        assert_eq!(log.len(), 3, "{log:?}");
        assert!(log.iter().all(|pull| pull.body.is_some()), "pulls stay");
    }

    /// Every read the rebuild is held to.
    fn asked_of_rebuild() -> Vec<HistoryAsk> {
        vec![
            week("AAPL"),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Regular,
                (JAN_2 + 14 * 3_600 + 1_800, JAN_2 + 15 * 3_600),
            ),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Extended,
                (JAN_2 + 14 * 3_600, JAN_2 + 16 * 3_600),
            ),
            ask(
                "BTC/USD",
                Timeframe::OneMinute,
                EquitySession::Regular,
                (JAN_2, JAN_2 + 600),
            ),
            week("NVDA"),
            // NVDA restated: the series is this window, nothing before it.
            ask(
                "NVDA",
                Timeframe::Daily,
                EquitySession::Regular,
                (JAN_2 + 5 * DAY, JAN_2 + 10 * DAY),
            ),
        ]
    }

    /// The first life of [`a_rebuild_answers_the_same_bars_from_the_log`]: what it
    /// read goes to `TAJI_STORE_CRASH_READ`.
    #[test]
    #[ignore = "a rebuild test's first life"]
    fn rebuild_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (server, price) = vendor(&rt);
        let store = Store::new(root.into());
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = asked_of_rebuild();
        for a in &asks {
            if a.item.key() == "NVDA" && a.from > JAN_2 {
                price.store(20, Ordering::Relaxed);
            }
            let served = hub
                .many_on(
                    std::slice::from_ref(a),
                    taji_alpaca::provider(),
                    &client,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served[0].is_ok(), "{a:?}: {served:?}");
            store.settled().expect("landed");
        }
        let read: Vec<String> = asks.iter().map(|a| read_of(&store, a)).collect();
        std::fs::write(
            std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
            read.join("\n"),
        )
        .expect("written");
    }

    #[test]
    fn a_rebuild_answers_the_same_bars_from_the_log() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let read = tmp.path().join("read");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "hub::tests::raw::rebuild_child", "--ignored"])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .env("TAJI_STORE_CRASH_READ", &read)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        for file in ["catalog.db", "taji.duckdb"] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        let store = Store::new(root);
        let asks = asked_of_rebuild();
        let again: Vec<String> = asks.iter().map(|a| read_of(&store, a)).collect();
        let before = std::fs::read_to_string(&read).expect("the first life's");
        assert_eq!(before, again.join("\n"));
        let nvda = read_of(&store, &asks[5]);
        let window = format!("[({}, {})]", asks[5].from, asks[5].to);
        assert!(nvda.starts_with(&window), "only the window is held: {nvda}");
        assert!(nvda.contains("20.5") && !nvda.contains("10.5"), "{nvda}");
    }

    /// Answers any `pricehistory` ask: a daily candle per UTC day stamped at
    /// Central midnight, else a candle per minute.
    struct Candles;

    impl Respond for Candles {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
            let at = |name: &str| query[name].parse::<i64>().expect("ms") / 1_000;
            let daily = query["frequencyType"] == "daily";
            let step = if daily { DAY } else { 60 };
            let candles: Vec<String> = (at("startDate")..at("endDate"))
                .step_by(usize::try_from(step).unwrap())
                .map(|t| {
                    let stamp = if daily { t + 6 * 3_600 } else { t };
                    format!(
                        r#"{{"open":10.5,"high":10.75,"low":10.25,"close":10.5,"volume":100,"datetime":{}}}"#,
                        stamp * 1_000
                    )
                })
                .collect();
            ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"symbol":"AAPL","empty":false,"candles":[{}]}}"#,
                candles.join(",")
            ))
        }
    }

    const SCHWAB_TOKEN: &str = "test-access";

    /// A client of a local Schwab at `base`, on `rt`.
    fn schwab(rt: &tokio::runtime::Runtime, server: &MockServer) -> Arc<dyn HistoricalData> {
        let _inside = rt.enter();
        Arc::new(taji_schwab::SchwabBars::new(schwab_on(server)))
    }

    fn schwab_vendor(rt: &tokio::runtime::Runtime) -> MockServer {
        rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/pricehistory"))
                .and(header("Authorization", format!("Bearer {SCHWAB_TOKEN}")))
                .respond_with(Candles)
                .mount(&server)
                .await;
            server
        })
    }

    /// A Schwab pull keeps the vendor's bytes and the call's words, and no token.
    #[test]
    fn a_schwab_pull_keeps_its_raw_answer() {
        const BODY: &str = r#"{ "symbol":"AAPL", "empty":false, "candles":[{"open":10.5,"high":11,"low":9,"close":10,"volume":100,"datetime":1704175200000}] }"#;
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/pricehistory"))
                .and(header("Authorization", format!("Bearer {SCHWAB_TOKEN}")))
                .respond_with(ResponseTemplate::new(200).set_body_string(BODY))
                .expect(1)
                .mount(&server)
                .await;
            server
        });
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let served = hub
            .many_on(
                &[week("AAPL")],
                taji_schwab::provider(),
                &schwab(&rt, &server),
                &Paid::default(),
                false,
            )
            .block();
        assert!(served.iter().all(Result::is_ok), "{served:?}");
        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!(row.status, "ok");
        assert_eq!(row.format.as_deref(), Some(taji_schwab::BARS_FORMAT));
        assert_eq!(row.body.as_deref(), Some(BODY.as_bytes()));
        assert_eq!(row.body_len, Some(i64::try_from(BODY.len()).unwrap()));
        assert_eq!(row.rows, Some(1));
        assert_eq!(
            row.request.as_array().map(Vec::len),
            Some(1),
            "{:?}",
            row.request
        );
        assert_eq!(row.request[0]["method"], "GET");
        assert!(
            row.request[0]["url"]
                .as_str()
                .is_some_and(|url| url.ends_with("/marketdata/v1/pricehistory"))
        );
        assert_eq!(row.request[0]["params"]["symbol"], "AAPL");
        assert_eq!(row.request[0]["params"]["frequencyType"], "daily");
        let request = row.request.to_string();
        for secret in [
            SCHWAB_TOKEN,
            "test-key",
            "test-secret",
            "Bearer",
            "Authorization",
        ] {
            assert!(!request.contains(secret), "{secret} in {request}");
        }
    }

    /// Every read the Schwab rebuild is held to.
    fn asked_of_schwab_rebuild() -> Vec<HistoryAsk> {
        vec![
            week("AAPL"),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Regular,
                (JAN_2 + 14 * 3_600 + 1_800, JAN_2 + 15 * 3_600),
            ),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Extended,
                (JAN_2 + 14 * 3_600, JAN_2 + 16 * 3_600),
            ),
        ]
    }

    /// The first life of [`a_schwab_rebuild_answers_the_same_bars_with_no_vendor`].
    #[test]
    #[ignore = "a rebuild test's first life"]
    fn schwab_rebuild_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = schwab_vendor(&rt);
        let store = Store::new(root.into());
        let hub = stored_hub(&rt, &store);
        let client = schwab(&rt, &server);
        let asks = asked_of_schwab_rebuild();
        for a in &asks {
            let served = hub
                .many_on(
                    std::slice::from_ref(a),
                    taji_schwab::provider(),
                    &client,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served[0].is_ok(), "{a:?}: {served:?}");
            store.settled().expect("landed");
        }
        let read: Vec<String> = asks
            .iter()
            .map(|a| read_from(&store, a, taji_schwab::provider()))
            .collect();
        std::fs::write(
            std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
            read.join("\n"),
        )
        .expect("written");
    }

    #[test]
    fn a_schwab_rebuild_answers_the_same_bars_with_no_vendor() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let read = tmp.path().join("read");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "hub::tests::raw::schwab_rebuild_child",
                "--ignored",
            ])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .env("TAJI_STORE_CRASH_READ", &read)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        for file in ["catalog.db", "taji.duckdb"] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        // The vendor died with the child, and nothing below holds a client.
        let store = Store::new(root);
        let asks = asked_of_schwab_rebuild();
        let again: Vec<String> = asks
            .iter()
            .map(|a| read_from(&store, a, taji_schwab::provider()))
            .collect();
        let before = std::fs::read_to_string(&read).expect("the first life's");
        assert_eq!(before, again.join("\n"));
        assert!(!before.contains("[]"), "something was held: {before}");
        let now = taji_types::clock::now().as_second();
        for a in &asks {
            let answer = serve(
                a,
                taji_schwab::provider(),
                &store,
                &Paid::default(),
                now,
                (None, None),
                false,
                &|_, _, _| panic!("a vendor call"),
            )
            .expect("held");
            assert_eq!(answer.source, "cache", "{a:?}");
            assert!(!answer.rows.is_empty(), "{a:?}");
        }
        assert_eq!(store.pull_rows().expect("the log").len(), 3);
    }

    /// TradeStation's `barcharts` as a local vendor: the bars of each ask, a bar a
    /// width, close-stamped, in two windows' bodies that share their seam bar. It
    /// holds no client, key or socket.
    struct StampedTape;

    impl StampedTape {
        fn body(times: impl Iterator<Item = i64>, width: i64) -> bytes::Bytes {
            let bars: Vec<String> = times
                .map(|t| {
                    let close = jiff::Timestamp::from_second(t + width).expect("a time");
                    format!(
                        r#"{{"High":"11.75","Low":"10.25","Open":"10.50","Close":"11.50","TimeStamp":"{close}","TotalVolume":"100","TotalTicks":5,"UpVolume":60,"DownVolume":40,"IsRealtime":false,"IsEndOfHistory":false,"BarStatus":"Closed"}}"#
                    )
                })
                .collect();
            bytes::Bytes::from(format!(r#"{{"Bars":[{}]}}"#, bars.join(",")))
        }
    }

    impl HistoricalData for StampedTape {
        fn get_bars(
            &self,
            _item: &Subject,
            _timeframe: Timeframe,
            _start: i64,
            _end: i64,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
        > {
            panic!("a bars pull is raw")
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
            let width = match timeframe {
                Timeframe::ThirtyMinute => 1_800,
                Timeframe::OneHour => 3_600,
                _ => 60,
            };
            let times: Vec<i64> = (start..end)
                .step_by(usize::try_from(width).unwrap())
                .collect();
            let half = times.len() / 2;
            let url = format!(
                "https://api.tradestation.com/v3/marketdata/barcharts/{}",
                item.key()
            );
            let entry = |first: i64| {
                serde_json::json!({
                    "method": "GET", "url": url,
                    "params": {"interval": (width / 60).to_string(), "unit": "Minute", "firstdate": first.to_string()},
                })
            };
            let request = vec![entry(start), entry(times[half])];
            Some(Box::pin(async move {
                Ok(taji_brokerage::traits::Raw {
                    format: taji_tradestation::hist::BARS_FORMAT,
                    request,
                    pages: vec![
                        Self::body(times[..=half].iter().copied(), width),
                        Self::body(times[half..].iter().copied(), width),
                    ],
                })
            }))
        }
    }

    /// 14:30Z, 09:30 ET, the regular session's open.
    const OPEN: i64 = JAN_2 + 14 * 3_600 + 1_800;

    /// Every read the TradeStation rebuild is held to.
    fn asked_of_tradestation() -> Vec<HistoryAsk> {
        vec![
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Regular,
                (OPEN, OPEN + 3_600),
            ),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Extended,
                (OPEN - 3_600, OPEN + 1_800),
            ),
            ask(
                "AAPL",
                Timeframe::OneHour,
                EquitySession::Regular,
                (OPEN, OPEN + 4 * 3_600),
            ),
        ]
    }

    /// What the store answers for `a` off TradeStation.
    fn read_of_tradestation(store: &Store, a: &HistoryAsk) -> String {
        let interval = Interval::of_item(a.timeframe, &a.item);
        let held = store
            .find(
                &a.item.key().to_uppercase(),
                interval,
                a.adjustment,
                Some(taji_tradestation::provider()),
                a.session,
            )
            .expect("held");
        let rows = store.read(&held, a.timeframe, a.from, a.to).expect("rows");
        format!("{:?} {:?} {:?}", held.held(), held.sessions(), rows)
    }

    /// A TradeStation pull stores the windows' bytes back to back, its requests
    /// beside them, and the rows it answers are those bytes parsed.
    #[test]
    fn a_tradestation_pull_keeps_its_raw_answer() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client: Arc<dyn HistoricalData> = Arc::new(StampedTape);
        let asks = asked_of_tradestation();
        let served = hub
            .many_on(
                &asks[..1],
                taji_tradestation::provider(),
                &client,
                &Paid::default(),
                false,
            )
            .block();
        let answered = served[0].as_ref().expect("answered");
        assert_eq!(answered.rows.len(), 60);
        let rows = store.pull_rows().expect("the log");
        let pull = rows
            .iter()
            .find(|row| row.format.is_some())
            .expect("a raw pull");
        let times: Vec<i64> = (OPEN..OPEN + 3_600).step_by(60).collect();
        let body = String::from_utf8(pull.body.clone().expect("a body")).expect("text");
        let want = [
            StampedTape::body(times[..=30].iter().copied(), 60),
            StampedTape::body(times[30..].iter().copied(), 60),
        ]
        .concat();
        assert_eq!(body.as_bytes(), want.as_slice(), "the vendor's bytes");
        assert_eq!(pull.status, "ok");
        assert_eq!(
            pull.format.as_deref(),
            Some(taji_tradestation::hist::BARS_FORMAT)
        );
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        assert_eq!(pull.rows, Some(60));
        assert_eq!(pull.request.as_array().map(Vec::len), Some(2));
        assert_eq!(pull.request[0]["method"], "GET");
        assert_eq!(pull.request[0]["params"]["unit"], "Minute");
        let request = pull.request.to_string().to_lowercase();
        assert!(
            !request.contains("bearer") && !request.contains("authorization"),
            "{request}"
        );
    }

    /// The first life of [`a_tradestation_rebuild_answers_the_same_bars_from_the_log`].
    #[test]
    #[ignore = "a rebuild test's first life"]
    fn tradestation_rebuild_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let store = Store::new(root.into());
        let hub = stored_hub(&rt, &store);
        let client: Arc<dyn HistoricalData> = Arc::new(StampedTape);
        let asks = asked_of_tradestation();
        for a in &asks {
            let served = hub
                .many_on(
                    std::slice::from_ref(a),
                    taji_tradestation::provider(),
                    &client,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served[0].is_ok(), "{a:?}: {served:?}");
            store.settled().expect("landed");
        }
        let read: Vec<String> = asks
            .iter()
            .map(|a| read_of_tradestation(&store, a))
            .collect();
        std::fs::write(
            std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
            read.join("\n"),
        )
        .expect("written");
    }

    /// With `catalog.db` and `taji.duckdb` gone, an open rebuilds every TradeStation
    /// series from `pulls.db` alone: the same bars, no client in this process.
    #[test]
    fn a_tradestation_rebuild_answers_the_same_bars_from_the_log() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let read = tmp.path().join("read");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "hub::tests::raw::tradestation_rebuild_child",
                "--ignored",
            ])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .env("TAJI_STORE_CRASH_READ", &read)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        for file in ["catalog.db", "taji.duckdb"] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        let store = Store::new(root);
        let again: Vec<String> = asked_of_tradestation()
            .iter()
            .map(|a| read_of_tradestation(&store, a))
            .collect();
        let before = std::fs::read_to_string(&read).expect("the first life's");
        assert_eq!(before, again.join("\n"));
        assert!(before.contains("10.5"), "rows were read: {before}");
    }
}

/// A Massive bars read over a local vendor, its pull's raw answer, and the
/// replay of that answer with no vendor at all.
mod raw_massive {
    use std::sync::atomic::{AtomicI64, Ordering};

    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;

    const KEY: &str = "MASSIVERAWTESTKEY";
    /// 2024-01-02, a Tuesday, at UTC midnight.
    const JAN_2: i64 = 1_704_153_600;
    const DAY: i64 = 86_400;

    /// Answers any aggregates ask: a daily bar per UTC day stamped at ET
    /// midnight, else a bar per minute with the vendor's inclusive end, at
    /// `price`, in two pages joined by a `next_url`.
    struct Tape {
        price: Arc<AtomicI64>,
    }

    impl Respond for Tape {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let segments: Vec<&str> = request.url.path().split('/').collect();
            let ticker = segments[4];
            let (multiplier, span) = (segments[6], segments[7]);
            let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
            let later = query.contains_key("cursor");
            let (from, to): (i64, i64) = if later {
                (query["from"].parse().unwrap(), query["to"].parse().unwrap())
            } else {
                (
                    segments[8].parse::<i64>().unwrap() / 1000,
                    segments[9].parse::<i64>().unwrap() / 1000,
                )
            };
            let times: Vec<i64> = if span == "day" {
                (from..to)
                    .step_by(DAY as usize)
                    .map(|t| t + 5 * 3_600)
                    .collect()
            } else {
                (from..=to).step_by(60).collect()
            };
            let half = times.len().div_ceil(2);
            let page = if later {
                &times[half..]
            } else {
                &times[..half]
            };
            let price = self.price.load(Ordering::Relaxed);
            let results: Vec<String> = page
                .iter()
                .map(|t| {
                    format!(
                        r#"{{"t":{},"o":{price}.5,"h":{price}.75,"l":{price}.25,"c":{price}.5,"v":100,"vw":{price}.5,"n":5}}"#,
                        t * 1000
                    )
                })
                .collect();
            let next = if later {
                String::new()
            } else {
                format!(
                    r#","next_url":"https://api.massive.com/v2/aggs/ticker/{ticker}/range/{multiplier}/{span}/cursor?cursor=p2&from={from}&to={to}&apiKey={KEY}""#
                )
            };
            ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"status":"OK","results":[{}]{next}}}"#,
                results.join(",")
            ))
        }
    }

    fn client(rt: &tokio::runtime::Runtime, base: &str) -> Arc<dyn HistoricalData> {
        let _inside = rt.enter();
        let (_, login) =
            taji_brokerage::egress::harness::fixed("massive", &["key"], &[("key", KEY)]);
        Arc::new(taji_massive::MassiveClient::new(login, base))
    }

    fn vendor(rt: &tokio::runtime::Runtime) -> (MockServer, Arc<AtomicI64>) {
        let price = Arc::new(AtomicI64::new(10));
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(header("authorization", format!("Bearer {KEY}").as_str()))
                .respond_with(Tape {
                    price: price.clone(),
                })
                .mount(&server)
                .await;
            server
        });
        (server, price)
    }

    fn ask(
        symbol: &str,
        timeframe: Timeframe,
        session: EquitySession,
        span: (i64, i64),
    ) -> HistoryAsk {
        HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
            timeframe,
            from: span.0,
            to: span.1,
            adjustment: Adjustment::Split,
            session,
            limit: None,
        }
    }

    fn week(symbol: &str) -> HistoryAsk {
        ask(
            symbol,
            Timeframe::Daily,
            EquitySession::Regular,
            (JAN_2, JAN_2 + 5 * DAY),
        )
    }

    fn read_of(store: &Store, a: &HistoryAsk) -> String {
        let interval = Interval::of_item(a.timeframe, &a.item);
        let held = store
            .find(
                &a.item.key().to_uppercase(),
                interval,
                a.adjustment,
                Some(taji_massive::provider()),
                a.session,
            )
            .expect("held");
        let rows = store.read(&held, a.timeframe, a.from, a.to).expect("rows");
        format!("{:?} {:?} {:?}", held.held(), held.sessions(), rows)
    }

    /// A lone pull keeps the vendor's bytes, its pages in order, and not the key.
    #[test]
    fn a_massive_pull_keeps_its_raw_answer() {
        let (open, close) = (JAN_2 + 14 * 3_600 + 1_800, JAN_2 + 15 * 3_600);
        let row = |t: i64, price: u32| {
            format!(
                r#"{{"t":{},"o":{price},"h":{price},"l":{price},"c":{price},"v":100,"vw":{price},"n":5}}"#,
                t * 1000
            )
        };
        let first = format!(
            r#"{{"status":"OK","results":[{}],"next_url":"https://api.massive.com/v2/aggs/ticker/AAPL/range/1/minute/cursor?cursor=p2&apiKey={KEY}"}}"#,
            row(open, 10)
        );
        let last = format!(r#"{{"status":"OK","results":[{}]}}"#, row(open + 60, 11));
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/v2/aggs/ticker/AAPL/range/1/minute/cursor"))
                .respond_with(ResponseTemplate::new(200).set_body_string(last.clone()))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(header("authorization", format!("Bearer {KEY}").as_str()))
                .respond_with(ResponseTemplate::new(200).set_body_string(first.clone()))
                .with_priority(5)
                .mount(&server)
                .await;
            server
        });
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = [ask(
            "AAPL",
            Timeframe::OneMinute,
            EquitySession::Regular,
            (open, close),
        )];
        let served = hub
            .many_on(
                &asks,
                taji_massive::provider(),
                &client,
                &Paid::default(),
                false,
            )
            .block();
        assert!(served[0].is_ok(), "{served:?}");
        let rows = store.pull_rows().expect("the log");
        let pull = rows
            .iter()
            .find(|row| row.format.is_some())
            .expect("a pull with raw");
        assert_eq!(pull.status, "ok");
        assert_eq!(pull.format.as_deref(), Some(taji_massive::BARS_FORMAT));
        assert_eq!(pull.rows, Some(2));
        let body = String::from_utf8(pull.body.clone().expect("a body")).expect("text");
        let keyless = first.replace(&format!("&apiKey={KEY}"), "");
        assert_eq!(
            body,
            format!("{keyless}{last}"),
            "the vendor's bytes but the key"
        );
        assert!(!body.contains(KEY), "{body}");
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        assert_eq!(pull.request[0]["method"], "GET");
        assert_eq!(pull.request[0]["params"]["adjusted"], "true");
        assert_eq!(pull.request[1]["params"]["cursor"], "p2");
        let request = pull.request.to_string();
        assert!(!request.contains(KEY), "{request}");
        assert!(
            !request.to_lowercase().contains("authorization"),
            "{request}"
        );
    }

    fn asked_of_rebuild() -> Vec<HistoryAsk> {
        vec![
            week("AAPL"),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Regular,
                (JAN_2 + 14 * 3_600 + 1_800, JAN_2 + 15 * 3_600),
            ),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Extended,
                (JAN_2 + 14 * 3_600, JAN_2 + 16 * 3_600),
            ),
            week("NVDA"),
            // NVDA restated: the series is this window, nothing before it.
            ask(
                "NVDA",
                Timeframe::Daily,
                EquitySession::Regular,
                (JAN_2 + 5 * DAY, JAN_2 + 10 * DAY),
            ),
        ]
    }

    /// The first life of [`a_rebuild_answers_the_same_bars_from_the_log`]: what it
    /// read goes to `TAJI_STORE_CRASH_READ`.
    #[test]
    #[ignore = "a rebuild test's first life"]
    fn rebuild_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (server, price) = vendor(&rt);
        let store = Store::new(root.into());
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = asked_of_rebuild();
        for a in &asks {
            if a.item.key() == "NVDA" && a.from > JAN_2 {
                price.store(20, Ordering::Relaxed);
            }
            let served = hub
                .many_on(
                    std::slice::from_ref(a),
                    taji_massive::provider(),
                    &client,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served[0].is_ok(), "{a:?}: {served:?}");
            store.settled().expect("landed");
        }
        let read: Vec<String> = asks.iter().map(|a| read_of(&store, a)).collect();
        std::fs::write(
            std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
            read.join("\n"),
        )
        .expect("written");
    }

    #[test]
    fn a_rebuild_answers_the_same_bars_from_the_log() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let read = tmp.path().join("read");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "hub::tests::raw_massive::rebuild_child",
                "--ignored",
            ])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .env("TAJI_STORE_CRASH_READ", &read)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        for file in ["catalog.db", "taji.duckdb"] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        // The vendor died with the child, and nothing below holds a client.
        let store = Store::new(root);
        let asks = asked_of_rebuild();
        let again: Vec<String> = asks.iter().map(|a| read_of(&store, a)).collect();
        let before = std::fs::read_to_string(&read).expect("the first life's");
        assert_eq!(before, again.join("\n"));
        let nvda = read_of(&store, &asks[4]);
        let window = format!("[({}, {})]", asks[4].from, asks[4].to);
        assert!(nvda.starts_with(&window), "only the window is held: {nvda}");
        assert!(nvda.contains("20.5") && !nvda.contains("10.5"), "{nvda}");
        let answer = serve(
            &asks[0],
            taji_massive::provider(),
            &store,
            &Paid::default(),
            taji_types::clock::now().as_second(),
            (None, None),
            false,
            &|_, _, _| panic!("a vendor call"),
        )
        .expect("held");
        assert_eq!(answer.source, "cache");
        assert_eq!(answer.rows.len(), 5);
    }
}

/// A Databento bars read over a local vendor, its pull's raw answer, and the
/// replay of that answer with no vendor at all.
mod raw_databento {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const KEY: &str = "test-databento-key-raw-000000000";
    /// 2024-01-02 09:30 ET.
    const OPEN: i64 = 1_704_205_800;

    fn client(rt: &tokio::runtime::Runtime, base: &str) -> Arc<dyn HistoricalData> {
        let _inside = rt.enter();
        Arc::new(taji_databento::DatabentoClient::at(
            databento_login(KEY),
            base,
        ))
    }

    fn ask(timeframe: Timeframe, session: EquitySession, span: (i64, i64)) -> HistoryAsk {
        HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap(),
            timeframe,
            from: span.0,
            to: span.1,
            adjustment: Adjustment::Raw,
            session,
            limit: None,
        }
    }

    fn minutes(session: EquitySession) -> HistoryAsk {
        ask(Timeframe::OneMinute, session, (OPEN, OPEN + 180))
    }

    /// Bars that will not parse keep their bytes and their cost; asked again they
    /// are read again and refused, nothing bought.
    #[test]
    fn paid_bars_that_will_not_parse_are_kept_and_not_bought_again() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v0/timeseries.get_range"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(zstd::encode_all(&b"not dbn"[..], 0).expect("zstd")),
                )
                .mount(&server)
                .await;
            server
        });
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = [minutes(EquitySession::Regular)];
        let paid = Paid {
            cost_usd: Decimal::new(25, 2),
            ..Paid::default()
        };
        let read = || {
            hub.many_on(&asks, taji_databento::provider(), &client, &paid, false)
                .block()
                .remove(0)
        };
        let kept = || {
            let rows = store.pull_rows().expect("the log");
            rows.into_iter()
                .filter(|row| row.status == "unparsed")
                .collect::<Vec<_>>()
        };
        assert!(read().is_err());
        let rows = kept();
        let [pull] = rows.as_slice() else {
            panic!("one kept: {rows:?}")
        };
        assert!(pull.body.as_deref().is_some_and(|body| !body.is_empty()));
        assert_eq!(pull.cost_usd, Decimal::new(25, 2));
        assert_eq!(rt.block_on(server.received_requests()).unwrap().len(), 1);
        let (spent, pulls) = (store.spend(), store.pull_rows().expect("the log").len());

        let refused = read().expect_err("still does not parse");
        assert!(
            refused.to_string().contains("not bought again"),
            "{refused}"
        );
        assert_eq!(
            rt.block_on(server.received_requests()).unwrap().len(),
            1,
            "no second purchase"
        );
        assert_eq!(store.pull_rows().expect("the log").len(), pulls);
        assert_eq!(store.spend(), spent);
    }

    /// A paid answer kept unparsed off one plugin's buy on one desk is read
    /// again, not bought again, by another plugin's buy on another desk.
    #[test]
    fn a_kept_unparsed_answer_is_read_again_for_another_buyer() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v0/timeseries.get_range"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(zstd::encode_all(&b"not dbn"[..], 0).expect("zstd")),
                )
                .mount(&server)
                .await;
            server
        });
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client = client(&rt, &server.uri());
        let asks = [minutes(EquitySession::Regular)];
        let read = |plugin: &str, desk: &str| {
            let paid = Paid {
                cost_usd: Decimal::new(25, 2),
                buyer: Some(store::Buyer {
                    desk: desk.into(),
                    ..buyer(plugin)
                }),
                ..Paid::default()
            };
            hub.many_on(&asks, taji_databento::provider(), &client, &paid, false)
                .block()
                .remove(0)
        };
        assert!(read("gex", "D1").is_err());
        let rows = store.pull_rows().expect("the log");
        let [kept] = rows.as_slice() else {
            panic!("one kept: {rows:?}")
        };
        assert_eq!(
            (
                kept.status.as_str(),
                kept.plugin.as_deref(),
                kept.desk.as_deref()
            ),
            ("unparsed", Some("gex"), Some("D1"))
        );

        let refused = read("flow", "D2").expect_err("still does not parse");
        assert!(
            refused.to_string().contains("not bought again"),
            "{refused}"
        );
        assert_eq!(
            rt.block_on(server.received_requests()).unwrap().len(),
            1,
            "no second purchase"
        );
        assert_eq!(store.pull_rows().expect("the log").len(), 1);
        assert_eq!(store.spend_of("flow"), Decimal::ZERO);
    }
}

/// A Robinhood bars read over a stand-in for its MCP session (the real session
/// has no local endpoint outside its own crate's tests), its pull's raw answer,
/// and the replay of that answer with no vendor at all.
mod raw_robinhood {
    use super::*;

    /// 2024-01-02, a Tuesday, at UTC midnight.
    const JAN_2: i64 = 1_704_153_600;
    const DAY: i64 = 86_400;

    /// The tool frame of `symbol`'s bars: a daily bar per UTC day stamped at
    /// ET midnight, else a bar per minute.
    fn frame(symbol: &str, timeframe: Timeframe, from: i64, to: i64) -> serde_json::Value {
        let daily = timeframe == Timeframe::Daily;
        let step = if daily { DAY } else { 60 };
        let bars: Vec<serde_json::Value> = (from..to)
            .step_by(usize::try_from(step).unwrap())
            .map(|t| {
                let stamp = jiff::Timestamp::from_second(if daily { t + 5 * 3_600 } else { t })
                    .expect("a time");
                serde_json::json!({
                    "begins_at": stamp.to_string(), "open_price": "10.50",
                    "high_price": "10.75", "low_price": "10.25", "close_price": "10.50",
                    "volume": 100, "session": "", "interpolated": false,
                })
            })
            .collect();
        let data = serde_json::json!({"data": {"results": [
            {"symbol": symbol, "interval": "x", "bounds": "regular", "bars": bars}
        ]}});
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {
            "content": [{"type": "text", "text": data.to_string()}], "structuredContent": data}})
    }

    /// What `RhAgenticBars` hands the hub for one window: the frame as a page and
    /// the call as a log entry.
    fn raw(symbol: &str, timeframe: Timeframe, from: i64, to: i64) -> taji_brokerage::traits::Raw {
        taji_brokerage::traits::Raw {
            format: taji_robinhood::mcp::history::BARS_FORMAT,
            request: vec![serde_json::json!({
                "method": "POST", "url": "https://agent.robinhood.com/mcp/trading",
                "params": {"tool": "get_equity_historicals", "arguments": {"symbols": [symbol]}},
            })],
            pages: vec![bytes::Bytes::from(
                serde_json::to_vec(&frame(symbol, timeframe, from, to)).expect("json"),
            )],
        }
    }

    /// Answers every ask raw, the frame generated.
    struct Mcp;

    impl HistoricalData for Mcp {
        fn get_bars(
            &self,
            _item: &Subject,
            _timeframe: Timeframe,
            _start: i64,
            _end: i64,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>,
        > {
            Box::pin(async { Err(BrokerageError::Provider("the raw path only".into())) })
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
            let raw = raw(&item.key().to_uppercase(), timeframe, start, end);
            Some(Box::pin(async move { Ok(raw) }))
        }
    }

    fn ask(
        symbol: &str,
        timeframe: Timeframe,
        session: EquitySession,
        span: (i64, i64),
    ) -> HistoryAsk {
        HistoryAsk {
            item: Subject::of_row(InstrumentClass::Equity, symbol).unwrap(),
            timeframe,
            from: span.0,
            to: span.1,
            adjustment: Adjustment::SplitSpinoff,
            session,
            limit: None,
        }
    }

    fn week(symbol: &str) -> HistoryAsk {
        ask(
            symbol,
            Timeframe::Daily,
            EquitySession::Regular,
            (JAN_2, JAN_2 + 5 * DAY),
        )
    }

    fn read_of(store: &Store, a: &HistoryAsk) -> String {
        let interval = Interval::of_item(a.timeframe, &a.item);
        let held = store
            .find(
                &a.item.key().to_uppercase(),
                interval,
                a.adjustment,
                Some(taji_robinhood::provider()),
                a.session,
            )
            .expect("held");
        let rows = store.read(&held, a.timeframe, a.from, a.to).expect("rows");
        format!("{:?} {:?} {:?}", held.held(), held.sessions(), rows)
    }

    /// A pull keeps the tool's frames and the call's words.
    #[test]
    fn a_robinhood_pull_keeps_its_raw_answer() {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        let client: Arc<dyn HistoricalData> = Arc::new(Mcp);
        let ask = week("AAPL");
        let served = hub
            .many_on(
                std::slice::from_ref(&ask),
                taji_robinhood::provider(),
                &client,
                &Paid::default(),
                false,
            )
            .block();
        assert!(served.iter().all(Result::is_ok), "{served:?}");
        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        let kept = raw("AAPL", Timeframe::Daily, JAN_2, JAN_2 + 5 * DAY);
        let body = kept.pages.concat();
        assert_eq!(row.status, "ok");
        assert_eq!(
            row.format.as_deref(),
            Some(taji_robinhood::mcp::history::BARS_FORMAT)
        );
        assert_eq!(row.body.as_deref(), Some(body.as_slice()));
        assert_eq!(row.body_len, Some(i64::try_from(body.len()).unwrap()));
        assert_eq!(row.rows, Some(5));
        assert_eq!(row.request, serde_json::Value::Array(kept.request));
        let request = row.request.to_string();
        for secret in ["Bearer", "Authorization", "access", "refresh"] {
            assert!(!request.contains(secret), "{secret} in {request}");
        }
    }

    /// Every read the Robinhood rebuild is held to.
    fn asked_of_rebuild() -> Vec<HistoryAsk> {
        vec![
            week("AAPL"),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Regular,
                (JAN_2 + 14 * 3_600 + 1_800, JAN_2 + 15 * 3_600),
            ),
            ask(
                "AAPL",
                Timeframe::OneMinute,
                EquitySession::Extended,
                (JAN_2 + 14 * 3_600, JAN_2 + 16 * 3_600),
            ),
        ]
    }

    /// The first life of [`a_robinhood_rebuild_answers_the_same_bars_with_no_vendor`].
    #[test]
    #[ignore = "a rebuild test's first life"]
    fn robinhood_rebuild_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let store = Store::new(root.into());
        let hub = stored_hub(&rt, &store);
        let client: Arc<dyn HistoricalData> = Arc::new(Mcp);
        let asks = asked_of_rebuild();
        for a in &asks {
            let served = hub
                .many_on(
                    std::slice::from_ref(a),
                    taji_robinhood::provider(),
                    &client,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served[0].is_ok(), "{a:?}: {served:?}");
            store.settled().expect("landed");
        }
        let read: Vec<String> = asks.iter().map(|a| read_of(&store, a)).collect();
        std::fs::write(
            std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
            read.join("\n"),
        )
        .expect("written");
    }

    #[test]
    fn a_robinhood_rebuild_answers_the_same_bars_with_no_vendor() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let read = tmp.path().join("read");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "hub::tests::raw_robinhood::robinhood_rebuild_child",
                "--ignored",
            ])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .env("TAJI_STORE_CRASH_READ", &read)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        for file in ["catalog.db", "taji.duckdb"] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        let store = Store::new(root);
        let asks = asked_of_rebuild();
        let again: Vec<String> = asks.iter().map(|a| read_of(&store, a)).collect();
        let before = std::fs::read_to_string(&read).expect("the first life's");
        assert_eq!(before, again.join("\n"));
        assert!(!before.contains("[]"), "something was held: {before}");
        let now = taji_types::clock::now().as_second();
        for a in &asks {
            let answer = serve(
                a,
                taji_robinhood::provider(),
                &store,
                &Paid::default(),
                now,
                (None, None),
                false,
                &|_, _, _| panic!("a vendor call"),
            )
            .expect("held");
            assert_eq!(answer.source, "cache", "{a:?}");
            assert!(!answer.rows.is_empty(), "{a:?}");
        }
        assert_eq!(store.pull_rows().expect("the log").len(), 3);
    }
}

mod raw_yahoo_chains;
mod raw_yahoo_products;

/// A quit drops the runtime under reads other threads wait on: the wait goes on
/// until the process ends, no panic in the log for a read nothing wants.
#[test]
fn a_read_outlived_by_its_runtime_waits_rather_than_panics() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::quiet(runtime.handle().clone());
    let waiting = tokio::runtime::Runtime::new().expect("a runtime");
    waiting.block_on(async move {
        let (entered, detached) = tokio::sync::oneshot::channel();
        let read = tokio::spawn(async move {
            hub.detached(Lane::Interactive, |_| async move {
                let _ = entered.send(());
                std::future::pending::<()>().await;
            })
            .await;
        });
        detached.await.expect("the read entered its runtime");
        runtime.shutdown_background();
        let waited = tokio::time::timeout(std::time::Duration::from_millis(200), read).await;
        assert!(waited.is_err(), "the read ended: {waited:?}");
    });
}

/// A keyless source that records each [`plugin::Source::switch`] it is told.
struct Switched(&'static plugin::Facts, Mutex<Vec<bool>>);

impl Switched {
    fn told(&self) -> Vec<bool> {
        lock(&self.1).clone()
    }
}

#[async_trait::async_trait]
impl plugin::Source for Switched {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
        Some(plugin::Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource("no reads".into()))
    }

    fn switch(&self, _: &plugin::Cx, on: bool) {
        lock(&self.1).push(on);
    }
}

/// A hub booted over a [`Switched`] source under `facts` with `off`'s ids off,
/// the source and its provider.
fn switched(
    dir: &Path,
    facts: &'static plugin::Facts,
    off: &[&str],
) -> (Arc<Hub>, Arc<Switched>, ProviderId) {
    let source = Arc::new(Switched(facts, Mutex::default()));
    let vendors = Vendors::of(vec![source.clone()], Vec::new());
    let p = ProviderId::from_wire(facts.id).expect("registered");
    let off = (off.iter())
        .filter_map(|id| ProviderId::from_wire(id))
        .collect();
    let config = config_on(dir, None, &[], Egress::new());
    let hub = Hub::boot_off(&config, tokio::runtime::Handle::current(), &vendors, off);
    (hub, source, p)
}

/// A source whose data is off at boot is told it is not read, never that it is.
#[tokio::test]
async fn a_source_booted_off_is_told_false_and_never_true() {
    static OFF_AT_BOOT: plugin::Facts = plugin::Facts {
        id: "switch-booted-off",
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, source, p) = switched(dir.path(), &OFF_AT_BOOT, &[OFF_AT_BOOT.id]);
    assert!(!hub.linked().contains(&p));
    assert!(!source.told().is_empty());
    assert!(source.told().iter().all(|on| !on), "{:?}", source.told());
}

/// Switching a seated source's data off then on tells it false then true.
#[tokio::test]
async fn data_off_then_on_tells_false_then_true() {
    static TOGGLED: plugin::Facts = plugin::Facts {
        id: "switch-toggled",
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, source, p) = switched(dir.path(), &TOGGLED, &[]);
    assert_eq!(source.told(), [true]);
    hub.data_off(vec![p]);
    hub.data_off(Vec::new());
    assert_eq!(source.told(), [true, false, true]);
}

/// A source taken off the hub is told it is no longer read.
#[tokio::test]
async fn an_unseated_source_is_told_false() {
    static UNSEATED: plugin::Facts = plugin::Facts {
        id: "switch-unseated",
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, source, p) = switched(dir.path(), &UNSEATED, &[]);
    hub.unseat_source(p, "taken out");
    assert_eq!(source.told(), [true, false]);
}

/// `data_off` tells only a provider whose membership in the list changed.
#[tokio::test]
async fn data_off_tells_nothing_to_a_provider_it_does_not_toggle() {
    static KEPT_ON: plugin::Facts = plugin::Facts {
        id: "switch-kept-on",
        ..plugin::Facts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, source, _) = switched(dir.path(), &KEPT_ON, &[]);
    hub.data_off(vec![taji_yahoo::provider()]);
    hub.data_off(Vec::new());
    assert_eq!(source.told(), [true]);
}

/// The products only [`Optioned`]'s option serves.
const WINDOWED: &[(InstrumentClass, DataProduct)] = &[(InstrumentClass::Future, DataProduct::Bars)];

/// A source declaring option `window` that seats [`WINDOWED`] refused at each
/// seat, as a window not ready does, and records each option it is told; its
/// seat is a new key's, or none.
struct Optioned(&'static plugin::Facts, bool, Mutex<Vec<(String, bool)>>);

#[async_trait::async_trait]
impl plugin::Source for Optioned {
    fn facts(&self) -> &'static plugin::Facts {
        self.0
    }

    fn seat(&self, cx: &plugin::Cx) -> Option<plugin::Seated> {
        let refused = grants::ClassGrant {
            products: [(DataProduct::Bars, Access::Refused)].into(),
            ..grants::ClassGrant::default()
        };
        cx.seat_grants([(InstrumentClass::Future, Some(refused))].into());
        self.1.then_some(plugin::Seated {
            history: None,
            live: None,
            kept: false,
        })
    }

    async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
        None
    }

    async fn read(&self, _: &plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource("no reads".into()))
    }

    fn option(&self, _: &plugin::Cx, key: &str, on: bool) {
        lock(&self.2).push((key.to_string(), on));
    }
}

/// `id`'s facts declaring option `window` over [`WINDOWED`].
const fn optioned(id: &'static str) -> plugin::Facts {
    plugin::Facts {
        id,
        options: &[plugin::SourceOption {
            key: "window",
            label: "Window",
            caption: "",
            products: WINDOWED,
        }],
        ..plugin::Facts::NONE
    }
}

/// The plan a source seated for its option's products is not the key's: a
/// relink to a new key and a Forget keep it.
#[tokio::test]
async fn a_seated_plan_survives_relink_and_forget() {
    static FACTS: plugin::Facts = optioned("plan-seated");
    let dir = tempfile::tempdir().expect("a state dir");
    let source = Arc::new(Optioned(&FACTS, true, Mutex::default()));
    let vendors = Vendors::of(vec![source], Vec::new());
    let p = ProviderId::from_wire(FACTS.id).expect("registered");
    let hub = Hub::boot(
        &config_on(dir.path(), None, &[], Egress::new()),
        tokio::runtime::Handle::current(),
        &vendors,
    );
    let refused = |hub: &Hub| {
        hub.grants()
            .access(p, InstrumentClass::Future, Some(DataProduct::Bars))
    };
    assert_eq!(refused(&hub), Some(Access::Refused));
    hub.link(p, None, BTreeMap::new());
    assert_eq!(refused(&hub), Some(Access::Refused), "relinked");
    hub.forget_every_grant();
    assert_eq!(refused(&hub), Some(Access::Refused), "forgotten");
}

/// A venue's provider its row wants and its seat does not read (the vault
/// locked at boot) is told its option is off when it is switched on.
#[tokio::test]
async fn an_option_of_an_unseated_provider_is_told_off() {
    static FACTS: plugin::Facts = optioned("unseated-window");
    static VENUE: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
        name: "Unseated",
        handle: "unseatedwindow",
        ..taji_plugin::vendor::VenueFacts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let source = Arc::new(Optioned(&FACTS, false, Mutex::default()));
    let vendors = Vendors::of(vec![source.clone()], Vec::new());
    let venue = crate::venues::standin::venue(FACTS.id, &VENUE);
    let p = ProviderId::from_wire(FACTS.id).expect("registered");
    let row = Account::new(
        Brokerage::of(venue),
        true,
        "1234".into(),
        "hash".into(),
        String::new(),
        FACTS.id.into(),
        &[],
    );
    let hub = Hub::boot(
        &config_on(dir.path(), None, &[row], Egress::new()),
        tokio::runtime::Handle::current(),
        &vendors,
    );
    assert!(lock(&hub.wanted).contains(&p), "its row wants it");
    hub.options_on(vec![(p, "window")]);
    assert_eq!(*lock(&source.2), [("window".to_string(), false)]);
}

/// Data switched back on for a provider its row wants and its seat does not read starts none of its options.
#[tokio::test]
async fn data_back_on_for_an_unseated_provider_starts_no_option() {
    static FACTS: plugin::Facts = optioned("unseated-data-on");
    static VENUE: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
        name: "Unseated data on",
        handle: "unseateddataon",
        ..taji_plugin::vendor::VenueFacts::NONE
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let source = Arc::new(Optioned(&FACTS, false, Mutex::default()));
    let vendors = Vendors::of(vec![source.clone()], Vec::new());
    let venue = crate::venues::standin::venue(FACTS.id, &VENUE);
    let p = ProviderId::from_wire(FACTS.id).expect("registered");
    let row = Account::new(
        Brokerage::of(venue),
        true,
        "1234".into(),
        "hash".into(),
        String::new(),
        FACTS.id.into(),
        &[],
    );
    let hub = Hub::boot(
        &config_on(dir.path(), None, &[row], Egress::new()),
        tokio::runtime::Handle::current(),
        &vendors,
    );
    hub.options_on(vec![(p, "window")]);
    hub.data_off(vec![p]);
    hub.data_off(Vec::new());
    assert!(
        !lock(&source.2).iter().any(|(_, on)| *on),
        "{:?}",
        lock(&source.2)
    );
}

/// A class with its own cap reports its own row beside its product's.
#[tokio::test(flavor = "multi_thread")]
async fn slots_name_a_class_row() {
    static FACTS: plugin::Facts = plugin::Facts {
        reads: &[
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                products::Span::Live,
            ),
            (
                InstrumentClass::Future,
                DataProduct::Bars,
                products::Span::Live,
            ),
        ],
        capacity: &[(DataProduct::Bars, 75)],
        class_capacity: &[(InstrumentClass::Future, DataProduct::Bars, 1)],
        ..streamed("toy-class-capped")
    };
    let dir = tempfile::tempdir().expect("a state dir");
    let (hub, _vendors, _make, p) = swapped_in(dir.path(), &FACTS);
    let policy = Policy {
        provider: Some(p),
        ..Policy::default()
    };
    let _bars = hub.stream(&future("ESZ26"), &policy).expect("streamed");
    let streams: Vec<(String, u32, Option<u32>)> = (crate::arms::rate_limits(Some(&hub)).iter())
        .filter(|row| row.provider == p)
        .flat_map(|row| &row.limits)
        .map(|spend| (spend.name.clone(), spend.used, spend.quota))
        .collect();
    assert_eq!(
        streams,
        [
            ("bars_streams".to_string(), 0, Some(75)),
            ("future_bars_streams".to_string(), 1, Some(1)),
        ]
    );
}
