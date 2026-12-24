//! SSGA's daily SPY holdings (`plugins/ssga/README.md`): one OOXML workbook,
//! no key, whose rows are the S&P 500's members and their weights, read as
//! rows here and served as `constituents` of `index:$SPX` by
//! [`source::Ssga`], the source this plugin registers.

#![forbid(unsafe_code)]

pub mod source;

use std::io::Cursor;
use std::str::FromStr;

use calamine::{Data, Range, Reader, Xlsx};
use rust_decimal::Decimal;
use taji_plugin::{Build, Manifest};

/// The plugin a binary composes: `taji::Kernel::new().add(ssga::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(source::Ssga::new);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

pub const ID: &str = "ssga";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

pub const HOST: &str = "www.ssga.com";
/// The one index SSGA's file serves: SPY replicates it.
pub const INDEX: &str = "$SPX";
/// Measured 2026-12-03: the file as of Wed 02-Dec was last modified Thu 03-Dec
/// 13:52 UTC, 37 h 52 m after the date's midnight. One observation, not a
/// stated time; 38 h is the whole hours past it.
pub const LAG_S: i64 = 136_800;
/// The stored page's format: the workbook as SSGA served it.
pub const FORMAT: &str = "ssga-holdings-xlsx-1";

/// One member of the index.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub symbol: String,
    pub name: Option<String>,
    /// A percent of the index, as the file states it.
    pub weight: Decimal,
}

/// The file's members and the day they are as of.
#[derive(Debug, Clone, PartialEq)]
pub struct Holdings {
    /// The "As of" date at 00:00:00 UTC, in seconds.
    pub as_of: i64,
    pub members: Vec<Member>,
}

/// The file's URL under `base` (`https://www.ssga.com`), `None` for an index
/// it does not hold.
#[must_use]
pub fn url(base: &str, index: &str) -> Option<String> {
    (index == INDEX).then(|| {
        format!("{base}/library-content/products/fund-data/etfs/us/holdings-daily-us-en-spy.xlsx")
    })
}

/// The members in `xlsx`, the workbook's first sheet.
///
/// # Errors
/// Naming what is wrong: no workbook, no sheet, no "As of" line or header row,
/// or a member whose weight is no number.
pub fn holdings(xlsx: &[u8]) -> Result<Holdings, String> {
    let mut book: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(xlsx))
        .map_err(|e| format!("not an xlsx workbook: {e}"))?;
    let sheet = (book.worksheet_range_at(0))
        .ok_or("the workbook has no sheet")?
        .map_err(|e| format!("the first sheet: {e}"))?;
    members(&sheet)
}

/// `sheet`'s members: above a header row naming `Name`, `Ticker` and `Weight`
/// the file states `As of DD-Mon-YYYY`; below it a row is a member where its
/// ticker is a symbol, one that starts with a letter, so the cash row (ticker
/// `-`), a contingent value right (a code starting with digits) and the
/// disclaimer rows that end the sheet (a name alone) are not.
fn members(sheet: &Range<Data>) -> Result<Holdings, String> {
    let text = |cell: &Data| match cell {
        Data::String(s) => s.trim().to_owned(),
        _ => String::new(),
    };
    let rows: Vec<&[Data]> = sheet.rows().collect();
    let header = rows
        .iter()
        .position(|row| {
            let words: Vec<String> = row.iter().map(text).collect();
            ["Name", "Ticker", "Weight"]
                .iter()
                .all(|w| words.iter().any(|c| c == w))
        })
        .ok_or("no header row naming Name, Ticker and Weight")?;
    let column = |word: &str| rows[header].iter().position(|c| text(c) == word);
    let (name, ticker, weight) = (column("Name"), column("Ticker"), column("Weight"));
    let (Some(name), Some(ticker), Some(weight)) = (name, ticker, weight) else {
        return Err("no header row naming Name, Ticker and Weight".into());
    };
    let as_of = rows[..header]
        .iter()
        .flat_map(|row| row.iter())
        .find_map(|cell| text(cell).strip_prefix("As of ").map(as_of))
        .ok_or("no \"As of\" line above the header")??;
    let mut members = Vec::new();
    for row in &rows[header + 1..] {
        let symbol = text(&row[ticker]);
        if !symbol.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let weight = match &row[weight] {
            Data::Float(w) => Decimal::from_str(&w.to_string()).ok(),
            Data::Int(w) => Some(Decimal::from(*w)),
            _ => None,
        }
        .ok_or_else(|| format!("{symbol}: weight {:?} is no number", row[weight]))?;
        members.push(Member {
            name: Some(text(&row[name])).filter(|n| !n.is_empty()),
            symbol,
            weight,
        });
    }
    Ok(Holdings { as_of, members })
}

/// `DD-Mon-YYYY` (`01-Dec-2026`) at 00:00:00 UTC, in seconds.
fn as_of(text: &str) -> Result<i64, String> {
    let date = jiff::civil::Date::strptime("%d-%b-%Y", text.trim())
        .map_err(|e| format!("\"As of\" {text:?}: {e}"))?;
    let midnight = (date.to_zoned_datetime(jiff::tz::TimeZone::UTC)).map_err(|e| e.to_string())?;
    Ok(midnight.timestamp().as_second())
}

#[cfg(test)]
mod tests {
    use calamine::{Cell, Data, Range};

    use super::{as_of, members};

    fn text(s: &str) -> Data {
        Data::String(s.into())
    }

    /// The sheet as the file lays it out (measured 2026-12-03): fund lines,
    /// a blank row, the header on row 5, members, the cash row, then notes.
    fn sheet(rows: &[Vec<Data>]) -> Range<Data> {
        let cells = (rows.iter().enumerate())
            .flat_map(|(r, row)| {
                (row.iter().enumerate())
                    .map(move |(c, d)| Cell::new((r as u32, c as u32), d.clone()))
            })
            .collect();
        Range::from_sparse(cells).unwrap()
    }

    fn member(name: &str, ticker: &str, weight: Data) -> Vec<Data> {
        vec![
            text(name),
            text(ticker),
            text("000000AA0"),
            text("0000001"),
            weight,
            text("-"),
            Data::Float(1.0e8),
            text("USD"),
        ]
    }

    fn file(members: Vec<Vec<Data>>) -> Range<Data> {
        let mut rows = vec![
            vec![
                text("Fund Name:"),
                text("State Street SPDR S&P 500 ETF Trust"),
            ],
            vec![text("Ticker Symbol:"), text("SPY")],
            vec![text("Holdings:"), text("As of 01-Dec-2026")],
            vec![],
            [
                "Name",
                "Ticker",
                "Identifier",
                "SEDOL",
                "Weight",
                "Sector",
                "Shares Held",
                "Local Currency",
            ]
            .map(text)
            .to_vec(),
        ];
        rows.extend(members);
        rows.push(vec![]);
        rows.push(vec![text(
            "State Street Global Advisors is now State Street Investment Management.",
        )]);
        rows.push(vec![text(
            "Portfolio holdings are as of the date indicated.",
        )]);
        sheet(&rows)
    }

    #[test]
    fn a_row_whose_ticker_is_a_symbol_is_read_as_a_member_and_no_other_is() {
        for (case, rows, want) in [
            (
                "weights as decimals and as a whole number",
                vec![
                    member("APPLE INC", "AAPL", Data::Float(8.25)),
                    member("NVIDIA CORP", "NVDA", Data::Float(5.0e-6)),
                    member("WHOLE", "WHL", Data::Int(2)),
                ],
                vec![
                    ("AAPL", Some("APPLE INC"), "8.25"),
                    ("NVDA", Some("NVIDIA CORP"), "0.000005"),
                    ("WHL", Some("WHOLE"), "2"),
                ],
            ),
            (
                "the cash row",
                vec![
                    member("APPLE INC", "AAPL", Data::Float(8.0)),
                    member("US DOLLAR", "-", Data::Float(0.125)),
                ],
                vec![("AAPL", Some("APPLE INC"), "8")],
            ),
            (
                "a share class spelled with a dot, as Taji's `equity:` spells it",
                vec![
                    member("BERKSHIRE HATHAWAY INC CL B", "BRK.B", Data::Float(1.5)),
                    member("BROWN FORMAN CORP CLASS B", "BF.B", Data::Float(0.0075)),
                ],
                vec![
                    ("BRK.B", Some("BERKSHIRE HATHAWAY INC CL B"), "1.5"),
                    ("BF.B", Some("BROWN FORMAN CORP CLASS B"), "0.0075"),
                ],
            ),
            (
                "the file's last row (2026-12-02), a contingent value right whose code starts with digits",
                vec![
                    member("APPLE INC", "AAPL", Data::Float(8.0)),
                    member("EXAMPLE CORP CVR", "2600001D", Data::Float(5.0e-6)),
                ],
                vec![("AAPL", Some("APPLE INC"), "8")],
            ),
        ] {
            let held = members(&file(rows)).expect(case);
            let weights: Vec<String> = held.members.iter().map(|m| m.weight.to_string()).collect();
            let read: Vec<_> = (held.members.iter().zip(&weights))
                .map(|(m, weight)| (m.symbol.as_str(), m.name.as_deref(), weight.as_str()))
                .collect();
            assert_eq!(read, want, "{case}");
            assert_eq!(held.as_of, 1_796_083_200, "{case}: 2026-12-01T00:00:00Z");
        }
    }

    /// The date is `DD-Mon-YYYY` at 00:00 UTC, a leap day too; any other text is
    /// refused by name as well.
    #[test]
    fn a_sheet_without_the_header_the_date_or_a_numeric_weight_is_refused_by_name() {
        for (case, cells, says) in [
            (
                "no Weight in the header",
                sheet(&[
                    vec![text("As of 01-Dec-2026")],
                    vec![text("Name"), text("Ticker")],
                ]),
                "header",
            ),
            (
                "no date",
                sheet(&[["Name", "Ticker", "Weight"].map(text).to_vec()]),
                "As of",
            ),
            (
                "a weight that is no number",
                file(vec![member("APPLE INC", "AAPL", text("n/a"))]),
                "AAPL",
            ),
        ] {
            let error = members(&cells).expect_err(case);
            assert!(error.contains(says), "{case}: {error}");
        }

        assert_eq!(as_of("01-Dec-2026"), Ok(1_796_083_200));
        assert_eq!(as_of("29-Feb-2028"), Ok(1_835_395_200));
        for bad in ["2026-12-01", "01-Dez-2026", "31-Nov-2026", ""] {
            assert!(
                as_of(bad).unwrap_err().contains(&format!("{bad:?}")),
                "{bad}"
            );
        }
    }
}
