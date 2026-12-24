//! IBKR's live suite (the contract: `taji-live`'s header), against a
//! paper Gateway: from the repo root, `IBKR_PORT=4002 cargo test -p taji-ibkr
//! --test live -- --ignored --test-threads=1 [filter]`, asserted against the
//! walks' evidence (`plugins/ibkr/README.md`).
//!
//! Without `IBKR_PORT` every test is a SKIP; a port that is not a paper port,
//! or a login holding an account that is not `DU`, panics before any other
//! call. Crypto rests at qty 0.001 under a fixed `Basis::Under` where paper
//! sends no last. Nothing here exercises: `exercise_lapse_answers_a_frame`
//! lapses only the contract `IBKR_LAPSE` names.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ibapi::market_data::TradingHours;
use ibapi::market_data::historical::{BarSize, Duration as IbDuration, WhatToShow};
use ibapi::orders::{OrderData, Orders};
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::intent::OrderSource;
use taji_brokerage::{
    EquitySession, HistoricalData, InstrumentClass, OrderIntent, OrderSnapshot, ReplaceRequest,
};
use taji_ibkr::{IbkrBroker, PAPER_PORTS, Tws, contract::contract_of, contract::listing};
use taji_live::{Basis, Session, Venue, dec, et_minute, et_now, fills, globex, guard, note, rth};
use taji_types::Timeframe;
use time::OffsetDateTime;

fn it(text: &str) -> taji_brokerage::Subject {
    text.parse().expect("an item")
}

fn cell(class: &str, word: &str, outcome: &str) {
    taji_live::cell(Ib::provider(), class, word, outcome);
}

/// IB's code in a refusal (`[110] …`, `provider: 453: …`, `code: 354`), `unsent` for the
/// adapter's own, `validate` for the intent's.
fn code_of(why: &str) -> String {
    if why.starts_with("validate") {
        return "validate".into();
    }
    if let Some(code) = why
        .split('[')
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .filter(|c| !c.is_empty() && c.chars().all(|ch| ch.is_ascii_digit()))
    {
        return code.into();
    }
    if let Some(code) = why
        .split_whitespace()
        .filter_map(|t| t.strip_suffix(':'))
        .find(|t| !t.is_empty() && t.chars().all(|ch| ch.is_ascii_digit()))
    {
        return code.into();
    }
    if let Some(code) = why
        .split("code: ")
        .nth(1)
        .map(|rest| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|c| !c.is_empty())
    {
        return code;
    }
    if why.contains("does not send") {
        return "unsent".into();
    }
    "error".into()
}

fn read_cell<T, E: std::fmt::Display>(class: &str, word: &str, read: &Result<T, E>) {
    match read {
        Ok(_) => cell(class, word, "PASS"),
        Err(e) => cell(class, word, &format!("REFUSED {}", code_of(&e.to_string()))),
    }
}

fn snapshot_cell(
    class: &str,
    word: &str,
    snap: &Result<taji_ibkr::Snapshot, taji_ibkr::IbkrError>,
) {
    match snap {
        Ok(s) if s.refused.is_some() && s.bid.is_none() && s.ask.is_none() && s.last.is_none() => {
            cell(class, word, &format!("REFUSED {}", s.refused.unwrap_or(0)));
        }
        other => read_cell(class, word, other),
    }
}

/// The paper port, `None` without `IBKR_PORT`; any other port panics before a
/// call.
fn paper_port() -> Option<u16> {
    let port: u16 = std::env::var("IBKR_PORT")
        .ok()?
        .parse()
        .expect("IBKR_PORT is a port");
    assert!(PAPER_PORTS.contains(&port), "{port} is not a paper port");
    Some(port)
}

fn host() -> String {
    std::env::var("IBKR_HOST").unwrap_or_else(|_| "127.0.0.1".into())
}

fn base_client_id() -> i32 {
    std::env::var("IBKR_CLIENT_ID").map_or(91, |id| id.parse().expect("an id"))
}

/// The paper Gateway under `IBKR_CLIENT_ID + n` (default 91, never the
/// kernel's; `n` apart per read, since a Gateway refuses a held id), `None`
/// (a SKIP) without `IBKR_PORT` or a listener, refused before any read on a
/// login that is not all paper.
async fn paper(
    n: i32,
    class: &str,
    word: &str,
) -> Option<(Arc<ibapi::Client>, Arc<dyn Tws>, Vec<String>)> {
    dial(base_client_id() + n, class, word).await
}

async fn dial(
    client_id: i32,
    class: &str,
    word: &str,
) -> Option<(Arc<ibapi::Client>, Arc<dyn Tws>, Vec<String>)> {
    let Some(port) = paper_port() else {
        cell(class, word, "SKIP no_IBKR_PORT");
        return None;
    };
    if !taji_ibkr::listening(&host(), port).await {
        cell(class, word, "SKIP not_running");
        return None;
    }
    let client = taji_ibkr::connect(&host(), port, client_id)
        .await
        .expect("connect");
    let tws: Arc<dyn Tws> = client.clone();
    let accounts = tws.managed_accounts().await.expect("accounts");
    assert!(
        !accounts.is_empty() && accounts.iter().all(|a| a.starts_with("DU")),
        "not a paper login: {:?}",
        tails(&accounts)
    );
    Some((client, tws, accounts))
}

/// Each account by its last four, as Taji's handles show one: a log never carries the whole number.
fn tails(accounts: &[String]) -> Vec<&str> {
    accounts
        .iter()
        .map(|a| &a[a.len().saturating_sub(4)..])
        .collect()
}

fn aapl() -> ibapi::contracts::Contract {
    contract_of(&it("equity:AAPL"), EquitySession::Regular).unwrap()
}

/// 13:30 UTC today (09:30 ET in summer), where the tick reads start.
fn open_today() -> OffsetDateTime {
    let now = OffsetDateTime::from(taji_plugin::clock::system_now());
    now.replace_time(time::Time::from_hms(13, 30, 0).unwrap())
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn the_paper_gateway_answers_the_slice_one_reads() {
    let Some((client, tws, accounts)) = paper(0, "equity", "bars").await else {
        return;
    };
    println!("1 accounts {:?}", tails(&accounts));
    println!("2 server time {:?}", tws.server_time().await);
    println!("3 time zone {:?}", tws.time_zone());
    println!("4 probe {:?}", taji_ibkr::probe(tws.as_ref()).await);
    println!(
        "5 head timestamp {:?}",
        tws.head_timestamp(aapl(), WhatToShow::Trades, TradingHours::Regular)
            .await
    );
    let now = taji_plugin::clock::now().as_second();
    let bars = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default())
        .get_bars(
            &it("equity:AAPL"),
            Timeframe::OneMinute,
            now - 4 * 86_400,
            now,
        )
        .await;
    read_cell("equity", "bars", &bars);
    let bars = bars.expect("1m bars");
    let volume: rust_decimal::Decimal = bars.iter().map(|b| b.volume).sum();
    println!("6 AAPL 1m: {} bars, volume {volume}", bars.len());
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn the_snapshot_carries_its_values() {
    let Some((client, tws, _)) = paper(2, "equity", "quotes").await else {
        return;
    };
    let snap = tws
        .market_data_snapshot(aapl(), std::time::Duration::from_secs(5))
        .await;
    snapshot_cell("equity", "quotes", &snap);
    println!("market_data_snapshot AAPL {snap:?}");
    client.disconnect().await;
}

/// One `1 secs` page, the last half hour: a second with no trade has no bar.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn one_second_bars_answer_a_page() {
    let Some((client, tws, _)) = paper(57, "equity", "bars_1s").await else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    let bars = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default())
        .get_bars(&it("equity:AAPL"), Timeframe::OneSecond, now - 1_800, now)
        .await;
    read_cell("equity", "bars_1s", &bars);
    println!("AAPL 1s: {:?}", bars.map(|bars| bars.len()));
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn adjusted_last_answers_a_window_ending_now() {
    let Some((client, tws, _)) = paper(3, "equity", "bars_adjusted").await else {
        return;
    };
    let bars = tws
        .historical_data_to_now(
            aapl(),
            BarSize::Day,
            IbDuration::years(1),
            WhatToShow::AdjustedLast,
            TradingHours::Regular,
        )
        .await
        .map(|bars| (bars.len(), bars.first().cloned(), bars.last().cloned()));
    read_cell("equity", "bars_adjusted", &bars);
    println!("historical_data_to_now AAPL ADJUSTED_LAST 1 Y {bars:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn historical_prints_page_from_a_start() {
    let Some((client, tws, _)) = paper(4, "equity", "trades").await else {
        return;
    };
    let prints = tws
        .historical_ticks_trades(aapl(), open_today(), 1000, TradingHours::Regular)
        .await
        .map(|ticks| (ticks.len(), ticks.first().cloned(), ticks.last().cloned()));
    read_cell("equity", "trades", &prints);
    println!("historical_ticks_trades AAPL {prints:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn historical_quotes_page_from_a_start() {
    let Some((client, tws, _)) = paper(5, "equity", "quotes_history").await else {
        return;
    };
    let quotes = tws
        .historical_ticks_bid_ask(aapl(), open_today(), 1000, TradingHours::Regular)
        .await
        .map(|ticks| (ticks.len(), ticks.first().copied(), ticks.last().copied()));
    read_cell("equity", "quotes_history", &quotes);
    println!("historical_ticks_bid_ask AAPL {quotes:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn matching_symbols_answers_a_pattern() {
    let Some((client, tws, _)) = paper(6, "equity", "search").await else {
        return;
    };
    let found = tws.matching_symbols("APPL".into()).await.map(|rows| {
        rows.iter()
            .map(|d| {
                format!(
                    "{} {} {}",
                    d.contract.symbol,
                    d.contract.security_type.as_ref().map_or("", |t| t.as_str()),
                    d.contract.primary_exchange
                )
            })
            .collect::<Vec<_>>()
    });
    read_cell("equity", "search", &found);
    println!("matching_symbols APPL {found:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn market_rule_answers_the_listings_ladder() {
    let Some((client, tws, _)) = paper(7, "equity", "instrument").await else {
        return;
    };
    let details = listing(tws.as_ref(), &it("equity:AAPL")).await;
    read_cell("equity", "instrument", &details);
    let details = details.expect("AAPL");
    println!(
        "AAPL conid {} min_tick {} rules {:?} exchanges {:?} zone {} liquid {:?} trading {:?}",
        details.contract.contract_id,
        details.min_tick,
        details.market_rule_ids,
        details.valid_exchanges,
        details.time_zone_id,
        details.liquid_hours,
        details.trading_hours
    );
    if let Some(id) = details.market_rule_ids.first().copied() {
        println!("market_rule {id} {:?}", tws.market_rule(id).await);
    }
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn depth_exchanges_list() {
    let Some((client, tws, _)) = paper(8, "equity", "depth_exchanges").await else {
        return;
    };
    let rows = tws.market_depth_exchanges().await.map(|rows| {
        rows.iter()
            .map(|r| format!("{} {:?}", r.exchange, r.security_type))
            .collect::<Vec<_>>()
    });
    read_cell("equity", "depth_exchanges", &rows);
    println!("market_depth_exchanges {rows:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn pnl_answers_a_frame_per_account_and_position() {
    let Some((client, tws, accounts)) = paper(10, "account", "pnl").await else {
        return;
    };
    let account = accounts[0].clone();
    let pnl = tws.pnl(account.clone()).await;
    read_cell("account", "pnl", &pnl);
    println!("pnl {pnl:?}");
    for position in tws.positions().await.expect("positions") {
        if position.account == account && position.position != 0.0 {
            println!(
                "pnl_single {} {:?}",
                position.contract.symbol,
                tws.pnl_single(account.clone(), position.contract.contract_id)
                    .await
            );
        }
    }
    client.disconnect().await;
}

/// Records the vendor facts the adapter leans on: whether a completed row
/// names the client id that placed it, and how far back a filter time reaches
/// for executions (the walk's `order` phase runs this after its cancels).
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn the_paper_gateway_lists_completed_rows_with_their_client_id() {
    let Some((client, tws, _)) = paper(1, "account", "completed_orders").await else {
        return;
    };
    let completed = tws.completed_orders(true).await;
    read_cell("account", "completed_orders", &completed);
    for data in completed.expect("completed") {
        println!(
            "completed client_id {} perm_id {} order_ref {:?} status {:?}",
            data.order.client_id, data.order.perm_id, data.order.order_ref, data.order_state.status
        );
    }
    let week = (taji_plugin::clock::now() - jiff::SignedDuration::from_hours(7 * 24))
        .strftime("%Y%m%d-%H:%M:%S")
        .to_string();
    let today = tws.executions(None).await.map(|rows| rows.len());
    let back = tws
        .executions(Some(week.clone()))
        .await
        .map(|rows| rows.len());
    println!(
        "executions today {today:?}, since {week} {back:?} (rows, each execution and its commission)"
    );
    client.disconnect().await;
}

/// What IB holds on each open order, every API client's: the `Constraints`
/// words its open-order read echoes, the conditions and trigger, the order
/// type, OCA group, adjusted stop, scale and algo, and an option's limit, VOL
/// knobs, hedge and combo legs as sent back. `IBKR_ORDER_REF` keeps the rows
/// the walk just placed: the order, or a group's members (`<ref>:tp`,
/// `<ref>:sl`, `<ref>:hedge`).
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn open_rows_echo_their_constraint_words() {
    let Some((client, tws, _)) = paper(16, "account", "open_orders").await else {
        return;
    };
    let only = std::env::var("IBKR_ORDER_REF").ok();
    let open = tws.all_open_orders().await;
    read_cell("account", "open_orders", &open);
    for row in open.expect("open orders") {
        if let Orders::OpenOrder(data) = row
            && only.as_ref().is_none_or(|r| {
                let got = &data.order.order_ref;
                got == r
                    || got
                        .strip_prefix(r.as_str())
                        .is_some_and(|m| m.starts_with(':'))
            })
        {
            let o = &data.order;
            let words: Vec<&str> = taji_ibkr::exec::echoed(o)
                .into_iter()
                .map(taji_brokerage::ConstraintWord::wire)
                .collect();
            println!(
                "open {} echo {} type {:?} aux {:?} percent {:?} oca {:?} {:?} adjust {:?} at {:?} stop {:?} limit {:?} \
                 trail {:?} unit {:?} scale {:?} {:?} {:?} algo {:?} {:?} trigger {:?} conditions {:?} status {:?} \
                 lmt {:?} vol {:?} {:?} continuous {} reference {:?} range {:?} {:?} dn {:?} hedge {:?} block {} legs {}",
                o.order_ref,
                words.join(","),
                o.order_type,
                o.aux_price,
                o.percent_offset,
                o.oca_group,
                o.oca_type,
                o.adjusted_order_type,
                o.trigger_price,
                o.adjusted_stop_price,
                o.adjusted_stop_limit_price,
                o.adjusted_trailing_amount,
                o.adjustable_trailing_unit,
                o.scale_init_level_size,
                o.scale_subs_level_size,
                o.scale_price_increment,
                o.algo_strategy,
                o.algo_params,
                o.trigger_method,
                o.conditions,
                data.order_state.status,
                o.limit_price,
                o.volatility,
                o.volatility_type,
                o.continuous_update,
                o.reference_price_type,
                o.stock_range_lower,
                o.stock_range_upper,
                o.delta_neutral,
                o.hedge_type,
                o.block_order,
                data.contract.combo_legs.len()
            );
        }
    }
    client.disconnect().await;
}

/// A live stream's notices up to its first data frame, or its end, within
/// 20 s; dropping the stream cancels it.
async fn first_frame<T: std::fmt::Debug>(
    frames: Result<taji_ibkr::Frames<T>, taji_ibkr::IbkrError>,
) -> String {
    let mut frames = match frames {
        Ok(frames) => frames,
        Err(e) => return format!("refused {e}"),
    };
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        match tokio::time::timeout_at(deadline, frames.recv()).await {
            Err(_) => seen.push("no frame in 20 s".to_string()),
            Ok(None) => seen.push("ended".to_string()),
            Ok(Some(Ok(ibapi::subscriptions::SubscriptionItem::Notice(n)))) => {
                seen.push(format!("notice {n}"));
                continue;
            }
            Ok(Some(frame)) => {
                let frame = format!("{frame:?}");
                let kind = frame.contains("MarketDataType(");
                seen.push(frame);
                if kind {
                    continue;
                }
            }
        }
        return seen.join(" | ");
    }
}

/// A stream's CELL: refused at the ask or by an error frame, a notice-only
/// stream (its first notice's code), delayed data or no frame (a SKIP), else
/// a PASS.
fn frame_cell(class: &str, word: &str, seen: &str) {
    let outcome = if let Some(why) = seen.strip_prefix("refused ") {
        format!("REFUSED {}", code_of(why))
    } else if let Some(at) = seen.find("Err(") {
        format!("REFUSED {}", code_of(&seen[at..]))
    } else if seen.starts_with("notice ") && !seen.contains("Data(") {
        format!("REFUSED {}", code_of(seen.trim_start_matches("notice ")))
    } else if seen.contains("MarketDataType(Delayed") {
        "SKIP delayed_data".into()
    } else if seen.ends_with("no frame in 20 s") || seen.ends_with("ended") {
        "SKIP no_frame".into()
    } else {
        "PASS".into()
    };
    cell(class, word, &outcome);
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn realtime_bars_answer_a_bar_or_a_notice() {
    let Some((client, tws, _)) = paper(11, "equity", "live_bars").await else {
        return;
    };
    let frames = tws.realtime_bars(aapl(), TradingHours::Extended).await;
    let seen = first_frame(frames).await;
    frame_cell("equity", "live_bars", &seen);
    println!("realtime_bars AAPL {seen}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn market_data_streams_a_tick_or_a_notice() {
    let Some((client, tws, _)) = paper(12, "equity", "live_quotes").await else {
        return;
    };
    let frames = tws.market_data_stream(aapl(), &[]).await;
    let seen = first_frame(frames).await;
    frame_cell("equity", "live_quotes", &seen);
    println!("market_data AAPL {seen}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn tick_by_tick_streams_a_print_or_a_notice() {
    let Some((client, tws, _)) = paper(13, "equity", "live_trades").await else {
        return;
    };
    let frames = tws.tick_by_tick_last(aapl()).await;
    let seen = first_frame(frames).await;
    frame_cell("equity", "live_trades", &seen);
    println!("tick_by_tick Last AAPL {seen}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn market_depth_streams_a_row_or_a_notice() {
    let Some((client, tws, _)) = paper(14, "equity", "depth").await else {
        return;
    };
    let frames = tws.market_depth(aapl(), 10).await;
    let seen = first_frame(frames).await;
    frame_cell("equity", "depth", &seen);
    println!("market_depth AAPL {seen}");
    client.disconnect().await;
}

/// A what-if is an estimate IB answers on the order's own stream, placing
/// nothing: a 1-share AAPL buy limit at $1.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn a_what_if_answers_an_estimate_and_places_nothing() {
    let Some((client, tws, accounts)) = paper(15, "equity", "what_if").await else {
        return;
    };
    let contract = listing(tws.as_ref(), &it("equity:AAPL"))
        .await
        .expect("listing")
        .contract;
    let order = ibapi::orders::Order {
        action: ibapi::orders::Action::Buy,
        total_quantity: 1.0,
        order_type: Some(ibapi::orders::OrderType::Limit),
        limit_price: Some(1.0),
        account: accounts[0].clone(),
        transmit: true,
        ..ibapi::orders::Order::default()
    };
    let id = tws.next_order_id().await.expect("an id");
    let state = tws.what_if(id, contract, order).await;
    read_cell("equity", "what_if", &state);
    println!("what_if AAPL LMT 1 @ 1.00 {state:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn the_aapl_chain_lists_expirations_and_strikes() {
    let Some((client, tws, _)) = paper(17, "option", "chains").await else {
        return;
    };
    let conid = listing(tws.as_ref(), &it("equity:AAPL"))
        .await
        .expect("AAPL")
        .contract
        .contract_id;
    let rows = tws
        .option_chain(
            "AAPL".into(),
            ibapi::contracts::SecurityType::Stock,
            conid,
            String::new(),
        )
        .await
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    format!(
                        "{} {} x{} {} expirations (first {:?}) {} strikes",
                        r.exchange,
                        r.trading_class,
                        r.multiplier,
                        r.expirations.len(),
                        r.expirations.iter().map(ToString::to_string).min(),
                        r.strikes.len()
                    )
                })
                .collect::<Vec<_>>()
        });
    read_cell("option", "chains", &rows);
    println!("option_chain AAPL {rows:?}");
    client.disconnect().await;
}

/// The AAPL call nearest the last on the first listed expiry at least 30
/// days out, off the chain's own frame, and the underlying's last.
async fn near_call(tws: &dyn Tws) -> (ibapi::contracts::Contract, Option<f64>) {
    let frame = taji_ibkr::data::chain_contracts(tws, "AAPL", &Default::default())
        .await
        .expect("the chain");
    let month = taji_plugin::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date()
        + jiff::Span::new().days(30);
    let expiry = *frame
        .expirations
        .iter()
        .find(|d| **d >= month)
        .expect("an expiry 30 days out");
    let ask = taji_ibkr::data::ChainAsk {
        expiry: Some(expiry),
        right: Some(taji_brokerage::OptionRight::Call),
        ..Default::default()
    };
    let frame = taji_ibkr::data::chain_contracts(tws, "AAPL", &ask)
        .await
        .expect("the contracts");
    let last = frame.underlying_last;
    let nearest = frame
        .contracts
        .iter()
        .min_by(|a, b| {
            let off =
                |c: &taji_ibkr::data::ChainContract| (c.strike - last.unwrap_or(c.strike)).abs();
            off(a).total_cmp(&off(b))
        })
        .expect("a contract");
    println!(
        "near call {} conid {} last {last:?}",
        nearest.occ, nearest.conid
    );
    (nearest.contract.clone(), last)
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn an_option_snapshot_carries_a_model_computation_or_says_so() {
    let Some((client, tws, _)) = paper(18, "option", "quotes").await else {
        return;
    };
    let (contract, _) = near_call(tws.as_ref()).await;
    let snap = tws
        .market_data_snapshot(contract, std::time::Duration::from_secs(5))
        .await;
    snapshot_cell("option", "quotes", &snap);
    println!("market_data_snapshot option {snap:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn implied_volatility_answers_greeks() {
    let Some((client, tws, _)) = paper(19, "option", "implied_volatility").await else {
        return;
    };
    let (contract, last) = near_call(tws.as_ref()).await;
    let last = last.unwrap_or(contract.strike.unwrap_or_default());
    let answer = tws.implied_volatility(contract, 5.0, last).await;
    read_cell("option", "implied_volatility", &answer);
    println!("calculate_implied_volatility at 5.00 under {last} {answer:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn option_price_answers_a_price() {
    let Some((client, tws, _)) = paper(20, "option", "option_price").await else {
        return;
    };
    let (contract, last) = near_call(tws.as_ref()).await;
    let last = last.unwrap_or(contract.strike.unwrap_or_default());
    let answer = tws.option_price(contract, 0.3, last).await;
    read_cell("option", "option_price", &answer);
    println!("calculate_option_price at 0.3 vol under {last} {answer:?}");
    client.disconnect().await;
}

/// IB answers a lapse (do-not-exercise) of one held paper contract with a
/// frame: its order row, its status or its refusal. Only with `IBKR_LAPSE`
/// naming the contract, inside an approved walk step.
#[tokio::test]
#[ignore = "lapses a held paper contract; run only inside an approved walk step"]
async fn exercise_lapse_answers_a_frame() {
    let Ok(occ) = std::env::var("IBKR_LAPSE") else {
        cell("option", "lapse", "SKIP no_IBKR_LAPSE");
        return;
    };
    let Some((client, tws, accounts)) = paper(25, "option", "lapse").await else {
        return;
    };
    let asked = taji_ibkr::contract::option_contract(&occ).expect("an OCC contract");
    let contract = tws
        .contract_details(asked)
        .await
        .expect("the contract's details")
        .into_iter()
        .next()
        .expect("one listing")
        .contract;
    let frames = tws
        .exercise_options(
            contract,
            ibapi::orders::ExerciseAction::Lapse,
            1,
            accounts[0].clone(),
            false,
        )
        .await;
    let seen = first_frame(frames).await;
    frame_cell("option", "lapse", &seen);
    println!("exercise_options {occ} lapse 1 {seen}");
    client.disconnect().await;
}

/// ES's listed contracts, the front's 1m and daily bars over the last week,
/// `@ES` daily, the front's snapshot, its open interest and head timestamp.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn the_paper_gateway_answers_a_future() {
    let Some((client, tws, _)) = paper(21, "future", "contracts").await else {
        return;
    };
    let listed = taji_ibkr::data::future_contracts(tws.as_ref(), "ES").await;
    read_cell("future", "contracts", &listed);
    let rows: Vec<String> = listed
        .iter()
        .flatten()
        .map(|d| {
            format!(
                "{} {} conid {} {} x{:?} expiry {:?} month {:?}",
                taji_ibkr::contract::spell(&d.contract),
                d.contract.local_symbol,
                d.contract.contract_id,
                d.contract.exchange,
                d.contract.multiplier,
                taji_ibkr::data::future_expiry(d),
                d.contract_month
            )
        })
        .collect();
    println!("1 ES contracts {rows:?} {:?}", listed.as_ref().err());
    let Some(front) = listed.ok().and_then(|rows| rows.into_iter().next()) else {
        client.disconnect().await;
        return;
    };
    let symbol = taji_ibkr::contract::spell(&front.contract);
    let now = taji_plugin::clock::now().as_second();
    let bars = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default());
    for (name, spelled, tf) in [
        ("2 front 1m", symbol.as_str(), Timeframe::OneMinute),
        ("3 front D", symbol.as_str(), Timeframe::Daily),
        ("4 @ES D", "@ES", Timeframe::Daily),
    ] {
        let got = bars
            .get_bars(
                &taji_ibkr::contract::untyped(spelled).unwrap(),
                tf,
                now - 7 * 86_400,
                now,
            )
            .await
            .map(|b| (b.len(), b.first().cloned(), b.last().cloned()));
        println!("{name} {spelled} {got:?}");
    }
    let snap = tws
        .market_data_snapshot(front.contract.clone(), std::time::Duration::from_secs(5))
        .await;
    println!("5 snapshot {symbol} {snap:?}");
    let oi = taji_ibkr::data::open_interest(tws.as_ref(), front.contract.clone()).await;
    println!("6 open interest {symbol} {oi:?}");
    let head = tws
        .head_timestamp(front.contract, WhatToShow::Trades, TradingHours::Extended)
        .await;
    println!("7 head timestamp {symbol} {head:?}");
    client.disconnect().await;
}

/// A what-if on MNQ's front: a 1-lot buy limit 30 % under the snapshot's
/// last, on MNQ's 0.25 tick. IB's estimate, nothing placed.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn a_future_what_if_answers_an_estimate_and_places_nothing() {
    let Some((client, tws, accounts)) = paper(22, "future", "what_if").await else {
        return;
    };
    let front = taji_ibkr::data::future_contracts(tws.as_ref(), "MNQ")
        .await
        .expect("MNQ's contracts")
        .into_iter()
        .next()
        .expect("a front contract")
        .contract;
    let symbol = taji_ibkr::contract::spell(&front);
    let snap = tws
        .market_data_snapshot(front.clone(), std::time::Duration::from_secs(5))
        .await;
    let Some(last) = snap.as_ref().ok().and_then(|s| s.last) else {
        cell("future", "what_if", "SKIP no_last");
        client.disconnect().await;
        return;
    };
    let limit = (last * 0.7 / 0.25).floor() * 0.25;
    let order = ibapi::orders::Order {
        action: ibapi::orders::Action::Buy,
        total_quantity: 1.0,
        order_type: Some(ibapi::orders::OrderType::Limit),
        limit_price: Some(limit),
        account: accounts[0].clone(),
        transmit: true,
        ..ibapi::orders::Order::default()
    };
    let id = tws.next_order_id().await.expect("an id");
    let state = tws.what_if(id, front, order).await;
    read_cell("future", "what_if", &state);
    println!("what_if {symbol} LMT 1 @ {limit} (last {last}) {state:?}");
    client.disconnect().await;
}

/// NQ's front's option chain, the nearest standard expiry's strike nearest
/// the future's last, that contract's listing (its spelling back) and
/// snapshot. Reads only.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn the_paper_gateway_answers_a_future_option() {
    let Some((client, tws, _)) = paper(23, "future_option", "chains").await else {
        return;
    };
    let front = taji_ibkr::data::future_contracts(tws.as_ref(), "NQ")
        .await
        .expect("NQ's contracts")
        .into_iter()
        .next()
        .expect("a front contract")
        .contract;
    let future = taji_ibkr::contract::spell(&front);
    let chain = taji_ibkr::data::future_option_chain(
        tws.as_ref(),
        &taji_ibkr::contract::untyped(&future).unwrap(),
    )
    .await;
    read_cell("future_option", "chains", &chain);
    let rows: Vec<String> = chain
        .iter()
        .flat_map(|c| &c.rows)
        .take(8)
        .map(|r| {
            format!(
                "{} {} {} x{} {} strikes",
                r.trading_class,
                r.exchange,
                r.expiry,
                r.multiplier,
                r.strikes.len()
            )
        })
        .collect();
    println!("1 {future} chain {rows:?} {:?}", chain.as_ref().err());
    let last = tws
        .market_data_snapshot(front, std::time::Duration::from_secs(5))
        .await
        .ok()
        .and_then(|s| s.last);
    let Some(row) = chain
        .ok()
        .and_then(|c| c.rows.into_iter().find(|r| r.trading_class == "NQ"))
    else {
        client.disconnect().await;
        return;
    };
    let strike = row
        .strikes
        .iter()
        .copied()
        .min_by(|a, b| {
            (a - last.unwrap_or(*a))
                .abs()
                .total_cmp(&(b - last.unwrap_or(*b)).abs())
        })
        .expect("a strike");
    let symbol = format!("{future} C{strike}");
    let listed = taji_ibkr::contract::listing(
        tws.as_ref(),
        &taji_ibkr::contract::untyped(&symbol).unwrap(),
    )
    .await;
    println!(
        "2 {symbol} listing {:?}",
        listed.as_ref().map(|d| (
            taji_ibkr::contract::spell(&d.contract),
            d.contract.contract_id,
            d.contract.trading_class.clone(),
            d.contract.multiplier
        ))
    );
    if let Ok(d) = listed {
        let snap = tws
            .market_data_snapshot(d.contract, std::time::Duration::from_secs(5))
            .await;
        println!("3 {symbol} snapshot {snap:?}");
    }
    client.disconnect().await;
}

/// NQ's front future and the contracts a live chain streams of it: the two
/// calls nearest the future's last on the nearest NQ-class expiry. Reads only.
async fn nq_live_options(
    tws: &dyn Tws,
) -> Option<(taji_brokerage::Subject, Vec<taji_ibkr::data::ChainContract>)> {
    let front = taji_ibkr::data::future_contracts(tws, "NQ")
        .await
        .ok()?
        .into_iter()
        .next()?
        .contract;
    let future = taji_ibkr::contract::untyped(&taji_ibkr::contract::spell(&front)).ok()?;
    let chain = taji_ibkr::data::future_option_chain(tws, &future)
        .await
        .ok()?;
    let ask = taji_ibkr::data::ChainAsk {
        expiry: Some(chain.rows.iter().find(|r| r.trading_class == "NQ")?.expiry),
        right: Some(taji_brokerage::OptionRight::Call),
        strikes: Some(2),
        ..taji_ibkr::data::ChainAsk::default()
    };
    let (contracts, _) = taji_ibkr::data::future_option_contracts(tws, &future, &ask)
        .await
        .ok()?;
    Some((future, contracts))
}

/// A future option's 5 s bars: a bar, or the notice that refuses them.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn future_option_realtime_bars_answer_a_bar_or_a_notice() {
    let Some((client, tws, _)) = paper(25, "future_option", "live_bars").await else {
        return;
    };
    let Some((future, contracts)) = nq_live_options(tws.as_ref()).await else {
        cell("future_option", "live_bars", "SKIP no_chain");
        client.disconnect().await;
        return;
    };
    let first = contracts.into_iter().next().expect("a contract");
    let frames = tws
        .realtime_bars(first.contract, TradingHours::Extended)
        .await;
    let seen = first_frame(frames).await;
    frame_cell("future_option", "live_bars", &seen);
    println!("realtime_bars {future} {} {seen}", first.occ);
    client.disconnect().await;
}

/// A future's live chain: a quote stream on each of the two contracts
/// [`nq_live_options`] builds, a frame or the notice that refuses each.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn future_option_live_chain_answers_a_frame_or_a_notice() {
    let Some((client, tws, _)) = paper(26, "future_option", "live_chains").await else {
        return;
    };
    let Some((future, contracts)) = nq_live_options(tws.as_ref()).await else {
        cell("future_option", "live_chains", "SKIP no_chain");
        client.disconnect().await;
        return;
    };
    println!("{future} live chain of {} contracts", contracts.len());
    for c in contracts {
        let frames = tws.market_data_stream(c.contract, &[]).await;
        let seen = first_frame(frames).await;
        frame_cell("future_option", "live_chains", &seen);
        println!("market_data {} {seen}", c.occ);
    }
    client.disconnect().await;
}

/// Each contract-details ask the adapter makes for a held future option,
/// against what paper answers. Reads only. Walk 3c/3d:
/// `future_option_spelling` logged 200 on a held NQ call by conid and by its
/// fields.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper and a held future option"]
async fn held_future_option_lookups() {
    use ibapi::contracts::{Contract, SecurityType};
    let Some((client, tws, accounts)) = paper(24, "future_option", "held_lookups").await else {
        return;
    };
    let positions = tws.positions().await;
    read_cell("future_option", "held_lookups", &positions);
    let held: Vec<_> = positions
        .expect("positions")
        .into_iter()
        .filter(|p| p.contract.security_type == Some(SecurityType::FuturesOption))
        .collect();
    println!(
        "accounts {:?}, {} future option row(s)",
        tails(&accounts),
        held.len()
    );
    async fn ask(tws: &dyn Tws, label: &str, c: Contract) {
        println!(
            "  ASK {label}: conid {} symbol {:?} sec {:?} ltd {:?} strike {:?} right {:?} class {:?} exchange {:?} currency {:?} multiplier {:?}",
            c.contract_id,
            c.symbol,
            c.security_type,
            c.last_trade_date_or_contract_month,
            c.strike,
            c.right,
            c.trading_class,
            c.exchange,
            c.currency,
            c.multiplier
        );
        match tws.contract_details(c).await {
            Ok(rows) => {
                println!("    ANSWER {} row(s)", rows.len());
                for d in rows.iter().take(5) {
                    println!(
                        "    row conid {} local {:?} ltd {:?} contract_month {:?} under_conid {} exchange {:?} class {:?}",
                        d.contract.contract_id,
                        d.contract.local_symbol,
                        d.contract.last_trade_date_or_contract_month,
                        d.contract_month,
                        d.underlying_contract_id,
                        d.contract.exchange,
                        d.contract.trading_class
                    );
                }
            }
            Err(e) => println!("    ERROR {e}"),
        }
    }
    for p in held {
        let o = &p.contract;
        println!(
            "POSITION {} net {}: conid {} symbol {:?} local {:?} ltd {:?} strike {:?} right {:?} multiplier {:?} exchange {:?} primary {:?} currency {:?} class {:?} sec {:?}",
            tails(std::slice::from_ref(&p.account))[0],
            p.position,
            o.contract_id,
            o.symbol,
            o.local_symbol,
            o.last_trade_date_or_contract_month,
            o.strike,
            o.right,
            o.multiplier,
            o.exchange,
            o.primary_exchange,
            o.currency,
            o.trading_class,
            o.security_type
        );
        let by_conid = |exchange: &str| Contract {
            contract_id: o.contract_id,
            security_type: Some(SecurityType::FuturesOption),
            currency: "USD".into(),
            exchange: exchange.into(),
            ..Contract::default()
        };
        ask(
            tws.as_ref(),
            "1 conid, FOP, exchange \"\" (details_by_conid)",
            by_conid(""),
        )
        .await;
        ask(tws.as_ref(), "2 conid, FOP, exchange CME", by_conid("CME")).await;
        // Round 7's ask, as `future_option_spelling` builds it.
        let fields = |exchange: &str| Contract {
            symbol: o.symbol.clone(),
            security_type: Some(SecurityType::FuturesOption),
            last_trade_date_or_contract_month: o.last_trade_date_or_contract_month.clone(),
            strike: o.strike,
            right: o.right,
            trading_class: o.trading_class.clone(),
            exchange: exchange.into(),
            currency: "USD".into(),
            ..Contract::default()
        };
        ask(
            tws.as_ref(),
            "3 fields, exchange \"\" (round 7)",
            fields(""),
        )
        .await;
        ask(tws.as_ref(), "4 fields, exchange CME", fields("CME")).await;
        ask(
            tws.as_ref(),
            "5 the position's own contract as IB sent it",
            o.clone(),
        )
        .await;
        let mut multiplied = fields("");
        multiplied.multiplier = o.multiplier;
        ask(
            tws.as_ref(),
            "6 fields + multiplier, exchange \"\"",
            multiplied,
        )
        .await;
        // The resolver's ask, which places on paper: the future's YYYYMM.
        let mut month = fields("");
        month.last_trade_date_or_contract_month = o
            .last_trade_date_or_contract_month
            .as_ref()
            .and_then(|e| e.to_string().get(..6)?.parse().ok());
        ask(
            tws.as_ref(),
            "7 fields with YYYYMM (the resolver's shape)",
            month,
        )
        .await;
        // The underlying's conid off whichever ask above answered a row.
        let mut under = None;
        for c in [
            by_conid("CME"),
            by_conid(""),
            o.clone(),
            fields("CME"),
            fields(""),
        ] {
            if under.is_none() {
                under = tws
                    .contract_details(c)
                    .await
                    .ok()
                    .and_then(|rows| rows.first().map(|d| d.underlying_contract_id))
                    .filter(|id| *id != 0);
            }
        }
        match under {
            Some(under) => {
                let future = |exchange: &str| Contract {
                    contract_id: under,
                    security_type: Some(SecurityType::Future),
                    currency: "USD".into(),
                    exchange: exchange.into(),
                    ..Contract::default()
                };
                ask(
                    tws.as_ref(),
                    "8 the future by underlying_contract_id, exchange \"\"",
                    future(""),
                )
                .await;
                ask(
                    tws.as_ref(),
                    "9 the future by underlying_contract_id, exchange CME",
                    future("CME"),
                )
                .await;
            }
            None => println!("  8/9 skipped: no ask answered an underlying_contract_id"),
        }
        println!(
            "  future_option_spelling -> {:?}",
            taji_ibkr::contract::future_option_spelling(tws.as_ref(), o).await
        );
    }
    client.disconnect().await;
}

/// BTC on PAXOS: its details, 1m and daily bars over the last day asked as
/// `TRADES` and as `AGGTRADES` (the crypto page lists the one, ibapi's doc
/// the other), a snapshot and 20 s of `AGGTRADES` 5 s bars. Reads only.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn crypto_details_bars_and_snapshot() {
    let Some((client, tws, _)) = paper(40, "crypto", "instrument").await else {
        return;
    };
    let listed = listing(tws.as_ref(), &it("crypto:BTC/USD")).await;
    read_cell("crypto", "instrument", &listed);
    println!(
        "1 BTC/USD details {:?}",
        listed.as_ref().map(|d| (
            d.contract.contract_id,
            d.contract.exchange.to_string(),
            d.min_tick,
            d.min_size,
            d.size_increment,
            d.trading_hours.clone()
        ))
    );
    let Ok(details) = listed else {
        client.disconnect().await;
        return;
    };
    let btc = details.contract;
    for (size, duration) in [
        (BarSize::Min, IbDuration::days(1)),
        (BarSize::Day, IbDuration::days(2)),
    ] {
        for what in [WhatToShow::Trades, WhatToShow::AggTrades] {
            let bars = tws
                .historical_data(
                    btc.clone(),
                    size,
                    OffsetDateTime::from(taji_plugin::clock::system_now()),
                    duration,
                    what,
                    TradingHours::Extended,
                )
                .await
                .map(|b| (b.len(), b.first().cloned(), b.last().cloned()));
            println!("2 BTC/USD {size:?} {what:?} {bars:?}");
        }
    }
    let snap = tws
        .market_data_snapshot(btc.clone(), std::time::Duration::from_secs(5))
        .await;
    println!("3 BTC/USD snapshot {snap:?}");
    let frames = tws.realtime_bars(btc, TradingHours::Extended).await;
    println!("4 BTC/USD realtime_bars {}", first_frame(frames).await);
    client.disconnect().await;
}

/// A 0.001 BTC limit buy 30 % under the last and a $5 market buy, each on
/// every tif, through what-if: IB's estimate or its refusal, nothing placed.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn crypto_what_if_measures_the_tifs() {
    use ibapi::orders::TimeInForce as IbTimeInForce;
    let Some((client, tws, accounts)) = paper(41, "crypto", "what_if").await else {
        return;
    };
    let btc = listing(tws.as_ref(), &it("crypto:BTC/USD"))
        .await
        .expect("BTC's listing")
        .contract;
    let snap = tws
        .market_data_snapshot(btc.clone(), std::time::Duration::from_secs(5))
        .await;
    // A what-if needs no data permission: without a last (paper has no PAXOS
    // data, 354) the limit is a fixed $1,000, far under any BTC print, on the
    // 0.25 tick.
    let last = snap.as_ref().ok().and_then(|s| s.last);
    if last.is_none() {
        println!("no last on BTC/USD ({snap:?}): limits at 1000");
    }
    let limit = last.map_or(1000.0, |last| (last * 0.7 * 4.0).floor() / 4.0);
    let tifs = [
        IbTimeInForce::Day,
        IbTimeInForce::GoodTillCanceled,
        IbTimeInForce::GoodTillDate,
        IbTimeInForce::ImmediateOrCancel,
        IbTimeInForce::FillOrKill,
        IbTimeInForce::DayTillCanceled,
        IbTimeInForce::GoodTillCrossing,
        IbTimeInForce::Unknown("Minutes".into()),
    ];
    let mut answered = 0;
    for (shape, order_type, limit_price, qty, cash) in [
        ("LMT 0.001", "LMT", Some(limit), 0.001, None),
        ("MKT $5", "MKT", None, 0.0, Some(5.0)),
    ] {
        for tif in &tifs {
            let good_till_date = if *tif == IbTimeInForce::GoodTillDate {
                (taji_plugin::clock::now() + jiff::SignedDuration::from_hours(48))
                    .strftime("%Y%m%d-%H:%M:%S")
                    .to_string()
            } else {
                String::new()
            };
            let order = ibapi::orders::Order {
                action: ibapi::orders::Action::Buy,
                total_quantity: qty,
                cash_qty: cash,
                order_type: order_type.parse().ok(),
                limit_price,
                tif: tif.clone(),
                good_till_date,
                account: accounts[0].clone(),
                transmit: true,
                ..ibapi::orders::Order::default()
            };
            let id = tws.next_order_id().await.expect("an id");
            let state = tws.what_if(id, btc.clone(), order).await;
            answered += usize::from(state.is_ok());
            println!(
                "what_if BTC/USD {shape} {} (last {last:?}) {state:?}",
                tif.as_str()
            );
        }
    }
    cell(
        "crypto",
        "what_if",
        if answered > 0 {
            "PASS"
        } else {
            "REFUSED error"
        },
    );
    client.disconnect().await;
}

/// SPX on CBOE: its details, daily and 1m bars, a snapshot (last and close,
/// no bid or ask) and 20 s of `TRADES` 5 s bars. Reads only.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn index_details_bars_and_snapshot() {
    let Some((client, tws, _)) = paper(42, "index", "instrument").await else {
        return;
    };
    let listed = listing(tws.as_ref(), &it("index:$SPX.X")).await;
    read_cell("index", "instrument", &listed);
    println!(
        "1 $SPX.X details {:?}",
        listed.as_ref().map(|d| (
            d.contract.contract_id,
            d.contract.exchange.to_string(),
            d.min_tick,
            d.market_rule_ids.clone()
        ))
    );
    let Ok(details) = listed else {
        client.disconnect().await;
        return;
    };
    let spx = details.contract;
    let now = taji_plugin::clock::now().as_second();
    let bars = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default());
    for tf in [Timeframe::Daily, Timeframe::OneMinute] {
        let got = bars
            .get_bars(&it("index:$SPX.X"), tf, now - 4 * 86_400, now)
            .await
            .map(|b| (b.len(), b.first().cloned(), b.last().cloned()));
        println!("2 $SPX.X {tf:?} {got:?}");
    }
    let snap = tws
        .market_data_snapshot(spx.clone(), std::time::Duration::from_secs(5))
        .await;
    println!("3 $SPX.X snapshot {snap:?}");
    let frames = tws.realtime_bars(spx, TradingHours::Extended).await;
    println!("4 $SPX.X realtime_bars {}", first_frame(frames).await);
    client.disconnect().await;
}

/// Whether a bar starting at `t` (UTC seconds) is on Taji's grid: 5m and 30m
/// on whole clock marks; 1h and 4h counted from the session open, ET minutes
/// for a stock (09:30 regular, 04:00 extended), an option, an index and a
/// future (Globex 18:00), the UTC day for a pair.
fn on_grid(class: &str, extended: bool, tf: Timeframe, t: i64) -> bool {
    let et = jiff::Timestamp::from_second(t)
        .unwrap()
        .in_tz("America/New_York")
        .unwrap();
    let minute = i64::from(et.hour()) * 60 + i64::from(et.minute());
    let period = match tf {
        Timeframe::FiveMinute => 5,
        Timeframe::ThirtyMinute => 30,
        Timeframe::OneHour => 60,
        _ => 240,
    };
    let anchor = match (class, extended) {
        ("forex" | "crypto", _) => return t % (period * 60) == 0,
        ("future", _) => 18 * 60,
        ("equity", true) => 4 * 60,
        _ if period < 60 => 0,
        _ => 9 * 60 + 30,
    };
    et.second() == 0 && (minute - anchor).rem_euclid(period) == 0
}

/// One `TIER` line: the adapter's own raw pull (the hub's path) at a native
/// tier over a recent full week, read back off its pages so IB's stamps stay
/// as sent (`parse_bars` snaps a bar off the UTC hour in a debug build's
/// `enforce_canonical` assert), the rows, the first bar and the distinct
/// starts in ET.
async fn tier_line(
    bars: &taji_ibkr::IbkrBars,
    (class, symbol, subject): (&str, &str, &taji_brokerage::Subject),
    (session, extended): (&str, bool),
    tf: (Timeframe, &str),
    (start, end): (i64, i64),
) {
    let (timeframe, name) = tf;
    let wire = if extended {
        EquitySession::Extended
    } else {
        EquitySession::Regular
    };
    let head = format!("TIER {class} {symbol} {name} {session}");
    let pull = bars
        .get_bars_session_raw(
            subject,
            timeframe,
            start,
            end,
            taji_types::Adjustment::Split,
            wire,
        )
        .expect("a raw pull")
        .await;
    let raw = match pull {
        Ok(raw) => raw,
        Err(e) => {
            note(&format!(
                "{head} refusal={}",
                e.to_string().replace('\n', " ")
            ));
            return;
        }
    };
    let mut times = std::collections::BTreeSet::new();
    for page in &raw.pages {
        let page: Value = serde_json::from_slice(page).expect("a page");
        for bar in page["bars"].as_array().expect("bars") {
            let t = bar["time"].as_i64().expect("a time");
            if (start..end).contains(&t) {
                times.insert(t);
            }
        }
    }
    let et = |t: i64| {
        jiff::Timestamp::from_second(t)
            .unwrap()
            .in_tz("America/New_York")
            .unwrap()
    };
    let starts: std::collections::BTreeSet<String> = times
        .iter()
        .map(|t| et(*t).strftime("%H:%M").to_string())
        .collect();
    let starts: Vec<_> = starts.into_iter().take(6).collect();
    let first = times.first().map_or("-".into(), |t| {
        et(*t).strftime("%Y-%m-%d %H:%M").to_string()
    });
    let grid = times
        .iter()
        .all(|t| on_grid(class, extended, timeframe, *t));
    note(&format!(
        "{head} rows={} first={first} starts={} grid={}",
        times.len(),
        starts.join(","),
        if grid { "on" } else { "off" }
    ));
}

/// Which native tiers IB serves on Taji's grid: the adapter's own
/// `get_bars_session` for 5m, 30m, 1h and 4h over the last full Monday to
/// Friday, one liquid symbol per class. Reads only.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn native_tiers_on_tajis_grid() {
    let Some((client, tws, _)) = paper(55, "bars", "native_tiers").await else {
        return;
    };
    let now = et_now();
    let back = (i64::from(now.weekday().to_sunday_zero_offset()) + 1) % 7;
    let saturday = now.date() - jiff::Span::new().days(back);
    let at = |days: i64, h: i8, m: i8| {
        (saturday - jiff::Span::new().days(days))
            .at(h, m, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second()
    };
    let end = at(0, 0, 0);
    // The adapter's 15 s identical-ask check ignores the hours, so the
    // extended pull ends a second earlier than the regular one.
    let end_of = |extended: bool| end - i64::from(extended);
    // A start at the first bar of a session ends the paging in one request.
    let (rth_open, ext_open, globex_open) = (at(5, 9, 30), at(5, 4, 0), at(6, 12, 0));
    let bars = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default());
    let tiers = [
        (Timeframe::FiveMinute, "5m"),
        (Timeframe::ThirtyMinute, "30m"),
        (Timeframe::OneHour, "1h"),
        (Timeframe::FourHour, "4h"),
    ];
    let equity = it("equity:AAPL");
    let index = it("index:$SPX.X");
    let forex = it("forex:EUR/USD");
    let crypto = it("crypto:BTC/USD");
    let option = near_call(tws.as_ref()).await.0;
    let option_symbol = format!("option:{}", option.local_symbol.replace(' ', ""));
    let option_item = it(&option_symbol);
    let front = taji_ibkr::data::future_contracts(tws.as_ref(), "MES")
        .await
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .map(|d| taji_ibkr::contract::spell(&d.contract));
    let future = front
        .as_deref()
        .and_then(|s| taji_ibkr::contract::untyped(s).ok());
    for (class, symbol, subject, session, extended, open) in [
        ("equity", "AAPL", Some(&equity), "regular", false, rth_open),
        ("equity", "AAPL", Some(&equity), "extended", true, ext_open),
        (
            "option",
            option_symbol.as_str(),
            Some(&option_item),
            "regular",
            false,
            rth_open,
        ),
        ("index", "$SPX.X", Some(&index), "rth", false, rth_open),
        (
            "future",
            front.as_deref().unwrap_or("MES"),
            future.as_ref(),
            "globex",
            false,
            globex_open,
        ),
        ("forex", "EUR/USD", Some(&forex), "day", false, globex_open),
        (
            "crypto",
            "BTC/USD",
            Some(&crypto),
            "day",
            false,
            globex_open,
        ),
    ] {
        for tf in tiers {
            match subject {
                Some(subject) => {
                    tier_line(
                        &bars,
                        (class, symbol, subject),
                        (session, extended),
                        tf,
                        (open, end_of(extended)),
                    )
                    .await;
                }
                None => note(&format!(
                    "TIER {class} {symbol} {} {session} refusal=no contract",
                    tf.1
                )),
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn eur_usd_answers_midpoint_bars_with_no_volume() {
    let Some((client, tws, _)) = paper(54, "forex", "bars").await else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    let bars = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default());
    for tf in [Timeframe::Daily, Timeframe::OneMinute] {
        let got = bars
            .get_bars(&it("forex:EUR/USD"), tf, now - 4 * 86_400, now)
            .await;
        read_cell("forex", "bars", &got);
        let got = got.expect("forex bars");
        let volume: Decimal = got.iter().map(|b| b.volume).sum();
        println!("EUR/USD {tf:?}: {} bars, volume {volume}", got.len());
    }
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn matching_symbols_answers_crypto_and_index() {
    let Some((client, tws, _)) = paper(43, "crypto", "search").await else {
        return;
    };
    let mut first = None;
    for pattern in ["BTC", "SPX"] {
        let found = tws.matching_symbols(pattern.into()).await.map(|rows| {
            rows.iter()
                .map(|d| {
                    format!(
                        "{} {} {} {} {}",
                        d.contract.symbol,
                        d.contract.security_type.as_ref().map_or("", |t| t.as_str()),
                        d.contract.exchange,
                        d.contract.primary_exchange,
                        d.contract.currency
                    )
                })
                .collect::<Vec<_>>()
        });
        println!("matching_symbols {pattern} {found:?}");
        first.get_or_insert(found);
    }
    read_cell("crypto", "search", &first.expect("asked"));
    client.disconnect().await;
}

// The data products the walk's `parity` and `account` phases read, through
// the crate's own reads.

/// IB's STK statistics ticks, as the hub asks them.
const STATS: &[&str] = &[
    "165", "233", "236", "411", "100", "101", "105", "106", "232", "375", "293", "294", "295",
];

/// AAPL's `generic` ticks over two seconds: a PASS on a tick of a `want`
/// type (named as ibapi's `TickType` debug-prints it), else the refusal or a
/// SKIP.
async fn ticks_cell(
    tws: &dyn Tws,
    class: &str,
    word: &str,
    generic: &'static [&'static str],
    done: &'static [ibapi::contracts::tick_types::TickType],
    want: &[&str],
) {
    let contract = listing(tws, &it("equity:AAPL"))
        .await
        .expect("AAPL")
        .contract;
    let ticks = tws
        .market_data_ticks(contract, generic, taji_ibkr::data::TICKS_WAIT, done)
        .await;
    match &ticks {
        Ok(t)
            if !t.iter().any(|tick| {
                let tick = format!("{tick:?}");
                want.iter()
                    .any(|w| tick.contains(&format!("tick_type: {w},")))
            }) =>
        {
            cell(class, word, &format!("SKIP no_{}_tick", want.join("_or_")));
        }
        other => read_cell(class, word, other),
    }
    println!("{word} AAPL {generic:?} {ticks:?}");
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn statistics_answers_its_generic_ticks() {
    let Some((client, tws, _)) = paper(44, "equity", "statistics").await else {
        return;
    };
    ticks_cell(
        tws.as_ref(),
        "equity",
        "statistics",
        STATS,
        &[],
        &["Low13Week", "AvgVolume", "TradeCount", "Shortable"],
    )
    .await;
    client.disconnect().await;
}

/// The underlying's option ticks (27 to 30 over generic 100 and 101): a SKIP where the
/// plan or the hour sends none.
#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn statistics_answers_option_volume_and_open_interest() {
    let Some((client, tws, _)) = paper(56, "equity", "statistics_options").await else {
        return;
    };
    ticks_cell(
        tws.as_ref(),
        "equity",
        "statistics_options",
        &["100", "101"],
        &[],
        &[
            "OptionCallVolume",
            "OptionPutVolume",
            "OptionCallOpenInterest",
            "OptionPutOpenInterest",
        ],
    )
    .await;
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn imbalance_answers_auction_ticks() {
    let Some((client, tws, _)) = paper(45, "equity", "imbalance").await else {
        return;
    };
    ticks_cell(
        tws.as_ref(),
        "equity",
        "imbalance",
        &["225"],
        &[],
        &["AuctionImbalance", "RegulatoryImbalance"],
    )
    .await;
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn status_answers_the_halted_tick() {
    use ibapi::contracts::tick_types::TickType;
    let Some((client, tws, _)) = paper(46, "equity", "status").await else {
        return;
    };
    ticks_cell(
        tws.as_ref(),
        "equity",
        "status",
        &[],
        &[TickType::Halted, TickType::DelayedHalted],
        &["Halted", "DelayedHalted"],
    )
    .await;
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn corporate_actions_answers_ib_dividends() {
    use ibapi::contracts::tick_types::TickType;
    let Some((client, tws, _)) = paper(47, "equity", "corporate_actions").await else {
        return;
    };
    ticks_cell(
        tws.as_ref(),
        "equity",
        "corporate_actions",
        &["456"],
        &[TickType::IbDividends],
        &["IbDividends"],
    )
    .await;
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn volatility_bars_answer_a_week() {
    let Some((client, tws, _)) = paper(48, "equity", "volatility").await else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    let bars = taji_ibkr::data::stat_bars(
        tws.as_ref(),
        &taji_ibkr::Pacer::default(),
        &it("equity:AAPL"),
        WhatToShow::HistoricalVolatility,
        now - 7 * 86_400,
        now,
    )
    .await;
    read_cell("equity", "volatility", &bars);
    println!("HISTORICAL_VOLATILITY AAPL {bars:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn histogram_answers_a_week() {
    let Some((client, tws, _)) = paper(49, "equity", "histogram").await else {
        return;
    };
    let rows = taji_ibkr::data::histogram(tws.as_ref(), &it("equity:AAPL"), BarSize::Week).await;
    read_cell("equity", "histogram", &rows);
    println!("histogram AAPL week {rows:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn news_answers_providers_and_headlines() {
    let Some((client, tws, _)) = paper(50, "equity", "news").await else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    let news =
        taji_ibkr::data::news(tws.as_ref(), &it("equity:AAPL"), now - 7 * 86_400, now, 5).await;
    read_cell("equity", "news", &news);
    println!("news AAPL {news:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn earnings_answers_wsh_events() {
    let Some((client, tws, _)) = paper(51, "equity", "earnings").await else {
        return;
    };
    let events = taji_ibkr::data::earnings(tws.as_ref(), &it("equity:AAPL")).await;
    read_cell("equity", "earnings", &events);
    println!("earnings AAPL {events:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn screener_answers_a_scan() {
    let Some((client, tws, _)) = paper(52, "equity", "screener").await else {
        return;
    };
    let rows = taji_ibkr::data::screener(
        tws.as_ref(),
        InstrumentClass::Equity,
        "TOP_PERC_GAIN",
        &[],
        10,
    )
    .await;
    read_cell("equity", "screener", &rows);
    println!("screener TOP_PERC_GAIN {rows:?}");
    client.disconnect().await;
}

#[tokio::test]
#[ignore = "needs IB Gateway logged into paper"]
async fn positions_read_the_book() {
    let Some(p) = Paper::open("account", "positions").await else {
        return;
    };
    let rows = p.broker.positions("", "").await;
    read_cell("account", "positions", &rows);
    println!("positions {rows:?}");
    p.close().await;
}

// The order words: each through `IbkrBroker`, as `plugins/ibkr/scripts/ibkr_walk.py`'s `order`,
// `option`, `future_order`, `fop` and `crypto` phases send them.

/// The client ids order tests take, one each, above every read's.
static NEXT_ID: AtomicI32 = AtomicI32::new(200);

fn utc_now() -> jiff::Timestamp {
    taji_plugin::clock::now()
}

/// Now inside 09:30–15:00 ET: an algo's hour never wraps past the close, and
/// an off-hours refusal is not paper's answer.
fn algo_hour() -> bool {
    (9 * 60 + 30..15 * 60).contains(&et_minute())
}

fn iso(t: jiff::Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Each algo over the hour from now, its members Taji's; the adapter spells
/// the times in the form IB takes on the order's class.
fn algo(strategy: &str) -> Value {
    let start = utc_now().as_second();
    let window = |more: Value| {
        let mut body = json!({"strategy": strategy, "start_utc": start, "end_utc": start + 3_600});
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        body
    };
    match strategy {
        "adaptive" => json!({"strategy": strategy, "priority": "normal"}),
        "vwap" | "twap" => window(json!({})),
        "percent_of_volume" => window(json!({"volume_share": "0.1"})),
        // IB requires maxPctVol on these two (441, 2026-09-30).
        "arrival_price" => window(json!({"max_volume_share": "0.1"})),
        "close_price" => {
            json!({"strategy": strategy, "max_volume_share": "0.1", "start_utc": start})
        }
        "dark_ice" => window(json!({"display_size": "1"})),
        "ad" | "accu_distr" => window(json!({"component_size": "1", "interval_secs": 60})),
        "pct_vol_px" => window(json!({"volume_share": "0.1", "volume_share_change": "0.1",
                                      "min_volume_share": "0.1", "max_volume_share": "0.2"})),
        "pct_vol_sz" | "pct_vol_tm" => {
            window(json!({"start_volume_share": "0.1", "end_volume_share": "0.2"}))
        }
        other => panic!("no members for {other}"),
    }
}

/// What the walks' evidence says IB answers.
#[derive(Debug, Clone, Copy)]
enum Expect {
    /// Acked, then cancelled.
    Rest,
    /// Refused with this code (`validate` for the intent's own refusal).
    Refused(&'static str),
    /// Either; no evidence pins it.
    Either,
}

/// IBKR's half of a [`Session`].
struct Ib(Arc<dyn Tws>);

impl Venue for Ib {
    fn provider() -> &'static str {
        "ibkr"
    }

    fn code_of(why: &str) -> String {
        code_of(why)
    }

    async fn still_open(&self, key: &str) -> bool {
        !open_rows(self.0.as_ref(), key).await.is_empty()
    }
}

/// IB's open rows of `key` and its members (`<key>:tp`, `<key>:sl`).
async fn open_rows(tws: &dyn Tws, key: &str) -> Vec<OrderData> {
    tws.all_open_orders()
        .await
        .expect("open orders")
        .into_iter()
        .filter_map(|row| match row {
            Orders::OpenOrder(data)
                if data.order.order_ref == key
                    || data
                        .order
                        .order_ref
                        .strip_prefix(key)
                        .is_some_and(|m| m.starts_with(':')) =>
            {
                Some(data)
            }
            _ => None,
        })
        .collect()
}

/// One order test's [`Session`] on the paper account under a fresh client id.
struct Paper {
    s: Session<Ib>,
    client: Arc<ibapi::Client>,
    tws: Arc<dyn Tws>,
}

impl std::ops::Deref for Paper {
    type Target = Session<Ib>;

    fn deref(&self) -> &Session<Ib> {
        &self.s
    }
}

impl Paper {
    async fn open(class: &'static str, word: &'static str) -> Option<Self> {
        let id = base_client_id() + NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (client, tws, accounts) = dial(id, class, word).await?;
        let broker = Arc::new(
            IbkrBroker::start(tws.clone(), accounts[0].clone())
                .await
                .expect("the broker"),
        );
        let s = Session::open(Ib(tws.clone()), broker, "ibkr_paper_live", class, word).await;
        Some(Self { s, client, tws })
    }

    /// As [`Paper::open`], a SKIP unless `LIVE_FILLS=1`.
    async fn open_fills(class: &'static str, word: &'static str) -> Option<Self> {
        if !fills() {
            cell(class, word, "SKIP LIVE_FILLS_unset");
            return None;
        }
        Self::open(class, word).await
    }

    /// [`Session::close`], then the client.
    async fn close(self) {
        self.s.close().await;
        self.client.disconnect().await;
    }

    async fn net(&self, instrument: &str) -> Decimal {
        self.broker
            .positions("", "")
            .await
            .expect("positions")
            .into_iter()
            .filter(|p| p.instrument_id == instrument)
            .map(|p| p.side_quantity)
            .sum()
    }

    /// Place, IB's answer, cancel, report.
    async fn rest(&self, kind: Value, basis: Basis, expect: Expect) {
        let mut w = self.place(kind, basis).await;
        let answer = w.answer().await;
        let end = w.cancel().await;
        self.report(&answer, &end, expect);
    }

    /// The CELL, then the evidence's check.
    fn report(&self, answer: &Result<String, String>, end: &str, expect: Expect) {
        match answer {
            Err(why) => {
                let code = Ib::code_of(why);
                self.cell(&format!("REFUSED {code}"));
                match expect {
                    Expect::Rest => panic!("{} refused: {why}", self.word),
                    Expect::Refused(c) => assert_eq!(code, c, "{why}"),
                    Expect::Either => {}
                }
            }
            Ok(state) => {
                assert_eq!(end, "canceled", "{} read {state}, ended {end}", self.word);
                self.cell("PASS");
                if let Expect::Refused(c) = expect {
                    panic!("{} acked ({state}) where IB refused {c}", self.word);
                }
            }
        }
    }

    async fn open_rows(&self, key: &str) -> Vec<OrderData> {
        open_rows(self.tws.as_ref(), key).await
    }

    /// As [`Paper::open_rows`], read up to three times 2 s apart until one
    /// lists.
    async fn echo(&self, key: &str) -> Vec<OrderData> {
        for _ in 0..3 {
            let rows = self.open_rows(key).await;
            if !rows.is_empty() {
                return rows;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        Vec::new()
    }

    /// Place, IB's echo of `words` (each of `unechoed` noted, not required),
    /// cancel, report.
    async fn echoes(
        &self,
        kind: Value,
        basis: Basis,
        words: &[&str],
        unechoed: &[&str],
        expect: Expect,
    ) {
        let mut w = self.place(kind, basis).await;
        let answer = w.answer().await;
        let mut missing = Vec::new();
        if answer.is_ok() {
            let rows = self.echo(&w.key).await;
            let got: Vec<&str> = rows
                .iter()
                .find(|r| r.order.order_ref == w.key)
                .map(|r| {
                    taji_ibkr::exec::echoed(&r.order)
                        .into_iter()
                        .map(taji_brokerage::ConstraintWord::wire)
                        .collect()
                })
                .unwrap_or_default();
            println!("{} echoes {got:?}", self.word);
            for word in words {
                if !got.contains(word) {
                    if unechoed.contains(word) {
                        println!("{}: {word} sent, not echoed", self.word);
                    } else {
                        missing.push(*word);
                    }
                }
            }
        }
        let end = w.cancel().await;
        assert!(missing.is_empty(), "IB echoes no {missing:?}");
        self.report(&answer, &end, expect);
    }

    /// Place, move the limit (`stop` false) or the stop to `to` through
    /// `replace_order`, read IB's echo at it, cancel, report.
    async fn reprices(&self, kind: Value, basis: Basis, to: f64, stop: bool, expect: Expect) {
        let mut w = self.place(kind, basis).await;
        let answer = w.answer().await;
        let mut moved = true;
        let mut seen = Vec::new();
        if answer.is_ok() {
            let (limit, stop_px) = if stop {
                (None, Some(dec(to)))
            } else {
                (Some(dec(to)), None)
            };
            let req = ReplaceRequest::new(None, limit, stop_px).expect("a move");
            let ack = self.broker.replace_order("", &w.key, &req).await;
            println!("{} replace {ack:?}", self.word);
            moved = false;
            for _ in 0..30 {
                let at = |p: Option<f64>| p.is_some_and(|p| (p - to).abs() < 1e-6);
                let rows = self.open_rows(&w.key).await;
                seen = rows
                    .iter()
                    .map(|r| {
                        let o = &r.order;
                        (o.limit_price, o.aux_price, o.trail_stop_price)
                    })
                    .collect();
                if rows.iter().any(|r| {
                    at(r.order.limit_price) || at(r.order.aux_price) || at(r.order.trail_stop_price)
                }) {
                    moved = true;
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        let end = w.cancel().await;
        assert!(
            moved,
            "{} did not move to {to}: (limit, aux, trail stop) {seen:?}",
            self.word
        );
        self.report(&answer, &end, expect);
    }

    /// A market-like order under `LIVE_FILLS=1`: filled within 60 s, else
    /// cancelled and a panic.
    async fn fill(&self, kind: Value, ref_price: f64) -> OrderSnapshot {
        assert!(fills(), "a fill outside LIVE_FILLS=1");
        let mut w = self.send(kind, ref_price, None).await;
        if let Some(why) = &w.refused {
            panic!("{} fill refused: {why}", self.word);
        }
        for _ in 0..60 {
            if let Ok(s) = self.broker.order_status("", &w.key).await
                && s.state == "filled"
            {
                w.open = false;
                return s;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let end = w.cancel().await;
        panic!("{} did not fill in 60 s (ended {end})", self.word);
    }

    async fn equity_last(&self, symbol: &str) -> f64 {
        daily_close(&self.tws, symbol).await
    }
}

/// The last daily close of `symbol`, read once a run: an identical history
/// ask within 15 s is a pacing violation.
async fn daily_close(tws: &Arc<dyn Tws>, symbol: &str) -> f64 {
    static CLOSES: Mutex<BTreeMap<String, f64>> = Mutex::new(BTreeMap::new());
    if let Some(close) = CLOSES.lock().unwrap().get(symbol) {
        return *close;
    }
    let now = utc_now().as_second();
    let close = taji_ibkr::IbkrBars::new(tws.clone(), Arc::default())
        .get_bars(
            &taji_ibkr::contract::untyped(symbol).unwrap(),
            Timeframe::Daily,
            now - 10 * 86_400,
            now,
        )
        .await
        .expect("daily bars")
        .last()
        .expect("a daily close")
        .close;
    let close = taji_types::px::to_f64(close);
    CLOSES.lock().unwrap().insert(symbol.into(), close);
    close
}

/// One test per word: `$body` runs on `$p`, an open [`Paper`] (a SKIP
/// without a Gateway), which closes after it.
macro_rules! order_test {
    ($name:ident, $class:literal, $word:expr, |$p:ident| $body:block) => {
        order_test!($name, $class, $word, open, |$p| $body);
    };
    ($name:ident, $class:literal, $word:expr, $open:ident, |$p:ident| $body:block) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        #[ignore = "needs IB Gateway logged into paper"]
        async fn $name() {
            let Some($p) = Paper::$open($class, $word).await else {
                return;
            };
            $body
            $p.close().await;
        }
    };
}

// Equity, on AAPL at its last daily close.

fn equity(exec: Value, tif: Value) -> Value {
    json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "1",
        "entry": exec, "tif": tif}})
}

/// `kind`'s inner object with `more` merged in.
fn with(mut kind: Value, more: Value) -> Value {
    let inner = kind
        .as_object_mut()
        .and_then(|m| m.values_mut().next())
        .and_then(Value::as_object_mut)
        .expect("a kind");
    inner.extend(more.as_object().expect("an object").clone());
    kind
}

fn px(last: f64, k: f64) -> String {
    format!("{:.2}", last * k)
}

/// A buy limit at 0.5x with `constraints`.
fn half_limit(last: f64, constraints: Value) -> Value {
    with(
        equity(json!({"Limit": px(last, 0.5)}), json!("Day")),
        json!({"constraints": constraints}),
    )
}

/// Paper's open-order read echoes these as defaults though they are sent
/// (2026-09-30; `imbalance_only` 2026-10-01).
const UNECHOED: &[&str] = &[
    "randomize_size",
    "randomize_price",
    "discretionary_to_limit",
    "post_to_ats",
    "imbalance_only",
];

macro_rules! equity_rest {
    ($name:ident, $word:literal, $expect:expr, |$last:ident| $kind:expr) => {
        order_test!($name, "equity", $word, |p| {
            let $last = p.equity_last("AAPL").await;
            p.rest($kind, Basis::Last($last), $expect).await;
        });
    };
}

macro_rules! equity_echo {
    ($name:ident, $word:literal, $words:expr, $expect:expr, |$last:ident| $kind:expr) => {
        equity_echo!($name, $word, $words, UNECHOED, $expect, |$last| $kind);
    };
    ($name:ident, $word:literal, $words:expr, $unechoed:expr, $expect:expr, |$last:ident| $kind:expr) => {
        order_test!($name, "equity", $word, |p| {
            let $last = p.equity_last("AAPL").await;
            p.echoes($kind, Basis::Last($last), $words, $unechoed, $expect)
                .await;
        });
    };
}

/// The order stream wakes the arm's reconcile: a wake within 2 s of a guarded
/// limit's place, and of its cancel.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs IB Gateway logged into paper"]
async fn push_wake() {
    let id = base_client_id() + NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let Some((client, tws, accounts)) = dial(id, "equity", "push_wake").await else {
        return;
    };
    let broker = IbkrBroker::start(tws.clone(), accounts[0].clone())
        .await
        .expect("the broker");
    let mut wakes = broker.wakes();
    let s = Session::open(
        Ib(tws.clone()),
        Arc::new(broker),
        "ibkr_paper_live",
        "equity",
        "push_wake",
    )
    .await;
    let p = Paper { s, client, tws };
    let last = p.equity_last("AAPL").await;
    let kind = equity(json!({"Limit": px(last, 0.5)}), json!("Day"));
    while wakes.try_recv().is_ok() {}
    let within = Duration::from_secs(2);
    let (mut w, placed) = tokio::join!(
        p.place(kind, Basis::Last(last)),
        tokio::time::timeout(within, wakes.recv())
    );
    w.answer().await.expect("the limit rests");
    while wakes.try_recv().is_ok() {}
    let (end, canceled) = tokio::join!(w.cancel(), tokio::time::timeout(within, wakes.recv()));
    assert_eq!(end, "canceled");
    let woke = placed.is_ok() && canceled.is_ok();
    p.cell(if woke { "PASS" } else { "FAIL" });
    assert!(woke, "place woke: {placed:?}, cancel woke: {canceled:?}");
    drop(w);
    p.close().await;
}

// The place's snapshot names IB's perm id as the order's native id (else
// `order_status` does within 5 s), and `order_status` names the same.
order_test!(native_id, "equity", "native_id", |p| {
    let last = p.equity_last("AAPL").await;
    let kind = equity(json!({"Limit": px(last, 0.5)}), json!("Day"));
    guard(&kind, Basis::Last(last));
    let intent = OrderIntent {
        intent_id: taji_plugin::ids::mint("intent"),
        account: p.account.clone(),
        source: OrderSource::Human,
        ref_price: dec(last),
        ref_price_asof: utc_now(),
        kind: serde_json::from_value(kind).expect("a Taji kind"),
        hedge_ref: None,
    };
    let placed = p.broker.place_order("", &intent).await;
    let mut w = taji_live::Placed {
        s: &p.s,
        key: intent.intent_id.to_string(),
        refused: placed.as_ref().err().map(ToString::to_string),
        open: placed.is_ok(),
    };
    let placed = placed.expect("the limit rests");
    let named = |n: Option<String>| n.filter(|n| n.parse::<i64>().is_ok_and(|n| n != 0));
    let at_place = named(placed.native_id);
    let mut native = at_place.clone();
    for _ in 0..20 {
        if native.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        native = named(
            p.broker
                .order_status("", &w.key)
                .await
                .ok()
                .and_then(|s| s.native_id),
        );
    }
    let read = p
        .broker
        .order_status("", &w.key)
        .await
        .ok()
        .and_then(|s| s.native_id);
    note(&format!(
        "native_id: at place {at_place:?}, within 5 s {native:?}, order_status {read:?}"
    ));
    let end = w.cancel().await;
    let ok = native.is_some() && read == native && end == "canceled";
    p.cell(if ok { "PASS" } else { "FAIL" });
    assert!(native.is_some(), "no perm id within 5 s of the place");
    assert_eq!(read, native, "order_status names the place's native id");
    assert_eq!(end, "canceled");
    drop(w);
});

equity_rest!(equity_limit_day, "limit_day", Expect::Rest, |last| equity(
    json!({"Limit": px(last, 0.5)}),
    json!("Day")
));
equity_rest!(equity_limit_gtc, "limit_gtc", Expect::Rest, |last| equity(
    json!({"Limit": px(last, 0.6)}),
    json!("Gtc")
));
equity_rest!(equity_stop, "stop", Expect::Rest, |last| equity(
    json!({"Stop": px(last, 1.5)}),
    json!("Day")
));
equity_rest!(
    equity_stop_limit,
    "stop_limit",
    Expect::Rest,
    |last| equity(
        json!({"StopLimit": {"stop": px(last, 1.5), "limit": px(last, 1.55)}}),
        json!("Day")
    )
);
equity_rest!(
    equity_trailing_stop_amount,
    "trailing_stop_amount",
    Expect::Rest,
    |last| with(
        equity(
            json!({"TrailingStop": {"Amount": px(last, 0.5)}}),
            json!("Day")
        ),
        json!({"side": "Sell"})
    )
);
equity_rest!(
    equity_trailing_stop_percent,
    "trailing_stop_percent",
    Expect::Rest,
    |last| with(
        equity(json!({"TrailingStop": {"Percent": "50"}}), json!("Day")),
        json!({"side": "Sell"})
    )
);
equity_rest!(equity_loc, "loc", Expect::Either, |last| equity(
    json!({"Loc": px(last, 0.5)}),
    json!("Day")
));
order_test!(equity_loo, "equity", "loo", |p| {
    if et_minute() >= 9 * 60 + 28 && et_minute() < 16 * 60 {
        p.cell("SKIP after_09:28_ET");
    } else {
        let last = p.equity_last("AAPL").await;
        let kind = equity(json!({"Loo": px(last, 0.5)}), json!("Day"));
        p.rest(kind, Basis::Last(last), Expect::Either).await;
    }
});
equity_rest!(equity_gtd_date, "gtd_date", Expect::Rest, |last| equity(
    json!({"Limit": px(last, 0.5)}),
    json!({"Gtd": (et_now().date() + jiff::Span::new().days(1)).to_string()})
));
order_test!(equity_ioc, "equity", "ioc", |p| {
    // IB acks an IOC, then cancels it unfilled (off hours it holds it for
    // the open): the end alone is checked.
    let last = p.equity_last("AAPL").await;
    let mut w = p
        .place(
            equity(json!({"Limit": px(last, 0.5)}), json!("Ioc")),
            Basis::Last(last),
        )
        .await;
    let answer = w.answer().await;
    let end = w.cancel().await;
    p.report(&answer.map(|_| end.clone()), &end, Expect::Rest);
});
equity_rest!(equity_extended, "extended", Expect::Rest, |last| with(
    equity(json!({"Limit": px(last, 0.5)}), json!("Day")),
    json!({"session": "extended"})
));
equity_rest!(equity_24h, "24h", Expect::Either, |last| with(
    equity(json!({"Limit": px(last, 0.5)}), json!("Day")),
    json!({"session": "24h"})
));
equity_rest!(equity_all_or_none, "all_or_none", Expect::Rest, |last| {
    half_limit(last, json!({"all_or_none": true}))
});
equity_rest!(
    equity_activate,
    "activate",
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"activate": [{"symbol": "AAPL", "predicate": "Gte", "price": px(last, 1.5), "join": "And"}]})
    )
);
equity_rest!(equity_activate_at, "activate_at", Expect::Rest, |last| {
    half_limit(
        last,
        json!({"activate_at": iso(utc_now() + jiff::SignedDuration::from_hours(1))}),
    )
});
equity_rest!(equity_route_nyse, "route", Expect::Refused("201"), |last| {
    half_limit(last, json!({"route": "NYSE"}))
});
// IB's display size is a multiple of the lot (201 at 1), 2026-09-30.
equity_rest!(
    equity_show_only,
    "show_only",
    Expect::Refused("201"),
    |last| half_limit(last, json!({"show_only": "1"}))
);
equity_rest!(
    equity_non_display,
    "non_display",
    Expect::Refused("201"),
    |last| half_limit(last, json!({"non_display": true, "route": "ISLAND"}))
);
equity_rest!(
    equity_discretionary_price,
    "discretionary_price",
    Expect::Rest,
    |last| half_limit(last, json!({"discretionary_price": "0.05"}))
);
equity_rest!(equity_dtc, "dtc", Expect::Rest, |last| equity(
    json!({"Limit": px(last, 0.5)}),
    json!("Dtc")
));
order_test!(equity_gtd_instant, "equity", "gtd_instant", |p| {
    // IB refuses an instant before the next open: noon ET of the next
    // weekday at least an hour off.
    let last = p.equity_last("AAPL").await;
    let now = et_now();
    let mut noon = now
        .with()
        .time(jiff::civil::time(12, 0, 0, 0))
        .build()
        .expect("noon");
    while matches!(
        noon.weekday(),
        jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
    ) || noon < &now + jiff::SignedDuration::from_hours(1)
    {
        noon = noon.tomorrow().expect("a day");
    }
    let kind = equity(
        json!({"Limit": px(last, 0.5)}),
        json!({"Gtd": iso(noon.timestamp())}),
    );
    p.rest(kind, Basis::Last(last), Expect::Rest).await;
});
order_test!(
    equity_trailing_stop_limit,
    "equity",
    "trailing_stop_limit",
    |p| {
        // IB trails a buy's stop down to the price plus the trail at once: a
        // move up reads back at IB's own price (2026-10-01), so the move is
        // down.
        let last = p.equity_last("AAPL").await;
        let kind = equity(
            json!({"TrailingStopLimit": {"trail": {"Percent": "50"}, "limit_offset": "0.05"}}),
            json!("Day"),
        );
        p.reprices(
            kind,
            Basis::Last(last),
            (last * 1.4 * 100.0).round() / 100.0,
            true,
            Expect::Rest,
        )
        .await;
    }
);
order_test!(equity_mit, "equity", "mit", |p| {
    let last = p.equity_last("AAPL").await;
    let kind = equity(json!({"Mit": px(last, 0.5)}), json!("Day"));
    p.reprices(
        kind,
        Basis::Last(last),
        (last * 0.45 * 100.0).round() / 100.0,
        true,
        Expect::Rest,
    )
    .await;
});
order_test!(equity_lit, "equity", "lit", |p| {
    let last = p.equity_last("AAPL").await;
    let kind = equity(
        json!({"Lit": {"trigger": px(last, 0.5), "limit": px(last, 0.55)}}),
        json!("Day"),
    );
    p.reprices(
        kind,
        Basis::Last(last),
        (last * 0.52 * 100.0).round() / 100.0,
        false,
        Expect::Rest,
    )
    .await;
});
order_test!(equity_replace, "equity", "replace", |p| {
    let last = p.equity_last("AAPL").await;
    let kind = equity(json!({"Limit": px(last, 0.5)}), json!("Day"));
    p.reprices(
        kind,
        Basis::Last(last),
        (last * 0.55 * 100.0).round() / 100.0,
        false,
        Expect::Rest,
    )
    .await;
});

/// Never: AAPL trading a billion shares in a day.
fn never() -> Value {
    json!({"symbol": "AAPL", "predicate": "Gte", "volume": 1_000_000_000})
}

equity_echo!(
    equity_activate_volume,
    "activate_volume",
    &["activate_volume"],
    Expect::Rest,
    |last| half_limit(last, json!({"activate": [never()]}))
);
equity_echo!(
    equity_activate_change,
    "activate_change",
    &["activate_change"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"activate": [{"symbol": "AAPL", "predicate": "Gte", "percent": "50"}]})
    )
);
equity_echo!(
    equity_activate_margin,
    "activate_margin",
    &["activate_margin"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"activate": [{"predicate": "Lte", "cushion": 1}]})
    )
);
equity_echo!(
    equity_activate_fill,
    "activate_fill",
    &["activate_fill"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"activate": [{"symbol": "AAPL", "class": "Equity"}]})
    )
);
equity_echo!(
    equity_activate_trigger,
    "activate_trigger",
    &["activate", "trigger"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"activate": [{"symbol": "AAPL", "predicate": "Gte", "price": px(last, 1.5), "trigger": "last"}]})
    )
);
equity_echo!(
    equity_trigger,
    "trigger",
    &["trigger"],
    Expect::Rest,
    |last| {
        with(
            equity(json!({"Stop": px(last, 0.5)}), json!("Day")),
            json!({"side": "Sell", "constraints": {"trigger": "last"}}),
        )
    }
);
equity_echo!(
    equity_rules,
    "rules_cancel",
    &["activate_volume", "rules_cancel", "rules_outside_rth"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"activate": [never()], "rules_cancel": true, "rules_outside_rth": true})
    )
);
equity_echo!(
    equity_min_qty,
    "min_qty",
    &["min_qty"],
    Expect::Refused("10256"),
    |last| half_limit(last, json!({"min_qty": 1}))
);
equity_echo!(
    equity_sweep_to_fill,
    "sweep_to_fill",
    &["sweep_to_fill"],
    Expect::Rest,
    |last| half_limit(last, json!({"sweep_to_fill": true}))
);
equity_echo!(
    equity_not_held,
    "not_held",
    &["not_held"],
    Expect::Refused("10297"),
    |last| half_limit(last, json!({"not_held": true}))
);
// IB takes an active window on a scale or AD order alone (201): the intent
// refuses a plain limit's.
equity_rest!(
    equity_active,
    "active",
    Expect::Refused("validate"),
    |last| {
        let now = utc_now();
        with(
            equity(json!({"Limit": px(last, 0.5)}), json!("Gtc")),
            json!({"constraints": {"active": {
            "start": iso(now), "end": iso(now + jiff::SignedDuration::from_hours(1))}}}),
        )
    }
);
equity_echo!(
    equity_inactive,
    "inactive",
    &["inactive"],
    Expect::Rest,
    |last| half_limit(last, json!({"inactive": true}))
);
equity_echo!(
    equity_randomize,
    "randomize",
    &["randomize_size", "randomize_price"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"randomize_size": true, "randomize_price": true})
    )
);
equity_echo!(
    equity_discretionary_to_limit,
    "discretionary_to_limit",
    &["discretionary_to_limit"],
    Expect::Rest,
    |last| half_limit(last, json!({"discretionary_to_limit": true}))
);
equity_echo!(
    equity_price_mgmt,
    "price_mgmt",
    &["price_mgmt"],
    Expect::Rest,
    |last| half_limit(last, json!({"price_mgmt": true}))
);
equity_echo!(
    equity_marketable_to_bbo,
    "marketable_to_bbo",
    &["marketable_to_bbo"],
    Expect::Refused("201"),
    |last| half_limit(last, json!({"marketable_to_bbo": true}))
);
equity_echo!(
    equity_post_to_ats,
    "post_to_ats",
    &["post_to_ats"],
    Expect::Rest,
    |last| half_limit(last, json!({"post_to_ats": 5}))
);
// IB keeps a duration on a GTD alone (10272).
equity_echo!(
    equity_duration_secs,
    "duration_secs",
    &["duration_secs"],
    Expect::Rest,
    |last| with(
        equity(
            json!({"Limit": px(last, 0.5)}),
            json!({"Gtd": (et_now().date() + jiff::Span::new().days(1)).to_string()})
        ),
        json!({"constraints": {"duration_secs": 60}})
    )
);
order_test!(equity_imbalance_only, "equity", "imbalance_only", |p| {
    // IB takes no closing-auction order after 15:50 ET.
    if et_minute() >= 15 * 60 + 50 && et_minute() < 16 * 60 + 30 {
        p.cell("SKIP after_15:50_ET");
    } else {
        let last = p.equity_last("AAPL").await;
        let kind = with(
            equity(json!({"Loc": px(last, 0.5)}), json!("Day")),
            json!({"constraints": {"imbalance_only": true}}),
        );
        p.echoes(
            kind,
            Basis::Last(last),
            &["imbalance_only"],
            UNECHOED,
            Expect::Rest,
        )
        .await;
    }
});

// The pegs, each a buy capped at a limit 0.5x.
equity_echo!(
    equity_peg_best,
    "peg_best",
    &["peg"],
    Expect::Rest,
    |last| half_limit(last, json!({"peg": "best"}))
);
equity_echo!(
    equity_peg_best_offset_amount,
    "peg_best_offset_amount",
    &["peg", "peg_offset"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"peg": "best", "peg_offset": {"Amount": "0.01"}})
    )
);
equity_echo!(
    equity_peg_best_offset_percent,
    "peg_best_offset_percent",
    &["peg", "peg_offset"],
    Expect::Rest,
    |last| half_limit(last, json!({"peg": "best", "peg_offset": {"Percent": "1"}}))
);
equity_echo!(equity_peg_mid, "peg_mid", &["peg"], Expect::Rest, |last| {
    half_limit(last, json!({"peg": "mid"}))
});
// SMART PEG MID's offset rides as aux_price and reads back 0 (2026-09-30).
equity_echo!(
    equity_peg_mid_offset,
    "peg_mid_offset",
    &["peg", "peg_offset"],
    &["peg_offset"],
    Expect::Rest,
    |last| half_limit(
        last,
        json!({"peg": "mid", "peg_offset": {"Amount": "0.01"}})
    )
);
equity_echo!(
    equity_peg_market,
    "peg_market",
    &["peg", "peg_offset"],
    Expect::Refused("387"),
    |last| half_limit(
        last,
        json!({"peg": "market", "peg_offset": {"Amount": "0.01"}})
    )
);
equity_echo!(
    equity_peg_best_passive,
    "peg_best_passive",
    &["peg", "peg_offset"],
    Expect::Refused("387"),
    |last| half_limit(
        last,
        json!({"peg": "best_passive", "peg_offset": {"Amount": "0.01"}})
    )
);
equity_echo!(
    equity_peg_ibkrats_best,
    "peg_ibkrats_best",
    &["peg", "peg_offset", "peg_compete_size", "not_held"],
    Expect::Refused("201"),
    |last| half_limit(
        last,
        json!({"route": "IBKRATS", "peg": "best", "peg_compete_size": 1, "peg_offset": {"Amount": "0.01"}})
    )
);
equity_echo!(
    equity_peg_ibkrats_mid,
    "peg_ibkrats_mid",
    &["peg", "peg_offset", "peg_offset_half", "not_held"],
    Expect::Refused("201"),
    |last| half_limit(
        last,
        json!({"route": "IBKRATS", "peg": "mid", "peg_offset": {"Amount": "0.01"}, "peg_offset_half": "0.005"})
    )
);
order_test!(equity_peg_bench, "equity", "peg_bench", |p| {
    // A bench peg reads back no peg (2026-09-30).
    let last = p.equity_last("AAPL").await;
    let spy = daily_close(&p.tws, "SPY").await;
    let kind = half_limit(
        last,
        json!({"peg": {"bench": {"symbol": "SPY", "start": px(last, 0.5),
            "reference": format!("{spy:.2}"), "change": "0.01", "reference_change": "1"}}}),
    );
    p.echoes(kind, Basis::Last(last), &["peg"], &["peg"], Expect::Rest)
        .await;
});
equity_echo!(equity_scale, "scale", &["scale"], Expect::Rest, |last| {
    half_limit(
        last,
        json!({"scale": {"level_size": 1, "increment": "0.01"}}),
    )
});

macro_rules! equity_algo {
    ($name:ident, $algo:literal) => {
        order_test!($name, "equity", concat!("algo_", $algo), |p| {
            if algo_hour() {
                let last = p.equity_last("AAPL").await;
                let kind = half_limit(
                    last,
                    json!({"algo": algo($algo)}),
                );
                p.echoes(kind, Basis::Last(last), &["algo"], UNECHOED, Expect::Rest)
                    .await;
            } else {
                p.cell("SKIP outside_09:30-15:00_ET");
            }
        });
    };
}

equity_algo!(equity_algo_adaptive, "adaptive");
equity_algo!(equity_algo_vwap, "vwap");
equity_algo!(equity_algo_twap, "twap");
equity_algo!(equity_algo_percent_of_volume, "percent_of_volume");
equity_algo!(equity_algo_arrival_price, "arrival_price");
equity_algo!(equity_algo_close_price, "close_price");
equity_algo!(equity_algo_dark_ice, "dark_ice");
equity_algo!(equity_algo_ad, "ad");
equity_algo!(equity_algo_accu_distr, "accu_distr");
equity_algo!(equity_algo_pct_vol_px, "pct_vol_px");
equity_algo!(equity_algo_pct_vol_sz, "pct_vol_sz");
equity_algo!(equity_algo_pct_vol_tm, "pct_vol_tm");

order_test!(equity_preview, "equity", "preview", |p| {
    let last = p.equity_last("AAPL").await;
    let kind = equity(json!({"Limit": px(last, 0.5)}), json!("Day"));
    guard(&kind, Basis::Last(last));
    let preview = preview(&p, kind, last).await;
    p.preview_cell(&preview);
});

async fn preview(
    p: &Paper,
    kind: Value,
    ref_price: f64,
) -> Result<taji_brokerage::OrderPreview, taji_brokerage::BrokerageError> {
    let intent = OrderIntent {
        intent_id: taji_plugin::ids::mint("intent"),
        account: "ibkr_paper_live".into(),
        source: OrderSource::Human,
        ref_price: dec(ref_price),
        ref_price_asof: utc_now(),
        kind: serde_json::from_value(kind).expect("a Taji kind"),
        hedge_ref: None,
    };
    p.broker.preview_order("", &intent).await
}

impl Paper {
    /// A what-if's answer: IB's estimate (paper's carries no commission on an
    /// option, 2026-10-01) or its refusal.
    fn preview_cell(
        &self,
        preview: &Result<taji_brokerage::OrderPreview, taji_brokerage::BrokerageError>,
    ) {
        println!("{} {preview:?}", self.word);
        match preview {
            Ok(_) => self.cell("PASS"),
            Err(e) => self.cell(&format!("REFUSED {}", code_of(&e.to_string()))),
        }
    }
}

fn pair(last: f64) -> Value {
    json!({"qty": "1", "take": px(last, 2.0), "stop": {"price": px(last, 0.4)}})
}

fn bracket(last: f64, more: Value) -> Value {
    with(
        json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "1",
            "entry": {"Limit": px(last, 0.5)}, "tif": "Day", "exits": [pair(last)]}}),
        more,
    )
}

equity_rest!(equity_bracket, "bracket", Expect::Rest, |last| bracket(
    last,
    json!({})
));
equity_rest!(equity_oto, "oto", Expect::Rest, |last| json!({"Order": {
    "instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "1",
    "entry": {"Limit": px(last, 0.5)}, "tif": "Day",
    "exits": [{"qty": "1", "stop": pair(last)["stop"]}]}}));
// The session rides the entry and the take-profit; the stop rests for the
// regular session.
equity_rest!(equity_bracket_24h, "bracket_24h", Expect::Either, |last| {
    bracket(last, json!({"session": "24h"}))
});

/// Place a group, read each member's echo with `read`, cancel, report.
async fn grouped(p: &Paper, kind: Value, basis: Basis, read: impl Fn(&[OrderData])) {
    let mut w = p.place(kind, basis).await;
    let answer = w.answer().await;
    if answer.is_ok() {
        let rows = p.echo(&w.key).await;
        for r in &rows {
            println!(
                "{} {:?} oca {:?} {:?} adjust {:?}",
                r.order.order_ref,
                r.order.order_type,
                r.order.oca_group,
                r.order.oca_type,
                r.order.adjusted_order_type
            );
        }
        read(&rows);
    }
    let end = w.cancel().await;
    p.report(&answer, &end, Expect::Rest);
}

order_test!(equity_bracket_adjust, "equity", "adjust", |p| {
    let last = p.equity_last("AAPL").await;
    let mut kind = bracket(last, json!({}));
    kind["Order"]["exits"][0]["stop"]["adjust"] = json!({"at": px(last, 0.45),
        "to": {"TrailingStop": {"stop": px(last, 0.4), "trail": {"Percent": "10"}}}});
    grouped(&p, kind, Basis::Last(last), |rows| {
        let sl = rows
            .iter()
            .find(|r| r.order.order_ref.ends_with(":sl"))
            .expect("the :sl member");
        let words: Vec<&str> = taji_ibkr::exec::echoed(&sl.order)
            .into_iter()
            .map(taji_brokerage::ConstraintWord::wire)
            .collect();
        assert!(words.contains(&"adjust"), "the :sl echoes {words:?}");
        assert!(
            sl.order
                .adjusted_order_type
                .as_ref()
                .is_some_and(|t| t.as_str().contains("TRAIL")),
            "adjusted to {:?}",
            sl.order.adjusted_order_type
        );
    })
    .await;
});

macro_rules! equity_oca {
    ($name:ident, $mode:literal, $ib:ident) => {
        order_test!($name, "equity", concat!("oca_", $mode), |p| {
            let last = p.equity_last("AAPL").await;
            let kind = bracket(last, json!({"oca": $mode}));
            grouped(&p, kind, Basis::Last(last), |rows| {
                let exits: Vec<_> = rows
                    .iter()
                    .filter(|r| r.order.order_ref.ends_with(":tp") || r.order.order_ref.ends_with(":sl"))
                    .collect();
                assert_eq!(exits.len(), 2, "both exits listed");
                assert!(
                    exits
                        .iter()
                        .all(|r| r.order.oca_type == ibapi::orders::OcaType::$ib),
                    "both exits {}",
                    stringify!($ib)
                );
            })
            .await;
        });
    };
}

equity_oca!(
    equity_oca_reduce_with_block,
    "reduce_with_block",
    ReduceWithBlock
);
equity_oca!(
    equity_oca_reduce_non_block,
    "reduce_non_block",
    ReduceWithoutBlock
);

// Equity fills, under LIVE_FILLS=1 in RTH, each sold back in its test.

/// Buy 1 AAPL at the market, run `held` while it is held, sell it.
async fn round_trip<F: std::future::Future<Output = ()>>(p: &Paper, held: impl FnOnce(f64) -> F) {
    let last = p.equity_last("AAPL").await;
    let buy = equity(json!("Market"), json!("Day"));
    guard(&buy, Basis::Last(last));
    let filled = p.fill(buy, last).await;
    println!("{} bought {:?}", p.word, filled.legs);
    held(last).await;
    p.fill(
        with(
            equity(json!("Market"), json!("Day")),
            json!({"side": "Sell"}),
        ),
        last,
    )
    .await;
}

macro_rules! in_rth {
    ($p:ident, $body:block) => {
        if rth() {
            $body
        } else {
            $p.cell("SKIP outside_RTH");
        }
    };
}

order_test!(equity_market, "equity", "market", open_fills, |p| {
    in_rth!(p, {
        round_trip(&p, |_| async {}).await;
        p.cell("PASS");
    });
});

macro_rules! equity_oco {
    ($name:ident, $word:literal, $oca:expr, $expect:expr) => {
        order_test!($name, "equity", $word, open_fills, |p| {
            in_rth!(p, {
                let p = &p;
                round_trip(p, |last| async move {
                    let mut kind = json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}},
                        "side": "Sell", "qty": "1", "exits": [pair(last)], "tif": "Day"}});
                    if let Some(mode) = $oca {
                        kind["Order"]["exits"][0]["oca"] = json!(mode);
                    }
                    p.rest(kind, Basis::Last(last), $expect).await;
                })
                .await;
            });
        });
    };
}

equity_oco!(equity_oco, "oco", None::<&str>, Expect::Rest);
equity_oco!(
    equity_oco_reduce_with_block,
    "oco_reduce_with_block",
    Some("reduce_with_block"),
    Expect::Either
);
equity_oco!(
    equity_oco_reduce_non_block,
    "oco_reduce_non_block",
    Some("reduce_non_block"),
    Expect::Either
);

order_test!(equity_moc, "equity", "moc", open_fills, |p| {
    // IB takes no MOC cancel after 15:50 ET: one placed 15:40–15:44 and not
    // cancelled by 15:48 is offset by a sell MOC.
    if (15 * 60 + 40..15 * 60 + 45).contains(&et_minute()) {
        let last = p.equity_last("AAPL").await;
        let mut w = p.send(equity(json!("Moc"), json!("Day")), last, None).await;
        let answer = w.answer().await;
        let end = w.cancel().await;
        if end != "canceled" {
            let offset = with(equity(json!("Moc"), json!("Day")), json!({"side": "Sell"}));
            let _ = p.send(offset, last, None).await;
            panic!("the MOC ended {end}: offset by a sell MOC");
        }
        p.report(&answer, &end, Expect::Rest);
    } else {
        p.cell("SKIP outside_15:40-15:44_ET");
    }
});

order_test!(equity_notional, "equity", "notional", open_fills, |p| {
    // IB refuses `cashQty` on a stock (10244): $25 goes out as whole shares
    // at the ref price.
    in_rth!(p, {
        let symbol = std::env::var("LIVE_NOTIONAL_SYMBOL").unwrap_or_else(|_| "F".into());
        let close = p.equity_last(&symbol).await;
        let whole = Decimal::from((25.0 / close).floor() as i64);
        let before = p.net(&symbol).await;
        let buy = json!({"Order": {"instrument": {"Equity": {"symbol": symbol}}, "side": "Buy", "qty": "0",
            "entry": "Market", "tif": "Day", "notional": "25"}});
        p.fill(buy, close).await;
        let bought = p.net(&symbol).await - before;
        let sell = json!({"Order": {"instrument": {"Equity": {"symbol": symbol}}, "side": "Sell",
            "qty": bought.to_string(), "entry": "Market", "tif": "Day"}});
        p.fill(sell, close).await;
        assert_eq!(
            bought, whole,
            "$25 of {symbol} at {close} buys {whole} whole shares"
        );
        p.cell("PASS");
    });
});

order_test!(equity_fractional, "equity", "fractional", open_fills, |p| {
    // IB refuses a fractional stock size over the API (10243): the adapter
    // refuses it unsent.
    let last = p.equity_last("AAPL").await;
    let mut w = p
        .send(
            with(equity(json!("Market"), json!("Day")), json!({"qty": "0.5"})),
            last,
            None,
        )
        .await;
    let answer = w.answer().await;
    let end = w.cancel().await;
    assert!(
        answer.as_ref().is_err_and(|why| why.contains("fractional")),
        "{answer:?}"
    );
    p.report(&answer, &end, Expect::Refused("unsent"));
});

order_test!(equity_short, "equity", "short", open_fills, |p| {
    in_rth!(p, {
        let last = p.equity_last("AAPL").await;
        let before = p.net("AAPL").await;
        if before > Decimal::ZERO {
            p.cell("SKIP AAPL_held_long");
        } else {
            let sell = with(
                equity(json!("Market"), json!("Day")),
                json!({"side": "Sell", "effect": "Open"}),
            );
            p.fill(sell, last).await;
            let short = p.net("AAPL").await;
            p.fill(
                with(
                    equity(json!("Market"), json!("Day")),
                    json!({"effect": "Close"}),
                ),
                last,
            )
            .await;
            assert_eq!(short, before - Decimal::ONE, "a bare SELL opens the short");
            p.cell("PASS");
        }
    });
});

order_test!(equity_mtl, "equity", "mtl", open_fills, |p| {
    in_rth!(p, {
        let last = p.equity_last("AAPL").await;
        p.fill(equity(json!("Mtl"), json!("Day")), last).await;
        p.fill(
            with(
                equity(json!("Market"), json!("Day")),
                json!({"side": "Sell"}),
            ),
            last,
        )
        .await;
        p.cell("PASS");
    });
});

// Options, on the AAPL call nearest the last on the first expiry 30 days out,
// at its anchor (mid, else IB's model price, else computed at 0.3 vol).

#[derive(Debug, Clone)]
struct OptionCtx {
    expiry: Date,
    strike: f64,
    anchor: f64,
    under: f64,
    strikes: Vec<f64>,
}

/// Read once a run.
async fn option_ctx(tws: &dyn Tws) -> Option<OptionCtx> {
    static CTX: Mutex<Option<Option<OptionCtx>>> = Mutex::new(None);
    if let Some(ctx) = CTX.lock().unwrap().clone() {
        return ctx;
    }
    use taji_ibkr::data::{ChainAsk, chain, chain_contracts};
    let frame = chain_contracts(tws, "AAPL", &ChainAsk::default())
        .await
        .expect("the chain");
    let month = et_now().date() + jiff::Span::new().days(30);
    let expiry = *frame
        .expirations
        .iter()
        .find(|d| **d >= month)
        .expect("an expiry 30 days out");
    let calls = ChainAsk {
        expiry: Some(expiry),
        right: Some(taji_brokerage::OptionRight::Call),
        ..ChainAsk::default()
    };
    let frame = chain_contracts(tws, "AAPL", &calls)
        .await
        .expect("the contracts");
    let under = frame.underlying_last.expect("AAPL's last");
    let strikes: Vec<f64> = frame.contracts.iter().map(|c| c.strike).collect();
    let strike = strikes
        .iter()
        .copied()
        .min_by(|a, b| (a - under).abs().total_cmp(&(b - under).abs()))
        .expect("a strike");
    let one = ChainAsk {
        strike_min: taji_types::px::from_f64(strike),
        strike_max: taji_types::px::from_f64(strike),
        ..calls
    };
    let anchor = chain(tws, "AAPL", &one)
        .await
        .expect("the call")
        .contracts
        .first()
        .and_then(|c| c.anchor);
    println!("option {expiry} C{strike} anchor {anchor:?} under {under}");
    let ctx = anchor.map(|anchor| OptionCtx {
        expiry,
        strike,
        anchor,
        under,
        strikes,
    });
    *CTX.lock().unwrap() = Some(ctx.clone());
    ctx
}

/// AAPL options quote in pennies under $3, nickels at or above.
fn tick(p: f64) -> f64 {
    let unit = if p < 3.0 { 0.01 } else { 0.05 };
    ((p / unit).round() * unit).max(0.01)
}

fn opx(anchor: f64, k: f64) -> String {
    format!("{:.2}", tick(anchor * k))
}

fn call(c: &OptionCtx, strike: f64) -> Value {
    json!({"Option": {"root": "AAPL", "expiry": c.expiry.to_string(),
           "strike": strike.to_string(), "right": "Call"}})
}

/// A spread leg on the `strike` call, its instrument the contract's item.
fn leg(c: &OptionCtx, strike: f64, side: &str, effect: &str) -> Value {
    let call = serde_json::from_value(call(c, strike)).expect("an option");
    let item = taji_brokerage::Subject::Instrument(call).to_string();
    json!({"instrument": item, "side": side, "effect": effect, "ratio": 1})
}

/// One order on the `strike` call.
fn option(c: &OptionCtx, strike: f64, side: &str, effect: &str, more: Value) -> Value {
    with(
        json!({"Order": {"instrument": call(c, strike), "side": side, "effect": effect,
               "qty": "1"}}),
        more,
    )
}

fn single(c: &OptionCtx, exec: Value, tif: Value) -> Value {
    option(
        c,
        c.strike,
        "Buy",
        "Open",
        json!({"entry": exec, "tif": tif}),
    )
}

fn option_limit(c: &OptionCtx, constraints: Value) -> Value {
    with(
        single(c, json!({"Limit": opx(c.anchor, 0.5)}), json!("Day")),
        json!({"constraints": constraints}),
    )
}

macro_rules! option_test {
    ($name:ident, $word:literal, |$p:ident, $c:ident| $body:block) => {
        order_test!($name, "option", $word, |$p| {
            match option_ctx($p.tws.as_ref()).await {
                Some($c) => $body,
                None => $p.cell("SKIP no_anchor"),
            }
        });
    };
}

macro_rules! option_rest {
    ($name:ident, $word:literal, $expect:expr, |$c:ident| $kind:expr) => {
        option_test!($name, $word, |p, $c| {
            p.rest($kind, Basis::Last($c.anchor), $expect).await;
        });
    };
}

macro_rules! option_echo {
    ($name:ident, $word:literal, $words:expr, $expect:expr, |$c:ident| $kind:expr) => {
        option_test!($name, $word, |p, $c| {
            p.echoes($kind, Basis::Last($c.anchor), $words, UNECHOED, $expect)
                .await;
        });
    };
}

option_rest!(option_limit_day, "limit_day", Expect::Rest, |c| single(
    &c,
    json!({"Limit": opx(c.anchor, 0.5)}),
    json!("Day")
));
option_test!(option_replace, "replace", |p, c| {
    let kind = single(&c, json!({"Limit": opx(c.anchor, 0.6)}), json!("Gtc"));
    let to: f64 = opx(c.anchor, 0.55).parse().unwrap();
    p.reprices(kind, Basis::Last(c.anchor), to, false, Expect::Rest)
        .await;
});
option_rest!(option_stop, "stop", Expect::Rest, |c| single(
    &c,
    json!({"Stop": opx(c.anchor, 1.5)}),
    json!("Day")
));
option_rest!(option_stop_limit, "stop_limit", Expect::Rest, |c| single(
    &c,
    json!({"StopLimit": {"stop": opx(c.anchor, 1.5), "limit": opx(c.anchor, 1.55)}}),
    json!("Day")
));
option_rest!(
    option_trailing_stop_percent,
    "trailing_stop_percent",
    Expect::Rest,
    |c| single(&c, json!({"TrailingStop": {"Percent": "50"}}), json!("Day"))
);
option_rest!(option_gtd_instant, "gtd_instant", Expect::Rest, |c| single(
    &c,
    json!({"Limit": opx(c.anchor, 0.5)}),
    json!({"Gtd": iso(utc_now() + jiff::SignedDuration::from_hours(2))})
));
option_rest!(option_ioc, "ioc", Expect::Rest, |c| single(
    &c,
    json!({"Limit": opx(c.anchor, 0.5)}),
    json!("Ioc")
));
option_rest!(option_fok, "fok", Expect::Rest, |c| single(
    &c,
    json!({"Limit": opx(c.anchor, 0.5)}),
    json!("Fok")
));
option_rest!(option_dtc, "dtc", Expect::Rest, |c| single(
    &c,
    json!({"Limit": opx(c.anchor, 0.5)}),
    json!("Dtc")
));
option_rest!(option_extended, "extended", Expect::Rest, |c| with(
    single(&c, json!({"Limit": opx(c.anchor, 0.5)}), json!("Day")),
    json!({"session": "extended"})
));

option_test!(option_vol, "vol", |p, c| {
    // IB prices a VOL order itself: at 0.01 vol its limit rests far under.
    let kind = single(
        &c,
        json!({"Vol": {"volatility": "0.01", "per": "annual"}}),
        json!("Day"),
    );
    let mut w = p.place(kind, Basis::Last(c.anchor)).await;
    let answer = w.answer().await;
    if answer.is_ok() {
        let rows = p.echo(&w.key).await;
        let limit = rows.first().and_then(|r| r.order.limit_price);
        println!(
            "VOL echo volatility {:?} limit {limit:?} (anchor {})",
            rows.first().map(|r| r.order.volatility),
            c.anchor
        );
    }
    let end = w.cancel().await;
    p.report(&answer, &end, Expect::Rest);
});
option_test!(option_vol_hedged, "vol_hedged", |p, c| {
    let kind = single(
        &c,
        json!({"Vol": {"volatility": "0.01", "per": "annual", "continuous": true, "reference": "nbbo",
            "stock_range": {"lower": format!("{:.2}", c.under * 0.5), "upper": format!("{:.2}", c.under * 1.5)},
            "hedge": {"exec": "Market"}}}),
        json!("Day"),
    );
    guard(&kind, Basis::Last(c.anchor));
    let mut w = p.send(kind, c.anchor, Some(c.under)).await;
    let answer = w.answer().await;
    let end = w.cancel().await;
    p.report(&answer, &end, Expect::Either);
});
option_echo!(
    option_block,
    "block",
    &["block"],
    Expect::Refused("117"),
    |c| option_limit(&c, json!({"block": true}))
);
option_test!(option_delta_hedge, "delta_hedge", |p, c| {
    let kind = option_limit(&c, json!({"delta_hedge": true}));
    guard(&kind, Basis::Last(c.anchor));
    let mut w = p.send(kind, c.anchor, Some(c.under)).await;
    let answer = w.answer().await;
    let end = w.cancel().await;
    p.report(&answer, &end, Expect::Either);
});
option_echo!(
    option_algo_balance_impact_risk,
    "algo_balance_impact_risk",
    &["algo"],
    Expect::Rest,
    |c| option_limit(
        &c,
        json!({"algo": {"strategy": "balance_impact_risk", "max_volume_share": "0.1",
            "risk_aversion": "neutral", "force_completion": false}})
    )
);
option_echo!(
    option_algo_min_impact,
    "algo_min_impact",
    &["algo"],
    Expect::Rest,
    |c| option_limit(
        &c,
        json!({"algo": {"strategy": "min_impact", "max_volume_share": "0.1"}})
    )
);

fn far_activate(c: &OptionCtx) -> Value {
    json!([{"symbol": "AAPL", "predicate": "Gte", "price": format!("{:.2}", c.under * 2.0), "join": "And"}])
}

option_echo!(
    option_activate,
    "activate",
    &["activate"],
    Expect::Rest,
    |c| option_limit(&c, json!({"activate": far_activate(&c)}))
);
option_echo!(
    option_activate_at,
    "activate_at",
    &["activate_at"],
    Expect::Rest,
    |c| option_limit(
        &c,
        json!({"activate_at": iso(utc_now() + jiff::SignedDuration::from_hours(1))})
    )
);
option_echo!(option_trigger, "trigger", &["trigger"], Expect::Rest, |c| {
    option_limit(&c, json!({"trigger": "last"}))
});
option_echo!(
    option_rules,
    "rules_cancel",
    &["rules_cancel", "rules_outside_rth"],
    Expect::Rest,
    |c| option_limit(
        &c,
        json!({"activate": far_activate(&c), "rules_cancel": true, "rules_outside_rth": true})
    )
);
option_echo!(
    option_peg_best_offset,
    "peg_best_offset",
    &["peg", "peg_offset"],
    Expect::Rest,
    |c| option_limit(&c, json!({"peg": "best", "peg_offset": {"Amount": "0.05"}}))
);
option_echo!(option_min_qty, "min_qty", &["min_qty"], Expect::Rest, |c| {
    option_limit(&c, json!({"min_qty": 1}))
});
option_echo!(
    option_not_held,
    "not_held",
    &["not_held"],
    Expect::Refused("10297"),
    |c| option_limit(&c, json!({"not_held": true}))
);
option_rest!(option_active, "active", Expect::Refused("validate"), |c| {
    let now = utc_now();
    with(
        single(&c, json!({"Limit": opx(c.anchor, 0.5)}), json!("Gtc")),
        json!({"constraints": {"active": {
            "start": iso(now), "end": iso(now + jiff::SignedDuration::from_hours(1))}}}),
    )
});
option_echo!(
    option_inactive,
    "inactive",
    &["inactive"],
    Expect::Rest,
    |c| option_limit(&c, json!({"inactive": true}))
);
option_echo!(
    option_randomize,
    "randomize",
    &["randomize_size", "randomize_price"],
    Expect::Rest,
    |c| option_limit(&c, json!({"randomize_size": true, "randomize_price": true}))
);
option_echo!(
    option_sweep_to_fill,
    "sweep_to_fill",
    &["sweep_to_fill"],
    Expect::Refused("10267"),
    |c| option_limit(&c, json!({"sweep_to_fill": true}))
);
option_echo!(option_scale, "scale", &["scale"], Expect::Rest, |c| {
    option_limit(&c, json!({"scale": {"level_size": 1, "increment": "0.05"}}))
});

fn option_pair(c: &OptionCtx) -> Value {
    json!({"qty": "1", "take": opx(c.anchor, 2.0), "stop": {"price": opx(c.anchor, 0.25)}})
}

option_rest!(option_bracket, "bracket", Expect::Rest, |c| option(
    &c,
    c.strike,
    "Buy",
    "Open",
    json!({
    "entry": {"Limit": opx(c.anchor, 0.5)}, "tif": "Day", "exits": [option_pair(&c)]})
));
option_rest!(option_oto, "oto", Expect::Rest, |c| option(
    &c,
    c.strike,
    "Buy",
    "Open",
    json!({
    "entry": {"Limit": opx(c.anchor, 0.5)}, "tif": "Day",
    "exits": [{"qty": "1", "stop": option_pair(&c)["stop"]}]})
));

/// A one-lot call vertical, the next strike up, at a net debit `net`.
fn vertical(c: &OptionCtx, net: &str) -> Value {
    let other = c
        .strikes
        .iter()
        .copied()
        .filter(|k| *k > c.strike)
        .fold(f64::INFINITY, f64::min);
    json!({"Spread": {
        "legs": [leg(c, c.strike, "Buy", "Open"), leg(c, other, "Sell", "Open")],
        "qty": "1", "net": {"Debit": net}, "tif": "Day"}})
}

option_test!(option_vertical, "vertical", |p, c| {
    // At 0.01 debit, no book pays it: one BAG row with two combo legs.
    let mut w = p.place(vertical(&c, "0.01"), Basis::Last(c.anchor)).await;
    let answer = w.answer().await;
    if answer.is_ok() {
        let rows = p.echo(&w.key).await;
        let legs = rows
            .iter()
            .find(|r| r.order.order_ref == w.key)
            .map(|r| r.contract.combo_legs.len());
        assert_eq!(legs, Some(2), "one row with 2 combo legs");
    }
    let end = w.cancel().await;
    p.report(&answer, &end, Expect::Rest);
});
option_test!(option_preview, "preview", |p, c| {
    let kind = single(&c, json!({"Limit": opx(c.anchor, 0.5)}), json!("Day"));
    guard(&kind, Basis::Last(c.anchor));
    p.preview_cell(&preview(&p, kind, c.anchor).await);
});
option_test!(option_vertical_preview, "vertical_preview", |p, c| {
    let kind = vertical(&c, "0.01");
    guard(&kind, Basis::Last(c.anchor));
    p.preview_cell(&preview(&p, kind, c.anchor).await);
});

/// The cheapest call at or above the last asking at least 0.20 on the
/// context's expiry: its strike and ask, off its own snapshot.
async fn cheap_call(p: &Paper, c: &OptionCtx) -> Option<(f64, f64)> {
    use taji_ibkr::data::{ChainAsk, chain};
    let ask = ChainAsk {
        expiry: Some(c.expiry),
        right: Some(taji_brokerage::OptionRight::Call),
        strike_min: taji_types::px::from_f64(c.under),
        strike_max: taji_types::px::from_f64(c.under * 1.15),
        ..ChainAsk::default()
    };
    chain(p.tws.as_ref(), "AAPL", &ask)
        .await
        .ok()?
        .contracts
        .iter()
        .filter_map(|k| Some((k.strike, k.snapshot.ask.filter(|a| *a >= 0.20)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Buy one `strike` call at the market priced at its own `ask`, run `held`,
/// sell it to flat.
async fn option_round_trip<F: std::future::Future<Output = ()>>(
    p: &Paper,
    c: &OptionCtx,
    strike: f64,
    ask: f64,
    held: impl FnOnce(f64) -> F,
) {
    let buy = option(
        c,
        strike,
        "Buy",
        "Open",
        json!({"entry": "Market", "tif": "Day"}),
    );
    let filled = p.fill(buy, ask).await;
    let paid = filled
        .legs
        .iter()
        .flat_map(|l| &l.executions)
        .map(|e| e.price)
        .next()
        .map_or(ask, |d| d.to_string().parse().unwrap_or(ask));
    held(paid).await;
    let sell = option(
        c,
        strike,
        "Sell",
        "Close",
        json!({"entry": "Market", "tif": "Day"}),
    );
    p.fill(sell, paid).await;
}

macro_rules! option_fill {
    ($name:ident, $word:literal, |$p:ident, $c:ident, $strike:ident, $paid:ident| $held:block) => {
        order_test!($name, "option", $word, open_fills, |$p| {
            in_rth!($p, {
                match option_ctx($p.tws.as_ref()).await {
                    None => $p.cell("SKIP no_anchor"),
                    Some($c) => match cheap_call(&$p, &$c).await {
                        None => $p.cell("SKIP no_call_at_0.20"),
                        Some(($strike, ask)) => {
                            let ($p, $c) = (&$p, &$c);
                            option_round_trip($p, $c, $strike, ask, |$paid| async move $held).await;
                            $p.cell("PASS");
                        }
                    },
                }
            });
        });
    };
}

option_fill!(option_market, "market", |p, c, strike, paid| {
    println!("filled C{strike} at {paid}");
});
option_fill!(option_oco, "oco", |p, c, strike, paid| {
    let kind = option(
        c,
        strike,
        "Sell",
        "Close",
        json!({"tif": "Day",
        "exits": [{"qty": "1", "take": format!("{:.2}", tick(paid * 3.0)),
        "stop": {"price": format!("{:.2}", tick(paid * 0.5))}}]}),
    );
    p.rest(kind, Basis::Last(paid), Expect::Rest).await;
});

// Futures, on MNQ's front at its last daily close; MNQ's tick is 0.25.

#[derive(Debug, Clone)]
struct FutureCtx {
    front: String,
    last: f64,
    next: Option<(String, f64)>,
}

async fn future_ctx(tws: &Arc<dyn Tws>) -> FutureCtx {
    static CTX: Mutex<Option<FutureCtx>> = Mutex::new(None);
    if let Some(ctx) = CTX.lock().unwrap().clone() {
        return ctx;
    }
    let listed = taji_ibkr::data::future_contracts(tws.as_ref(), "MNQ")
        .await
        .expect("MNQ's contracts");
    let spelled: Vec<String> = listed
        .iter()
        .map(|d| taji_ibkr::contract::spell(&d.contract))
        .collect();
    let front = spelled.first().expect("a front").clone();
    let last = daily_close(tws, &front).await;
    let next = match spelled.get(1) {
        Some(s) => Some((s.clone(), daily_close(tws, s).await)),
        None => None,
    };
    let ctx = FutureCtx { front, last, next };
    *CTX.lock().unwrap() = Some(ctx.clone());
    ctx
}

fn quarter(p: f64) -> String {
    format!("{:.2}", (p / 0.25).floor() * 0.25)
}

fn future(c: &FutureCtx, exec: Value, tif: Value, side: &str) -> Value {
    json!({"Order": {"instrument": (taji_brokerage::Instrument::of_symbol(&c.front).unwrap()), "side": side, "qty": "1",
        "entry": exec, "tif": tif}})
}

macro_rules! future_rest {
    ($name:ident, $word:literal, $expect:expr, |$c:ident| $kind:expr) => {
        order_test!($name, "future", $word, |p| {
            let $c = future_ctx(&p.tws).await;
            p.rest($kind, Basis::Last($c.last), $expect).await;
        });
    };
}

future_rest!(future_limit_day, "limit_day", Expect::Rest, |c| future(
    &c,
    json!({"Limit": quarter(c.last * 0.7)}),
    json!("Day"),
    "Buy"
));
future_rest!(future_stop, "stop", Expect::Rest, |c| future(
    &c,
    json!({"Stop": quarter(c.last * 0.7)}),
    json!("Day"),
    "Sell"
));
future_rest!(future_stop_limit, "stop_limit", Expect::Rest, |c| future(
    &c,
    json!({"StopLimit": {"stop": quarter(c.last * 0.7), "limit": quarter(c.last * 0.69)}}),
    json!("Day"),
    "Sell"
));
future_rest!(
    future_trailing_stop_amount,
    "trailing_stop_amount",
    Expect::Rest,
    |c| future(
        &c,
        json!({"TrailingStop": {"Amount": quarter(c.last * 0.3)}}),
        json!("Day"),
        "Sell"
    )
);
future_rest!(
    future_trailing_stop_percent,
    "trailing_stop_percent",
    Expect::Rest,
    |c| future(
        &c,
        json!({"TrailingStop": {"Percent": "30"}}),
        json!("Day"),
        "Sell"
    )
);
future_rest!(future_gtd, "gtd_date", Expect::Either, |c| future(
    &c,
    json!({"Limit": quarter(c.last * 0.7)}),
    json!({"Gtd": (et_now().date() + jiff::Span::new().days(1)).to_string()}),
    "Buy"
));
order_test!(future_ioc, "future", "ioc", |p| {
    let c = future_ctx(&p.tws).await;
    let kind = future(
        &c,
        json!({"Limit": quarter(c.last * 0.7)}),
        json!("Ioc"),
        "Buy",
    );
    let mut w = p.place(kind, Basis::Last(c.last)).await;
    let answer = w.answer().await;
    let end = w.cancel().await;
    p.report(&answer.map(|_| end.clone()), &end, Expect::Rest);
});

fn future_pair(c: &FutureCtx) -> Value {
    json!({"qty": "1", "take": quarter(c.last * 1.35), "stop": {"price": quarter(c.last * 0.6)}})
}

future_rest!(
    future_bracket,
    "bracket",
    Expect::Rest,
    |c| json!({"Order": {
    "instrument": (taji_brokerage::Instrument::of_symbol(&c.front).unwrap()), "side": "Buy", "qty": "1",
    "entry": {"Limit": quarter(c.last * 0.7)}, "tif": "Day", "exits": [future_pair(&c)]}})
);
future_rest!(future_oto, "oto", Expect::Rest, |c| json!({"Order": {
    "instrument": (taji_brokerage::Instrument::of_symbol(&c.front).unwrap()), "side": "Buy", "qty": "1",
    "entry": {"Limit": quarter(c.last * 0.7)}, "tif": "Day",
    "exits": [{"qty": "1", "stop": future_pair(&c)["stop"]}]}}));
order_test!(future_replace, "future", "replace", |p| {
    let c = future_ctx(&p.tws).await;
    let kind = future(
        &c,
        json!({"Limit": quarter(c.last * 0.7)}),
        json!("Gtc"),
        "Buy",
    );
    let to: f64 = quarter(c.last * 0.65).parse().unwrap();
    p.reprices(kind, Basis::Last(c.last), to, false, Expect::Rest)
        .await;
});

/// The leg price ladder of `contract` on `exchange`: `(low_edge, increment)`
/// per band.
async fn ladder(tws: &dyn Tws, contract: &str, exchange: &str) -> Vec<(f64, f64)> {
    let details = listing(tws, &taji_ibkr::contract::untyped(contract).unwrap())
        .await
        .expect("the listing");
    let at = details
        .valid_exchanges
        .iter()
        .position(|e| e == exchange)
        .unwrap_or(0);
    let id: i32 = details
        .market_rule_ids
        .get(at)
        .or_else(|| details.market_rule_ids.first())
        .copied()
        .expect("a market rule");
    let rule = tws.market_rule(id).await.expect("the market rule");
    println!(
        "{contract} min_tick {} exchanges {:?} rules {:?}: rule {id} {:?}",
        details.min_tick, details.valid_exchanges, details.market_rule_ids, rule.price_increments
    );
    rule.price_increments
        .iter()
        .map(|b| (b.low_edge, b.increment))
        .collect()
}

/// The increment the ladder sets at `price`'s magnitude.
fn increment_at(ladder: &[(f64, f64)], price: f64) -> f64 {
    ladder
        .iter()
        .rfind(|(edge, _)| price.abs() >= *edge)
        .or(ladder.first())
        .map_or(0.25, |(_, inc)| *inc)
}

order_test!(future_calendar, "future", "calendar", |p| {
    // One BAG: buy the next contract, sell the front, at a whole point at
    // least 40 % of their close difference under it, then that plus 0.25, 0.50
    // and 0.75. Each price prints IB's answer beside what the legs' market
    // rule predicts; the asserts are the evidence's, 2026-10-01: a debit
    // on two whole-point prices and a credit acked; three prices off the
    // legs' market rule refused 110.
    let c = future_ctx(&p.tws).await;
    let Some((next, next_last)) = c.next.clone() else {
        p.cell("SKIP no_second_contract");
        return;
    };
    let rules = ladder(p.tws.as_ref(), &c.front, "CME").await;
    let diff = next_last - c.last;
    let base = (diff - 0.4 * diff.abs() - 1.0).floor();
    let item = |symbol: &str| {
        let future = taji_brokerage::Instrument::of_symbol(symbol).expect("a future");
        taji_brokerage::Subject::Instrument(future).to_string()
    };
    let mut answers = Vec::new();
    for step in [0.0, 0.25, 0.5, 0.75] {
        let price: f64 = base + step;
        let (word, abs) = if price > 0.0 {
            ("Debit", price)
        } else {
            ("Credit", -price)
        };
        let kind = json!({"Spread": {"legs": [
            {"instrument": item(&next), "side": "Buy", "ratio": 1},
            {"instrument": item(&c.front), "side": "Sell", "ratio": 1}],
            "qty": "1", "net": {word: format!("{abs:.2}")}, "tif": "Day"}});
        guard(&kind, Basis::Last(diff));
        let mut w = p.send(kind, (price * 2.0).abs().max(1.0), None).await;
        let answer = w.answer().await;
        let end = w.cancel().await;
        let inc = increment_at(&rules, price);
        let predicts = if (price / inc - (price / inc).round()).abs() < 1e-9 {
            "ack"
        } else {
            "110"
        };
        let ib = match &answer {
            Ok(_) => "ack".to_string(),
            Err(why) => code_of(why),
        };
        note(&format!(
            "CALENDAR {next}/{} {word} {abs:.2} IB {ib} rule {inc} predicts {predicts} (ended {end})",
            c.front
        ));
        answers.push((word, step, ib));
    }
    p.cell(&match answers[0].2.as_str() {
        "ack" => "PASS".to_string(),
        code => format!("REFUSED {code}"),
    });
    for (word, step, ib) in &answers {
        let expect = match (*word, *step) {
            (_, 0.0) | ("Debit", 0.5) => Some("ack"),
            ("Debit", 0.75) | ("Credit", 0.5) => Some("110"),
            _ => None,
        };
        if let Some(expect) = expect {
            assert_eq!(ib, expect, "{word} at whole + {step}");
        }
    }
});

macro_rules! future_algo {
    ($name:ident, $algo:literal) => {
        order_test!($name, "future", concat!("algo_", $algo), |p| {
            if algo_hour() {
                let c = future_ctx(&p.tws).await;
                let kind = with(
                    future(&c, json!({"Limit": quarter(c.last * 0.7)}), json!("Day"), "Buy"),
                    json!({"constraints": {"algo": algo($algo)}}),
                );
                p.rest(kind, Basis::Last(c.last), Expect::Rest).await;
            } else {
                p.cell("SKIP outside_09:30-15:00_ET");
            }
        });
    };
}

future_algo!(future_algo_ad, "ad");
future_algo!(future_algo_adaptive, "adaptive");
future_algo!(future_algo_dark_ice, "dark_ice");
future_algo!(future_algo_percent_of_volume, "percent_of_volume");
future_algo!(future_algo_pct_vol_px, "pct_vol_px");
future_algo!(future_algo_pct_vol_sz, "pct_vol_sz");
future_algo!(future_algo_pct_vol_tm, "pct_vol_tm");
future_algo!(future_algo_twap, "twap");
future_algo!(future_algo_vwap, "vwap");

macro_rules! in_globex {
    ($p:ident, $body:block) => {
        if globex() {
            $body
        } else {
            $p.cell("SKIP outside_Globex");
        }
    };
}

order_test!(future_market, "future", "market", open_fills, |p| {
    in_globex!(p, {
        let c = future_ctx(&p.tws).await;
        p.fill(future(&c, json!("Market"), json!("Day"), "Buy"), c.last)
            .await;
        p.fill(future(&c, json!("Market"), json!("Day"), "Sell"), c.last)
            .await;
        p.cell("PASS");
    });
});
order_test!(future_oco, "future", "oco", open_fills, |p| {
    in_globex!(p, {
        let c = future_ctx(&p.tws).await;
        p.fill(future(&c, json!("Market"), json!("Day"), "Buy"), c.last)
            .await;
        let kind = json!({"Order": {"instrument": (taji_brokerage::Instrument::of_symbol(&c.front).unwrap()), "side": "Sell",
            "qty": "1", "exits": [future_pair(&c)], "tif": "Day"}});
        p.rest(kind, Basis::Last(c.last), Expect::Either).await;
        p.fill(future(&c, json!("Market"), json!("Day"), "Sell"), c.last)
            .await;
    });
});
order_test!(future_short, "future", "short", open_fills, |p| {
    in_globex!(p, {
        let c = future_ctx(&p.tws).await;
        let before = p.net(&c.front).await;
        if before == Decimal::ZERO {
            p.fill(future(&c, json!("Market"), json!("Day"), "Sell"), c.last)
                .await;
            let short = p.net(&c.front).await;
            p.fill(future(&c, json!("Market"), json!("Day"), "Buy"), c.last)
                .await;
            assert_eq!(short, -Decimal::ONE, "a bare SELL with nothing held");
            p.cell("PASS");
        } else {
            p.cell("SKIP front_held");
        }
    });
});

// Future options, on the NQ front's standard class in its contract month, the
// first strike at least 30 % above the future's last.

#[derive(Debug, Clone)]
struct FopCtx {
    call: String,
    price: Option<f64>,
    ask: Option<f64>,
    tick: f64,
    point: f64,
    /// A class other than the root's in the month, spelled with its class.
    weekly: Option<String>,
    /// The month's highest strike's call: the cheapest to buy.
    cheapest: String,
}

fn strike_word(k: f64) -> String {
    if k.fract() == 0.0 {
        format!("{k:.0}")
    } else {
        format!("{k}")
    }
}

async fn fop_ctx(tws: &Arc<dyn Tws>) -> Option<FopCtx> {
    static CTX: Mutex<Option<Option<FopCtx>>> = Mutex::new(None);
    if let Some(ctx) = CTX.lock().unwrap().clone() {
        return ctx;
    }
    let front = taji_ibkr::data::future_contracts(tws.as_ref(), "NQ")
        .await
        .expect("NQ's contracts")
        .into_iter()
        .next()
        .expect("a front");
    let future = taji_ibkr::contract::spell(&front.contract);
    let fut_last = daily_close(tws, &future).await;
    let chain = taji_ibkr::data::future_option_chain(
        tws.as_ref(),
        &taji_ibkr::contract::untyped(&future).unwrap(),
    )
    .await
    .expect("the chain");
    let month = &front
        .contract_month
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let in_month: Vec<_> = chain
        .rows
        .iter()
        .filter(|r| r.expiry.strftime("%Y%m").to_string() == month.get(..6).unwrap_or(month))
        .collect();
    let spelled = |k: f64, class: &str| {
        let third = if class == "NQ" {
            String::new()
        } else {
            format!(" {class}")
        };
        format!("{future} C{}{third}", strike_word(k))
    };
    let far = |r: &taji_ibkr::data::FopRow| {
        r.strikes
            .iter()
            .copied()
            .filter(|k| *k >= 1.3 * fut_last)
            .fold(f64::INFINITY, f64::min)
    };
    let ctx = match in_month
        .iter()
        .find(|r| r.trading_class == "NQ")
        .or(in_month.first())
    {
        None => None,
        Some(standard) if far(standard).is_finite() => {
            let call = spelled(far(standard), &standard.trading_class);
            let details = listing(tws.as_ref(), &taji_ibkr::contract::untyped(&call).unwrap())
                .await
                .expect("the call");
            let snap = tws
                .market_data_snapshot(details.contract.clone(), Duration::from_secs(5))
                .await
                .ok();
            let ask = snap.as_ref().and_then(|s| s.ask);
            let price = snap
                .as_ref()
                .and_then(|s| s.last.or_else(|| taji_ibkr::data::mid(s)));
            let weekly = in_month
                .iter()
                .find(|r| r.trading_class != "NQ")
                .filter(|r| far(r).is_finite())
                .map(|r| spelled(far(r), &r.trading_class));
            let top = standard.strikes.iter().copied().fold(0.0, f64::max);
            Some(FopCtx {
                cheapest: spelled(top, &standard.trading_class),
                call,
                price,
                ask,
                tick: if details.min_tick > 0.0 {
                    details.min_tick
                } else {
                    0.25
                },
                point: details.contract.multiplier.unwrap_or(20.0),
                weekly,
            })
        }
        Some(_) => None,
    };
    println!("fop {ctx:?}");
    *CTX.lock().unwrap() = Some(ctx.clone());
    ctx
}

impl FopCtx {
    fn at(&self, price: f64, k: f64) -> String {
        format!(
            "{}",
            ((price * k / self.tick).floor() * self.tick).max(self.tick)
        )
    }

    /// Why nothing rests at 0.3x the price: no price, 0.3x reaching the ask,
    /// or the one-tick floor lifting 0.3x above 0.7x.
    fn unrestable(&self) -> Option<&'static str> {
        let Some(price) = self.price else {
            return Some("SKIP no_price");
        };
        let at: f64 = self.at(price, 0.3).parse().unwrap();
        if self.ask.is_some_and(|ask| at >= ask) {
            Some("SKIP 0.3x_reaches_the_ask")
        } else if at > 0.7 * price {
            Some("SKIP tick_floor")
        } else {
            None
        }
    }
}

macro_rules! fop_test {
    ($name:ident, $word:literal, |$p:ident, $c:ident, $price:ident| $body:block) => {
        order_test!($name, "future_option", $word, |$p| {
            match fop_ctx(&$p.tws).await {
                None => $p.cell("SKIP no_month_row"),
                Some($c) => match $c.unrestable() {
                    Some(why) => $p.cell(why),
                    None => {
                        let $price = $c.price.expect("a price");
                        $body
                    }
                },
            }
        });
    };
}

fn fop_limit(contract: &str, at: &str) -> Value {
    json!({"Order": {"instrument": {"FutureOption": {"contract": contract}}, "side": "Buy",
        "qty": "1", "entry": {"Limit": at}, "tif": "Day"}})
}

fop_test!(fop_limit_day, "limit_day", |p, c, price| {
    p.rest(
        fop_limit(&c.call, &c.at(price, 0.3)),
        Basis::Last(price),
        Expect::Rest,
    )
    .await;
});
fop_test!(fop_bracket, "bracket", |p, c, price| {
    let kind = json!({"Order": {"instrument": {"FutureOption": {"contract": c.call}}, "side": "Buy",
        "qty": "1", "entry": {"Limit": c.at(price, 0.3)}, "tif": "Day",
        "exits": [{"qty": "1", "take": c.at(price, 3.0), "stop": {"price": c.at(price, 0.15)}}]}});
    p.rest(kind, Basis::Last(price), Expect::Rest).await;
});
fop_test!(fop_oto, "oto", |p, c, price| {
    let kind = json!({"Order": {"instrument": {"FutureOption": {"contract": c.call}}, "side": "Buy",
        "qty": "1", "entry": {"Limit": c.at(price, 0.3)}, "tif": "Day",
        "exits": [{"qty": "1", "stop": {"price": c.at(price, 0.15)}}]}});
    p.rest(kind, Basis::Last(price), Expect::Rest).await;
});
fop_test!(fop_algo_ad, "algo_ad", |p, c, price| {
    if algo_hour() {
        let kind = with(
            fop_limit(&c.call, &c.at(price, 0.3)),
            json!({"constraints": {"algo": algo("ad")}}),
        );
        p.rest(kind, Basis::Last(price), Expect::Rest).await;
    } else {
        p.cell("SKIP outside_09:30-15:00_ET");
    }
});
order_test!(fop_class, "future_option", "class", |p| {
    // A class off the root's is the spelling's third token; IB refuses the
    // two-token one.
    let Some(c) = fop_ctx(&p.tws).await else {
        p.cell("SKIP no_month_row");
        return;
    };
    let Some(weekly) = c.weekly.clone() else {
        p.cell("SKIP no_other_class");
        return;
    };
    let details = listing(
        p.tws.as_ref(),
        &taji_ibkr::contract::untyped(&weekly).unwrap(),
    )
    .await
    .expect("the class's call");
    let snap = p
        .tws
        .market_data_snapshot(details.contract, Duration::from_secs(5))
        .await
        .ok();
    let Some(price) = snap
        .as_ref()
        .and_then(|s| s.last.or_else(|| taji_ibkr::data::mid(s)))
    else {
        p.cell("SKIP no_price");
        return;
    };
    let ctx = FopCtx {
        price: Some(price),
        ask: snap.and_then(|s| s.ask),
        ..c
    };
    if let Some(why) = ctx.unrestable() {
        p.cell(why);
        return;
    }
    p.rest(
        fop_limit(&weekly, &ctx.at(price, 0.3)),
        Basis::Last(price),
        Expect::Rest,
    )
    .await;
});

macro_rules! fop_fill {
    ($name:ident, $word:literal, |$p:ident, $c:ident, $fill:ident| $held:block) => {
        order_test!($name, "future_option", $word, open_fills, |$p| {
            in_globex!($p, {
                match fop_ctx(&$p.tws).await {
                    None => $p.cell("SKIP no_month_row"),
                    Some($c) => {
                        let details = listing($p.tws.as_ref(), &taji_ibkr::contract::untyped(&$c.cheapest).unwrap()).await.expect("the call");
                        let ask = $p
                            .tws
                            .market_data_snapshot(details.contract, Duration::from_secs(5))
                            .await
                            .ok()
                            .and_then(|s| s.ask);
                        match ask {
                            None => $p.cell("SKIP no_ask"),
                            Some(ask) => {
                                let side = |s: &str| json!({"Order": {
                                    "instrument": {"FutureOption": {"contract": $c.cheapest}},
                                    "side": s, "qty": "1", "entry": "Market", "tif": "Day"}});
                                let filled = $p.fill(side("Buy"), ask * $c.point).await;
                                let $fill = filled
                                    .legs
                                    .iter()
                                    .flat_map(|l| &l.executions)
                                    .map(|e| e.price.to_string().parse::<f64>().unwrap_or(ask))
                                    .next()
                                    .unwrap_or(ask);
                                $held
                                $p.fill(side("Sell"), $fill * $c.point).await;
                                $p.cell("PASS");
                            }
                        }
                    }
                }
            });
        });
    };
}

fop_fill!(fop_market, "market", |p, c, fill| {
    println!("filled {} at {fill}", c.cheapest);
});
fop_fill!(fop_oco, "oco", |p, c, fill| {
    let at = |k: f64| format!("{}", ((fill * k / c.tick).floor() * c.tick).max(c.tick));
    if at(0.15).parse::<f64>().unwrap() > 0.7 * fill {
        println!(
            "the one-tick floor {} is above 0.7 x the fill {fill}",
            at(0.15)
        );
    } else {
        let kind = json!({"Order": {"instrument": {"FutureOption": {"contract": c.cheapest}},
            "side": "Sell", "qty": "1", "tif": "Day",
            "exits": [{"qty": "1", "take": at(3.0), "stop": {"price": at(0.15)}}]}});
        p.rest(kind, Basis::Last(fill), Expect::Either).await;
    }
});

// Crypto: BTC/USD on PAXOS, 0.001 at a time.

/// BTC's last, else `None`: paper sends no PAXOS data (354).
async fn btc_last(tws: &dyn Tws) -> Option<f64> {
    let btc = listing(tws, &it("crypto:BTC/USD"))
        .await
        .expect("BTC's listing")
        .contract;
    tws.market_data_snapshot(btc, Duration::from_secs(5))
        .await
        .ok()
        .and_then(|s| s.last)
}

/// A rest 30 % under the last, else a fixed $1,000, far under any BTC print
/// since 2017.
async fn btc_rest(tws: &dyn Tws) -> (String, Basis) {
    match btc_last(tws).await {
        Some(last) => (
            format!("{:.2}", (last * 0.7 * 4.0).floor() / 4.0),
            Basis::Last(last),
        ),
        None => ("1000.00".into(), Basis::Under(1000.0)),
    }
}

fn crypto(exec: Value, tif: &str) -> Value {
    json!({"Order": {"instrument": {"Crypto": {"pair": "BTC/USD"}}, "side": "Buy", "qty": "0.001",
        "entry": exec, "tif": tif}})
}

order_test!(crypto_limit_minutes, "crypto", "limit_minutes", |p| {
    // Paper cancels a `Minutes` limit itself within seconds, before a
    // reprice reaches it (2026-09-30, 2026-10-01): the ack is the cell.
    let (at, basis) = btc_rest(p.tws.as_ref()).await;
    p.rest(crypto(json!({"Limit": at}), "Minutes"), basis, Expect::Rest)
        .await;
});
order_test!(crypto_ioc, "crypto", "ioc", |p| {
    let (at, basis) = btc_rest(p.tws.as_ref()).await;
    let mut w = p.place(crypto(json!({"Limit": at}), "Ioc"), basis).await;
    let answer = w.answer().await;
    let end = w.cancel().await;
    p.report(&answer.map(|_| end.clone()), &end, Expect::Either);
});
order_test!(crypto_notional, "crypto", "notional", open_fills, |p| {
    // $5 as `cashQty`, sold back as the units it bought.
    let before = p.net("BTC/USD").await;
    let buy = with(
        crypto(json!("Market"), "Ioc"),
        json!({"qty": "0", "notional": "5"}),
    );
    p.fill(buy, 5.0).await;
    let bought = p.net("BTC/USD").await - before;
    let sell = json!({"Order": {"instrument": {"Crypto": {"pair": "BTC/USD"}}, "side": "Sell",
        "qty": bought.to_string(), "entry": "Market", "tif": "Ioc"}});
    p.fill(sell, 5.0).await;
    p.cell("PASS");
});

// The words a class declares that its tests above do not place: each rests
// on the class's own contract, after the equity test of that word, in the
// class's hours.

// After `equity_moc`, in RTH: a MOO sent now works the next open.
order_test!(equity_moo, "equity", "moo", open_fills, |p| {
    in_rth!(p, {
        let last = p.equity_last("AAPL").await;
        let mut w = p.send(equity(json!("Moo"), json!("Day")), last, None).await;
        let answer = w.answer().await;
        let end = w.cancel().await;
        if end != "canceled" {
            let offset = with(equity(json!("Moo"), json!("Day")), json!({"side": "Sell"}));
            let _ = p.send(offset, last, None).await;
            panic!("the MOO ended {end}: offset by a sell MOO");
        }
        p.report(&answer, &end, Expect::Either);
    });
});
equity_rest!(equity_peg_min_qty, "peg_min_qty", Expect::Either, |last| {
    half_limit(
        last,
        json!({"route": "IBKRATS", "peg": "mid", "peg_offset": {"Amount": "0.01"}, "peg_min_qty": 1}),
    )
});

/// A rule that never holds, one per kind; AAPL as the equity tests ask.
fn never_rule(word: &str) -> Value {
    match word {
        "activate" => json!({"symbol": "AAPL", "predicate": "Gte", "price": "100000"}),
        "activate_volume" => never(),
        "activate_change" => json!({"symbol": "AAPL", "predicate": "Gte", "percent": "50"}),
        "activate_margin" => json!({"predicate": "Lte", "cushion": 1}),
        "activate_fill" => json!({"symbol": "AAPL", "class": "Equity"}),
        other => panic!("no rule for {other}"),
    }
}

/// An option rest in RTH, else a SKIP.
macro_rules! option_rth {
    ($name:ident, $word:literal, |$c:ident| $kind:expr) => {
        option_test!($name, $word, |p, $c| {
            in_rth!(p, {
                p.rest($kind, Basis::Last($c.anchor), Expect::Either).await;
            });
        });
    };
}

option_rth!(option_all_or_none, "all_or_none", |c| option_limit(
    &c,
    json!({"all_or_none": true})
));
option_rth!(option_activate_volume, "activate_volume", |c| option_limit(
    &c,
    json!({"activate": [never_rule("activate_volume")]})
));
option_rth!(option_activate_change, "activate_change", |c| option_limit(
    &c,
    json!({"activate": [never_rule("activate_change")]})
));
option_rth!(option_activate_margin, "activate_margin", |c| option_limit(
    &c,
    json!({"activate": [never_rule("activate_margin")]})
));
option_rth!(option_activate_fill, "activate_fill", |c| option_limit(
    &c,
    json!({"activate": [never_rule("activate_fill")]})
));
option_rth!(option_route, "route", |c| option_limit(
    &c,
    json!({"route": "CBOE"})
));
option_rth!(option_adjust, "adjust", |c| {
    let mut pair = option_pair(&c);
    pair["stop"]["adjust"] = json!({"at": opx(c.anchor, 0.4),
        "to": {"TrailingStop": {"stop": opx(c.anchor, 0.25), "trail": {"Percent": "10"}}}});
    option(
        &c,
        c.strike,
        "Buy",
        "Open",
        json!({
        "entry": {"Limit": opx(c.anchor, 0.5)}, "tif": "Day", "exits": [pair]}),
    )
});

/// A future rest in Globex hours, else a SKIP.
macro_rules! future_globex {
    ($name:ident, $word:literal, |$c:ident| $kind:expr) => {
        order_test!($name, "future", $word, |p| {
            in_globex!(p, {
                let $c = future_ctx(&p.tws).await;
                p.rest($kind, Basis::Last($c.last), Expect::Either).await;
            });
        });
    };
}

/// A buy limit at 0.7x with `constraints`.
fn future_limit(c: &FutureCtx, constraints: Value) -> Value {
    with(
        future(
            c,
            json!({"Limit": quarter(c.last * 0.7)}),
            json!("Day"),
            "Buy",
        ),
        json!({"constraints": constraints}),
    )
}

future_globex!(future_trailing_stop_limit, "trailing_stop_limit", |c| {
    future(
        &c,
        json!({"TrailingStopLimit": {"trail": {"Percent": "30"}, "limit_offset": "0.25"}}),
        json!("Day"),
        "Buy",
    )
});
future_globex!(future_mit, "mit", |c| future(
    &c,
    json!({"Mit": quarter(c.last * 0.7)}),
    json!("Day"),
    "Buy"
));
future_globex!(future_adjust, "adjust", |c| {
    let mut pair = future_pair(&c);
    pair["stop"]["adjust"] = json!({"at": quarter(c.last * 0.65),
        "to": {"TrailingStop": {"stop": quarter(c.last * 0.6), "trail": {"Percent": "10"}}}});
    json!({"Order": {"instrument": (taji_brokerage::Instrument::of_symbol(&c.front).unwrap()), "side": "Buy", "qty": "1",
        "entry": {"Limit": quarter(c.last * 0.7)}, "tif": "Day", "exits": [pair]}})
});

/// A future option rest in Globex hours, else a SKIP.
macro_rules! fop_globex {
    ($name:ident, $word:literal, |$c:ident, $price:ident| $kind:expr) => {
        fop_test!($name, $word, |p, $c, $price| {
            in_globex!(p, {
                p.rest($kind, Basis::Last($price), Expect::Either).await;
            });
        });
    };
}

/// A buy at the class's 0.3x limit with `more` merged into the order.
fn fop_with(c: &FopCtx, price: f64, more: Value) -> Value {
    with(fop_limit(&c.call, &c.at(price, 0.3)), more)
}

/// A buy of the call at `exec`, resting above its price.
fn fop_exec(c: &FopCtx, exec: Value) -> Value {
    json!({"Order": {"instrument": {"FutureOption": {"contract": c.call}}, "side": "Buy",
        "qty": "1", "entry": exec, "tif": "Day"}})
}

fop_globex!(future_option_stop, "stop", |c, price| fop_exec(
    &c,
    json!({"Stop": c.at(price, 3.0)})
));
fop_globex!(future_option_stop_limit, "stop_limit", |c, price| fop_exec(
    &c,
    json!({"StopLimit": {"stop": c.at(price, 3.0), "limit": c.at(price, 3.1)}})
));
fop_globex!(future_option_trailing_stop, "trailing_stop", |c, price| {
    fop_exec(&c, json!({"TrailingStop": {"Percent": "50"}}))
});
fop_globex!(
    future_option_trailing_stop_limit,
    "trailing_stop_limit",
    |c, price| fop_exec(
        &c,
        json!({"TrailingStopLimit": {"trail": {"Percent": "50"}, "limit_offset": c.tick.to_string()}})
    )
);
fop_globex!(future_option_mit, "mit", |c, price| fop_exec(
    &c,
    json!({"Mit": c.at(price, 0.3)})
));
fop_globex!(future_option_gtc, "gtc", |c, price| fop_with(
    &c,
    price,
    json!({"tif": "Gtc"})
));
fop_globex!(future_option_gtd, "gtd", |c, price| fop_with(
    &c,
    price,
    json!({"tif": {"Gtd": (et_now().date() + jiff::Span::new().days(1)).to_string()}})
));
fop_test!(future_option_ioc, "ioc", |p, c, price| {
    in_globex!(p, {
        let kind = fop_with(&c, price, json!({"tif": "Ioc"}));
        let mut w = p.place(kind, Basis::Last(price)).await;
        let answer = w.answer().await;
        let end = w.cancel().await;
        p.report(&answer.map(|_| end.clone()), &end, Expect::Either);
    });
});
fop_globex!(future_option_adjust, "adjust", |c, price| {
    json!({"Order": {"instrument": {"FutureOption": {"contract": c.call}}, "side": "Buy",
        "qty": "1", "entry": {"Limit": c.at(price, 0.3)}, "tif": "Day",
        "exits": [{"qty": "1", "take": c.at(price, 3.0), "stop": {"price": c.at(price, 0.15),
            "adjust": {"at": c.at(price, 0.2),
                "to": {"TrailingStop": {"stop": c.at(price, 0.15), "trail": {"Percent": "10"}}}}}}]}})
});

/// One test per constraint word on a future and on a future option, each a
/// buy limit carrying `$constraints`.
macro_rules! constraint_tests {
    ($future:ident, $fop:ident, $word:literal, $constraints:expr) => {
        future_globex!($future, $word, |c| future_limit(&c, $constraints));
        fop_globex!($fop, $word, |c, price| fop_with(
            &c,
            price,
            json!({"constraints": $constraints})
        ));
    };
}

constraint_tests!(
    future_all_or_none,
    future_option_all_or_none,
    "all_or_none",
    json!({"all_or_none": true})
);
constraint_tests!(
    future_activate,
    future_option_activate,
    "activate",
    json!({"activate": [never_rule("activate")]})
);
constraint_tests!(
    future_activate_volume,
    future_option_activate_volume,
    "activate_volume",
    json!({"activate": [never_rule("activate_volume")]})
);
constraint_tests!(
    future_activate_change,
    future_option_activate_change,
    "activate_change",
    json!({"activate": [never_rule("activate_change")]})
);
constraint_tests!(
    future_activate_margin,
    future_option_activate_margin,
    "activate_margin",
    json!({"activate": [never_rule("activate_margin")]})
);
constraint_tests!(
    future_activate_fill,
    future_option_activate_fill,
    "activate_fill",
    json!({"activate": [never_rule("activate_fill")]})
);
constraint_tests!(
    future_activate_at,
    future_option_activate_at,
    "activate_at",
    json!({"activate_at": iso(utc_now() + jiff::SignedDuration::from_hours(1))})
);
constraint_tests!(
    future_trigger,
    future_option_trigger,
    "trigger",
    json!({"trigger": "last"})
);
constraint_tests!(
    future_rules_cancel,
    future_option_rules_cancel,
    "rules_cancel",
    json!({"activate": [never_rule("activate_volume")], "rules_cancel": true})
);
constraint_tests!(
    future_rules_outside_rth,
    future_option_rules_outside_rth,
    "rules_outside_rth",
    json!({"activate": [never_rule("activate_volume")], "rules_outside_rth": true})
);
constraint_tests!(
    future_route,
    future_option_route,
    "route",
    json!({"route": "CME"})
);
constraint_tests!(
    future_show_only,
    future_option_show_only,
    "show_only",
    json!({"show_only": "1"})
);
constraint_tests!(
    future_min_qty,
    future_option_min_qty,
    "min_qty",
    json!({"min_qty": 1})
);
constraint_tests!(
    future_sweep_to_fill,
    future_option_sweep_to_fill,
    "sweep_to_fill",
    json!({"sweep_to_fill": true})
);
constraint_tests!(
    future_not_held,
    future_option_not_held,
    "not_held",
    json!({"not_held": true})
);
constraint_tests!(
    future_inactive,
    future_option_inactive,
    "inactive",
    json!({"inactive": true})
);
constraint_tests!(
    future_randomize_size,
    future_option_randomize_size,
    "randomize_size",
    json!({"randomize_size": true})
);
constraint_tests!(
    future_randomize_price,
    future_option_randomize_price,
    "randomize_price",
    json!({"randomize_price": true})
);

/// Each declared word's test where it is not `<class>_<word>`.
const NAMED: &[(&str, &str, &str)] = &[
    ("equity", "limit", "equity_limit_day"),
    ("equity", "day", "equity_limit_day"),
    ("equity", "gtc", "equity_limit_gtc"),
    ("equity", "gtd", "equity_gtd_date"),
    ("equity", "trailing_stop", "equity_trailing_stop_amount"),
    ("equity", "rules_cancel", "equity_rules"),
    ("equity", "rules_outside_rth", "equity_rules"),
    ("equity", "route", "equity_route_nyse"),
    ("equity", "peg", "equity_peg_best"),
    ("equity", "peg_offset", "equity_peg_best_offset_amount"),
    ("equity", "peg_offset_half", "equity_peg_ibkrats_mid"),
    ("equity", "peg_compete_size", "equity_peg_ibkrats_best"),
    ("equity", "randomize_size", "equity_randomize"),
    ("equity", "randomize_price", "equity_randomize"),
    ("equity", "algo", "equity_algo_adaptive"),
    ("equity", "adjust", "equity_bracket_adjust"),
    ("equity", "oca", "equity_oca_reduce_non_block"),
    ("option", "limit", "option_limit_day"),
    ("option", "day", "option_limit_day"),
    ("option", "gtc", "option_replace"),
    ("option", "gtd", "option_gtd_instant"),
    ("option", "trailing_stop", "option_trailing_stop_percent"),
    ("option", "multi_leg", "option_vertical"),
    ("option", "rules_cancel", "option_rules"),
    ("option", "rules_outside_rth", "option_rules"),
    ("option", "peg", "option_peg_best_offset"),
    ("option", "peg_offset", "option_peg_best_offset"),
    ("option", "randomize_size", "option_randomize"),
    ("option", "randomize_price", "option_randomize"),
    ("option", "algo", "option_algo_min_impact"),
    ("future", "limit", "future_limit_day"),
    ("future", "day", "future_limit_day"),
    ("future", "gtc", "future_replace"),
    ("future", "trailing_stop", "future_trailing_stop_amount"),
    ("future", "multi_leg", "future_calendar"),
    ("future", "algo", "future_algo_adaptive"),
    ("crypto", "market", "crypto_notional"),
    ("crypto", "limit", "crypto_limit_minutes"),
    ("crypto", "minutes", "crypto_limit_minutes"),
    ("crypto", "fractional", "crypto_limit_minutes"),
    ("future_option", "market", "fop_market"),
    ("future_option", "limit", "fop_limit_day"),
    ("future_option", "day", "fop_limit_day"),
    ("future_option", "bracket", "fop_bracket"),
    ("future_option", "oto", "fop_oto"),
    ("future_option", "oco", "fop_oco"),
    ("future_option", "algo", "fop_algo_ad"),
];

#[test]
fn every_declared_word_has_a_test() {
    let missing = taji_live::untested(&taji_ibkr::exec::ibkr_capabilities(), NAMED);
    assert!(missing.is_empty(), "declared, no test: {missing:#?}");
}
