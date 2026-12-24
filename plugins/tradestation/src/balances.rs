//! `GET /v3/brokerage/accounts/{account}/balances` -- the account's own reported equity, cash and
//! buying power.
//!
//! # What this is for
//!
//! The broker's own equity figure, verbatim, so an equity curve can be the broker's arithmetic
//! rather than a P&L re-derived from the venue's own fills.
//!
//! # Read-only by construction
//!
//! One function reaches the network, [`fetch_money`], and it issues a `GET`. There is no
//! `post_json`/`put_json`/`delete_json` call anywhere in this module, so a holder of it cannot
//! move money or place an order.
//!
//! # Evidence (MEASURED, not documented)
//!
//! Both responses came off `sim-api.tradestation.com` on 2026-08-20. What the two reads
//! settled, none of which the vendor's OpenAPI document constrains:
//!
//! | Question | Measured answer |
//! |---|---|
//! | Top-level shape | `{"Balances": [...], "Errors": []}` -- `Errors[]` present and empty on both successful reads, exactly as the positions read is (`crate::orders::parse_positions`) |
//! | Is `Equity` present per account type? | yes on both: `AccountType "Futures"` and `AccountType "Margin"`, each a JSON STRING (`"100000"`) |
//! | `CashBalance`, `BuyingPower`? | top-level STRINGS on both rows; on Futures `BuyingPower` is margin-based |
//! | Do the rows carry the same key set? | **no** -- the Futures row carries `CurrencyDetails`, the Margin row does not. See "Why no key census" below |
//! | Does a multi-account request identify its rows? | yes -- a two-id request returned two rows in request order, each with its own `AccountID` |
//! | What does a bogus account id do? | **HTTP 403** with `{"Error":"Forbidden","Message":"Invalid Account ID(s)."}` -- a transport-level refusal, NOT an entry in `Errors[]`. So [`TsClient::get_json`] fails before this module's decode is reached, and "my account is missing from `Balances[]`" is a shape no measured read has produced |
//!
//! # Why no key census
//!
//! [`crate::orders::parse_positions`] pairs its manual decode with a once-per-process census of
//! unrecognized sibling keys, as the compensating drift signal for not having
//! `deny_unknown_fields`. That instrument is deliberately NOT copied here, for a reason specific to
//! this endpoint: the key set is a function of `AccountType` (measured above), so a single fixed
//! known-key list would fire on every boot of whichever arm is not the one it was written from --
//! a warning that is guaranteed rather than informative. What replaces it is that this decode is
//! TOTAL over exactly two REQUIRED keys and refuses rather than defaults when either is missing or
//! unparseable, so an unrecognized sibling carries no money meaning here. `CashBalance` and
//! `BuyingPower` are optional and pass through as sent; absent is `None`, never `"0"`.
//!
use rust_decimal::Decimal;
use serde_json::Value;

use crate::error::{Result, TsError};
use crate::http::TsClient;

/// The `/v3` path suffix, formatted with the account id. Not public: callers build the URL
/// through [`balances_url`] so the host comes from the client's own `Env` rather than from a
/// literal at the call site.
const BALANCES_PATH: &str = "brokerage/accounts";

/// The URL [`fetch_money`] GETs, built against the client's OWN `Env`.
///
/// Public so a composition root can run its own sim-host assertion over the very URL this module
/// will send rather than over a representative one.
#[must_use]
pub fn balances_url(client: &TsClient, account: &str) -> String {
    client.v3_url(&format!("{BALANCES_PATH}/{account}/balances"))
}

/// The venue's money on one account: `Equity` required, the rest as sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TsMoney {
    pub equity: Decimal,
    pub cash: Option<String>,
    pub buying_power: Option<String>,
}

/// GET one account's balances and return its reported money.
///
/// FAIL-CLOSED end to end: a refused read, a missing row, a missing `Equity` or an unparseable one
/// is an `Err`. There is no path through this function that returns a number the venue did not
/// send. That matters more here than on most reads -- a defaulted equity is indistinguishable from
/// a real one once it is a point on a chart.
///
/// `account` is ONE account id. The endpoint accepts 1-25 comma-separated ids and this function
/// returns one account's money, so a comma is refused rather than silently answered about
/// whichever row happened to match.
pub async fn fetch_money(client: &TsClient, account: &str) -> Result<TsMoney> {
    one_account(account)?;
    let body = client.get_json(&balances_url(client, account)).await?;
    parse_money(&body, account)
}

fn one_account(account: &str) -> Result<()> {
    if account.contains(',') {
        return Err(TsError::InvalidRequest(format!(
            "balances read got {account:?}: this reads ONE account's balances, so a \
             comma-separated list is refused rather than answered about one of its members"
        )));
    }
    Ok(())
}

/// Decode the money for `account` out of a `/balances` response body.
///
/// Separate from the fetch, and pure, for the reason [`crate::orders::parse_positions`] is: the
/// decode is the half a captured server frame can be run through, and it is
/// tested.
///
/// The row is selected by `AccountID`, never by position. A single-account request has only ever
/// returned the row it asked for, but "take the first row" would be a rule that silently returns
/// ANOTHER account's money the day the request or the response grows a second row -- and an equity
/// curve carrying a neighbouring account's value is worse than one with a gap in it.
pub fn parse_money(body: &Value, account: &str) -> Result<TsMoney> {
    // Present on every measured read, and empty on both. Same fail-closed treatment
    // `parse_positions` gives its own `Errors[]`: a populated array means the venue answered
    // ABOUT a failure, and this is not the place to decide which failures are benign.
    no_errors(body, "balances")?;
    let row = account_row(body, account)?;
    let raw = row.get("Equity").and_then(Value::as_str).ok_or_else(|| {
        TsError::UnrecognizedValue(format!(
            "balances row for {account:?} has no string Equity field"
        ))
    })?;
    let equity = raw.parse::<Decimal>().map_err(|e| {
        TsError::UnrecognizedValue(format!(
            "balances row for {account:?} has an unparseable Equity {raw:?}: {e}"
        ))
    })?;
    let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_string);
    Ok(TsMoney {
        equity,
        cash: text("CashBalance"),
        buying_power: text("BuyingPower"),
    })
}

fn no_errors(body: &Value, read: &str) -> Result<()> {
    let errors = body
        .get("Errors")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "{read} response missing an Errors[] array (present on every measured read)"
            ))
        })?;
    if !errors.is_empty() {
        return Err(TsError::UnrecognizedValue(format!(
            "{read} read carried {} entries in Errors[] -- treated as a failed read: {}",
            errors.len(),
            Value::Array(errors.clone())
        )));
    }
    Ok(())
}

/// The one row of `Balances` whose `AccountID` is `account`.
fn account_row<'a>(body: &'a Value, account: &str) -> Result<&'a Value> {
    let rows = body
        .get("Balances")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            TsError::UnrecognizedValue("balances response missing a Balances[] array".to_string())
        })?;

    let mut matching = rows
        .iter()
        .filter(|r| r.get("AccountID").and_then(Value::as_str) == Some(account));
    let row = matching.next().ok_or_else(|| {
        let saw: Vec<&str> = rows
            .iter()
            .map(|r| {
                r.get("AccountID")
                    .and_then(Value::as_str)
                    .unwrap_or("<none>")
            })
            .collect();
        TsError::UnrecognizedValue(format!(
            "balances response carries no row for account {account:?} (rows: {saw:?})"
        ))
    })?;
    // Two rows for one account id is a contradiction the vendor has never produced and this
    // decoder does not pick a winner in -- the same refusal `parse_positions` makes when its two
    // sign authorities disagree.
    if matching.next().is_some() {
        return Err(TsError::UnrecognizedValue(format!(
            "balances response carries MORE THAN ONE row for account {account:?} -- refusing \
             rather than choosing between them"
        )));
    }
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(s: &str) -> Value {
        serde_json::from_str(s).expect("fixture json")
    }

    #[test]
    fn money_is_one_accounts_stated_equity_or_a_refusal_that_reports_no_value() {
        for (case, answer, words) in [
            (
                "two rows for one account",
                r#"{"Balances":[{"AccountID":"A","Equity":"1"},
                                {"AccountID":"A","Equity":"2"}],"Errors":[]}"#,
                "MORE THAN ONE row",
            ),
            (
                "a populated Errors[] beside a decodable row",
                r#"{"Balances":[{"AccountID":"A","Equity":"1"}],
                    "Errors":[{"AccountID":"A","Error":"Forbidden","Message":"nope"}]}"#,
                "entries in Errors[]",
            ),
            (
                "no Errors[]",
                r#"{"Balances":[{"AccountID":"A","Equity":"1"}]}"#,
                "missing an Errors[] array",
            ),
            (
                "no Balances[]",
                r#"{"Errors":[]}"#,
                "missing a Balances[] array",
            ),
            (
                "an empty equity",
                r#"{"Balances":[{"AccountID":"A","Equity":""}],"Errors":[]}"#,
                "unparseable Equity",
            ),
            (
                "a grouped equity",
                r#"{"Balances":[{"AccountID":"A","Equity":"1,234.00"}],"Errors":[]}"#,
                "unparseable Equity",
            ),
            (
                "an equity sent as a number",
                r#"{"Balances":[{"AccountID":"A","Equity":100000}],"Errors":[]}"#,
                "no string Equity field",
            ),
            (
                "no equity",
                r#"{"Balances":[{"AccountID":"A","CashBalance":"1"}],"Errors":[]}"#,
                "no string Equity field",
            ),
        ] {
            let Err(e) = parse_money(&body(answer), "A") else {
                panic!("{case}: must refuse");
            };
            assert!(
                e.to_string().contains(words),
                "{case}: unexpected error: {e}"
            );
            assert!(
                !e.to_string().contains("0.0"),
                "{case}: the refusal must not report a value: {e}"
            );
        }

        // A negative equity is a real account state (a margin account can owe), so it decodes.
        let owed = r#"{"Balances":[{"AccountID":"A","Equity":"-1234.56"}],"Errors":[]}"#;
        assert_eq!(
            parse_money(&body(owed), "A")
                .expect("a negative equity is a state, not an error")
                .equity,
            Decimal::new(-123_456, 2)
        );
    }

    #[tokio::test]
    async fn a_comma_separated_account_list_is_refused_before_any_request() {
        // No client is contacted: the refusal is on the argument, and `TsClient` here would need
        // a network to prove otherwise -- so the guard is checked through the public entry point
        // with a client that could not succeed if the guard were absent.
        let client = TsClient::with_http_and_env(
            "balances-test",
            crate::http::Env::Sim,
            reqwest::Client::new(),
            crate::auth::TokenStore::new(crate::test_login("tok"), reqwest::Client::new()),
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        );
        let e = fetch_money(&client, "A,B").await.expect_err("must refuse");
        assert!(e.to_string().contains("ONE account's balances"), "{e}");
    }

    #[test]
    fn the_url_is_built_against_the_clients_own_env() {
        let client = TsClient::with_http_and_env(
            "balances-test",
            crate::http::Env::Sim,
            reqwest::Client::new(),
            crate::auth::TokenStore::new(crate::test_login("tok"), reqwest::Client::new()),
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        );
        assert_eq!(
            balances_url(&client, "SIM00001"),
            format!(
                "{}/v3/brokerage/accounts/SIM00001/balances",
                crate::SIM_API_BASE
            )
        );
    }
}
