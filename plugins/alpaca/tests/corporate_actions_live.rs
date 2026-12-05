//! The rename and merger rows Alpaca serves for known events, printed. Market
//! data only; credentials from the environment or `.env`, never printed;
//! without them the test prints SKIP:
//!
//!   ALPACA_API_KEY=… ALPACA_API_SECRET=… cargo test -p taji-alpaca --test corporate_actions_live -- --ignored --nocapture

mod common;

use taji_alpaca::{AlpacaClient, PAPER_TRADING_URL};

#[tokio::test]
#[ignore = "reads Alpaca's market data with ALPACA_API_KEY / ALPACA_API_SECRET"]
async fn renames_and_mergers_are_served() {
    const WORD: &str = "renames_and_mergers_are_served";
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
    for (symbol, start, end) in [
        ("FB", "2022-06-01", "2022-06-30"),
        ("META", "2022-06-01", "2022-06-30"),
        ("XLNX", "2022-02-01", "2022-02-28"),
        ("TWTR", "2022-10-01", "2022-11-30"),
    ] {
        let raw = client
            .corporate_actions_raw(&[symbol.to_string()], start, end)
            .await
            .expect("a corporate-actions read");
        let ca = taji_alpaca::corporate_actions::parse_pages(&raw.pages).expect("its actions");
        println!("{symbol} {start}..{end}");
        for n in &ca.name_changes {
            println!("  {n:?}");
        }
        for m in &ca.mergers {
            println!("  {m:?}");
        }
        match symbol {
            "FB" | "META" => assert!(
                ca.name_changes
                    .iter()
                    .any(|n| n.old_symbol == "FB" && n.new_symbol == "META")
            ),
            _ => assert!(ca.mergers.iter().any(|m| m.acquiree_symbol == symbol)),
        }
    }
}
