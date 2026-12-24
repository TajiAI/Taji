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
    ("/get/filings", every_filings_read_answers_the_fakes_row),
    (
        "/get/filing_sections",
        every_filings_read_answers_the_fakes_row,
    ),
    (
        "/get/fundamentals",
        every_filings_read_answers_the_fakes_row,
    ),
    (
        "/get/executive_comp",
        every_filings_read_answers_the_fakes_row,
    ),
    (
        "/get/insider_trades",
        every_filings_read_answers_the_fakes_row,
    ),
    (
        "/get/ownership_stakes",
        every_filings_read_answers_the_fakes_row,
    ),
    ("/get/holdings", every_filings_read_answers_the_fakes_row),
    ("/get/news", every_filings_read_answers_the_fakes_row),
    ("/get/earnings", every_filings_read_answers_the_fakes_row),
    (
        "/get/corporate_actions",
        every_filings_read_answers_the_fakes_row,
    ),
    ("/get/ipos", every_filings_read_answers_the_fakes_row),
    ("/get/economic", every_filings_read_answers_the_fakes_row),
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
/// reads back its section. Every other read answers its row count and its first
/// row's cells: the EPS surprise (0.15) is the kernel's own arithmetic, and an
/// unpinned calendar read asks the fake, the one linked calendar with Yahoo
/// off.
#[test]
fn every_filings_read_answers_the_fakes_row() {
    let kernel = boot();
    let filings = get(&kernel, "/get/filings?symbols=equity:FAKE&provider=fake");
    assert_eq!(filings.num_rows(), 1);
    assert_eq!(cell(&filings, "form", 0), "10-Q");
    let accession = cell(&filings, "accession", 0);
    assert_eq!(accession, ACCESSION);

    let income = get(
        &kernel,
        "/get/fundamentals?symbols=equity:FAKE&kind=income&provider=fake",
    );
    let revenue = (0..income.num_rows())
        .find(|&i| cell(&income, "line", i) == "revenue")
        .expect("a revenue line");
    assert_eq!(cell(&income, "value", revenue), "1250000");
    assert_eq!(cell(&income, "period_end_date", revenue), "2026-09-30");

    type Cells = &'static [(&'static str, &'static str)];
    let reads: [(String, usize, Cells); 11] = [
        (
            format!("/get/filing_sections?accession={accession}&provider=fake"),
            1,
            &[
                ("title", "Management's discussion"),
                ("prior_accession", "0000000001-26-000003"),
            ],
        ),
        (
            "/get/executive_comp?symbols=equity:FAKE&provider=fake".into(),
            1,
            &[("name", "Ada Fakeman"), ("total", "5250000")],
        ),
        (
            "/get/insider_trades?symbols=equity:FAKE&provider=fake".into(),
            1,
            &[
                ("insider_name", "Bob Insider"),
                ("shares", "500"),
                ("price", "99.5"),
            ],
        ),
        (
            "/get/ownership_stakes?symbols=equity:FAKE&provider=fake".into(),
            1,
            &[("filer_name", "Big Holder LP"), ("pct_of_class", "7.5")],
        ),
        (
            "/get/holdings?symbols=equity:FAKE&provider=fake".into(),
            1,
            &[("filer_name", "Fake Capital"), ("shares", "10000")],
        ),
        (
            format!("/get/news?symbols=equity:FAKE&{SPAN}&provider=fake"),
            1,
            &[
                ("headline", "Fake Corp raises its outlook"),
                ("provider", "fake"),
            ],
        ),
        (
            format!("/get/earnings?symbols=equity:FAKE&{SPAN}&provider=fake"),
            1,
            &[("eps_actual", "1.65"), ("eps_surprise", "0.15")],
        ),
        (
            format!("/get/corporate_actions?symbols=equity:FAKE&{SPAN}&provider=fake"),
            1,
            &[("caev", "DVCA"), ("amount", "0.25")],
        ),
        (
            format!("/get/ipos?{SPAN}&provider=fake"),
            1,
            &[("symbol", "NEWC"), ("price_high", "16")],
        ),
        (
            "/get/economic?from=2026-11-09&to=2026-11-14&provider=fake".into(),
            2,
            &[("event", "cpi.mom"), ("actual", "1.5")],
        ),
        (
            "/get/economic?from=2026-11-13&to=2026-11-14".into(),
            1,
            &[("event", "cpi.mom")],
        ),
    ];
    for (path, count, cells) in reads {
        let rows = get(&kernel, &path);
        assert_eq!(rows.num_rows(), count, "{path}");
        for &(column, value) in cells {
            assert_eq!(cell(&rows, column, 0), value, "{path}: {column}");
        }
    }
}
