//! Financial Modeling Prep's live suite (the contract: `taji-live`'s header),
//! against the user's own key: `cargo test -p taji-fmp --test live --
//! --ignored --test-threads=1 [filter]`. Without `FMP_API_KEY` a test prints
//! SKIP, and a read the key's plan lacks prints `SKIP plan`. Reads only;
//! `check` sends a made-up key and needs none.

use taji_brokerage::BrokerageError;
use taji_brokerage::egress::{Egress, Grant};
use taji_fmp::source::{FACTS, answer};
use taji_fmp::{BASE_URL, Client, FmpError, parse_bars};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::types::Adjustment;
use taji_plugin::vendor::{Rows, Unit, VendorError};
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

fn cell(word: &str, outcome: &str) {
    taji_live::cell("fmp", "equity", word, outcome);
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

async fn bars(word: &str, basis: Adjustment) {
    let Some(fmp) = client(word) else { return };
    let to = taji_plugin::clock::now().as_second();
    let span = (to - 30 * 86_400, to);
    let got = fmp.bars_raw("AAPL", span.0, span.1, basis).await;
    let Some(raw) = answered(word, got) else {
        return;
    };
    let bars = parse_bars(raw.format, &raw.pages, span).expect("daily rows");
    assert!(bars.len() >= 15, "{} bars in 30 days", bars.len());
    assert!(bars.iter().all(|bar| bar.is_structurally_valid()));
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_split_spinoff() {
    bars("bars", Adjustment::SplitSpinoff).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_raw() {
    bars("bars_raw", Adjustment::Raw).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn bars_dividend() {
    bars("bars_dividend", Adjustment::SplitDividendSpinoff).await;
}

/// `product` of AAPL, as the hub asks it.
fn ask(product: DataProduct, words: &[(&str, &str)]) -> Unit {
    Unit {
        product,
        class: InstrumentClass::Equity,
        asked: Some("equity:AAPL".parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: (words.iter())
            .map(|(word, value)| ((*word).to_string(), (*value).to_string()))
            .collect(),
        refresh: false,
    }
}

/// `ask`'s answer mapped as the hub maps it; `None`, its cell written, without
/// a key or where the plan lacks it.
async fn mapped(word: &str, ask: &Unit) -> Option<Rows> {
    let fmp = client(word)?;
    match answer(&fmp, ask).await {
        Ok(body) => {
            let now = taji_plugin::clock::now().as_second();
            Some((FACTS.rows)(ask.product, &body, now))
        }
        Err(VendorError::PlanRefused(_)) => {
            cell(word, "SKIP plan");
            None
        }
        // FMP's own 402 for a value, or for the screen's route.
        Err(VendorError::NoSource(why)) if why.starts_with("Financial Modeling Prep") => {
            cell(word, "SKIP plan");
            None
        }
        Err(e) => {
            cell(word, "REFUSED");
            panic!("{word}: {e}")
        }
    }
}

async fn rows(product: DataProduct, words: &[(&str, &str)]) -> Option<Rows> {
    mapped(product.wire(), &ask(product, words)).await
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn search() {
    let got = rows(DataProduct::Search, &[("search", "AAPL")]).await;
    let Some(Rows::Search(rows)) = got else {
        return;
    };
    assert!(rows.iter().any(|row| row.symbol == "AAPL"), "{rows:?}");
    cell("search", "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn instrument() {
    let got = rows(DataProduct::Instrument, &[]).await;
    let Some(Rows::Instrument(rows)) = got else {
        return;
    };
    assert_eq!(rows[0].kind.as_deref(), Some("stock"));
    assert!(rows[0].listed_date.is_some(), "{rows:?}");
    cell("instrument", "PASS");
}

/// A week's stories, none published later than now: read as New York time, a
/// UTC stamp would be.
async fn news_of(word: &str, wide: bool) {
    let now = taji_plugin::clock::now().as_second();
    let aapl = ask(DataProduct::News, &[]);
    let ask = Unit {
        asked: aapl.asked.clone().filter(|_| !wide),
        from: Some(now - 7 * 86_400),
        to: None,
        limit: Some(50),
        ..aapl
    };
    let Some(Rows::News(rows)) = mapped(word, &ask).await else {
        return;
    };
    assert!(!rows.is_empty(), "no story in a week");
    let now = taji_plugin::clock::now().as_second();
    for row in &rows {
        assert!(
            row.published_utc <= now,
            "published later than now: {row:?}"
        );
    }
    if !wide {
        assert!(
            rows.iter()
                .all(|row| row.symbols.iter().any(|s| s == "AAPL")),
            "{rows:?}"
        );
    }
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn news() {
    news_of("news", false).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn news_latest() {
    news_of("news_latest", true).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn hotlists() {
    for hotlist in FACTS.hotlists {
        let ask = ask(DataProduct::Screener, hotlist.words);
        let Some(Rows::Screener(rows)) = mapped(hotlist.list, &ask).await else {
            continue;
        };
        assert!(!rows.is_empty(), "{} is empty", hotlist.list);
        for row in &rows {
            assert!(row.last.is_some() && row.change_pct.is_some(), "{row:?}");
        }
        cell(hotlist.list, "PASS");
    }
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn screen() {
    let filter = "priceMoreThan=100;exchange=NASDAQ;isEtf=false";
    let words = [("scan", "screen"), ("filter", filter)];
    let ask = ask(DataProduct::Screener, &words);
    let Some(Rows::Screener(rows)) = mapped("screen", &ask).await else {
        return;
    };
    assert!(rows.iter().any(|row| row.symbol == "AAPL"), "{rows:?}");
    for row in &rows {
        assert!(row.last.is_some_and(|last| last >= 100.into()), "{row:?}");
    }
    cell("screen", "PASS");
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
