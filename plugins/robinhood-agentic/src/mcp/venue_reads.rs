//! `RhAgenticVenueReads` — the account's money on the Agentic credential, plus
//! the quote and bar reads that ride the same session.
//!
//! The money is ONE document: `get_portfolio` carries the equity and the buying
//! power, and each figure is reported verbatim.
//! Nothing is summed — the venue's own string, or the read fails.
//!
//! The positions read is NOT here — it is
//! [`ExecutionOps::positions`](taji_plugin::vendor::brokerage::ExecutionOps::positions), the trait
//! that carries it.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use taji_plugin::vendor::brokerage::{BrokerageError, Money, VenueClock, VenueReads};

use crate::mcp::DataCall;
use crate::mcp::MAX_SYMBOLS_PER_QUOTE;
use crate::mcp::calls::{
    AccountRef, Bounds, CryptoQuotes, InstrumentIds, Interval, McpError, OptionHistoricals,
    QuoteRequest, SymbolsRequest, data_of, rows_of,
};
use crate::mcp::session::McpSession;

/// Read-only money on ONE account, scoped the way
/// [`crate::mcp::broker::RhAgenticBroker`] is and sharing its session (one
/// token chain per credential: the refresh token is single-use).
pub struct RhAgenticVenueReads {
    session: Arc<McpSession>,
    venue_account: AccountRef,
    account: String,
    options_level: Option<String>,
    shorting_enabled: Option<bool>,
}

impl RhAgenticVenueReads {
    #[must_use]
    pub fn new(
        session: Arc<McpSession>,
        venue_account: AccountRef,
        account: impl Into<String>,
    ) -> Self {
        Self {
            session,
            venue_account,
            account: account.into(),
            options_level: None,
            shorting_enabled: None,
        }
    }

    /// The account's flags off its `get_accounts` row: its `type` and its
    /// `option_level` (`option_level_2` reads `2`). A `cash` account cannot
    /// sell short; the row says nothing more of it.
    #[must_use]
    pub fn with_account(mut self, kind: &str, option_level: Option<&str>) -> Self {
        self.shorting_enabled = (kind == "cash").then_some(false);
        self.options_level = option_level.map(|level| {
            level
                .strip_prefix("option_level_")
                .unwrap_or(level)
                .to_string()
        });
        self
    }

    async fn money_impl(&self, account: &str) -> Result<Money, BrokerageError> {
        if account != self.account {
            return Err(BrokerageError::Provider(format!(
                "RhAgenticVenueReads is scoped to account {:?} at construction; refusing a money \
                 read for {account:?}",
                self.account
            )));
        }
        let portfolio = self
            .session
            .portfolio(&self.venue_account)
            .await
            .map_err(refusal)?;
        Ok(Money {
            currency: None,
            // `get_portfolio` does publish `cash` (key measured 2026-09-19), but
            // `Portfolio` does not carry it yet.
            cash: None,
            equity: portfolio.equity,
            buying_power: Some(portfolio.buying_power),
            // No RegT figure is published under that name.
            regt_buying_power: None,
            options_buying_power: None,
            non_marginable_buying_power: None,
            maintenance_margin: None,
            options_level: self.options_level.clone(),
            shorting_enabled: self.shorting_enabled,
            asof_utc: now(),
        })
    }
}

impl VenueReads for RhAgenticVenueReads {
    fn money(
        &self,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Money, BrokerageError>> + Send + '_>> {
        let account = account.to_string();
        Box::pin(async move { self.money_impl(&account).await })
    }

    /// This venue publishes no market-clock endpoint: `Ok(None)` is that
    /// declaration, and the caller reads the calendar it already has.
    fn clock(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<VenueClock>, BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(None) })
    }
}

/// Quotes for `symbols`, in the venue's OWN words, in the caller's order.
///
/// Chunked at [`MAX_SYMBOLS_PER_QUOTE`]: above that cap the venue omits `closes`
/// from every row rather than refusing, which is a silent degradation and so a
/// chunk boundary here. Every requested symbol must come back — the venue drops
/// ones it cannot resolve with no `not_found` array and no error — so a missing row
/// is an `Err` naming it and never a shorter list.
///
/// A free function rather than a `VenueReads` method because a quote is not account
/// money.
///
/// # Errors
/// The venue's refusal, verbatim, or [`McpError::Shape`] naming every symbol it
/// dropped.
pub async fn quotes(
    session: &McpSession,
    symbols: &[String],
) -> Result<Vec<Value>, BrokerageError> {
    let mut rows = Vec::with_capacity(symbols.len());
    for chunk in symbols.chunks(MAX_SYMBOLS_PER_QUOTE) {
        let request = QuoteRequest::new(chunk).map_err(BrokerageError::Provider)?;
        rows.extend(session.quotes(request).await.map_err(refusal)?);
    }
    Ok(rows)
}

/// [`quotes`] without the refusal: the rows the venue answered, a symbol it
/// dropped simply absent. The poll's tick reads this, so one dropped symbol
/// costs no other consumer its row.
///
/// # Errors
/// The venue's refusal, verbatim.
pub async fn quote_rows(
    session: &McpSession,
    symbols: &[String],
) -> Result<Vec<Value>, BrokerageError> {
    let mut rows = Vec::with_capacity(symbols.len());
    for chunk in symbols.chunks(MAX_SYMBOLS_PER_QUOTE) {
        let request = QuoteRequest::new(chunk).map_err(BrokerageError::Provider)?;
        rows.extend(session.quote_rows(request).await.map_err(refusal)?);
    }
    Ok(rows)
}

/// `get_crypto_quotes` for `pairs`: the venue's rows as it answered them
/// (`BTCUSD` to `BTC-USD`), a pair it dropped simply absent.
///
/// # Errors
/// The venue's refusal, verbatim.
pub async fn crypto_quote_rows(
    session: &McpSession,
    pairs: &[String],
) -> Result<Vec<Value>, BrokerageError> {
    const TOOL: &str = "get_crypto_quotes";
    let call = CryptoQuotes::new(pairs).map_err(BrokerageError::Provider)?;
    let frame = session
        .read(DataCall::CryptoQuotes(call))
        .await
        .map_err(refusal)?;
    rows_of(TOOL, &data_of(TOOL, &frame).map_err(refusal)?, "results").map_err(refusal)
}

/// `data.books`: null when no symbol of the batch resolved (measured: the answer
/// is `{"books":null,"errors":[…]}`), which is an empty list, not a shape error.
fn books_of(data: &Value) -> Result<Vec<Value>, McpError> {
    if data.get("books").is_some_and(Value::is_null) {
        return Ok(Vec::new());
    }
    rows_of("get_equity_price_book", data, "books")
}

/// `get_equity_price_book` for `symbols`, one call: the venue's `books[]`
/// verbatim, a symbol it answers no book for simply absent.
///
/// # Errors
/// More than the tool's 4 symbols, or the venue's refusal, verbatim.
pub async fn books(session: &McpSession, symbols: &[String]) -> Result<Vec<Value>, BrokerageError> {
    const TOOL: &str = "get_equity_price_book";
    let request = SymbolsRequest::new(symbols, crate::mcp::MAX_SYMBOLS_PER_BOOK)
        .map_err(BrokerageError::Provider)?;
    let frame = session.price_book(request).await.map_err(refusal)?;
    books_of(&data_of(TOOL, &frame).map_err(refusal)?).map_err(refusal)
}

/// `get_index_quotes` for the index `ids` ([`crate::mcp::market::index_id`]),
/// one call: each row's `instrument_id`, `symbol`, `value`, `state`, and
/// `ts_utc` off its `venue_timestamp`.
///
/// # Errors
/// A restricted index or the venue's refusal.
pub async fn index_quote_rows(
    session: &McpSession,
    ids: &[String],
) -> Result<Vec<Value>, BrokerageError> {
    let call = InstrumentIds::new(ids).map_err(BrokerageError::Provider)?;
    let frame = session
        .read(DataCall::IndexQuotes(call))
        .await
        .map_err(refusal)?;
    taji_robinhood_reads::market::decode_index_quotes(&frame).map_err(refusal)
}

/// [`crate::mcp::market::index_id`] for a subscribe: an index the venue
/// restricts or does not list is [`BrokerageError::NotFound`].
///
/// # Errors
/// That, or the venue's refusal.
pub async fn index_id(session: &McpSession, symbol: &str) -> Result<String, BrokerageError> {
    crate::mcp::market::index_id(session, symbol)
        .await
        .map_err(|e| match e {
            McpError::Vendor(said) => BrokerageError::NotFound(said),
            other => refusal(other),
        })
}

/// [`crate::mcp::market::option_id`] for a subscribe: a contract the venue does
/// not list is [`BrokerageError::NotFound`].
///
/// # Errors
/// That, or the venue's refusal.
pub async fn option_id(session: &McpSession, symbol: &str) -> Result<String, BrokerageError> {
    crate::mcp::market::option_id(session, symbol)
        .await
        .map_err(|e| match e {
            McpError::Vendor(said) => BrokerageError::NotFound(said),
            other => refusal(other),
        })
}

/// `get_option_quotes` for the contract `ids`, chunked at
/// [`MAX_SYMBOLS_PER_QUOTE`]: each row's `instrument_id`, `bid`, `ask`, sizes,
/// and `ts_utc` off its `updated_at`.
///
/// # Errors
/// The venue's refusal, verbatim.
pub async fn option_quote_rows(
    session: &McpSession,
    ids: &[String],
) -> Result<Vec<Value>, BrokerageError> {
    let mut rows = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(MAX_SYMBOLS_PER_QUOTE) {
        let call = InstrumentIds::new(chunk).map_err(BrokerageError::Provider)?;
        let frame = session
            .read(DataCall::OptionQuotes(call))
            .await
            .map_err(refusal)?;
        rows.extend(taji_robinhood_reads::market::decode_option_quotes(&frame).map_err(refusal)?);
    }
    Ok(rows)
}

/// `get_option_historicals` `minute` for the contract `ids` (at most
/// [`crate::mcp::MAX_SYMBOLS_PER_CALL`]), one call over `[start, end)`: the
/// rows of [`taji_robinhood_reads::market::decode_option_historicals`], each carrying its
/// `instrument_id`. `end` is the current minute's end, as for
/// [`live_minutes`].
///
/// # Errors
/// [`BrokerageError::RateLimited`] on the vendor's throttle or the session's
/// budget, more than the tool's 10 contracts, otherwise the venue's refusal.
pub async fn option_minutes(
    session: &McpSession,
    ids: &[String],
    start: jiff::Timestamp,
    end_exclusive: jiff::Timestamp,
) -> Result<Vec<Value>, BrokerageError> {
    let mut call = OptionHistoricals::new(ids, start).map_err(BrokerageError::Provider)?;
    call.end_time = Some(end_exclusive);
    call.interval = Some(Interval::Minute);
    let frame = session
        .read(DataCall::OptionHistoricals(call))
        .await
        .map_err(refusal)?;
    taji_robinhood_reads::market::decode_option_historicals(&frame).map_err(refusal)
}

/// One batch of bars at `interval`, for at most [`crate::mcp::MAX_SYMBOLS_PER_CALL`] symbols
/// over the half-open window `[start, end)`.
///
/// History; the live minutes are [`live_minutes`].
///
/// The 5,000-bar-per-symbol cap is the CALLER's to chunk against its own calendar,
/// as it already does for every other provider: a violation comes back as the
/// vendor's own refusal, whose words name the fix.
///
/// # Errors
/// [`BrokerageError::Unsupported`] for a timeframe the vendor spells no interval
/// for — never an approximation — and otherwise the venue's refusal.
pub async fn bars(
    session: &McpSession,
    symbols: &[String],
    timeframe_minutes: i64,
    start: jiff::Timestamp,
    end_exclusive: jiff::Timestamp,
) -> Result<Vec<crate::mcp::RawSeries>, BrokerageError> {
    let interval = Interval::of_minutes(timeframe_minutes).ok_or_else(|| {
        BrokerageError::Unsupported(format!(
            "robinhood-agentic spells no interval for a {timeframe_minutes}-minute bar"
        ))
    })?;
    let request = crate::mcp::HistoricalsRequest::new(symbols, start, end_exclusive, interval)
        .map_err(BrokerageError::Provider)?;
    let requested = request.symbols().to_vec();
    let answer = session.historicals(request).await.map_err(refusal)?;
    if !answer.missing.is_empty() {
        return Err(BrokerageError::NotFound(format!(
            "robinhood-agentic carries no bars for {:?} of {requested:?}",
            answer.missing
        )));
    }
    Ok(answer.results)
}

/// Minute bars over the extended session for at most
/// [`crate::mcp::MAX_SYMBOLS_PER_CALL`] symbols, `[start, end)`, what
/// [`crate::mcp::poll::RhPoller`] asks each tick. `end` is the current minute's
/// end: with it omitted, the vendor's "now" drops the in-progress minute
/// (`plugins/robinhood-agentic/README.md`, 2026-09-24).
///
/// # Errors
/// [`BrokerageError::RateLimited`] on the vendor's throttle or the session's
/// budget, otherwise the venue's refusal.
pub async fn live_minutes(
    session: &McpSession,
    symbols: &[String],
    bounds: Bounds,
    start: jiff::Timestamp,
    end_exclusive: jiff::Timestamp,
) -> Result<Vec<crate::mcp::RawSeries>, BrokerageError> {
    let request = crate::mcp::HistoricalsRequest {
        bounds,
        ..crate::mcp::HistoricalsRequest::new(symbols, start, end_exclusive, Interval::Minute)
            .map_err(BrokerageError::Provider)?
    };
    session
        .historicals(request)
        .await
        .map(|answer| answer.results)
        .map_err(refusal)
}

/// The venue's refusal, classified for a Taji node. `Auth` stays `Auth`: it is the
/// one class whose repair is a relink rather than a retry.
fn refusal(e: McpError) -> BrokerageError {
    if let Some(wait) = e.rate_limited() {
        return wait;
    }
    match e {
        McpError::Auth(d) => BrokerageError::Auth(d),
        // A refused login is a dead credential to a read; only `McpError::Auth`
        // spends the refresh token, and that stays in the session.
        e if e == crate::mcp::session::login_refused() => BrokerageError::Auth(e.to_string()),
        McpError::NotFoundAlone { missing, inactive } => BrokerageError::NotFound(format!(
            "robinhood-agentic does not carry: missing {missing:?}, inactive {inactive:?}"
        )),
        other => BrokerageError::Provider(other.to_string()),
    }
}

fn now() -> i64 {
    taji_plugin::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// `get_accounts`' `option_level_2` reads `2`; a cash row cannot short, a
    /// margin row's shorting is not stated.
    #[test]
    fn the_listings_flags_ride_the_reads() {
        let reads = |kind: &str, level: Option<&str>| {
            let session = McpSession::new(crate::mcp::session::tests::login());
            RhAgenticVenueReads::new(
                Arc::new(session),
                AccountRef::new("RH1EXAMPLE01").unwrap(),
                "row",
            )
            .with_account(kind, level)
        };
        let cash = reads("cash", Some("option_level_2"));
        assert_eq!(
            (cash.options_level.as_deref(), cash.shorting_enabled),
            (Some("2"), Some(false))
        );
        let margin = reads("margin", None);
        assert_eq!(
            (margin.options_level, margin.shorting_enabled),
            (None, None)
        );
    }

    /// A batch whose every symbol is unresolved answers `books: null` beside its
    /// `errors`: no books, not a shape error. A missing key still is one.
    #[test]
    fn a_null_books_is_an_empty_list() {
        let none = json!({"books": null, "errors": [{"symbol": "ZZZZ", "error": "not found"}]});
        assert_eq!(books_of(&none).unwrap(), Vec::<Value>::new());
        let some = json!({"books": [{"symbol": "AAPL"}]});
        assert_eq!(books_of(&some).unwrap().len(), 1);
        assert!(books_of(&json!({"errors": []})).is_err());
    }

    /// The mapped intervals are the vendor words that EQUAL a Taji timeframe;
    /// everything else is unmapped rather than approximated to a neighbour.
    #[test]
    fn a_timeframe_maps_to_the_vendors_word_or_to_nothing() {
        for (minutes, word) in [
            (1, "minute"),
            (5, "5minute"),
            (10, "10minute"),
            (30, "30minute"),
            (60, "hour"),
            (240, "4hour"),
            (1_440, "day"),
            (10_080, "week"),
        ] {
            assert_eq!(
                Interval::of_minutes(minutes).expect("mapped").wire(),
                word,
                "{minutes}"
            );
        }
        // 15m has no vendor word, and the calendar intervals (month and coarser)
        // have no fixed minute count to ask by. Answering with a neighbouring
        // interval would reprice every series built on one.
        for minutes in [0, 2, 15, 43_200] {
            assert_eq!(Interval::of_minutes(minutes), None, "{minutes}");
        }
    }
}
