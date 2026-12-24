//! A filing as SEC's submissions index states it, which a filings source
//! answers and the kernel's 13F store keeps, and what each source of filings
//! and Congress's disclosures reads alike: an acceptance instant, a
//! transaction's kind, an untitled insider's role, an executive's name, a
//! member's surname.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::Unit;

/// One filing in the submissions index, as SEC states it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Filing {
    /// `0000100000-25-000079`.
    pub accession: String,
    /// Unpadded (`100000`).
    pub cik: String,
    /// The filer's name.
    pub company: Option<String>,
    /// The form type (`10-K`, `8-K`).
    pub form: String,
    /// `YYYY-MM-DD`.
    pub filed: String,
    /// SEC's acceptance instant, ISO 8601 with its offset; null on a row of
    /// the quarterly index, which does not carry it.
    pub accepted: Option<String>,
    /// The period of report, `YYYY-MM-DD`.
    pub period: Option<String>,
    /// An 8-K's items (`2.02`).
    pub items: Vec<String>,
    /// SEC's description of the primary document.
    pub primary_doc_description: Option<String>,
    /// The filing's index page on `www.sec.gov`.
    pub url: Option<String>,
    /// The filer's fiscal year end as its submissions state it today, `MMDD`;
    /// null off the market-wide feeds and the full-text search.
    #[serde(default)]
    pub fiscal_year_end: Option<String>,
}

/// The UTC seconds of SEC's acceptance time, `YYYY-MM-DD HH:MM:SS` in
/// America/New_York (an SGML header's `ACCEPTANCE-DATETIME` as a source
/// states it); `None` for any other text or a time New York never had.
#[must_use]
pub fn accepted_utc(et: &str) -> Option<i64> {
    let at = chrono::NaiveDateTime::parse_from_str(et.trim(), "%Y-%m-%d %H:%M:%S").ok()?;
    taji_brokerage::reference::new_york(at.date(), at.time())
}

/// `insider_trades.kind` of a Form 3, 4 or 5 line's transaction `code`.
#[must_use]
pub fn insider_kind(code: &str) -> &'static str {
    match code {
        "P" => "buy",
        "S" => "sell",
        "A" => "award",
        "M" | "X" => "exercise",
        "F" => "tax",
        "G" => "gift",
        _ => "other",
    }
}

/// `insider_trades.insider_role` of an insider whose filing states no title.
#[must_use]
pub fn untitled_role(director: Option<bool>, ten_percent: Option<bool>) -> &'static str {
    if director == Some(true) {
        "Director"
    } else if ten_percent == Some(true) {
        "10% owner"
    } else {
        "Other"
    }
}

/// `insider_trades.pct_holdings_change`: signed `shares` as a percent of what
/// was held before them, `None` where nothing was.
#[must_use]
pub fn holdings_change(shares: Decimal, owned_after: Decimal) -> Option<Decimal> {
    let before = owned_after - shares;
    (!before.is_zero()).then(|| (shares / before * Decimal::ONE_HUNDRED).round_dp(10))
}

/// `political_trades.kind` of a disclosed `transaction` (`Purchase`,
/// `Sale (Partial)`, `BUY`).
#[must_use]
pub fn disclosed_kind(transaction: &str) -> &'static str {
    let transaction = transaction.to_lowercase();
    if transaction.starts_with("purchase") || transaction.starts_with("buy") {
        "buy"
    } else if transaction.starts_with("sale") || transaction.starts_with("sell") {
        "sell"
    } else if transaction.starts_with("exchange") {
        "exchange"
    } else {
        "other"
    }
}

/// What a name may end in after its surname.
const SUFFIXES: [&str; 6] = ["Jr", "Sr", "II", "III", "IV", "V"];

/// The surname of `name`: its last word, less a suffix after it (`Sample, IV`,
/// `Sample Jr.`).
#[must_use]
pub fn surname(name: &str) -> Option<&str> {
    let mut words = (name.rsplit(|c: char| c.is_whitespace() || c == ','))
        .map(|word| word.trim_end_matches('.'))
        .filter(|word| !word.is_empty());
    let last = words.next()?;
    let suffix = SUFFIXES.iter().any(|s| s.eq_ignore_ascii_case(last));
    words.next().filter(|_| suffix).or(Some(last))
}

/// Whether the kernel keeps the trades of `ask`, of insiders or of members of
/// Congress, by words a source reads past: `limit` then counts the trades
/// kept, never the page or the filings they are found in.
#[must_use]
pub fn sifted(ask: &Unit) -> bool {
    let given = |word: &str| ask.words.contains_key(word);
    ["kinds", "roles", "min_value"].into_iter().any(given)
        || (ask.asked.is_some() && given("insider"))
}

/// The words that open an executive's title in a summary compensation table's
/// name cell.
const TITLE_WORDS: &str = "Executive Senior Vice President Chairman Chair Chief CEO CFO COO \
    General Former Corporate Group Director Managing Principal Treasurer Secretary Controller EVP \
    SVP Co-Founder Founder Interim Head Global";

/// The person and their title off a summary compensation table's name cell,
/// which a source splits wherever the filing wraps it (`Sam B. Example Executive Vice` / `President and CEO
/// Microsoft Commercial`): the name up to its first title word, each word's
/// footnote mark (`Sample5`) dropped, the rest of the cell before `title`;
/// `None` for a cell that opens with a title word, which names no one (MSFT's
/// 2022 proxy, `Executive Vice`, its name in the row before).
#[must_use]
pub fn person(name: &str, title: Option<&str>) -> Option<(String, Option<String>)> {
    let words: Vec<&str> = name
        .split_whitespace()
        .map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit() || "*†‡§".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();
    let cut = words
        .iter()
        .position(|w| {
            TITLE_WORDS
                .split_whitespace()
                .any(|t| t == w.trim_end_matches(','))
        })
        .unwrap_or(words.len());
    if cut == 0 {
        return None;
    }
    let rest = words[cut..].join(" ");
    let title = match (rest.is_empty(), title) {
        (true, title) => title.map(str::to_string),
        (false, Some(title)) => Some(format!("{rest} {title}")),
        (false, None) => Some(rest),
    };
    Some((words[..cut].join(" "), title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acceptance_is_new_york_time_in_utc() {
        // EDT, then EST.
        assert_eq!(accepted_utc("2022-04-28 18:03:58"), Some(1_651_183_438));
        assert_eq!(accepted_utc("2024-01-02 16:30:00"), Some(1_704_231_000));
        assert_eq!(accepted_utc("2022-04-28"), None);
        assert_eq!(accepted_utc(""), None);
    }

    #[test]
    fn a_surname_is_a_names_last_word_less_a_suffix() {
        for (name, want) in [
            ("Sam Q Sample", Some("Sample")),
            ("Sam Q Sample, IV", Some("Sample")),
            ("Sam Sample Jr.", Some("Sample")),
            ("Sample,sr", Some("Sample")),
            ("Sample", Some("Sample")),
            ("V", Some("V")),
            (" ", None),
        ] {
            assert_eq!(surname(name), want, "{name:?}");
        }
    }

    #[test]
    fn a_disclosed_transaction_is_one_of_four_kinds() {
        for (stated, kind) in [
            ("Purchase", "buy"),
            ("BUY", "buy"),
            ("Sale (Partial)", "sell"),
            ("Exchange", "exchange"),
            ("Received", "other"),
        ] {
            assert_eq!(disclosed_kind(stated), kind, "{stated}");
        }
    }
}
