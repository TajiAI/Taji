//! `get_earnings_results`, the read the hub's earnings plane makes: ONE symbol
//! per call, so a roster of n names is n calls on the session's budget. The
//! row it answers, and `get_earnings_calendar`'s, is
//! `taji_robinhood_reads::earnings`'.

use taji_robinhood_reads::earnings::{EarningsAnswer, decode_earnings};

use crate::mcp::calls::{DataCall, McpError, One};
use crate::mcp::session::McpSession;

/// `get_earnings_results` for one symbol.
///
/// # Errors
/// [`McpError`], whose arms name who fixes what. A name upstream cannot
/// resolve is not an error: it comes back under
/// [`EarningsAnswer::not_found`] with no rows.
pub async fn results(session: &McpSession, symbol: &str) -> Result<EarningsAnswer, McpError> {
    let body = session
        .read(DataCall::EarningsResults(One::earnings_results(symbol)))
        .await?;
    decode_earnings(&body)
}
