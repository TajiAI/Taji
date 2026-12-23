//! Financial Modeling Prep's live suite (the contract: `taji-live`'s header),
//! against the user's own key: `cargo test -p taji-fmp --test live --
//! --ignored --test-threads=1 [filter]`. Without `FMP_API_KEY` a test prints
//! SKIP, and a read the key's plan lacks prints `SKIP plan`. Reads only;
//! `check` sends a made-up key and needs none.

use std::collections::BTreeSet;
use std::time::Duration;

use rust_decimal::Decimal;
use taji_brokerage::egress::{Egress, Grant, Login};
use taji_brokerage::reference::corporate_actions::Row as Action;
use taji_brokerage::reference::insider_trades::Row as Trade;
use taji_brokerage::reference::ipos::Row as Offering;
use taji_brokerage::reference::political_trades::Row as Disclosed;
use taji_brokerage::reference::{Caev, EstimateLine, Line, Period};
use taji_brokerage::{BrokerageError, DataProduct, InstrumentClass, Subject};
use taji_fmp::live::{FmpStream, HOSTS, Heard};
use taji_fmp::source::{FACTS, answer};
use taji_fmp::{BASE_URL, Client, FmpError, parse_bars};
use taji_plugin::vendor::releases::{Event, Role, events_ask, events_of};
use taji_plugin::vendor::types::{Adjustment, Timeframe};
use taji_plugin::vendor::{Rows, Unit, VendorError};
use zeroize::Zeroizing;

/// `key`'s login, admitted toward FMP's hosts as the kernel admits a linked
/// one.
fn login(key: String) -> Login {
    Egress::new().admit(Grant {
        plugin: "fmp",
        record: "fmp",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key))],
        hosts: &[
            "financialmodelingprep.com",
            "websockets.financialmodelingprep.com",
            "crypto.financialmodelingprep.com",
            "forex.financialmodelingprep.com",
        ],
        reveal: &[],
    })
}

fn over(key: String) -> Client {
    Client::new(login(key), BASE_URL)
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

/// `product` of AAPL, or of the market over its last `market` days.
fn spanning(product: DataProduct, market: Option<i64>) -> Unit {
    let aapl = ask(product, &[]);
    let Some(days) = market else { return aapl };
    let to = taji_plugin::clock::now().as_second();
    Unit {
        asked: None,
        from: Some(to - days * 86_400),
        to: Some(to),
        ..aapl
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
    let got = mapped("search", &ask(DataProduct::Search, &[("search", "AAPL")])).await;
    let Some(Rows::Search(rows)) = got else {
        return;
    };
    assert!(rows.iter().any(|row| row.symbol == "AAPL"), "{rows:?}");
    cell("search", "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn instrument() {
    let got = mapped("instrument", &ask(DataProduct::Instrument, &[])).await;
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
    let got = mapped(kind, &ask(DataProduct::Fundamentals, &[("kind", kind)])).await;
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

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn fundamentals_analyst() {
    fundamentals("analyst", Line::TargetPrice).await;
}

/// AAPL's reports, or a week of the market's: each known by now, one of them out.
async fn earnings(word: &str, market: Option<i64>) {
    let got = mapped(word, &spanning(DataProduct::Earnings, market)).await;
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
    let got = mapped(word, &spanning(DataProduct::CorporateActions, market)).await;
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
    let got = mapped("ipos", &spanning(DataProduct::Ipos, Some(30))).await;
    let Some(Rows::Ipos(rows)) = got else {
        return;
    };
    assert!(rows.iter().any(|row| row.company.is_some()), "{rows:?}");
    assert!(rows.iter().any(|row| row.status.is_some()), "{rows:?}");
    let priced = |row: &Offering| row.price_low.is_some() || row.offer_price.is_some();
    assert!(rows.iter().any(priced), "{rows:?}");
    cell("ipos", "PASS");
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

/// `ask`'s insiders' trades, each known by now and some a buy or a sale; `None`
/// as [`mapped`]'s.
async fn insider_trades(word: &str, ask: &Unit) -> Option<Vec<Trade>> {
    let Rows::InsiderTrades(rows) = mapped(word, ask).await? else {
        panic!("not insiders' trades");
    };
    let now = taji_plugin::clock::now().as_second();
    assert!(!rows.is_empty(), "{word} is empty");
    for row in &rows {
        assert!(row.knowable_utc <= now && row.filed.is_some(), "{row:?}");
        assert!(row.insider_cik.is_some(), "{row:?}");
    }
    let dealt = |row: &Trade| row.code == "P" || row.code == "S";
    assert!(rows.iter().any(dealt), "{rows:?}");
    cell(word, "PASS");
    Some(rows)
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn insider_trades_of_a_stock() {
    let ask = ask(DataProduct::InsiderTrades, &[]);
    insider_trades("insider_trades", &ask).await;
}

/// The market's latest, then the first insider's of it.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn insider_trades_of_the_market_and_an_insider() {
    let latest = Unit {
        asked: None,
        ..ask(DataProduct::InsiderTrades, &[])
    };
    let Some(rows) = insider_trades("insider_trades_latest", &latest).await else {
        return;
    };
    let dealer = (rows.iter()).find(|row| row.code == "P" || row.code == "S");
    let cik = dealer.and_then(|row| row.insider_cik.clone());
    let cik = cik.expect("an insider who dealt");
    let own = Unit {
        asked: None,
        ..ask(DataProduct::InsiderTrades, &[("insider", &cik)])
    };
    let word = "insider_trades_of_an_insider";
    let Some(rows) = insider_trades(word, &own).await else {
        return;
    };
    assert!(
        rows.iter()
            .all(|row| row.insider_cik.as_ref() == Some(&cik))
    );
}

/// `ask`'s disclosed trades, each known by now and some with an amount; `None`
/// as [`mapped`]'s.
async fn political_trades(word: &str, ask: &Unit) -> Option<Vec<Disclosed>> {
    let Rows::PoliticalTrades(rows) = mapped(word, ask).await? else {
        panic!("not Congress's trades");
    };
    let now = taji_plugin::clock::now().as_second();
    assert!(!rows.is_empty(), "{word} is empty");
    assert!(rows.iter().all(|row| row.knowable_utc <= now), "{rows:?}");
    assert!(rows.iter().any(|row| row.amount_min.is_some()), "{rows:?}");
    Some(rows)
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn political_trades_of_a_stock() {
    let word = "political_trades";
    let ask = ask(DataProduct::PoliticalTrades, &[]);
    if political_trades(word, &ask).await.is_some() {
        cell(word, "PASS");
    }
}

/// Both chambers' latest, then the first member's of them by name.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn political_trades_of_the_market_and_a_member() {
    let word = "political_trades_latest";
    let latest = Unit {
        asked: None,
        ..ask(DataProduct::PoliticalTrades, &[])
    };
    let Some(rows) = political_trades(word, &latest).await else {
        return;
    };
    for chamber in ["senate", "house"] {
        let of = |row: &Disclosed| row.chamber.as_deref() == Some(chamber);
        assert!(rows.iter().any(of), "none of the {chamber}");
    }
    cell(word, "PASS");
    let (word, name) = ("political_trades_of_a_member", &rows[0].politician);
    let own = Unit {
        asked: None,
        ..ask(DataProduct::PoliticalTrades, &[("politician", name)])
    };
    let Some(rows) = political_trades(word, &own).await else {
        return;
    };
    assert!(rows.iter().any(|row| row.politician == *name), "{name}");
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn executive_comp() {
    let word = "executive_comp";
    let got = mapped(word, &ask(DataProduct::ExecutiveComp, &[])).await;
    let Some(Rows::ExecutiveComp(rows)) = got else {
        return;
    };
    assert!(!rows.is_empty(), "no pay in five years");
    assert!(rows.iter().all(|row| row.year.is_some()), "{rows:?}");
    assert!(rows.iter().any(|row| row.title.is_some()), "{rows:?}");
    assert!(rows.iter().any(|row| row.total.is_some()), "{rows:?}");
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn constituents() {
    for (index, word, least) in [
        ("index:$SPX", "index constituents", 490),
        ("index:$NDX", "index constituents_ndx", 95),
        ("index:$DJI", "index constituents_dji", 30),
    ] {
        let ask = Unit {
            class: InstrumentClass::Index,
            asked: Some(index.parse().expect("an item")),
            ..ask(DataProduct::Constituents, &[])
        };
        let Some(Rows::Constituents(rows)) = mapped(word, &ask).await else {
            continue;
        };
        assert!(rows.len() >= least, "{index}: {} members", rows.len());
        assert!(rows.iter().all(|row| row.name.is_some()), "{rows:?}");
        cell(word, "PASS");
    }
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn fund_constituents() {
    let word = "constituents";
    let ask = Unit {
        asked: Some("equity:QQQ".parse().expect("an item")),
        ..ask(DataProduct::Constituents, &[])
    };
    let Some(Rows::Constituents(rows)) = mapped(word, &ask).await else {
        return;
    };
    assert!(rows.len() >= 95, "{} members", rows.len());
    assert!(rows.iter().all(|row| row.name.is_some()), "{rows:?}");
    let total: Decimal = rows.iter().filter_map(|row| row.weight).sum();
    assert!(
        (90.into()..=101.into()).contains(&total),
        "weights sum to {total}"
    );
    cell(word, "PASS");
}

/// AAPL's consensus of each period: its lines in order, revenue and EPS each of
/// some analysts, one of them of a period to come.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn estimates() {
    for (period, word) in [
        (Period::Annual, "estimates"),
        (Period::Quarterly, "estimates_quarterly"),
    ] {
        let ask = ask(DataProduct::Estimates, &[("period", period.word())]);
        let Some(Rows::Estimates(rows)) = mapped(word, &ask).await else {
            continue;
        };
        let today = taji_plugin::clock::now().as_second();
        let today = (chrono::DateTime::from_timestamp(today, 0).expect("now")).date_naive();
        for line in [EstimateLine::Revenue, EstimateLine::Eps] {
            let mut of = rows.iter().filter(|row| row.line == Some(line));
            assert!(of.any(|row| row.analysts.is_some()), "{line:?}: {rows:?}");
        }
        assert!(rows.iter().any(|row| row.period_end_date > Some(today)));
        for row in &rows {
            assert_eq!(row.period, Some(period));
            let stated: Vec<_> = [row.low, row.mean, row.high]
                .into_iter()
                .flatten()
                .collect();
            assert!(stated.is_sorted(), "low, mean, high: {row:?}");
        }
        cell(word, "PASS");
    }
}

/// `ask`'s ratings, the newest first, each a grade or a target.
async fn ratings_of(word: &str, ask: &Unit) {
    let Some(Rows::Ratings(rows)) = mapped(word, ask).await else {
        return;
    };
    assert!(!rows.is_empty(), "{word} is empty");
    assert!(
        rows.is_sorted_by_key(|row| std::cmp::Reverse(row.knowable_utc)),
        "{rows:?}"
    );
    let now = taji_plugin::clock::now().as_second();
    for row in &rows {
        assert!(row.knowable_utc <= now, "{row:?}");
        // A plan may lack either route alone.
        assert!(row.grade_to.is_some() || row.target_to.is_some(), "{row:?}");
    }
    cell(word, "PASS");
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn ratings() {
    ratings_of("ratings", &ask(DataProduct::Ratings, &[])).await;
}

#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn ratings_latest() {
    let latest = Unit {
        asked: None,
        ..ask(DataProduct::Ratings, &[])
    };
    ratings_of("ratings_latest", &latest).await;
}

/// AAPL's calls, the newest first, then the newest of them: turns in order, the
/// operator among several speakers.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn transcripts() {
    let word = "transcripts";
    let got = mapped(word, &ask(DataProduct::Transcripts, &[])).await;
    let Some(Rows::Transcripts(calls)) = got else {
        return;
    };
    assert!(
        calls.is_sorted_by_key(|call| std::cmp::Reverse(call.knowable_utc)),
        "{calls:?}"
    );
    assert!(calls.iter().all(|call| call.date.is_some()), "{calls:?}");
    let newest = calls.first().expect("a call");
    let (year, quarter) = (newest.fiscal_year.zip(newest.fiscal_quarter)).expect("its quarter");
    cell(word, "PASS");
    let (word, call) = ("transcripts_of_a_call", format!("{year}Q{quarter}"));
    let ask = ask(DataProduct::Transcripts, &[("call", &call)]);
    let Some(Rows::Transcripts(turns)) = mapped(word, &ask).await else {
        return;
    };
    let order: Vec<_> = turns.iter().filter_map(|row| row.turn).collect();
    assert!(order.into_iter().eq(1..=turns.len() as i64), "in order");
    let speakers: BTreeSet<_> = turns
        .iter()
        .filter_map(|row| row.speaker.as_ref())
        .collect();
    assert!(speakers.len() > 3, "{speakers:?}");
    assert!(turns.iter().all(|row| row.text.is_some()));
    cell(word, "PASS");
}

/// Each class's socket: a quote and a trade of its busiest symbol, each at an
/// instant. A plan without streams is `SKIP plan`. Only crypto prints at every
/// hour, so another class's silence is `SKIP closed`.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn sockets() {
    // As the kernel does at boot: two providers are in the tree, and rustls
    // picks neither.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    for (class, url) in HOSTS {
        let symbol = match class {
            InstrumentClass::Crypto => "btcusd",
            InstrumentClass::Forex => "eurusd",
            _ => "spy",
        };
        let word = format!("{} live", class.wire());
        let Some(key) = taji_live::env::secret("FMP_API_KEY") else {
            cell(&word, "SKIP no FMP_API_KEY");
            continue;
        };
        let stream = FmpStream::new(login(key), url);
        let mut heard = stream.subscribe(symbol);
        let mut wanted = BTreeSet::from(["Q", "T"]);
        let listen = async {
            while !wanted.is_empty() {
                match heard.recv().await.expect("the socket's word") {
                    Heard::Tick(frame) => {
                        assert!(frame["t"].as_i64().is_some(), "{word}: no instant");
                        wanted.remove(frame["type"].as_str().unwrap_or_default());
                    }
                    Heard::Refused(_) => return "SKIP plan",
                    Heard::Shut(why) | Heard::Lapsed(why) => panic!("{word}: {why}"),
                }
            }
            "PASS"
        };
        let outcome = tokio::time::timeout(Duration::from_secs(45), listen).await;
        assert!(
            outcome.is_ok() || class != InstrumentClass::Crypto,
            "{word}: no {wanted:?} in 45 s"
        );
        cell(&word, outcome.unwrap_or("SKIP closed"));
    }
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

/// The US calendar of the last 31 days: each headline event a month holds is
/// there by FMP's name, some with an estimate in a unit.
#[tokio::test]
#[ignore = "needs FMP_API_KEY"]
async fn economic() {
    let word = "economic";
    let Some(client) = client(word) else { return };
    let now = taji_plugin::clock::now().as_second();
    let day = |at: i64| (chrono::DateTime::from_timestamp(at, 0).expect("a day")).date_naive();
    let ask = events_ask(day(now - 31 * 86_400), day(now), &["US".into()]);
    let body = match answer(&client, &ask).await {
        Ok(body) => body,
        Err(VendorError::PlanRefused(_)) => return cell(word, "SKIP plan"),
        Err(e) => panic!("{e:?}"),
    };
    let events = events_of(&body).expect("events");
    let Some(Role::Calendar(names)) = FACTS.releases else {
        panic!("no calendar");
    };
    let monthly = |key: &str| !matches!(key, "eci.qoq" | "gdp.qoq" | "fomc.rate");
    for (key, names) in names.iter().filter(|(key, _)| monthly(key)) {
        let held = (events.iter()).any(|event| names.contains(&event.name.as_str()));
        assert!(held, "{key}: none named {names:?}");
    }
    let judged = |event: &Event| event.estimate.is_some() && event.measure.is_some();
    assert!(events.iter().any(judged), "no estimate in a unit");
    cell(word, "PASS");
}
