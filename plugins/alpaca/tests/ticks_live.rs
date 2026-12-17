//! Live measurement of the tick subscriptions through the client's own
//! `subscribe_ticks`: each `channel:item` in `TICKS` (e.g.
//! `trades:equity:AAPL,statuses:equity:AAPL,orderbooks:crypto:BTC/USD`) prints the socket's control
//! frames and its first three envelopes inside `TICKS_SECS` (default 30).
//! Market data only; credentials from the environment or `.env`, never printed;
//! without them or `TICKS` the test prints SKIP:
//!
//!   TICKS=trades:equity:AAPL cargo test -p taji-alpaca --test ticks_live -- --ignored --nocapture

mod common;

use std::time::Duration;

use taji_alpaca::live::{Channel, TickFrame};
use taji_alpaca::{AlpacaClient, PAPER_TRADING_URL};

/// The socket's own log lines: its handshake, subscription acks and errors.
struct Controls;

impl log::Log for Controls {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.target().starts_with("taji_alpaca::live")
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            println!("[{}] {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

#[tokio::test]
#[ignore = "dials Alpaca's market-data sockets"]
async fn each_tick_subscription_prints_what_it_hears() {
    log::set_logger(&Controls).expect("one logger");
    log::set_max_level(log::LevelFilter::Debug);
    const WORD: &str = "each_tick_subscription_prints_what_it_hears";
    let env = |name: &str| {
        let value = taji_live::env::secret(name);
        if value.is_none() {
            taji_live::cell("alpaca", "all", WORD, &format!("SKIP no {name}"));
        }
        value
    };
    let Some((key, secret, ticks)) = (|| {
        Some((
            env("ALPACA_API_KEY")?,
            env("ALPACA_API_SECRET")?,
            env("TICKS")?,
        ))
    })() else {
        return;
    };
    let secs = std::env::var("TICKS_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let client = AlpacaClient::new(
        common::login(key, secret),
        PAPER_TRADING_URL,
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    );
    let mut held = Vec::new();
    for ask in ticks.split(',') {
        let (channel, symbol) = ask.split_once(':').expect("channel:item");
        let channel = match channel {
            "trades" => Channel::Trades,
            "quotes" => Channel::Quotes,
            "statuses" => Channel::Statuses,
            "orderbooks" => Channel::Orderbooks,
            other => panic!("{other} is not a tick channel"),
        };
        let ticks = client
            .subscribe_ticks(channel, &symbol.parse().expect("an item"))
            .await
            .expect("subscribed");
        held.push((ask.to_string(), ticks));
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(secs);
    for (ask, ticks) in &mut held {
        let mut heard = 0;
        while heard < 3 {
            match tokio::time::timeout_at(until, ticks.recv()).await {
                Err(_) => break,
                Ok(Ok(TickFrame::Envelope(env))) => {
                    heard += 1;
                    println!("{ask}: {env}");
                }
                Ok(Ok(TickFrame::Ended(why) | TickFrame::Refused(why))) => {
                    println!("{ask}: ENDED {why}");
                    break;
                }
                Ok(Err(e)) => {
                    println!("{ask}: {e}");
                    break;
                }
            }
        }
        println!("{ask}: {heard} envelope(s)");
    }
}
