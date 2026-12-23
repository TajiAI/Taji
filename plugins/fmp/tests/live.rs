//! Financial Modeling Prep's live suite (the contract: `taji-live`'s header),
//! against the user's own key: `cargo test -p taji-fmp --test live --
//! --ignored --test-threads=1 [filter]`. Without `FMP_API_KEY` a test prints
//! SKIP, and a read the key's plan lacks prints `SKIP plan`. Reads only;
//! `check` sends a made-up key and needs none.

use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::{BrokerageError, Subject};
use taji_fmp::{BASE_URL, Client, FmpError, parse_bars};
use taji_plugin::vendor::types::{Adjustment, Timeframe};
use zeroize::Zeroizing;

/// A client over `key`, admitted toward FMP's host as the kernel admits a
/// linked one.
fn over(key: String) -> Client {
    let login = Egress::new().admit(Grant {
        plugin: "fmp",
        record: "fmp",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key))],
        hosts: &["financialmodelingprep.com"],
        reveal: &[],
    });
    Client::new(login, BASE_URL)
}

/// `word` is a read of a stock's, or `<class> <read>`.
fn cell(word: &str, outcome: &str) {
    let (class, word) = word.split_once(' ').unwrap_or(("equity", word));
    taji_live::cell("fmp", class, word, outcome);
}

fn client(word: &str) -> Option<Client> {
    let key = taji_live::env::secret("FMP_API_KEY");
    if key.is_none() {
        cell(word, "SKIP no FMP_API_KEY");
    }
    key.map(over)
}

/// `got`'s value; `None`, its cell `SKIP plan`, where the plan lacks it; else
/// its `REFUSED` cell and a panic.
fn answered<T>(word: &str, got: Result<T, BrokerageError>) -> Option<T> {
    let e = match got {
        Ok(value) => return Some(value),
        Err(e) => e,
    };
    let code = match &e {
        BrokerageError::Refused { status: 402, .. } | BrokerageError::Unsupported(_) => {
            cell(word, "SKIP plan");
            return None;
        }
        BrokerageError::RateLimited { .. } | BrokerageError::RateLimitedPart { .. } => {
            "rate_limited"
        }
        BrokerageError::Network(_) => "unreachable",
        _ => "refused",
    };
    cell(word, &format!("REFUSED {code}"));
    panic!("{word}: {e}")
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn quote() {
    let Some(fmp) = client("quotes") else { return };
    let got = fmp.quote("AAPL").await.map_err(Into::into);
    let Some(row) = answered("quotes", got) else {
        return;
    };
    let row = row.expect("AAPL is quoted");
    assert!(
        row["price"].is_number() && row["timestamp"].is_i64(),
        "{row}"
    );
    cell("quotes", "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn quote_list() {
    let Some(fmp) = client("quote_list") else {
        return;
    };
    let got = fmp.quotes(&["AAPL", "MSFT"]).await.map_err(Into::into);
    let Some(rows) = answered("quote_list", got) else {
        return;
    };
    assert_eq!(rows.len(), 2);
    assert!(
        (rows.iter()).all(|row| row["price"].is_number() && row["timestamp"].is_i64()),
        "{rows:?}"
    );
    cell("quote_list", "PASS");
}

/// The last 30 days of `item`, `least` bars or more.
async fn bars(word: &str, item: &str, timeframe: Timeframe, basis: Adjustment, least: usize) {
    let Some(fmp) = client(word) else { return };
    let item: Subject = item.parse().expect("an item");
    let to = taji_plugin::clock::now().as_second();
    let span = (to - 30 * 86_400, to);
    let got = fmp.bars_raw(&item, timeframe, span, basis).await;
    let Some(raw) = answered(word, got) else {
        return;
    };
    let bars = parse_bars(raw.format, &raw.pages, &item, timeframe, span).expect("bar rows");
    assert!(bars.len() >= least, "{} bars in 30 days", bars.len());
    assert!(bars.iter().all(|bar| bar.is_structurally_valid()));
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_split_spinoff() {
    let (day, basis) = (Timeframe::Daily, Adjustment::SplitSpinoff);
    bars("bars", "equity:AAPL", day, basis, 15).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_raw() {
    let (day, basis) = (Timeframe::Daily, Adjustment::Raw);
    bars("bars_raw", "equity:AAPL", day, basis, 15).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_dividend() {
    let (day, basis) = (Timeframe::Daily, Adjustment::SplitDividendSpinoff);
    bars("bars_dividend", "equity:AAPL", day, basis, 15).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_of_each_class() {
    let (day, basis) = (Timeframe::Daily, Adjustment::SplitSpinoff);
    bars("index bars", "index:$SPX", day, basis, 15).await;
    bars("crypto bars", "crypto:BTC/USD", day, basis, 25).await;
    bars("forex bars", "forex:EUR/USD", day, basis, 15).await;
}

/// 15 sessions of 13 half hours at least, so a page's cap that paging does not
/// follow fails here.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_intraday() {
    let (half_hour, split) = (Timeframe::ThirtyMinute, Adjustment::SplitSpinoff);
    bars("bars_30m", "equity:AAPL", half_hour, split, 195).await;
    bars(
        "bars_30m_raw",
        "equity:AAPL",
        half_hour,
        Adjustment::Raw,
        195,
    )
    .await;
    bars("index bars_30m", "index:$SPX", half_hour, split, 195).await;
}

/// An index, a coin and a pair, each alone, then together on the list.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn quotes_of_each_class() {
    let symbols = ["^GSPC", "BTCUSD", "EURUSD"];
    for (word, symbol) in ["index quotes", "crypto quotes", "forex quotes"]
        .into_iter()
        .zip(symbols)
    {
        let Some(fmp) = client(word) else { return };
        let got = fmp.quote(symbol).await.map_err(Into::into);
        let Some(row) = answered(word, got) else {
            continue;
        };
        let row = row.expect("quoted");
        assert!(
            row["price"].is_number() && row["timestamp"].is_i64(),
            "{row}"
        );
        cell(word, "PASS");
    }
    let word = "index quote_list";
    let Some(fmp) = client(word) else { return };
    let got = fmp.quotes(&symbols).await.map_err(Into::into);
    let Some(rows) = answered(word, got) else {
        return;
    };
    assert_eq!(rows.len(), symbols.len(), "{rows:?}");
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "reaches Financial Modeling Prep, needs no key"]
async fn check() {
    match over("0".repeat(32)).check().await {
        Err(FmpError::Refused(_)) => {}
        other => panic!("expected Refused, got {other:?}"),
    }
    cell("check", "PASS");
}
