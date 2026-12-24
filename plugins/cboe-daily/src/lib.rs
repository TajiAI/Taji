//! Cboe's daily index history (`plugins/cboe-daily/README.md`): one CSV per symbol,
//! the whole history in each, no key and no range parameter, read as rows
//! here and served as `index_daily` by [`source::Cboe`], the source this
//! plugin registers.

#![forbid(unsafe_code)]

mod offer;
pub mod source;

use rust_decimal::Decimal;
use taji_plugin::{Build, Manifest};

/// The plugin a binary composes: `taji::Kernel::new().add(cboe_daily::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(source::Cboe::new);
        b.mark(include_bytes!("../ui/mark.png").as_slice());
    }
}

pub const ID: &str = "cboe-daily";

/// The hub provider, by the id this plugin registers it under.
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}
/// Where Cboe serves the files: `cdn.cboe.com` answers each with a 307 here
/// (measured 2026-11-11), and a redirect is never followed.
pub const HOST: &str = "cdn-api.cboe.com";
pub const SYMBOLS: [&str; 4] = ["SPX", "VIX", "VIX1D", "VVIX"];
/// Cboe posted the day's row at 21:51 ET (`plugins/cboe-daily/README.md`); 28 h after
/// the midnight stamp is 00:00 EDT / 23:00 EST, past it in either offset.
pub const LAG_S: i64 = 100_800;
/// The stored page's format: one symbol's CSV as Cboe served it.
pub const FORMAT: &str = "cboe-daily-csv-1";

/// One day of one symbol. SPX and VVIX are close-only (`DATE,<symbol>`).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub ts_utc: i64,
    pub open: Option<Decimal>,
    pub high: Option<Decimal>,
    pub low: Option<Decimal>,
    pub close: Decimal,
}

/// `symbol`'s history file under `base` (`https://cdn-api.cboe.com`).
#[must_use]
pub fn url(base: &str, symbol: &str) -> String {
    format!("{base}/api/global/us_indices/daily_prices/{symbol}_History.csv")
}

/// `MM/DD/YYYY` (one-digit month and day taken) at 00:00:00 UTC, in seconds.
///
/// # Errors
/// Naming the text where it is no such date.
pub fn date(mdy: &str) -> Result<i64, String> {
    let bad = || format!("not a MM/DD/YYYY date: {mdy:?}");
    let digits = |part: &str, len: std::ops::RangeInclusive<usize>| {
        (len.contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<i16>().ok())
            .flatten()
            .ok_or_else(bad)
    };
    let mut parts = mdy.trim().split('/');
    let (Some(m), Some(d), Some(y), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    let (month, day, year) = (digits(m, 1..=2)?, digits(d, 1..=2)?, digits(y, 4..=4)?);
    let month = i8::try_from(month).map_err(|_| bad())?;
    let day = i8::try_from(day).map_err(|_| bad())?;
    let date = jiff::civil::Date::new(year, month, day).map_err(|_| bad())?;
    let midnight = date
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .map_err(|_| bad())?;
    Ok(midnight.timestamp().as_second())
}

/// `symbol`'s rows in `csv`, those stamped before `since` dropped: five
/// columns are its open, high, low and close, two its close alone.
///
/// # Errors
/// A row of another width, or a cell that is no number, naming the symbol and
/// the row's date; a date that is none.
pub fn rows(symbol: &str, csv: &str, since: Option<i64>) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    let records = (csv.lines())
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty())
        .skip(1);
    for line in records {
        let record: Vec<&str> = line.split(',').collect();
        let ts_utc = date(record[0])?;
        if since.is_some_and(|held| ts_utc < held) {
            continue;
        }
        let number = |i: usize| {
            record[i]
                .parse::<Decimal>()
                .map_err(|e| format!("{symbol} {}: {e}", record[0]))
        };
        let (open, high, low, close) = match record.len() {
            5 => (
                Some(number(1)?),
                Some(number(2)?),
                Some(number(3)?),
                number(4)?,
            ),
            2 => (None, None, None, number(1)?),
            n => return Err(format!("{symbol} {}: {n} columns, not 2 or 5", record[0])),
        };
        rows.push(Row {
            ts_utc,
            open,
            high,
            low,
            close,
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::{date, rows};

    /// A row's price is the decimal Cboe wrote, never through a float, and its date a
    /// `MM/DD/YYYY` day, UTC midnight; a date of any other shape is refused by its text.
    #[test]
    fn a_row_reads_its_price_as_a_decimal_and_its_date_as_utc_midnight() {
        let csv = "DATE,OPEN,HIGH,LOW,CLOSE\n01/02/1990,20.00,21.00,19.00,20.50\n";
        let [row] = rows("VIX", csv, None).unwrap().try_into().unwrap();
        assert_eq!(row.close.to_string(), "20.50");
        assert_eq!(row.open.map(|d| d.to_string()).as_deref(), Some("20.00"));
        let close_only = rows("SPX", "DATE,SPX\n01/02/1990,5000.25\n", None).unwrap();
        assert_eq!(close_only[0].close.to_string(), "5000.25");
        assert_eq!(close_only[0].open, None);

        assert_eq!(date("01/02/1990"), Ok(631_238_400), "1990-01-02T00:00:00Z");
        assert_eq!(date("9/5/2026"), Ok(1_788_566_400), "2026-09-05T00:00:00Z");
        assert!(date("02/29/2024").is_ok());
        for bad in [
            "02/29/2025",
            "13/01/2026",
            "2026-09-24",
            "09/24/26",
            "",
            "a/b/cdef",
            "01/02/1990/1",
        ] {
            let error = date(bad).unwrap_err();
            assert!(error.contains(&format!("{bad:?}")), "{error}");
        }
        assert!(date("01/02/1990") < date("01/03/1990"));
    }
}
