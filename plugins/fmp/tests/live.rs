//! Financial Modeling Prep's live suite (the contract: `taji-live`'s header),
//! against the user's own key: `cargo test -p taji-fmp --test live --
//! --ignored --test-threads=1 [filter]`. Without `FMP_API_KEY` a test prints
//! SKIP, and a read the key's plan lacks prints `SKIP plan`. Reads only;
//! `check` sends a made-up key and needs none.

use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::reference::corporate_actions::Row as Action;
use taji_brokerage::reference::ipos::Row as Offering;
use taji_brokerage::reference::{Caev, Line};
use taji_brokerage::{BrokerageError, DataProduct, InstrumentClass, Subject};
use taji_fmp::source::{FACTS, answer};
use taji_fmp::{BASE_URL, Client, FmpError, parse_bars};
use taji_plugin::vendor::types::{Adjustment, Timeframe};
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

/// `product` of AAPL, or of the market over its last `market` days, mapped as
/// the hub maps it, in the cell `word`; `None`, the cell written, without a key
/// or where the plan lacks it.
async fn rows(
    word: &str,
    product: DataProduct,
    words: &[(&str, &str)],
    market: Option<i64>,
) -> Option<Rows> {
    let fmp = client(word)?;
    let to = taji_plugin::clock::now().as_second();
    let ask = Unit {
        product,
        class: InstrumentClass::Equity,
        asked: (market.is_none()).then(|| "equity:AAPL".parse().expect("an item")),
        from: market.map(|days| to - days * 86_400),
        to: market.map(|_| to),
        limit: None,
        words: (words.iter())
            .map(|(word, value)| ((*word).to_string(), (*value).to_string()))
            .collect(),
        refresh: false,
    };
    match answer(&fmp, &ask).await {
        Ok(body) => {
            let now = taji_plugin::clock::now().as_second();
            Some((FACTS.rows)(product, &body, now))
        }
        Err(VendorError::PlanRefused(why) | VendorError::NoSource(why))
            if ["plan refused", "Premium Query Parameter"]
                .iter()
                .any(|said| why.contains(said)) =>
        {
            cell(word, "SKIP plan");
            None
        }
        Err(e) => {
            cell(word, "REFUSED");
            panic!("{word}: {e}")
        }
    }
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn search() {
    let got = rows("search", DataProduct::Search, &[("search", "AAPL")], None).await;
    let Some(Rows::Search(rows)) = got else {
        return;
    };
    assert!(rows.iter().any(|row| row.symbol == "AAPL"), "{rows:?}");
    cell("search", "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn instrument() {
    let got = rows("instrument", DataProduct::Instrument, &[], None).await;
    let Some(Rows::Instrument(rows)) = got else {
        return;
    };
    assert_eq!(rows[0].kind.as_deref(), Some("stock"));
    assert!(rows[0].listed_date.is_some(), "{rows:?}");
    cell("instrument", "PASS");
}

/// AAPL's `kind`: `line` among its rows, each known by now and two days or more
/// after its period's last, which a filing time filled in off that date is not.
async fn fundamentals(kind: &str, line: Line) {
    let got = rows(kind, DataProduct::Fundamentals, &[("kind", kind)], None).await;
    let Some(Rows::Fundamentals(rows)) = got else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    assert!(rows.iter().any(|row| row.line == Some(line)), "{kind}");
    for row in &rows {
        let closed = row.period_end_date.map_or(0, |day| {
            day.and_time(Default::default()).and_utc().timestamp() + 2 * 86_400
        });
        assert!((closed..=now).contains(&row.knowable_utc), "{row:?}");
    }
    cell(kind, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn fundamentals_income() {
    fundamentals("income", Line::NetIncome).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn fundamentals_balance() {
    fundamentals("balance", Line::TotalAssets).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn fundamentals_cash_flow() {
    fundamentals("cash_flow", Line::OperatingCashFlow).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn fundamentals_float() {
    fundamentals("float", Line::Float).await;
}

/// AAPL's reports, or a week of the market's: each known by now, one of them out.
async fn earnings(word: &str, market: Option<i64>) {
    let got = rows(word, DataProduct::Earnings, &[], market).await;
    let Some(Rows::Earnings(rows)) = got else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    assert!(rows.iter().all(|row| row.knowable_utc <= now), "{rows:?}");
    assert!(rows.iter().any(|row| row.eps_actual.is_some()), "{rows:?}");
    assert!(rows.iter().any(|row| row.timing.is_some()), "{rows:?}");
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn earnings_of_a_stock() {
    earnings("earnings", None).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn earnings_of_the_market() {
    earnings("earnings_market", Some(7)).await;
}

/// AAPL's actions, or a month of the market's: a dividend paid and a split of
/// two share counts among them.
async fn corporate_actions(word: &str, market: Option<i64>) {
    let got = rows(word, DataProduct::CorporateActions, &[], market).await;
    let Some(Rows::CorporateActions(rows)) = got else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    assert!(rows.iter().all(|row| row.knowable_utc <= now), "{rows:?}");
    let any = |caevs: &[Caev], stated: fn(&Action) -> bool| {
        (rows.iter()).any(|row| row.caev.is_some_and(|caev| caevs.contains(&caev)) && stated(row))
    };
    assert!(any(&[Caev::Dvca], |row| row.amount.is_some()), "{rows:?}");
    let shares = |row: &Action| row.ratio_from.is_some() && row.ratio_to.is_some();
    assert!(any(&[Caev::Splf, Caev::Splr], shares), "{rows:?}");
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn corporate_actions_of_a_stock() {
    corporate_actions("corporate_actions", None).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn corporate_actions_of_the_market() {
    corporate_actions("corporate_actions_market", Some(30)).await;
}

/// A month's offerings, some with a company, a status and a price: the fields
/// are read off FMP's client types, not a measured answer.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn ipos() {
    let got = rows("ipos", DataProduct::Ipos, &[], Some(30)).await;
    let Some(Rows::Ipos(rows)) = got else {
        return;
    };
    assert!(rows.iter().any(|row| row.company.is_some()), "{rows:?}");
    assert!(rows.iter().any(|row| row.status.is_some()), "{rows:?}");
    let priced = |row: &Offering| row.price_low.is_some() || row.offer_price.is_some();
    assert!(rows.iter().any(priced), "{rows:?}");
    cell("ipos", "PASS");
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
