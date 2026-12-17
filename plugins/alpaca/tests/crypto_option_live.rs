//! Live measurement of the single-leg option and crypto shapes through the
//! adapter's own `place_order`, on the PAPER endpoint only: each cell prints
//! the body `build_alpaca_order` sends, the venue's id and status, then cancels
//! what rests, or closes what filled with an order of its own. Nothing else in
//! the account is read or touched beyond the one instrument the cell trades.
//!
//! `ALPACA_LIVE_CELLS` names the cells (comma-separated, required); an option
//! market cell fills and closes 09:30–16:00 ET only, the others queue
//! `accepted` after hours. Credentials from the environment, never
//! printed:
//!
//!   set -a; . <.env>; set +a
//!   ALPACA_LIVE_CELLS=crypto_limit_gtc,contracts \
//!     cargo test -p taji-alpaca --test crypto_option_live -- --ignored --nocapture

mod common;

use std::time::Duration;

use rust_decimal::Decimal;
use taji_alpaca::exec::AlpacaEquityBroker;
use taji_alpaca::exec::http::AlpacaHttpClient;
use taji_alpaca::exec::orders::build_alpaca_order;
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::intent::{
    Exec, Instrument, OptionRight, OrderIntent, OrderKind, OrderSource, PositionIntentEffect, Side,
    Tif,
};
use taji_plugin::vendor::brokerage::{ExecutionOps, OrderSnapshot};

const BASE: &str = "https://paper-api.alpaca.markets";
const PAIR: &str = "BTC/USD";
const OPTION_UNDERLYING: &str = "F";
// Sizes clear the venue's floor, measured 2026-09-23: 403 `cost basis must be
// >= minimal amount of order 10`.

fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn intent(kind: OrderKind) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_plugin::ids::mint("intent"),
        account: "paper".to_string(),
        source: OrderSource::Human,
        ref_price: Decimal::ONE,
        ref_price_asof: taji_plugin::clock::now(),
        kind,
    }
}

fn crypto(side: Side, qty: &str, exec: Exec, tif: Tif, notional: Option<&str>) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Crypto {
            pair: PAIR.to_string(),
        },
        side,
        qty: dec(qty),
        entry: Some(exec),
        exits: vec![],
        tif,
        session: EquitySession::Regular,
        notional: notional.map(dec),
        effect: None,
        constraints: None,
        chase: None,
    }
}

async fn settle(broker: &AlpacaEquityBroker, id: &str) -> OrderSnapshot {
    let mut snap = broker.order_status("", id).await.expect("status");
    for _ in 0..10 {
        if !snap.cancelable {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        snap = broker.order_status("", id).await.expect("status");
    }
    snap
}

/// Place, print, then cancel a resting order; returns the terminal snapshot.
async fn cell(broker: &AlpacaEquityBroker, label: &str, kind: OrderKind) -> OrderSnapshot {
    let intent = intent(kind);
    let body = build_alpaca_order(&intent, "<coid>".to_string()).expect("builds");
    println!(
        "CELL {label}\n  sent {}",
        serde_json::to_string(&body).unwrap()
    );
    let placed = match broker.place_order("", &intent).await {
        Ok(snap) => snap,
        Err(e) => {
            println!("  REFUSED {e}");
            panic!("{label}: refused");
        }
    };
    println!("  placed id {} state {}", placed.order_id, placed.state);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let now = broker
        .order_status("", &placed.order_id)
        .await
        .expect("status");
    if now.cancelable {
        broker
            .cancel_order("", &placed.order_id)
            .await
            .expect("cancel");
    }
    let done = settle(broker, &placed.order_id).await;
    let filled: Decimal = done
        .legs
        .iter()
        .flat_map(|l| &l.executions)
        .map(|e| e.quantity)
        .sum();
    println!("  final state {} filled {filled}", done.state);
    done
}

/// Sell back whatever `symbol` holds after a filled buy: the cell's own
/// position, closed by an order of its own.
async fn close(broker: &AlpacaEquityBroker, symbol: &str, kind: impl Fn(Decimal) -> OrderKind) {
    let held = broker
        .positions("", "")
        .await
        .expect("positions")
        .into_iter()
        .find(|p| p.instrument_id == symbol)
        .map(|p| p.side_quantity)
        .unwrap_or_default();
    if held <= Decimal::ZERO {
        println!("  nothing held in {symbol}");
        return;
    }
    let done = cell(broker, &format!("close {symbol} {held}"), kind(held)).await;
    assert_eq!(done.state, "filled", "the close must fill");
}

async fn far_otm_call(http: &AlpacaHttpClient) -> (String, jiff::civil::Date, Decimal) {
    let today = taji_plugin::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date();
    let from = today.checked_add(jiff::Span::new().days(20)).unwrap();
    let to = today.checked_add(jiff::Span::new().days(60)).unwrap();
    let page = http
        .option_contracts(&format!(
            "underlying_symbols={OPTION_UNDERLYING}&type=call&expiration_date_gte={from}&\
             expiration_date_lte={to}&limit=500"
        ))
        .await
        .expect("contracts");
    let row = page
        .option_contracts
        .iter()
        .filter(|c| c.tradable && c.close_price.is_some())
        .max_by_key(|c| dec(&c.strike_price))
        .expect("a tradable priced call");
    println!(
        "CONTRACTS {} rows; chosen {} close {:?}",
        page.option_contracts.len(),
        row.symbol,
        row.close_price
    );
    (
        row.symbol.clone(),
        row.expiration_date.parse().unwrap(),
        dec(&row.strike_price),
    )
}

fn option(
    expiry: jiff::civil::Date,
    strike: Decimal,
    side: Side,
    exec: Exec,
    tif: Tif,
) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Option {
            root: OPTION_UNDERLYING.to_string(),
            expiry,
            strike,
            right: OptionRight::Call,
        },
        side,
        qty: Decimal::ONE,
        entry: Some(exec),
        exits: vec![],
        tif,
        session: EquitySession::Regular,
        notional: None,
        effect: Some(match side {
            Side::Buy => PositionIntentEffect::Open,
            Side::Sell => PositionIntentEffect::Close,
        }),
        constraints: None,
        chase: None,
    }
}

#[tokio::test]
#[ignore = "places orders on the Alpaca paper account; run by hand"]
async fn crypto_and_option_shapes_on_paper() {
    let key = std::env::var("ALPACA_API_KEY").expect("ALPACA_API_KEY");
    let secret = std::env::var("ALPACA_API_SECRET").expect("ALPACA_API_SECRET");
    let cells = std::env::var("ALPACA_LIVE_CELLS").expect("ALPACA_LIVE_CELLS");
    let http = AlpacaHttpClient::new(
        BASE.to_string(),
        common::login(key, secret),
        30,
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    )
    .unwrap();
    let broker = AlpacaEquityBroker::new(http.clone(), "paper");
    let far_below = Exec::Limit(dec("40000"));
    let stop_above = Exec::StopLimit {
        stop: dec("150000"),
        limit: dec("150100"),
    };
    let sell_all =
        |qty: Decimal| crypto(Side::Sell, &qty.to_string(), Exec::Market, Tif::Gtc, None);
    for name in cells.split(',').map(str::trim) {
        match name {
            "crypto_limit_gtc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0.0003", far_below.clone(), Tif::Gtc, None),
                )
                .await;
            }
            "crypto_limit_ioc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0.0003", far_below.clone(), Tif::Ioc, None),
                )
                .await;
            }
            "crypto_stop_limit_gtc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0.0001", stop_above.clone(), Tif::Gtc, None),
                )
                .await;
            }
            "crypto_stop_limit_ioc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0.0001", stop_above.clone(), Tif::Ioc, None),
                )
                .await;
            }
            "crypto_market_gtc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0.00015", Exec::Market, Tif::Gtc, None),
                )
                .await;
                close(&broker, PAIR, sell_all).await;
            }
            "crypto_market_ioc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0.00015", Exec::Market, Tif::Ioc, None),
                )
                .await;
                close(&broker, PAIR, sell_all).await;
            }
            "crypto_notional_market_gtc" => {
                cell(
                    &broker,
                    name,
                    crypto(Side::Buy, "0", Exec::Market, Tif::Gtc, Some("10")),
                )
                .await;
                close(&broker, PAIR, sell_all).await;
            }
            "contracts" => {
                far_otm_call(&http).await;
            }
            option_cell if option_cell.starts_with("option_") => {
                let (symbol, expiry, strike) = far_otm_call(&http).await;
                let tif = if option_cell.ends_with("_gtc") {
                    Tif::Gtc
                } else {
                    Tif::Day
                };
                let exec = match option_cell
                    .trim_end_matches("_gtc")
                    .trim_end_matches("_day")
                {
                    "option_market" => Exec::Market,
                    "option_limit" => Exec::Limit(dec("0.01")),
                    "option_stop" => Exec::Stop(dec("5")),
                    "option_stop_limit" => Exec::StopLimit {
                        stop: dec("5"),
                        limit: dec("5.05"),
                    },
                    other => panic!("unknown option cell {other}"),
                };
                cell(&broker, name, option(expiry, strike, Side::Buy, exec, tif)).await;
                close(&broker, &symbol, |_| {
                    option(expiry, strike, Side::Sell, Exec::Market, Tif::Day)
                })
                .await;
            }
            other => panic!("unknown cell {other}"),
        }
    }
}
