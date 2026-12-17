//! The filings family over `fake`: `get/filings`, `get/filing_sections`,
//! `get/fundamentals`, `get/executive_comp`, `get/insider_trades`,
//! `get/ownership_stakes`, `get/holdings`, `get/news`, `get/earnings`,
//! `get/corporate_actions`, `get/ipos` and `get/economic`, each answering the
//! row `examples/headless/filings.rs` made up.

use arrow::array::RecordBatch;
use arrow::util::display::array_value_to_string;
use rust_decimal::Decimal;

use super::boot;
use super::kernel::Kernel;

pub const COVERS: &[(&str, fn())] = &[
    ("/get/filings", sec),
    ("/get/filing_sections", sec),
    ("/get/fundamentals", statements),
    ("/get/executive_comp", statements),
    ("/get/insider_trades", holders),
    ("/get/ownership_stakes", holders),
    ("/get/holdings", holders),
    ("/get/news", feeds),
    ("/get/earnings", feeds),
    ("/get/corporate_actions", feeds),
    ("/get/ipos", calendars),
    ("/get/economic", calendars),
];

const ACCESSION: &str = "0000000001-26-000007";
const SPAN: &str = "from=2026-11-01&to=2026-11-14";

/// `path`'s one Arrow answer, as one batch.
fn get(kernel: &Kernel, path: &str) -> RecordBatch {
    let (code, body) = kernel.ask("GET", path, "").expect("the kernel answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let batches: Vec<RecordBatch> = reader.flatten().collect();
    arrow::compute::concat_batches(&batches[0].schema(), &batches).unwrap()
}

/// `column` of `row` as text; a number is normalized (`1.50` is `1.5`).
fn cell(batch: &RecordBatch, column: &str, row: usize) -> String {
    let array = batch
        .column_by_name(column)
        .unwrap_or_else(|| panic!("no column {column}"));
    let text = array_value_to_string(array, row).unwrap();
    match text.parse::<Decimal>() {
        Ok(number) if text.contains('.') => number.normalize().to_string(),
        _ => text,
    }
}

/// The filings index names the quarter's 10-Q, and the accession it names
/// reads back its section and what the section gained.
#[test]
fn sec() {
    let kernel = boot();
    let filings = get(&kernel, "/get/filings?symbols=equity:FAKE&provider=fake");
    assert_eq!(filings.num_rows(), 1);
    assert_eq!(cell(&filings, "form", 0), "10-Q");
    let accession = cell(&filings, "accession", 0);
    assert_eq!(accession, ACCESSION);

    let sections = get(
        &kernel,
        &format!("/get/filing_sections?accession={accession}&provider=fake"),
    );
    assert_eq!(sections.num_rows(), 1);
    assert_eq!(cell(&sections, "title", 0), "Management's discussion");
    assert_eq!(
        cell(&sections, "prior_accession", 0),
        "0000000001-26-000003"
    );
}

/// The quarter's revenue line and the CEO's summary compensation.
#[test]
fn statements() {
    let kernel = boot();
    let income = get(
        &kernel,
        "/get/fundamentals?symbols=equity:FAKE&kind=income&provider=fake",
    );
    let revenue = (0..income.num_rows())
        .find(|&i| cell(&income, "line", i) == "revenue")
        .expect("a revenue line");
    assert_eq!(cell(&income, "value", revenue), "1250000");
    assert_eq!(cell(&income, "period_end_date", revenue), "2026-09-30");

    let comp = get(
        &kernel,
        "/get/executive_comp?symbols=equity:FAKE&provider=fake",
    );
    assert_eq!(comp.num_rows(), 1);
    assert_eq!(cell(&comp, "name", 0), "Ada Fakeman");
    assert_eq!(cell(&comp, "total", 0), "5250000");
}

/// An insider's buy of 500 at 99.50, a 13D stake of 7.5%, a fund's 10,000
/// shares.
#[test]
fn holders() {
    let kernel = boot();
    let trades = get(
        &kernel,
        "/get/insider_trades?symbols=equity:FAKE&provider=fake",
    );
    assert_eq!(trades.num_rows(), 1);
    assert_eq!(cell(&trades, "insider_name", 0), "Bob Insider");
    assert_eq!(cell(&trades, "shares", 0), "500");
    assert_eq!(cell(&trades, "price", 0), "99.5");

    let stakes = get(
        &kernel,
        "/get/ownership_stakes?symbols=equity:FAKE&provider=fake",
    );
    assert_eq!(stakes.num_rows(), 1);
    assert_eq!(cell(&stakes, "filer_name", 0), "Big Holder LP");
    assert_eq!(cell(&stakes, "pct_of_class", 0), "7.5");

    let holdings = get(&kernel, "/get/holdings?symbols=equity:FAKE&provider=fake");
    assert_eq!(holdings.num_rows(), 1);
    assert_eq!(cell(&holdings, "filer_name", 0), "Fake Capital");
    assert_eq!(cell(&holdings, "shares", 0), "10000");
}

/// The headline, the quarter's reported EPS (1.65 against 1.50, a 0.15
/// surprise the kernel computes), and the dividend.
#[test]
fn feeds() {
    let kernel = boot();
    let news = get(
        &kernel,
        &format!("/get/news?symbols=equity:FAKE&{SPAN}&provider=fake"),
    );
    assert_eq!(news.num_rows(), 1);
    assert_eq!(cell(&news, "headline", 0), "Fake Corp raises its outlook");
    assert_eq!(cell(&news, "provider", 0), "fake");

    let earnings = get(
        &kernel,
        &format!("/get/earnings?symbols=equity:FAKE&{SPAN}&provider=fake"),
    );
    assert_eq!(earnings.num_rows(), 1);
    assert_eq!(cell(&earnings, "eps_actual", 0), "1.65");
    assert_eq!(cell(&earnings, "eps_surprise", 0), "0.15");

    let actions = get(
        &kernel,
        &format!("/get/corporate_actions?symbols=equity:FAKE&{SPAN}&provider=fake"),
    );
    assert_eq!(actions.num_rows(), 1);
    assert_eq!(cell(&actions, "caev", 0), "DVCA");
    assert_eq!(cell(&actions, "amount", 0), "0.25");
}

/// The listing due on the 14th, and the two US events of the calendar, whose
/// actual is the fake's 1.5; unpinned, the kernel with Yahoo off asks the
/// fake, the one linked calendar.
#[test]
fn calendars() {
    let kernel = boot();
    let ipos = get(&kernel, &format!("/get/ipos?{SPAN}&provider=fake"));
    assert_eq!(ipos.num_rows(), 1);
    assert_eq!(cell(&ipos, "symbol", 0), "NEWC");
    assert_eq!(cell(&ipos, "price_high", 0), "16");

    let events = get(
        &kernel,
        "/get/economic?from=2026-11-09&to=2026-11-14&provider=fake",
    );
    assert_eq!(events.num_rows(), 2);
    assert_eq!(cell(&events, "event", 0), "cpi.mom");
    assert_eq!(cell(&events, "actual", 0), "1.5");

    let unpinned = get(&kernel, "/get/economic?from=2026-11-13&to=2026-11-14");
    assert_eq!(unpinned.num_rows(), 1);
    assert_eq!(cell(&unpinned, "event", 0), "cpi.mom");
}
