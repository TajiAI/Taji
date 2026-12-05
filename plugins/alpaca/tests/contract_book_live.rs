//! `get-option-contract-symbol_or_id` and `CryptoLatestOrderbooks` through the
//! client, read only; credentials from the environment or `.env`, never
//! printed; without them a test prints SKIP:
//!
//!   ALPACA_API_KEY=… ALPACA_API_SECRET=… cargo test -p taji-alpaca --test contract_book_live -- --ignored --nocapture

mod common;

use taji_alpaca::{AlpacaClient, PAPER_TRADING_URL};

/// The client, or `None` after a `SKIP no <NAME>` cell for `word`.
fn client(word: &str) -> Option<AlpacaClient> {
    let env = |name| {
        let value = taji_live::env::secret(name);
        if value.is_none() {
            taji_live::cell("alpaca", "all", word, &format!("SKIP no {name}"));
        }
        value
    };
    let (key, secret) = (env("ALPACA_API_KEY")?, env("ALPACA_API_SECRET")?);
    Some(AlpacaClient::new(
        common::login(key, secret),
        PAPER_TRADING_URL,
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    ))
}

#[tokio::test]
#[ignore = "reads Alpaca with ALPACA_API_KEY / ALPACA_API_SECRET"]
async fn one_listed_contract_is_its_row() {
    let Some(client) = client("one_listed_contract_is_its_row") else {
        return;
    };
    let listing = client
        .option_contracts_raw("AAPL", &taji_alpaca::reads::ChainFilter::default())
        .await
        .expect("AAPL's contracts");
    let listed = taji_alpaca::reads::rows_under(&listing.pages, "option_contracts", None)
        .expect("AAPL's contracts");
    let symbol = listed[0]["symbol"].as_str().expect("a listed symbol");
    let raw = client
        .option_contract_raw(symbol)
        .await
        .expect("its contract");
    let answers = taji_alpaca::reads::answers(&raw.pages).expect("its row");
    let row = &answers[0];
    println!("{symbol}: {row}");
    assert_eq!(row["symbol"], symbol);
    assert_eq!(row["underlying_symbol"], "AAPL");
}

#[tokio::test]
#[ignore = "reads Alpaca with ALPACA_API_KEY / ALPACA_API_SECRET"]
async fn the_latest_btc_book_has_both_sides() {
    let Some(client) = client("the_latest_btc_book_has_both_sides") else {
        return;
    };
    let books = client
        .latest_orderbooks(&["BTC/USD".to_string()])
        .await
        .expect("the book");
    let book = &books["BTC/USD"];
    println!(
        "t {} bids {} asks {}",
        book["t"],
        book["b"].as_array().map_or(0, Vec::len),
        book["a"].as_array().map_or(0, Vec::len)
    );
    assert!(!book["b"].as_array().unwrap().is_empty());
    assert!(!book["a"].as_array().unwrap().is_empty());
}
