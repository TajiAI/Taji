//! Yahoo's live suite (the contract: `taji-live`'s header): from
//! the repo root, `cargo test -p taji-yahoo --test live -- --ignored
//! --test-threads=1 [filter]`. Public, no key, the repo's Python (`TAJI_PYTHON`). Reads only.

use taji_python::Worker;
use taji_yahoo::{Client, Interval};

fn yahoo() -> Client {
    let data = std::env::temp_dir().join(format!("taji-yahoo-live-{}", std::process::id()));
    Client::new(Worker::direct(&taji_python::dev_home(), &[], &data).expect("a worker"))
}

/// [`Client::bars_raw`]'s page as the typed [`taji_yahoo::Bars`] it holds, and
/// [`Client::page`]'s answer as the `T` the hub reads it as.
trait Typed {
    async fn one<T: serde::de::DeserializeOwned>(
        &self,
        name: &'static str,
        args: Vec<serde_json::Value>,
    ) -> Result<T, String>;

    async fn bars(
        &self,
        symbol: &str,
        interval: Interval,
        start: i64,
        end: i64,
        prepost: bool,
    ) -> Result<taji_yahoo::Bars, String>;
}

impl Typed for Client {
    async fn one<T: serde::de::DeserializeOwned>(
        &self,
        name: &'static str,
        args: Vec<serde_json::Value>,
    ) -> Result<T, String> {
        let page = self.page(name, args).await?;
        taji_yahoo::answer(&[bytes::Bytes::from(page.body)])
    }

    async fn bars(
        &self,
        symbol: &str,
        interval: Interval,
        start: i64,
        end: i64,
        prepost: bool,
    ) -> Result<taji_yahoo::Bars, String> {
        let raw = self.bars_raw(symbol, interval, start, end, prepost).await?;
        serde_json::from_str(&raw.body).map_err(|e| format!("yahoo bars of {symbol}: {e}"))
    }
}

/// [`Client::calendar_pages`]' rows of `kind`, as the hub reads them.
async fn calendar<T: PartialEq + serde::de::DeserializeOwned>(
    client: &Client,
    kind: &'static str,
    start: &str,
    end: &str,
) -> Result<taji_yahoo::Listed<T>, String> {
    let pages = client.calendar_pages(kind, start, end).await?;
    let pages: Vec<bytes::Bytes> = pages.into_iter().map(|p| p.body.into()).collect();
    taji_yahoo::listed(&pages)
}

/// 2024-01-02 00:00 UTC.
const JAN_2: i64 = 1_704_153_600;
const DAY: i64 = 86_400;

#[tokio::test]
#[ignore = "reads Yahoo"]
async fn aapl_info() {
    let info = yahoo().info(&["AAPL".into()]).await.expect("info");
    let aapl = &info[0];
    assert_eq!(aapl.symbol, "AAPL");
    assert!(aapl.market_cap.is_some_and(|cap| cap > 1e11), "{aapl:?}");
    assert!(
        aapl.pe.is_some() && aapl.high_52w.is_some() && aapl.earnings_utc.is_some(),
        "{aapl:?}"
    );
    assert_eq!(aapl.time_zone.as_deref(), Some("America/New_York"));
    taji_live::cell("yahoo", "equity", "aapl_info", "PASS");
}

/// AAPL's first three sessions of 2024, split-adjusted at two decimals, each
/// at its New York date's midnight UTC.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn bars_daily() {
    let got = yahoo()
        .bars("AAPL", Interval::Daily, JAN_2, JAN_2 + 3 * DAY, false)
        .await
        .expect("bars");
    let days: Vec<i64> = got.bars.iter().map(|b| b.time).collect();
    assert_eq!(days, [JAN_2, JAN_2 + DAY, JAN_2 + 2 * DAY], "{got:?}");
    let (open, close) = (got.bars[0].open, got.bars[0].close);
    assert_eq!(got.price_hint, Some(2));
    assert!(
        open > 0.0 && (close * 100.0).round() / 100.0 == close,
        "{got:?}"
    );
    assert!(got.bars[0].volume > 8e7, "{got:?}");
    assert!(got.session_end.is_some() && got.session_day.is_some());
    for symbol in ["ES=F", "^GSPC", "BTC-USD", "BRK-B", "ESZ26.CME"] {
        let got = yahoo()
            .bars(symbol, Interval::Daily, JAN_2, JAN_2 + 3 * DAY, false)
            .await
            .expect("bars");
        assert!(!got.bars.is_empty(), "{symbol}: {got:?}");
    }
    taji_live::cell("yahoo", "equity", "bars_daily", "PASS");
}

/// The last week's minutes answer; a day past the 30-day reach is no bars,
/// never a refusal.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn bars_1m() {
    let now = taji_plugin::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or_default());
    let yahoo = yahoo();
    let week = yahoo
        .bars("AAPL", Interval::OneMinute, now - 7 * DAY, now, false)
        .await
        .expect("bars");
    assert!(week.bars.len() > 390, "{}", week.bars.len());
    assert!(week.bars.windows(2).all(|w| w[0].time < w[1].time));
    let old = yahoo
        .bars(
            "AAPL",
            Interval::OneMinute,
            now - 60 * DAY,
            now - 59 * DAY,
            false,
        )
        .await
        .expect("no bars");
    assert!(old.bars.is_empty());
    let extended = yahoo
        .bars("AAPL", Interval::OneMinute, now - 7 * DAY, now, true)
        .await
        .expect("bars");
    assert!(
        extended.bars.len() > week.bars.len() + 300,
        "{}",
        extended.bars.len()
    );
    taji_live::cell("yahoo", "equity", "bars_1m", "PASS");
}

/// AAPL's 2020 4-for-1 split on its ex-date, and its dividends in dollars.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn corporate_actions() {
    let got = yahoo()
        .one::<taji_yahoo::Actions>("actions", vec!["AAPL".into()])
        .await
        .expect("actions");
    assert!(
        got.splits
            .iter()
            .any(|s| s.day == "2020-08-31" && (s.ratio - 4.0).abs() < 1e-9),
        "{:?}",
        got.splits
    );
    assert!(
        got.dividends
            .iter()
            .any(|d| d.day == "2020-05-08" && d.amount > 0.0 && d.amount < 1.0)
    );
    assert_eq!(got.currency.as_deref(), Some("USD"));
    taji_live::cell("yahoo", "equity", "corporate_actions", "PASS");
}

/// AAPL's releases after the close, newest first, the next unreported.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn earnings() {
    let got = yahoo()
        .one::<Vec<taji_yahoo::Earning>>("earnings", vec!["AAPL".into()])
        .await
        .expect("earnings");
    assert!(got.len() > 20, "{got:?}");
    // The page lists a release twice at times (AAPL 2002-07-16).
    assert!(got.windows(2).all(|w| w[0].day >= w[1].day), "{got:?}");
    assert!(
        got.iter()
            .any(|e| e.actual.is_some() && e.estimate.is_some())
    );
    assert!(
        got.iter()
            .filter(|e| e.actual.is_some())
            .all(|e| e.timing.as_deref() == Some("amc"))
    );
    taji_live::cell("yahoo", "equity", "earnings", "PASS");
}

/// AAPL's two quarters and two years ahead, each dated and covered; a fund has
/// none.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn estimates() {
    let yahoo = yahoo();
    let read = async |symbol: &str| {
        (yahoo.one::<Vec<taji_yahoo::Estimate>>("estimates", vec![symbol.into()]))
            .await
            .expect("estimates")
    };
    let got = read("AAPL").await;
    let periods: Vec<_> = got.iter().filter_map(|e| e.period.as_deref()).collect();
    assert_eq!(periods, ["0q", "+1q", "0y", "+1y"]);
    for estimate in &got {
        assert!(
            (estimate.end.as_deref()).is_some_and(|end| end.parse::<chrono::NaiveDate>().is_ok()),
            "{estimate:?}"
        );
        for of in [&estimate.eps, &estimate.revenue] {
            assert!(of.low <= of.mean && of.mean <= of.high, "{of:?}");
            assert!(of.low.is_some() && of.analysts > Some(0), "{of:?}");
            assert_eq!(of.currency.as_deref(), Some("USD"));
        }
    }
    let fund = read("SPY").await;
    assert!(fund.is_empty(), "{fund:?}");
    taji_live::cell("yahoo", "equity", "estimates", "PASS");
}

/// AAPL's rating changes, each a firm's at an instant, a target on some; a
/// fund has none.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn ratings() {
    let yahoo = yahoo();
    let read = async |symbol: &str| {
        (yahoo.one::<Vec<taji_yahoo::Rated>>("ratings", vec![symbol.into()]))
            .await
            .expect("ratings")
    };
    let got = read("AAPL").await;
    assert!(got.len() > 100, "{}", got.len());
    assert!(got.iter().all(|r| r.at > 0 && r.change.firm.is_some()));
    let actions: std::collections::BTreeSet<&str> = (got.iter())
        .filter_map(|r| r.change.action.as_deref())
        .collect();
    assert!(
        (actions.iter()).all(|a| ["up", "down", "init", "main", "reit"].contains(a)),
        "{actions:?}"
    );
    assert!(
        got.iter()
            .any(|r| r.change.target > Some(0.0) && r.change.prior_target > Some(0.0))
    );
    let fund = read("SPY").await;
    assert!(fund.is_empty(), "{fund:?}");
    taji_live::cell("yahoo", "equity", "ratings", "PASS");
}

/// AAPL's next expiry: calls and puts, quoted, its underlying priced.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn chains() {
    let yahoo = yahoo();
    let listed = yahoo.chain("AAPL", "9999", "9999").await.expect("expiries");
    assert!(
        listed.expiries.len() > 5 && listed.rows.is_empty(),
        "{listed:?}"
    );
    let next = &listed.expiries[0];
    let got = yahoo.chain("AAPL", next, next).await.expect("chain");
    assert!(got.spot.is_some_and(|s| s > 1.0), "{:?}", got.spot);
    assert!(got.rows.len() > 20, "{}", got.rows.len());
    assert!(
        got.rows.iter().any(|r| r.contract.contains('C'))
            && got.rows.iter().any(|r| r.contract.contains('P'))
    );
    assert!(
        got.rows
            .iter()
            .any(|r| r.open_interest.is_some() && r.iv.is_some())
    );
    taji_live::cell("yahoo", "option", "chains", "PASS");
}

/// "apple" finds AAPL first, an equity on NASDAQ.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn search() {
    let got = yahoo()
        .one::<Vec<taji_yahoo::Found>>("search", vec!["apple".into(), 10.into()])
        .await
        .expect("search");
    let aapl = got.iter().find(|f| f.symbol == "AAPL").expect("AAPL");
    assert_eq!(
        (aapl.kind.as_str(), aapl.exchange.as_deref()),
        ("EQUITY", Some("NASDAQ"))
    );
    taji_live::cell("yahoo", "equity", "search", "PASS");
}

/// AAPL's last price and its instant and a pair's last, off one request.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn quotes() {
    let yahoo = yahoo();
    let got = (yahoo.quotes(&["AAPL".into(), "BTC-USD".into()]).await).expect("quotes");
    let [aapl, btc] = got.as_slice() else {
        panic!("two quotes: {got:?}");
    };
    assert_eq!(
        (aapl.symbol.as_str(), btc.symbol.as_str()),
        ("AAPL", "BTC-USD")
    );
    assert!(
        aapl.last.is_some_and(|p| p > 1.0) && aapl.time.is_some(),
        "{aapl:?}"
    );
    assert_eq!(aapl.price_hint, Some(2));
    assert!(btc.last.is_some(), "{btc:?}");
    taji_live::cell("yahoo", "equity", "quotes", "PASS");
}

/// An unknown symbol answers empty (no quote, no actions), never an error;
/// its `info` names no time zone.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn zzzz_unknown_symbol() {
    let yahoo = yahoo();
    let quotes = yahoo.quotes(&["ZZZZQ".into()]).await.expect("quotes");
    assert!(quotes.is_empty(), "{quotes:?}");
    let actions = yahoo
        .one::<taji_yahoo::Actions>("actions", vec!["ZZZZQ".into()])
        .await
        .expect("actions");
    assert!(
        actions.dividends.is_empty() && actions.splits.is_empty(),
        "{actions:?}"
    );
    let info = yahoo.info(&["ZZZZQ".into()]).await.expect("info");
    assert!(info[0].time_zone.is_none(), "{info:?}");
    taji_live::cell("yahoo", "equity", "zzzz_unknown_symbol", "PASS");
}

/// AAPL's fiscal 2024 (ended September) revenue and capex, its quarters, and
/// a balance sheet's current debt; AAPL reports in USD, TM in JPY.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn fundamentals() {
    let yahoo = yahoo();
    let income = yahoo
        .one::<taji_yahoo::Statements>("statements", vec!["AAPL".into(), "income".into()])
        .await
        .expect("income");
    let fy24 = income
        .annual
        .iter()
        .find(|p| p.end == "2024-09-30")
        .expect("FY2024");
    assert!(fy24.lines.get("TotalRevenue").is_some_and(|v| *v > 0.0));
    assert!(income.quarterly.len() >= 4);
    assert_eq!(income.currency.as_deref(), Some("USD"));
    let tm = yahoo
        .one::<taji_yahoo::Statements>("statements", vec!["TM".into(), "income".into()])
        .await
        .expect("TM income");
    assert_eq!(tm.currency.as_deref(), Some("JPY"));
    let flow = yahoo
        .one::<taji_yahoo::Statements>("statements", vec!["AAPL".into(), "cash_flow".into()])
        .await
        .expect("cash flow");
    assert!(flow.annual[0].lines["CapitalExpenditure"] < 0.0);
    let sheet = yahoo
        .one::<taji_yahoo::Statements>("statements", vec!["AAPL".into(), "balance".into()])
        .await
        .expect("balance");
    assert!(sheet.quarterly[0].lines.contains_key("CurrentDebt"));
    taji_live::cell("yahoo", "equity", "fundamentals", "PASS");
}

/// The next week's calendar, every country, then the US alone: Yahoo keeps a
/// window around today, so the span is today's.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn economic() {
    let yahoo = yahoo();
    let today =
        chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).date_naive();
    let (first, last) = (
        today.to_string(),
        (today + chrono::Days::new(7)).to_string(),
    );
    let all = yahoo.economic(&first, &last, &[]).await.expect("economic");
    let countries: std::collections::BTreeSet<&str> =
        all.iter().map(|e| e.country.as_str()).collect();
    assert!(
        all.len() > 100 && countries.len() > 10,
        "{} rows, {countries:?}",
        all.len()
    );
    let us = yahoo
        .economic(&first, &last, &["US".into()])
        .await
        .expect("economic US");
    assert!(
        !us.is_empty() && us.iter().all(|e| e.country == "US"),
        "{us:?}"
    );
    assert!(us.iter().any(|e| e.prior.is_some()), "{us:?}");
    taji_live::cell("yahoo", "economic", "economic", "PASS");
}

/// A week of the market's earnings pages past one page; its splits and IPOs
/// answer, each row under a ticker.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn calendars() {
    let yahoo = yahoo();
    let (start, end) = ("2026-10-26", "2026-11-02");
    let earnings = calendar::<taji_yahoo::Earning>(&yahoo, "earnings", start, end)
        .await
        .expect("earnings");
    assert!(earnings.len() > taji_yahoo::PAGE, "{}", earnings.len());
    let splits = calendar::<taji_yahoo::CalendarSplit>(&yahoo, "splits", start, end)
        .await
        .expect("splits");
    assert!(
        splits.iter().all(|(_, s)| s.old > 0.0 && s.new > 0.0),
        "{splits:?}"
    );
    let ipos = calendar::<taji_yahoo::Ipo>(&yahoo, "ipos", start, end)
        .await
        .expect("ipos");
    assert!(ipos.iter().any(|(_, i)| i.listing.is_some()), "{ipos:?}");
    taji_live::cell("yahoo", "equity", "calendars", "PASS");
}

const CLOCK_24: [&str; 24] = [
    "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00", "07:00", "08:00", "09:00",
    "10:00", "11:00", "12:00", "13:00", "14:00", "15:00", "16:00", "17:00", "18:00", "19:00",
    "20:00", "21:00", "22:00", "23:00",
];

/// `symbol` at each of `ticks` over 2026-10-29 00:00 ET to 2026-10-31 00:00
/// ET: the start sets in `zone` equal the hub's
/// (`engine/crates/taji-trading/src/hub/tests/session_starts.rs`).
async fn hour_starts((class, symbol): (&str, &str), zone: &str, ticks: &[(Interval, &[&str])]) {
    let at = |day| {
        jiff::civil::date(2026, 10, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    };
    let yahoo = yahoo();
    for &(interval, expected) in ticks {
        let got = yahoo
            .bars(symbol, interval, at(29), at(31), false)
            .await
            .unwrap_or_else(|e| panic!("{symbol} {interval:?}: {e}"));
        taji_live::assert_starts(
            &format!("yahoo {symbol} {interval:?}"),
            // Yahoo closes a futures week with flat zero-volume hours (ES=F
            // 2026-10-30 16:00 and 17:00 ET), which are no trading.
            got.bars
                .iter()
                .filter(|b| class != "future" || b.time < at(30) + 16 * 3_600)
                .map(|b| b.time),
            zone,
            expected,
        );
    }
    taji_live::cell("yahoo", class, "bars_hours", "PASS");
}

/// SPY regular: 09:30 to 15:30, and 09:30 and 13:30.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn equity_regular_60m_4h() {
    hour_starts(
        ("equity", "SPY"),
        "America/New_York",
        &[
            (
                Interval::Hour,
                &[
                    "09:30", "10:30", "11:30", "12:30", "13:30", "14:30", "15:30",
                ],
            ),
            (Interval::FourHour, &["09:30", "13:30"]),
        ],
    )
    .await;
}

/// ES=F: the Globex clock hours, 17:00 ET halted. Its 4h is a UTC grid, off
/// the hub's, so the hub asks the 1h alone.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn future_60m() {
    let halted: Vec<&str> = CLOCK_24.into_iter().filter(|h| *h != "17:00").collect();
    hour_starts(
        ("future", "ES=F"),
        "America/New_York",
        &[(Interval::Hour, &halted)],
    )
    .await;
}

/// BTC-USD: the UTC clock and the UTC 4h grid.
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn crypto_60m_4h() {
    hour_starts(
        ("crypto", "BTC-USD"),
        "UTC",
        &[
            (Interval::Hour, &CLOCK_24),
            (
                Interval::FourHour,
                &["00:00", "04:00", "08:00", "12:00", "16:00", "20:00"],
            ),
        ],
    )
    .await;
}

/// Each hour tier of each class asked native over the last week, one `TIER`
/// line per cell: the bars' ET start minutes of the day, and whether every
/// start is on Taji's grid (`open + n*period`; forex counts from 00:00Z).
#[tokio::test]
#[ignore = "reads Yahoo"]
async fn native_tiers_on_tajis_grid() {
    let zone = jiff::tz::TimeZone::get("America/New_York").expect("a New York zone");
    let now = taji_plugin::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or_default());
    let yahoo = yahoo();
    // (class, symbol, session, prepost, open as minutes of the day on its clock, UTC clock)
    let cells = [
        ("equity", "AAPL", "Regular", false, 9 * 60 + 30, false),
        ("equity", "AAPL", "Extended", true, 4 * 60, false),
        ("index", "^GSPC", "Regular", false, 9 * 60 + 30, false),
        ("forex", "EURUSD=X", "-", false, 0, true),
        ("future", "ES=F", "Globex", false, 18 * 60, false),
    ];
    for (class, symbol, session, prepost, open, utc) in cells {
        for (interval, tier, period) in
            [(Interval::Hour, "1h", 60), (Interval::FourHour, "4h", 240)]
        {
            let line = match yahoo
                .bars(symbol, interval, now - 7 * DAY, now, prepost)
                .await
            {
                Err(e) => format!("refusal={e}"),
                Ok(got) => {
                    let minute = |t: i64, tz: &jiff::tz::TimeZone| {
                        let z = jiff::Timestamp::from_second(t)
                            .expect("a time")
                            .to_zoned_datetime(tz.clone());
                        i64::from(z.hour()) * 60 + i64::from(z.minute())
                    };
                    let on = got.bars.iter().all(|b| {
                        let tz = if utc { &jiff::tz::TimeZone::UTC } else { &zone };
                        (minute(b.time, tz) - open).rem_euclid(period) == 0
                    });
                    let starts: std::collections::BTreeSet<i64> =
                        got.bars.iter().map(|b| minute(b.time, &zone)).collect();
                    let starts: Vec<String> = starts
                        .iter()
                        .take(6)
                        .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
                        .collect();
                    let first = got.bars.first().map_or("none".into(), |b| {
                        jiff::Timestamp::from_second(b.time)
                            .expect("a time")
                            .to_zoned_datetime(zone.clone())
                            .strftime("%Y-%m-%d %H:%M")
                            .to_string()
                    });
                    format!(
                        "rows={} first={first} starts={} grid={}",
                        got.bars.len(),
                        starts.join(","),
                        if on { "on" } else { "off" }
                    )
                }
            };
            println!("TIER {class} {symbol} {tier} {session} {line}");
        }
    }
}
