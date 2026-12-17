//! EDGAR's live suite (the contract: `taji-live`'s header): `cargo test -p
//! taji-edgar --test live -- --ignored --test-threads=1 [filter]` on `make
//! setup`'s `.python` (else `TAJI_PYTHON`). Public, no key; reads only.
//! One unconfined worker ([`Worker::direct`]), its data a fresh temp dir,
//! inherits edgartools' environment, which without `EDGAR_IDENTITY` the suite
//! sets as the hub does: a contact agent of its own minted per run (never a
//! person's), `EDGAR_RATE_LIMIT_PER_SEC=9`. A test that cannot reach
//! `www.sec.gov` prints SKIP; a 403 or 429 prints `REFUSED rate_limited` and
//! fails: the identity or the pace is wrong.

use std::sync::OnceLock;
use std::time::Duration;

use taji_edgar::{Edgar, EdgarError, Filing, Who, accepted_utc};
use taji_python::Worker;

const AAPL: u64 = 320_193;
/// Berkshire Hathaway, a 13F-HR filer.
const FUND: u64 = 1_067_983;
/// Carl C. Icahn, an activist's own submissions index.
const ACTIVIST: u64 = 921_669;

fn edgar() -> &'static Edgar {
    static EDGAR: OnceLock<Edgar> = OnceLock::new();
    EDGAR.get_or_init(|| {
        if std::env::var_os("EDGAR_IDENTITY").is_none() {
            use std::hash::{BuildHasher, Hasher};
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u32(std::process::id());
            // SAFETY: before the worker starts, on the one test thread
            // `--test-threads=1` runs.
            unsafe {
                std::env::set_var(
                    "EDGAR_IDENTITY",
                    format!("Taji {:016x}@taji.is", h.finish()),
                );
                std::env::set_var("EDGAR_RATE_LIMIT_PER_SEC", "9");
            }
        }
        let dir = std::env::temp_dir().join(format!("taji-edgar-live-{}", std::process::id()));
        Edgar::new(Worker::direct(&taji_python::dev_home(), &[], &dir).expect("a worker"))
    })
}

/// Whether `www.sec.gov` answers a TCP open, else the test's SKIP line.
async fn reached(word: &str) -> bool {
    let open = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect("www.sec.gov:443"),
    )
    .await;
    let up = matches!(open, Ok(Ok(_)));
    if !up {
        taji_live::cell("edgar", "equity", word, "SKIP www.sec.gov unreachable");
    }
    up
}

/// `got`'s value, else its `REFUSED` line and a panic.
fn answered<T>(word: &str, got: Result<T, EdgarError>) -> T {
    got.unwrap_or_else(|e| {
        let code = match &e {
            EdgarError::RateLimited { .. } => "rate_limited",
            EdgarError::Decode(_) => "decode",
            EdgarError::Python(_) => "python",
        };
        taji_live::cell("edgar", "equity", word, &format!("REFUSED {code}"));
        panic!("{word}: {e}")
    })
}

async fn index(word: &str, who: Who) -> Vec<Filing> {
    answered(word, edgar().index(&who).await)
}

fn newest<'a>(rows: &'a [Filing], form: &str) -> &'a Filing {
    rows.iter()
        .find(|f| f.form == form)
        .unwrap_or_else(|| panic!("a {form}"))
}

#[tokio::test]
#[ignore = "reads sec.gov"]
async fn filings() {
    if !reached("filings").await {
        return;
    }
    let rows = index("filings", Who::Symbol("AAPL".into())).await;
    let k = newest(&rows, "10-K");
    assert_eq!(k.cik, "320193");
    assert!(k.accepted.is_some() && k.accession.len() == 20, "{k:?}");
    assert!(rows.windows(2).all(|w| w[0].filed >= w[1].filed));
    assert_eq!(index("filings", Who::Cik(AAPL)).await, rows);
    assert!(
        index("filings", Who::Symbol("ZZZZQQ".into()))
            .await
            .is_empty()
    );
    let xom = index("filings", Who::Symbol("XOM".into())).await;
    let ciks: std::collections::BTreeSet<&str> = xom.iter().map(|f| f.cik.as_str()).collect();
    assert!(
        ciks.contains("2115436") && ciks.contains("34088"),
        "{ciks:?}"
    );
    taji_live::cell("edgar", "equity", "filings", "PASS");
}

#[tokio::test]
#[ignore = "reads sec.gov"]
async fn filings_latest() {
    if !reached("filings_latest").await {
        return;
    }
    let day = chrono::NaiveDate::from_ymd_opt(2024, 3, 1);
    let rows = answered("filings_latest", edgar().latest(&["4"], 5, day).await);
    assert_eq!(rows.len(), 5);
    assert!(
        rows.iter()
            .all(|f| f.form == "4" && f.filed.as_str() < "2024-03-01")
    );
    assert!(rows.windows(2).all(|w| w[0].filed >= w[1].filed));
    let now = answered("filings_latest", edgar().latest(&["4"], 5, None).await);
    assert_eq!(now.len(), 5);
    assert!(now.iter().all(|f| f.form == "4"));
    taji_live::cell("edgar", "equity", "filings_latest", "PASS");
}

/// `tariff` in 2025's 10-Ks: across companies, then AAPL's alone.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn filings_text() {
    if !reached("filings_text").await {
        return;
    }
    let span = (
        chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
        chrono::NaiveDate::from_ymd_opt(2025, 12, 31).unwrap(),
    );
    let forms = ["10-K".to_string()];
    let all = answered(
        "filings_text",
        edgar().search("tariff", &forms, None, span, 20).await,
    );
    let ciks: std::collections::BTreeSet<&str> =
        all.hits.iter().map(|h| h.filing.cik.as_str()).collect();
    assert!(
        all.total >= all.hits.len() as u64 && ciks.len() > 1,
        "{ciks:?}"
    );
    assert!(all.hits.iter().all(|h| h.filing.form == "10-K"));
    assert!(
        all.hits
            .iter()
            .filter_map(|h| h.snippet.as_ref())
            .any(|s| s.hit.eq_ignore_ascii_case("tariff"))
    );
    let aapl = answered(
        "filings_text",
        edgar()
            .search("tariff", &forms, Some(&Who::Cik(AAPL)), span, 20)
            .await,
    );
    assert!(!aapl.hits.is_empty() && aapl.hits.iter().all(|h| h.filing.cik == "320193"));
    taji_live::cell("edgar", "equity", "filings_text", "PASS");
}

/// AAPL's FY2025 10-K: its items, Item 1A's text, and an unknown accession.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn filing_sections() {
    if !reached("filing_sections").await {
        return;
    }
    let edgar = edgar();
    let tenk = "0000320193-25-000079";
    let toc = answered("filing_sections", edgar.sections(tenk, None).await).expect("the 10-K");
    assert!(
        toc.accepted.as_deref().and_then(accepted_utc).is_some(),
        "{:?}",
        toc.accepted
    );
    let ids: Vec<&str> = toc.sections.iter().map(|s| s.id.as_str()).collect();
    assert!(
        ["item1", "item1a", "item7", "item8"]
            .iter()
            .all(|i| ids.contains(i)),
        "{ids:?}"
    );
    assert!(toc.sections.iter().all(|s| s.text.is_none()));
    let risk = answered(
        "filing_sections",
        edgar.sections(tenk, Some("item1a")).await,
    )
    .expect("the 10-K");
    let text = risk.sections[0].text.as_deref().unwrap_or_default();
    assert!(
        risk.sections.len() == 1 && text.len() > 10_000,
        "{}",
        text.len()
    );
    assert_eq!(
        answered(
            "filing_sections",
            edgar.sections("0000320193-99-999999", None).await
        ),
        None
    );
    taji_live::cell("edgar", "equity", "filing_sections", "PASS");
}

/// AAPL's Q2 FY22 10-Q states its quarter's revenue at its acceptance, and
/// MSFT's FY2017 10-K labels its dollars `U_iso4217USD`.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn fundamentals() {
    if !reached("fundamentals").await {
        return;
    }
    let got = answered(
        "fundamentals",
        edgar().statements("0000320193-22-000059").await,
    );
    assert!(
        got.accepted_et.as_deref().and_then(accepted_utc).is_some(),
        "{:?}",
        got.accepted_et
    );
    let value = |items: &[taji_edgar::Item], standard: &str, period: &str| {
        items
            .iter()
            .find(|i| i.statement == "income" && i.standard.as_deref() == Some(standard))
            .and_then(|i| i.values.get(period).cloned())
    };
    let positive = |v: Option<String>| v.and_then(|v| v.parse::<i64>().ok()).is_some_and(|v| v > 0);
    assert!(positive(value(
        &got.items,
        "Revenue",
        "duration_2021-12-26_2022-03-26"
    )));
    assert!(got.items.iter().any(|i| i.statement == "cover"));
    let msft = answered(
        "fundamentals",
        edgar().statements("0001564590-17-014900").await,
    );
    assert!(positive(value(
        &msft.items,
        "GrossProfit",
        "duration_2016-07-01_2017-06-30"
    )));
    taji_live::cell("edgar", "equity", "fundamentals", "PASS");
}

/// AAPL's newest Form 4: its header's acceptance, issuer, owner and lines.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn insider_trades() {
    if !reached("insider_trades").await {
        return;
    }
    let rows = index("insider_trades", Who::Cik(AAPL)).await;
    let four = newest(&rows, "4");
    let got = answered("insider_trades", edgar().ownership(four).await);
    assert!(
        got["accepted"].as_str().and_then(accepted_utc).is_some(),
        "{got}"
    );
    assert_eq!(got["issuer_cik"], "320193", "{got}");
    assert!(got["owner"].is_object(), "{got}");
    assert!(
        got["lines"].as_array().is_some_and(|l| !l.is_empty()),
        "{got}"
    );
    taji_live::cell("edgar", "equity", "insider_trades", "PASS");
}

/// Berkshire's newest 13F-HR, in dollars, its lines keyed by CUSIP.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn holdings_filer() {
    if !reached("holdings_filer").await {
        return;
    }
    let rows = index("holdings_filer", Who::Cik(FUND)).await;
    let report = answered(
        "holdings_filer",
        edgar().report(newest(&rows, "13F-HR")).await,
    );
    let total: i64 = report.lines.iter().map(|l| l.value).sum();
    assert!(total > 100_000_000_000, "{total}");
    assert!(report.lines.iter().any(|l| l.cusip.len() == 9));
    taji_live::cell("edgar", "equity", "holdings_filer", "PASS");
}

/// SEC's Form 13F data sets list at least two zips, newest first; none is
/// downloaded.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn holdings_sets() {
    if !reached("holdings_sets").await {
        return;
    }
    let sets = answered("holdings_sets", edgar().sets().await);
    assert!(sets.len() >= 2, "{sets:?}");
    assert!(sets.windows(2).all(|w| w[0].end >= w[1].end));
    assert!(sets.iter().all(|s| s.url.ends_with(".zip")), "{sets:?}");
    taji_live::cell("edgar", "equity", "holdings_sets", "PASS");
}

/// Icahn's newest 13D names its reporting persons; AAPL's newest 13G its
/// holder with a percent of class.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn ownership_stakes() {
    if !reached("ownership_stakes").await {
        return;
    }
    let schedules = |rows: Vec<Filing>, kind: &str| {
        rows.into_iter()
            .find(|f| f.form.contains(kind))
            .unwrap_or_else(|| panic!("a {kind}"))
    };
    let activist = schedules(index("ownership_stakes", Who::Cik(ACTIVIST)).await, "13D");
    let d = answered("ownership_stakes", edgar().schedule(&activist).await);
    assert!(d.error.is_none() && d.accepted.is_some(), "{d:?}");
    assert!(
        d.persons.iter().any(|p| p
            .name
            .as_deref()
            .is_some_and(|n| n.to_uppercase().contains("ICAHN"))),
        "{d:?}"
    );
    let passive = schedules(index("ownership_stakes", Who::Cik(AAPL)).await, "13G");
    let g = answered("ownership_stakes", edgar().schedule(&passive).await);
    assert!(g.error.is_none() && !g.persons.is_empty(), "{g:?}");
    assert!(
        !g.structured || g.persons.iter().any(|p| p.percent.is_some()),
        "{g:?}"
    );
    taji_live::cell("edgar", "equity", "ownership_stakes", "PASS");
}

/// AAPL's newest DEF 14A states Tim Cook's pay.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn executive_comp() {
    if !reached("executive_comp").await {
        return;
    }
    let rows = index("executive_comp", Who::Cik(AAPL)).await;
    let table = answered(
        "executive_comp",
        edgar().comp(newest(&rows, "DEF 14A")).await,
    );
    assert!(
        table.error.is_none() && table.accepted.is_some(),
        "{table:?}"
    );
    let cook = table
        .rows
        .iter()
        .find(|r| r.name.as_deref().is_some_and(|n| n.starts_with("Tim Cook")))
        .expect("Tim Cook");
    assert!(cook.salary.is_some() && cook.total.is_some(), "{cook:?}");
    taji_live::cell("edgar", "equity", "executive_comp", "PASS");
}

#[tokio::test]
#[ignore = "reads edgartools' bundled table"]
async fn cusip_tickers() {
    let got = answered(
        "cusip_tickers",
        edgar()
            .tickers(&["78462F103".into(), "000000000".into()])
            .await,
    );
    assert_eq!(got.get("78462F103").map(String::as_str), Some("SPY"));
    assert!(!got.contains_key("000000000"));
    taji_live::cell("edgar", "equity", "cusip_tickers", "PASS");
}

/// Filers whose submissions mix filing agents' accessions and their own.
const GAP_FILERS: [&str; 10] = [
    "AAPL", "MSFT", "JPM", "XOM", "KO", "WMT", "NVDA", "TSLA", "BRK-B", "CVI",
];

/// Five filings of each of [`GAP_FILERS`]: the submissions'
/// `acceptanceDateTime` against the SGML header's, each gap in seconds
/// (positive: the submissions' instant is later). An accession whose prefix is
/// not its filer's CIK came through a filing agent. A submissions instant
/// earlier than its header's would be lookahead in `filings` index rows: the
/// test names each and fails.
#[tokio::test]
#[ignore = "reads sec.gov"]
async fn acceptance_gap() {
    if !reached("acceptance_gap").await {
        return;
    }
    let edgar = edgar();
    let (mut agents, mut own, mut early) = (0, 0, Vec::new());
    for symbol in GAP_FILERS {
        let rows = answered(
            "acceptance_gap",
            edgar.index(&Who::Symbol(symbol.into())).await,
        );
        for f in rows.iter().filter(|f| f.accepted.is_some()).take(5) {
            let index = f
                .accepted
                .as_deref()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .map(|at| at.timestamp());
            let header = answered(
                "acceptance_gap",
                edgar.sections(&f.accession, Some("-")).await,
            )
            .and_then(|s| s.accepted)
            .as_deref()
            .and_then(accepted_utc);
            let by = if f
                .accession
                .trim_start_matches('0')
                .starts_with(&format!("{}-", f.cik))
            {
                own += 1;
                "self"
            } else {
                agents += 1;
                "agent"
            };
            let gap = index.zip(header).map(|(i, h)| i - h);
            taji_live::note(&format!(
                "GAP {symbol} {} {} {by} {}",
                f.accession,
                f.form,
                gap.map_or("unknown".into(), |g| format!("{g} s"))
            ));
            if gap.is_some_and(|g| g < 0) {
                early.push(f.accession.clone());
            }
        }
    }
    assert!(agents > 0 && own > 0, "agents {agents}, self {own}");
    assert!(
        early.is_empty(),
        "submissions earlier than the header: {early:?}"
    );
    taji_live::cell("edgar", "equity", "acceptance_gap", "PASS");
}
