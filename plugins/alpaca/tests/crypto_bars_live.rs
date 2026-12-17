//! Live measurement of the crypto socket through the client's own
//! `subscribe_bars`: `BTC/USD` over `CRYPTO_LIVE_SECS` (default 900: on `us`
//! it prints in about one minute in four), every forming and closed minute
//! printed with its arrival. On every event the tape is in order: closes
//! strictly rise and no forming frame is at or before the last close; a
//! close may land after the next minute's forming frames (2026-10-21: a new
//! minute is never held), counted as late. A forming frame between two
//! closes is asserted, SKIP when the pair never printed. Market data
//! only, on any key; credentials from the environment, never printed:
//!
//!   set -a; . <.env>; set +a
//!   cargo test -p taji-alpaca --test crypto_bars_live -- --ignored --nocapture

mod common;

use std::time::{Duration, Instant};

use taji_alpaca::{AlpacaClient, PAPER_TRADING_URL};
use taji_plugin::vendor::brokerage::{BarEvent, LiveStream};
use taji_plugin::vendor::types::Timeframe;

#[tokio::test]
#[ignore = "dials Alpaca's crypto socket"]
async fn a_pair_forms_its_minute_between_closes_on_the_crypto_socket() {
    let key = |name| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let secs = std::env::var("CRYPTO_LIVE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(900);
    let client = AlpacaClient::new(
        common::login(key("ALPACA_API_KEY"), key("ALPACA_API_SECRET")),
        PAPER_TRADING_URL,
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    );
    let mut rx = client
        .subscribe_bars(
            &"crypto:BTC/USD".parse().expect("an item"),
            Timeframe::OneMinute,
            None,
        )
        .await
        .expect("subscribed");
    let start = Instant::now();
    let end = start + Duration::from_secs(secs);
    let (mut closes, mut forming, mut between, mut late) = (0, 0, 0, 0);
    let (mut last_close, mut last_forming) = (i64::MIN, i64::MIN);
    while let Ok(event) = tokio::time::timeout_at(end.into(), rx.recv()).await {
        let BarEvent::Live(snap) = event.expect("the channel is open") else {
            continue;
        };
        let b = &snap.bar;
        assert_eq!(b.time % 60, 0);
        let utc = taji_plugin::clock::now().strftime("%H:%M:%S%.3f");
        println!(
            "{utc} +{:>6.1}s {} t {} o {} h {} l {} c {} v {}",
            start.elapsed().as_secs_f64(),
            if snap.is_closed { "CLOSED " } else { "forming" },
            b.time,
            b.open,
            b.high,
            b.low,
            b.close,
            b.volume
        );
        if snap.is_closed {
            assert!(
                b.time > last_close,
                "a close at {} after {last_close}",
                b.time
            );
            if b.time < last_forming {
                late += 1;
            }
            last_close = b.time;
            closes += 1;
        } else {
            assert!(
                b.time > last_close,
                "a forming {} at or before the close {last_close}",
                b.time
            );
            last_forming = b.time;
            forming += 1;
            if closes > 0 {
                between += 1;
            }
        }
    }
    println!(
        "BTC/USD over {secs} s: {closes} closed ({late} after the next minute formed), {forming} forming, {between} after a close"
    );
    assert!(closes >= 1, "no minute closed in {secs} s");
    if forming == 0 {
        println!("SKIP BTC/USD never printed in {secs} s");
        return;
    }
    assert!(between >= 1, "no forming frame after a close in {secs} s");
}
