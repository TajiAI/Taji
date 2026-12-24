//! SSGA's daily fund holdings (`plugins/ssga/README.md`): one OOXML workbook a
//! fund, no key, whose rows are what the fund holds and each one's weight, read
//! as rows here and served as `constituents` of a fund (`equity:XLK`), and of
//! `index:$SPX` off SPY's, by [`source::Ssga`], the source this plugin
//! registers.

#![forbid(unsafe_code)]

pub mod source;

use std::io::Cursor;
use std::str::FromStr;

use calamine::{Data, Range, Reader, Xlsx};
use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::InstrumentClass;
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
/// The one index a fund's file serves: [`INDEX_FUND`] replicates it.
pub const INDEX: &str = "$SPX";
const INDEX_FUND: &str = "SPY";
/// Measured 2026-12-03: the file as of Wed 02-Dec was last modified Thu 03-Dec
/// 13:52 UTC, 37 h 52 m after the date's midnight. One observation, not a
/// stated time; 38 h is the whole hours past it.
pub const LAG_S: i64 = 136_800;
/// The stored page's format: the workbook as SSGA served it.
pub const FORMAT: &str = "ssga-holdings-xlsx-1";

/// One US-listed holding of the fund.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub symbol: String,
    pub name: Option<String>,
    /// A percent of the fund, as the file states it.
    pub weight: Decimal,
}

/// The file's members and the day they are as of.
#[derive(Debug, Clone, PartialEq)]
pub struct Holdings {
    /// The "As of" date at 00:00:00 UTC, in seconds.
    pub as_of: i64,
    pub members: Vec<Member>,
}

/// The URL under `base` (`https://www.ssga.com`) of the file of `symbol`, a
/// fund's ticker or [`INDEX`]; `None` for any other index and a ticker that is
/// more than ASCII letters, digits, `.` and `-`, for it is a part of the path.
#[must_use]
pub fn url(base: &str, class: InstrumentClass, symbol: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    let fund = match class {
        InstrumentClass::Index if symbol == INDEX => INDEX_FUND,
        InstrumentClass::Equity if !symbol.is_empty() && symbol.chars().all(plain) => symbol,
        _ => return None,
    };
    let fund = fund.to_ascii_lowercase();
    Some(format!(
        "{base}/library-content/products/fund-data/etfs/us/holdings-daily-us-en-{fund}.xlsx"
    ))
}

/// The members in `xlsx`, the workbook's first sheet.
///
/// # Errors
/// Naming what is wrong: no workbook, no sheet, no "As of" line or header row,
/// tickers with no currency beside them, or a member whose weight is no number.
pub fn holdings(xlsx: &[u8]) -> Result<Holdings, String> {
    let mut book: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(xlsx))
        .map_err(|e| format!("not an xlsx workbook: {e}"))?;
    let sheet = (book.worksheet_range_at(0))
        .ok_or("the workbook has no sheet")?
        .map_err(|e| format!("the first sheet: {e}"))?;
    members(&sheet)
}

/// `sheet`'s members: above a header row naming `Name` and `Weight` the file
/// states `As of DD-Mon-YYYY`; below it a row is a member where its currency is
/// the dollar and its `Ticker` a US stock's ([`listed`]). A listing abroad is
/// not, for its ticker there may be another company's here; nor is cash, a
/// future, a contingent value right or a note under the sheet. A bond fund's
/// file has no `Ticker`, so no member.
fn members(sheet: &Range<Data>) -> Result<Holdings, String> {
    let text = |cell: &Data| match cell {
        Data::String(s) => s.trim().to_owned(),
        _ => String::new(),
    };
    let rows: Vec<&[Data]> = sheet.rows().collect();
    let named = |row: &[Data], word: &str| row.iter().position(|c| text(c) == word);
    let (header, name, weight) = (rows.iter().enumerate())
        .find_map(|(i, row)| Some((i, named(row, "Name")?, named(row, "Weight")?)))
        .ok_or("no header row naming Name and Weight")?;
    let as_of = rows[..header]
        .iter()
        .flat_map(|row| row.iter())
        .find_map(|cell| text(cell).strip_prefix("As of ").map(as_of))
        .ok_or("no \"As of\" line above the header")??;
    let mut members = Vec::new();
    let Some(ticker) = named(rows[header], "Ticker") else {
        return Ok(Holdings { as_of, members });
    };
    let currency = named(rows[header], "Local Currency")
        .ok_or("the header row names Ticker and no Local Currency")?;
    for row in &rows[header + 1..] {
        let symbol = text(&row[ticker]);
        if text(&row[currency]) != "USD" || !listed(&symbol) {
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

/// Whether `ticker` is spelled as a US stock's: letters, then at most a
/// one-letter class (`BRK.B`).
fn listed(ticker: &str) -> bool {
    let letters = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic());
    match ticker.split_once('.') {
        Some((root, class)) => letters(root) && letters(class) && class.len() == 1,
        None => letters(ticker),
    }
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

    use super::{as_of, listed, members};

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

    /// A fund's futures and cash rows, and a listing abroad whose ticker is
    /// spelled as a US one's.
    #[test]
    fn a_future_cash_and_a_foreign_listing_are_not_members() {
        let mut abroad = member("EXAMPLE PLC", "EXA", Data::Float(3.0));
        abroad[7] = text("GBP");
        let held = members(&file(vec![
            member("EXAMPLE CHIPS INC", "EXCH", Data::Float(9.5)),
            abroad,
            member("SAMPLE INDEX FUT DEC26", "IXZZ6", Data::Float(0.25)),
            member("US DOLLAR", "CASH_USD", Data::Float(0.5)),
        ]))
        .unwrap();
        let symbols: Vec<_> = held.members.iter().map(|m| m.symbol.as_str()).collect();
        assert_eq!(symbols, ["EXCH"]);
    }

    #[test]
    fn a_us_ticker_is_letters_and_at_most_a_one_letter_class() {
        for ticker in ["A", "EXCH", "EXC.B"] {
            assert!(listed(ticker), "{ticker}");
        }
        for ticker in [
            "", "-", "IXZZ6", "CASH_USD", "2600001D", "EXC.", ".B", "EXC.WS", "EXC.B.C", "EXC/B",
        ] {
            assert!(!listed(ticker), "{ticker}");
        }
    }

    /// A bond fund's columns, as JNK's file names them.
    #[test]
    fn a_bond_funds_file_has_no_member() {
        let held = members(&sheet(&[
            vec![text("Holdings:"), text("As of 01-Dec-2026")],
            ["Name", "Identifier", "SEDOL", "Weight", "Coupon"]
                .map(text)
                .to_vec(),
            vec![
                text("EXAMPLE CORP 5.5 12/01/2031"),
                text("000000AA0"),
                text("0000001"),
                Data::Float(0.75),
                Data::Float(5.5),
            ],
        ]))
        .unwrap();
        assert_eq!((held.as_of, held.members), (1_796_083_200, vec![]));
    }

    #[test]
    fn a_sheet_without_the_header_the_date_or_a_numeric_weight_is_refused_by_name() {
        let columns = ["Name", "Ticker", "Weight"].map(text).to_vec();
        for (case, cells, says) in [
            (
                "no Weight in the header",
                sheet(&[
                    vec![text("As of 01-Dec-2026")],
                    vec![text("Name"), text("Ticker")],
                ]),
                "header",
            ),
            ("no date", sheet(std::slice::from_ref(&columns)), "As of"),
            (
                "tickers with no currency beside them",
                sheet(&[vec![text("As of 01-Dec-2026")], columns]),
                "Local Currency",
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
    }

    #[test]
    fn as_of_reads_the_files_date() {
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
