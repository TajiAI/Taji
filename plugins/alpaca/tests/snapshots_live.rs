//! `StockSnapshots` for 150 symbols in [`MAX_SNAPSHOT_SYMBOLS`] batches, the
//! read `Hub::fetch` makes of a basket. Market data only; credentials from the
//! environment or `.env`, never printed; without them the test prints SKIP:
//!
//!   ALPACA_API_KEY=… ALPACA_API_SECRET=… cargo test -p taji-alpaca --test snapshots_live -- --ignored --nocapture

mod common;

use taji_alpaca::reads::MAX_SNAPSHOT_SYMBOLS;
use taji_alpaca::{AlpacaClient, PAPER_TRADING_URL};
use taji_plugin::vendor::brokerage::InstrumentClass;

const SYMBOLS: [&str; 150] = [
    "AAPL", "MSFT", "NVDA", "AMZN", "GOOGL", "GOOG", "META", "TSLA", "AVGO", "SPY", "JPM", "LLY",
    "V", "UNH", "XOM", "MA", "JNJ", "PG", "HD", "COST", "ABBV", "MRK", "CVX", "KO", "PEP", "WMT",
    "BAC", "ADBE", "CRM", "NFLX", "TMO", "ORCL", "AMD", "ACN", "MCD", "CSCO", "ABT", "LIN", "DHR",
    "WFC", "DIS", "TXN", "INTU", "VZ", "PM", "IBM", "CAT", "QCOM", "AMGN", "NEE", "CMCSA", "PFE",
    "UNP", "GE", "SPGI", "LOW", "RTX", "HON", "AMAT", "T", "BKNG", "COP", "ISRG", "NKE", "ELV",
    "PLD", "SBUX", "MS", "GS", "BLK", "MDT", "DE", "SYK", "LMT", "TJX", "ADP", "GILD", "VRTX",
    "QQQ", "ADI", "CB", "CI", "MDLZ", "REGN", "C", "SCHW", "AMT", "LRCX", "MO", "SO", "BMY", "ZTS",
    "PGR", "DUK", "BSX", "ETN", "SLB", "EOG", "IWM", "CME", "MU", "PANW", "BDX", "ITW", "NOC",
    "SHW", "APD", "CL", "CSX", "USB", "WM", "ICE", "MCO", "HUM", "KLAC", "EQIX", "AON", "PNC",
    "TGT", "FCX", "ORLY", "MPC", "SNPS", "CDNS", "PSX", "GD", "EMR", "NSC", "MAR", "APH", "ROP",
    "HCA", "MSI", "PH", "AJG", "TT", "ECL", "CTAS", "CMG", "TDG", "ADSK", "AZO", "MCHP", "KMB",
    "AIG", "AFL", "WELL", "TRV", "SRE", "PCAR",
];

#[tokio::test]
#[ignore = "reads Alpaca's market data with ALPACA_API_KEY / ALPACA_API_SECRET"]
async fn a_basket_is_answered_in_its_batches() {
    const WORD: &str = "a_basket_is_answered_in_its_batches";
    let env = |name| {
        let value = taji_live::env::secret(name);
        if value.is_none() {
            taji_live::cell("alpaca", "all", WORD, &format!("SKIP no {name}"));
        }
        value
    };
    let Some((key, secret)) = (|| Some((env("ALPACA_API_KEY")?, env("ALPACA_API_SECRET")?)))()
    else {
        return;
    };
    let client = AlpacaClient::new(
        common::login(key, secret),
        PAPER_TRADING_URL,
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    );
    let symbols: Vec<String> = SYMBOLS.iter().map(|s| (*s).to_string()).collect();
    let mut rows = 0;
    for batch in symbols.chunks(MAX_SNAPSHOT_SYMBOLS) {
        let (feed, map) = client
            .snapshots(InstrumentClass::Equity, batch)
            .await
            .expect("a snapshot batch");
        println!(
            "{} symbols on {feed}: {} answered",
            batch.len(),
            map.as_object().map_or(0, |m| m.len())
        );
        for symbol in batch {
            let snap = &map[symbol];
            if !snap["latestTrade"]["p"].is_null() || !snap["dailyBar"].is_null() {
                rows += 1;
            }
        }
    }
    assert!(rows >= 140, "{rows} of 150 carry a trade or a session");
}
