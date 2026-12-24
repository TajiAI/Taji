//! Account-scoped reads beyond the portfolio and the position and order pages:
//! tax lots, the P&L pair, the two upgrade-info reads, and the bank and credit
//! card transactions.

use jiff::ToSpan;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::equity::civil_date;
use super::{AccountRef, put, put_json};

/// `get_equity_tax_lots`: the open lots of one holding, newest page first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquityTaxLots {
    pub account: AccountRef,
    pub symbol: String,
    pub cursor: Option<String>,
}

impl EquityTaxLots {
    #[must_use]
    pub fn new(account: AccountRef, symbol: &str) -> Self {
        Self {
            account,
            symbol: symbol.trim().to_uppercase(),
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"account_number": self.account.as_str(), "symbol": self.symbol});
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// The preset spans `get_pnl_trade_history` and `get_realized_pnl` both list.
const SPANS: &[&str] = &["day", "week", "month", "3month", "ytd", "year", "all"];

/// `span`, trimmed, if `tool` lists it.
fn preset(tool: &str, spans: &[&str], span: &str) -> Result<String, String> {
    let span = span.trim();
    if spans.contains(&span) {
        Ok(span.to_string())
    } else {
        Err(format!("{tool} span {span}: one of {}", spans.join(", ")))
    }
}

/// `get_pnl_trade_history`: closed trades over a PRESET span — the venue offers no
/// arbitrary range on this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PnlTradeHistory {
    pub account: AccountRef,
    span: Option<String>,
    pub symbol: Option<String>,
    /// `equity`, `option`, `crypto` or `prediction_market`; all four when `None`.
    pub asset_classes: Option<Vec<String>>,
    pub cursor: Option<String>,
}

impl PnlTradeHistory {
    #[must_use]
    pub fn new(account: AccountRef) -> Self {
        Self {
            account,
            span: None,
            symbol: None,
            asset_classes: None,
            cursor: None,
        }
    }

    /// # Errors
    ///
    /// A word outside "day, week (default), month, 3month, ytd, year, or all".
    pub fn span(mut self, span: &str) -> Result<Self, String> {
        self.span = Some(preset("get_pnl_trade_history", SPANS, span)?);
        Ok(self)
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"account_number": self.account.as_str()});
        put(&mut args, "span", self.span.as_deref());
        put(&mut args, "symbol", self.symbol.as_deref());
        put_json(
            &mut args,
            "asset_classes",
            self.asset_classes.as_ref().map(|v| json!(v)),
        );
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `get_realized_pnl`: realized P&L over a preset span OR a custom window, never
/// both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealizedPnl {
    pub account: AccountRef,
    /// `day`, `week`, `month`, `3month`, `ytd`, `year`, `all`. Mutually exclusive with
    /// the date pair, which [`Self::over`] is the way to set.
    span: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    /// Any of `equity`, `option`, `crypto`.
    pub asset_classes: Option<Vec<String>>,
    /// USD only today.
    pub display_currency: Option<String>,
    /// IANA name for the day boundaries; the account's own zone by default.
    pub timezone: Option<String>,
}

impl RealizedPnl {
    #[must_use]
    pub fn new(account: AccountRef) -> Self {
        Self {
            account,
            span: None,
            start_date: None,
            end_date: None,
            asset_classes: None,
            display_currency: None,
            timezone: None,
        }
    }

    /// A preset span, clearing any custom window.
    ///
    /// # Errors
    ///
    /// A word outside "day, week, month, 3month, ytd, year, or all".
    pub fn span(mut self, span: &str) -> Result<Self, String> {
        self.span = Some(preset("get_realized_pnl", SPANS, span)?);
        self.start_date = None;
        self.end_date = None;
        Ok(self)
    }

    /// A custom `YYYY-MM-DD` window, clearing the span.
    ///
    /// # Errors
    ///
    /// What `start_date` says it rules out: it "must be on or before end_date and
    /// not in the future"; both are inclusive, and either must be a real date. An
    /// `end_date` beyond today is the venue's own "returns data through the
    /// present", so it is sent. "In the future" is judged against the latest date
    /// any zone is on, since `timezone` (which sets the day) is a later field: a
    /// start the venue would still accept in a far-east zone is not refused here.
    pub fn over(mut self, start: &str, end: &str) -> Result<Self, String> {
        let start = civil_date("start_date", start)?;
        let end = civil_date("end_date", end)?;
        if start > end {
            return Err(format!(
                "the realized-P&L window is inclusive on both ends; got {start} .. {end}"
            ));
        }
        let latest_today = taji_plugin::clock::now()
            .checked_add(14.hours())
            .map_err(|e| format!("today: {e}"))?
            .in_tz("UTC")
            .map_err(|e| format!("today: {e}"))?
            .date();
        if start > latest_today {
            return Err(format!("start_date {start} is in the future"));
        }
        self.span = None;
        self.start_date = Some(start.to_string());
        self.end_date = Some(end.to_string());
        Ok(self)
    }

    /// The window as a caller holds it: a `span`, or both dates, or neither.
    ///
    /// # Errors
    ///
    /// `span` with a date ("Mutually exclusive with start_date/end_date"), a lone
    /// date (each is "use with" the other, "instead of span"), and what
    /// [`Self::over`] refuses.
    pub fn of(
        account: AccountRef,
        span: Option<&str>,
        start: Option<&str>,
        end: Option<&str>,
    ) -> Result<Self, String> {
        let call = Self::new(account);
        match (span, start, end) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                Err("span is mutually exclusive with start_date and end_date".to_string())
            }
            (None, Some(start), Some(end)) => call.over(start, end),
            (None, Some(_), None) | (None, None, Some(_)) => Err(
                "start_date and end_date go together, instead of span: send both or neither"
                    .to_string(),
            ),
            (Some(span), None, None) => call.span(span),
            (None, None, None) => Ok(call),
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"account_number": self.account.as_str()});
        put(&mut args, "span", self.span.as_deref());
        put(&mut args, "start_date", self.start_date.as_deref());
        put(&mut args, "end_date", self.end_date.as_deref());
        put_json(
            &mut args,
            "asset_classes",
            self.asset_classes.as_ref().map(|v| json!(v)),
        );
        put(
            &mut args,
            "display_currency",
            self.display_currency.as_deref(),
        );
        put(&mut args, "timezone", self.timezone.as_deref());
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> AccountRef {
        AccountRef::new("RH1EXAMPLE01").expect("a fake account number")
    }
    /// The span and the custom window are mutually exclusive on the wire: asking
    /// both is refused (never one silently winning), as is a lone date (never
    /// dropped) and a start "in the future", and setting one clears the other.
    #[test]
    fn a_pnl_read_takes_a_listed_span_or_an_ordered_window_never_both() {
        for (span, listed) in [("day", true), ("quarter", false)] {
            let realized = RealizedPnl::new(account()).span(span);
            assert_eq!(realized.is_ok(), listed, "realized P&L over a {span}");
            let trades = PnlTradeHistory::new(account()).span(span);
            assert_eq!(trades.is_ok(), listed, "trade history over a {span}");
        }
        let (january, march) = (Some("2026-01-01"), Some("2026-03-31"));
        for (case, span, start, end, taken) in [
            ("a span", Some("month"), None, None, true),
            ("neither", None, None, None, true),
            ("both dates", None, january, march, true),
            ("a lone start", None, january, None, false),
            ("a lone end", None, None, march, false),
            (
                "a span and both dates",
                Some("month"),
                january,
                march,
                false,
            ),
            ("a span and a start", Some("month"), january, None, false),
            (
                "a start in the future",
                None,
                Some("2999-01-01"),
                Some("2999-12-31"),
                false,
            ),
            (
                "an end in the future",
                None,
                january,
                Some("2999-12-31"),
                true,
            ),
            (
                "a start spelled another way",
                None,
                Some("01/01/2026"),
                march,
                false,
            ),
            ("a start after its end", None, march, january, false),
        ] {
            let got = RealizedPnl::of(account(), span, start, end);
            assert_eq!(got.is_ok(), taken, "{case}: {got:?}");
        }

        let windowed = RealizedPnl::new(account())
            .span("year")
            .expect("a listed span")
            .over("2026-01-01", "2026-03-31")
            .expect("an ordered window");
        let args = windowed.arguments();
        assert!(args.get("span").is_none(), "{args}");
        assert_eq!(args["start_date"], "2026-01-01");

        let spanned = windowed.span("month").expect("a listed span");
        let args = spanned.arguments();
        assert_eq!(args["span"], "month");
        assert!(args.get("start_date").is_none(), "{args}");
    }

    /// Transactions per page, 1-250.
    #[test]
    fn transactions_limit_is_one_to_two_fifty() {
        let with = |limit| Transactions::new(None, None, None, limit, None, None, None);
        assert!(with(Some(0)).is_err());
        assert!(with(Some(251)).is_err());
        assert!(with(Some(1)).is_ok());
        assert!(with(Some(250)).is_ok());
        assert!(with(None).is_ok());
    }
}

/// `get_banking_transactions`' and `get_credit_transactions`' shared filter; the
/// bank read alone adds an `account_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transactions {
    /// `YYYY-MM-DD`, US Pacific; January 1 of this year by default.
    start_date: Option<String>,
    /// `YYYY-MM-DD`, inclusive; today by default.
    end_date: Option<String>,
    /// Fuzzy match on the description or merchant.
    description: Option<String>,
    /// 1-250 a page; 100 by default.
    limit: Option<u32>,
    /// Signed USD bounds on each transaction's amount.
    min_amount: Option<Decimal>,
    max_amount: Option<Decimal>,
    cursor: Option<String>,
}

impl Transactions {
    /// # Errors
    ///
    /// A `limit` outside 1..=250 ("Transactions per page, 1-250").
    pub fn new(
        start_date: Option<String>,
        end_date: Option<String>,
        description: Option<String>,
        limit: Option<u32>,
        min_amount: Option<Decimal>,
        max_amount: Option<Decimal>,
        cursor: Option<String>,
    ) -> Result<Self, String> {
        if let Some(n) = limit
            && !(1..=250).contains(&n)
        {
            return Err(format!("limit {n}: transactions per page, 1-250"));
        }
        Ok(Self {
            start_date,
            end_date,
            description,
            limit,
            min_amount,
            max_amount,
            cursor,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let number = |d: Decimal| {
            Value::Number(
                d.normalize()
                    .to_string()
                    .parse()
                    .expect("a decimal's text is a JSON number"),
            )
        };
        let mut args = json!({});
        put(&mut args, "start_date", self.start_date.as_deref());
        put(&mut args, "end_date", self.end_date.as_deref());
        put(&mut args, "description", self.description.as_deref());
        put_json(&mut args, "limit", self.limit.map(|v| json!(v)));
        put_json(&mut args, "min_amount", self.min_amount.map(number));
        put_json(&mut args, "max_amount", self.max_amount.map(number));
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}
