//! The Robinhood **Agentic** pathway: the official agent credential, as a venue
//! Taji reads and trades.
//!
//! Everything here talks to `https://agent.robinhood.com/mcp/trading` on an
//! OAuth 2.1 Dynamic-Client-Registration credential of its own. Nothing in this
//! module is re-exported at the crate root, deliberately: every call site spells
//! `mcp::`, so which credential a line of code is in is visible in the line
//! itself.
//!
//! # One grant, no fallback
//!
//! Measured 2026-08-21 (AAPL, read-only): the MCP token serves
//! `get_equity_historicals` (HTTP 200, 23 bars) and 401s on every other
//! Robinhood surface — the partition is at the OAuth CLIENT, not the token, the
//! scope or the expiry. This pathway needs its own grant and has nothing to fall
//! back to, which is why it is its own venue word, `robinhood-agentic`.
//!
//! # What may leave this module, and it is the TYPE that decides
//!
//! The endpoint advertises 104 tools (its own `tools/list`, held to
//! `tests/fixtures/tools-list.json` by `tests/official_schema.rs`): 92 this crate
//! spells, five of them Legend's (`get_legend_layouts`, `get_legend_charts`, `get_legend_indicators`,
//! `set_legend_chart_settings` and `add_legend_indicator`, for the window's own layout), and the twelve other
//! `*_legend_*` tools for the user's web charts,
//! indicators and drawings, which Taji does not call and which sit in none of the three lists below. The grant
//! returns `scope: "internal"` — the only scope the server issues. There is
//! nothing to narrow at the protocol layer, so the containment is OURS, and it is
//! structural rather than a check:
//!
//! 1. No function at any visibility takes a tool name as data. The names come out
//!    of an exhaustive `match` on [`calls::DataCall`] (every read),
//!    [`calls::OrderCall`] (every order-shaped request) or [`calls::AgentCall`]
//!    (the watchlist, alert, scan and Legend chart writes), and all three wire dispatches are
//!    private.
//! 2. THREE release-mode `assert!`s, one per list: `ALLOWED_TOOLS` guards the read
//!    dispatch, [`ORDER_TOOLS`] the order dispatch and [`AGENT_TOOLS`] the agent
//!    dispatch, so a read path can never put an order tool on the wire and vice
//!    versa. Deliberately not `debug_assert!`: `[profile.release]` deletes those
//!    from the binary that ships, which would leave a cited mechanism that does
//!    not RUN. All three fail CLOSED — a typo in a list refuses a legal call
//!    rather than admitting an illegal one.
//! 3. A literal-asserting unit test pins each list, so widening one is an explicit,
//!    reviewed act rather than a one-word diff, and `tests/official_schema.rs`
//!    holds each request variant to exactly one of the three lists.
//!
//! Layers 1 and 2 catch different things and neither is redundant: the asserts
//! catch a future variant wired to a WRONG tool-name string, the types catch a
//! tool that was never constructible.
//!
//! The orders TAJI sends — equity, option and crypto places and cancels, and an
//! option exercise — leave through [`session::McpSession::order`] and
//! [`session::McpSession::order_raw`], whose one engine caller is
//! [`crate::mcp::broker`], so every order Taji places on this credential has
//! passed its risk gate. Both share the one
//! guarded dispatch.
//!
//! # The vocabulary is the server's list, and a decoder still needs a frame
//!
//! Every request type here mirrors one tool of the server's `tools/list` verbatim, and
//! `tests/official_schema.rs` holds each variant to exactly one dispatch list. What it
//! does NOT do is claim anything about a RESPONSE. So, for any tool:
//!
//! 1. Spelling it is the enum variant plus its list entry. Nothing arrives because it
//!    exists upstream; it arrives because the server lists it.
//! 2. A RESPONSE decoder reads a captured frame, else the tool's own
//!    `outputSchema`, with a synthetic frame labelled assumed in its decoder's doc
//!    until a live frame replaces it.
//! 3. A silent-degradation check has been run — the defect class measured on
//!    `get_equity_quotes`.
//! 4. The enum variant, the list entry and the literal-test edit land
//!    in ONE commit.
//! 5. All three lists stay compile-time `const` and all three asserts stay
//!    release-mode. None is ever runtime-configurable.
//!
//! # Rate limit: two budgets a second
//!
//! AAPL `get_equity_quotes` ran clean at 16/s and was `RATE_LIMITED` at 24/s
//! (2026-11-06, `plugins/robinhood-agentic/README.md`); the window is unmeasured. Every
//! tool call is admitted on one of the session's two budgets:
//! `rh-agentic-data`, 16 a second, for bars, quotes,
//! books and every other market read, and `rh-agentic-account`, 5 a second,
//! for accounts, portfolio, positions, orders and every write. A market read over its budget is refused unsent,
//! an account read waits out the spent second once, a write goes into debt. A
//! throttle ([`McpError::RateLimited`], a `RATE_LIMITED` answer or an HTTP
//! 429) holds both budgets 5 s and is the caller's at once; nothing is re-sent.
//! A throttle on a list write (the lane) holds the lists budget alone, 60 s.
//!
//! `get_equity_quotes` silently drops symbols it cannot resolve — measured twice on
//! 2026-08-21, 4 requested / 1 returned, then 4 requested / 3 returned — with no
//! `not_found` array and no error either time. A caller must check every requested
//! symbol came back, which [`crate::mcp::venue_reads::quotes`] does.
//!
//! # The refresh token ROTATES, so the host keeps it on arrival
//!
//! A session holds a host-admitted `Login` (`taji_plugin::vendor::brokerage::egress`), never a
//! value: the refresh grant and every MCP POST carry its markers through
//! `Login::send`, which reaches [`HOSTS`] alone, and a grant's answer is sealed
//! into the login (`Login::seal`) before anything here reads it, so the rotated
//! refresh token is the login's at once and the host's `Keep` writes it to the
//! vault record it came from. A 401 on the grant gets ZERO retries: the repair
//! is a browser trip, not a loop.
//!
//! Measured 2026-08-21: a grant with the stored refresh token succeeded and
//! returned a DIFFERENT refresh token, and a second grant with the ORIGINAL token
//! was answered HTTP 401. Two uncoordinated refreshers leave the loser
//! permanently 401'd, and recovery is a browser flow, which cannot happen at
//! 04:00. So one login has one session ([`session::McpSession::of`]), whose
//! `token` mutex is its one mint turn.
//!
//! What TAJI walks on this pathway: accounts, the portfolio, equity positions,
//! quotes and bars, and orders on three books — equity, option and crypto, each
//! placed, previewed, listed and cancelled, plus an option exercise
//! ([`broker::RhAgenticBroker`]). The agent's watchlist, alert and scan writes are
//! spellable and dispatchable, and no engine node uses them; of its reads, the
//! screener source reads `get_scans` and `run_scan`, and nothing reads
//! `get_option_watchlist`. Index bars are `get_index_historicals` for history
//! and [`poll`]'s fold of `get_index_quotes` live: the grant publishes no
//! stream, so every live read is polled.

pub mod authorize;
pub mod broker;
pub mod calls;
pub mod earnings;
#[cfg(test)]
mod egress_tests;
pub mod filings;
pub mod history;
pub mod market;
pub mod political_trades;
pub mod poll;
pub mod popular_lists;
pub mod session;
pub mod venue_reads;

pub use calls::{
    AccountRef, AgentCall, AgenticAccount, Bounds, DataCall, EquityHours, EquityKind, EquityOrder,
    EquitySide, EquitySize, EquityTif, HistoricalsRequest, IdList, Interval, McpError, One,
    OrderAck, OrderCall, Portfolio, QuoteRequest, RawBar, RawHistoricals, RawOrder, RawPosition,
    RawSeries, RhsAccount, SymbolsRequest, decode_accepted, decode_accounts, decode_ack,
    decode_orders, decode_portfolio, decode_positions, decode_quotes, tool_payload,
};
pub use session::{McpSession, parse_rpc_body};

/// The hosts a login's markers may reach: the MCP endpoint's and the token
/// endpoint's.
pub const HOSTS: &[&str] = &["agent.robinhood.com", "api.robinhood.com"];

/// The login's fields: the DCR client id and the rotating refresh token it was
/// admitted with, and the access token a grant seals beside them.
pub const CLIENT_ID: &str = "client_id";
pub const REFRESH_TOKEN: &str = "refresh_token";
pub const ACCESS_TOKEN: &str = "access_token";

/// Quote holds a class keeps (equities, crypto pairs): three chunks of
/// [`MAX_SYMBOLS_PER_QUOTE`], rotated a chunk a tick so each symbol is asked
/// every 1.5 s at 2 calls a second.
pub const MAX_QUOTE_HOLDS: usize = 60;

/// The vendor's own cap on symbols per `get_equity_quotes` call. Above it the
/// venue omits `closes` from every row (measured 2026-08-21), which is a silent
/// degradation rather than a refusal, so the chunking is ours.
pub const MAX_SYMBOLS_PER_QUOTE: usize = 20;

/// The vendor's own cap on symbols per `get_equity_price_book` call.
pub const MAX_SYMBOLS_PER_BOOK: usize = 4;

/// The vendor's own cap on symbols per `get_equity_historicals` call with an
/// interval: 76 is refused loudly with
/// `too many symbols for get_equity_historicals (max 75, got 76)` (2026-12-17).
pub const MAX_SYMBOLS_PER_CALL: usize = 75;

/// The cap `get_option_historicals` and `get_index_historicals` state on ids per
/// call; Taji holds index quotes to it too.
pub const MAX_IDS_PER_CALL: usize = 10;

/// Refresh the access token when it expires within this.
///
/// The assumed lifetime floor is 5.0 days (README, The credential), ~185x the
/// longest measured hydration, so this margin is never the thing that binds; it
/// exists so a process that has been up for a week refreshes rather than 401s.
const TOKEN_REFRESH_MARGIN: std::time::Duration = std::time::Duration::from_secs(3600);

/// The one endpoint. `const`, with no env, registry or argument override.
///
/// Retargeting this client requires editing and rebuilding it, so a printed URL, a
/// mis-set variable, or a config typo cannot move an order-capable credential
/// somewhere else.
pub const MCP_URL: &str = "https://agent.robinhood.com/mcp/trading";

/// The OAuth token endpoint. Robinhood's, not the MCP host's — measured.
pub const TOKEN_URL: &str = "https://api.robinhood.com/oauth2/token/";

/// The MCP protocol version. One value, not a ladder: `2025-06-18` was the first
/// choice and the server accepted it. A client that negotiated downward would
/// silently run a different protocol than the one measured.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// What this client calls itself in `initialize`. Wire-visible in `clientInfo`.
const CLIENT_NAME: &str = "taji-robinhood";

/// Every READ this process may dispatch, and the whole of
/// [`session::McpSession::dispatch`]'s vocabulary.
///
/// Non-configurable and checked in RELEASE builds on every send. A typo cannot widen
/// anything: an unknown tool name is inexpressible through [`DataCall`], and a wrong
/// string here makes the assert refuse a legal call — fail closed — rather than
/// admit an illegal one. An ORDER tool here would be refused too: the read dispatch
/// checks this list and the order dispatch checks [`ORDER_TOOLS`], and the two are
/// disjoint.
///
/// All three lists are `pub` so `tests/official_schema.rs` can hold each variant to
/// exactly one of them. Reading a list widens nothing: what a dispatch may
/// send is decided by the `const` here and by the enums, neither of which any
/// caller can add to at runtime.
pub const ALLOWED_TOOLS: &[&str] = &[
    "get_accounts",
    "get_portfolio",
    "get_equity_positions",
    "get_equity_orders",
    "get_advanced_orders",
    "get_equity_quotes",
    "get_equity_historicals",
    "get_equity_price_book",
    "get_equity_tradability",
    "get_equity_fundamentals",
    "get_financials",
    "get_equity_analyst_ratings",
    "get_equity_technical_indicators",
    "get_earnings_calendar",
    "get_earnings_results",
    "get_sec_filing_index",
    "get_sec_filing",
    "get_sec_filing_facts",
    "get_sec_filing_facts_catalog",
    "search",
    "get_politician_trades",
    "get_indexes",
    "get_index_quotes",
    "get_index_historicals",
    "get_option_chains",
    "get_option_instruments",
    "get_option_quotes",
    "get_option_historicals",
    "get_option_positions",
    "get_option_orders",
    "get_option_watchlist",
    "get_crypto_account_onboarding_info",
    "get_currency_pairs",
    "get_crypto_quotes",
    "get_crypto_positions",
    "get_crypto_orders",
    "get_equity_tax_lots",
    "get_pnl_trade_history",
    "get_realized_pnl",
    "get_limited_margin_upgrade_info",
    "get_option_level_upgrade_info",
    "get_trade_approval_setting",
    "get_trade_approvals",
    "get_watchlists",
    "get_watchlist_items",
    "get_popular_watchlists",
    "get_alerts",
    "get_alert_log",
    "get_scans",
    "get_scanner_filter_specs",
    "get_scanner_datapoints",
    "run_scan",
    "get_bank_accounts",
    "get_banking_transactions",
    "get_credit_card_account",
    "get_credit_transactions",
    "get_legend_layouts",
    "get_legend_charts",
    "get_legend_indicators",
    "get_legend_indicator_catalog",
];

/// Every ORDER-SHAPED request this process may dispatch, and the whole of
/// [`session::McpSession::dispatch_order`]'s vocabulary.
///
/// A REVIEW and a PREVIEW are here rather than with the reads: they take an order's
/// own arguments, and a list that could name one from the read path would be one
/// typo away from naming its place.
pub const ORDER_TOOLS: &[&str] = &[
    "place_equity_order",
    "cancel_equity_order",
    "review_equity_order",
    "place_option_order",
    "review_option_order",
    "cancel_option_order",
    "exercise_option",
    "cancel_option_exercise",
    "place_crypto_order",
    "preview_crypto_order",
    "cancel_crypto_order",
    "place_advanced_order",
    "review_advanced_order",
    "cancel_advanced_order",
    "decline_trade_approval",
];

/// Every AGENT-HALF write this process may dispatch, and the whole of
/// [`session::McpSession::agent`]'s vocabulary: watchlists, alerts, scans and a Legend
/// chart's settings.
///
/// Its own list and its own dispatch for the same reason the other two are apart —
/// none of these moves a book, and nothing in Taji reads their answers.
pub const AGENT_TOOLS: &[&str] = &[
    "add_to_watchlist",
    "remove_from_watchlist",
    "create_watchlist",
    "update_watchlist",
    "follow_watchlist",
    "unfollow_watchlist",
    "add_option_to_watchlist",
    "remove_option_from_watchlist",
    "create_alert",
    "update_alert",
    "delete_alert",
    "mark_alerts_read",
    "create_scan",
    "update_scan_config",
    "update_scan_filters",
    "preview_scan",
    "set_legend_chart_settings",
    "add_legend_indicator",
];
