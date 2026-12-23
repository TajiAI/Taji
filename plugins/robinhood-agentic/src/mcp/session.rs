//! The wire session: JSON-RPC 2.0 over HTTPS POST with SSE framing, and the
//! two-tier rotating-credential accessor beneath it.
//!
//! # Wire facts, all measured 2026-08-21, none re-derived here
//!
//! | Fact | Value |
//! |---|---|
//! | Transport | JSON-RPC 2.0 over HTTPS POST, MCP streamable HTTP, protocol `2025-06-18` |
//! | Response encoding | `text/event-stream` on EVERY response including `initialize` |
//! | Handshake | `initialize` -> capture the `Mcp-Session-Id` header (optional: absent since 2026-10-21, echoed only when issued) -> `notifications/initialized` (EMPTY body) -> `tools/call` |
//! | Window | `[start_time, end_time)`, honored exactly; daily bars stamped UTC midnight |
//! | Caps | 75 symbols/call (76 refused loudly, 2026-12-17); 5,000 bars/symbol/call |
//! | OHLC | STRINGS at 6dp; `volume` an integer; `interpolated` ABSENT when false |
//! | Price basis | `adjustment_type="split"` is split **+ spin-off** — see `DataCall::arguments` |
//! | Dropped symbols | `data.not_found` on a mixed batch; a bad symbol ALONE errors `API error 404 {"missing_instruments":[..]}` or `API error 400 {"inactive_instruments":[..]}` |

use std::collections::BTreeMap;
use std::sync::atomic::{self, AtomicU64};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

use tokio::time::Instant;

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Charge, Kind, Spend};
use taji_plugin::vendor::read;

use super::calls::{
    AccountRef, AgentCall, AgenticAccount, DataCall, HistoricalsRequest, McpError, OrderAck,
    OrderCall, Portfolio, QuoteRequest, RATE_LIMIT_HOLD, RawHistoricals, RawOrder, RawPosition,
    SymbolsRequest, decode_accounts, decode_ack, decode_historicals, decode_orders,
    decode_portfolio, decode_positions, decode_quote_rows, decode_quotes, masked, tool_error,
};
use super::{
    ACCESS_TOKEN, AGENT_TOOLS, ALLOWED_TOOLS, CLIENT_ID, CLIENT_NAME, MCP_URL, ORDER_TOOLS,
    PROTOCOL_VERSION, REFRESH_TOKEN, TOKEN_REFRESH_MARGIN, TOKEN_URL,
};

/// Under the 180–240 s the MCP host closes an idle connection after
/// (`plugins/robinhood-agentic/README.md`).
pub const WARM_EVERY: std::time::Duration = std::time::Duration::from_secs(120);

// Two budgets a second on one login; the venue publishes no limit. Data is the
// highest rate measured clean (AAPL `get_equity_quotes`: 16/s, 240 sent / 240 ok;
// 24/s `RATE_LIMITED` at the 241st call); account, 5 a second,
// is assumed (`plugins/robinhood-agentic/README.md` § MCP rate limit).
pub(crate) const DATA_CALLS_PER_SECOND: u32 = 16;
const ACCOUNT_CALLS_PER_SECOND: u32 = 5;
/// A person's pace for a list write, as a background lane write is admitted.
const LIST_WRITES_PER_MINUTE: u32 = 6;

/// How long after an order, a cancel or an order read-back ends the lane stays shut.
const LANE_QUIET: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a throttle shuts the lane.
const LANE_PAUSE: std::time::Duration = std::time::Duration::from_secs(60);

/// How many pages a cursor-following read will walk before it refuses. The venue
/// states no page count, so this is a loop guard rather than a limit: a server that
/// answered the same cursor forever would otherwise hang a boot.
const MAX_PAGES: usize = 50;

/// The bound on one MCP HTTP request, body included: the measured p95 is under
/// 0.4 s (`plugins/robinhood-agentic/README.md`), and a caller that gave up (the router's
/// instrument read) holds its blocking-pool thread until this fires.
const MCP_CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// The session's client, [`MCP_CALL_TIMEOUT`] in production: an order client,
/// since order tools are calls on it.
fn bounded_http(timeout: std::time::Duration) -> reqwest::Client {
    taji_plugin::vendor::brokerage::http::order_client(timeout)
        .build()
        .expect("static client config")
}

/// A grant's fields moved into the login before anything here reads the
/// answer: both tokens, and the two codes it carries beyond the OAuth set.
const SEALED: &[&str] = &[
    "/access_token",
    "/refresh_token",
    "/backup_code",
    "/mfa_code",
];

/// Each login's listed session, held weakly: it lives while a holder does, so
/// the login leaves the egress table with its last one.
static SESSIONS: LazyLock<Mutex<BTreeMap<LoginId, Weak<McpSession>>>> =
    LazyLock::new(Mutex::default);

/// The budgets of `id`'s listed session while one lives.
#[must_use]
pub fn spend(id: &LoginId) -> Option<Vec<Spend>> {
    let session = SESSIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(id)
        .and_then(Weak::upgrade);
    session.map(|session| session.spend())
}

/// One MCP session on one login: lazily granted, lazily handshaken.
pub struct McpSession {
    pub(super) http: reqwest::Client,
    /// The credential: every grant and POST sends its markers, and a grant's
    /// answer is sealed into it.
    login: Login,
    /// When the access token the login holds dies, once a grant put one there.
    /// Its lock is the login's one mint turn, held by the grant's own task.
    pub(super) token: Arc<tokio::sync::Mutex<Option<i64>>>,
    /// Lazily initialized per process, and re-initialized once if the server forgets
    /// it.
    pub(super) session_id: tokio::sync::Mutex<Option<String>>,
    pub(super) next_id: AtomicU64,
    /// How many refresh grants THIS session has performed. See [`Self::grants_spent`].
    pub(super) grants: Arc<AtomicU64>,
    /// `rh-agentic-data` and `rh-agentic-account`: every tool call is admitted
    /// on its [`Bucket`]'s before it leaves, so the poller's bars and quotes
    /// cannot spend the reconcile's reads, and a throttle off the lane holds
    /// both [`RATE_LIMIT_HOLD`]. One session per login, so one pair per login.
    pub(super) data: Arc<Budget>,
    pub(super) account: Arc<Budget>,
    /// `rh-agentic-lists`: a [`Self::background`] write spends it with `account`,
    /// and its throttle holds it alone.
    pub(super) lists: Arc<Budget>,
    /// The background lane's state: orders in flight, the last one's end, a throttle's pause.
    lane: Mutex<LaneState>,
    /// The one account this grant may trade, listed once: a grant binds one
    /// row, and a relink builds a new session.
    pub(super) agentic: tokio::sync::OnceCell<AccountRef>,
    /// TESTS ONLY, and behind `#[cfg(test)]` or the `test-endpoint` feature (a
    /// dependent's dev-dependency) so no shipped binary carries the field at all: the in-process mock server that stands in for the endpoint, so
    /// the order path's send-once discipline and the rotation ordering can be
    /// exercised without a credential and without a network.
    #[cfg(any(test, feature = "test-endpoint"))]
    pub(super) test_base: Option<String>,
}

impl std::fmt::Debug for McpSession {
    /// Nothing about a credential is printable: the login prints its id and
    /// label alone, and the session prints neither.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSession").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct LaneState {
    orders: u32,
    last_order_end: Option<Instant>,
    paused_until: Option<Instant>,
}

/// Why [`McpSession::background`] sent nothing, or the venue's refusal of what it sent.
#[derive(Debug, PartialEq)]
pub enum Lane {
    /// An order is in flight or just ended, or a budget is short: retry later.
    Busy,
    /// A throttle shut the lane until then.
    Paused(Instant),
    Mcp(McpError),
}

/// An order, cancel or order read-back in flight, from [`McpSession::ordering`]:
/// the lane admits nothing while one lives, nor for [`LANE_QUIET`] after the last drops.
pub(crate) struct Ordering<'a>(&'a McpSession);

impl Drop for Ordering<'_> {
    fn drop(&mut self) {
        let mut lane = self.0.lane();
        lane.orders -= 1;
        lane.last_order_end = Some(Instant::now());
    }
}

/// Which of the session's two budgets a call spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bucket {
    /// Bars, quotes, books and every other read about the market.
    Data,
    /// The account's own reads (accounts, portfolio, positions, orders) and
    /// every write.
    Account,
}

fn bucket_of(call: &DataCall) -> Bucket {
    match call {
        DataCall::Accounts
        | DataCall::Portfolio(_)
        | DataCall::EquityPositions { .. }
        | DataCall::EquityOrders { .. }
        | DataCall::AdvancedOrders(_)
        | DataCall::OptionPositions(_)
        | DataCall::OptionOrders(_)
        | DataCall::CryptoPositions(_)
        | DataCall::CryptoOrders(_)
        | DataCall::CryptoOnboardingInfo
        | DataCall::EquityTaxLots(_)
        | DataCall::PnlTradeHistory(_)
        | DataCall::RealizedPnl(_)
        | DataCall::LimitedMarginUpgradeInfo(_)
        | DataCall::OptionLevelUpgradeInfo(_)
        | DataCall::TradeApprovalSetting(_)
        | DataCall::TradeApprovals { .. }
        | DataCall::BankAccounts
        | DataCall::BankingTransactions { .. }
        | DataCall::CreditCardAccount
        | DataCall::CreditTransactions(_) => Bucket::Account,
        _ => Bucket::Data,
    }
}

impl McpSession {
    /// `login`'s one listed session, built on its first ask: two over one
    /// single-use refresh token would spend it against each other.
    #[must_use]
    pub fn of(login: Login) -> Arc<Self> {
        let mut all = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, one| one.strong_count() > 0);
        if let Some(one) = all.get(login.id()).and_then(Weak::upgrade) {
            return one;
        }
        let id = login.id().clone();
        let one = Arc::new(Self::new(login));
        all.insert(id, Arc::downgrade(&one));
        one
    }

    /// A session on `login` that is not listed, so [`spend`] never reads its
    /// budgets: tests and the rate probe only. No network I/O.
    #[must_use]
    pub fn new(login: Login) -> Self {
        Self {
            http: bounded_http(MCP_CALL_TIMEOUT),
            login,
            token: Arc::default(),
            session_id: tokio::sync::Mutex::new(None),
            next_id: AtomicU64::new(1),
            grants: Arc::default(),
            data: Budget::new(
                "rh-agentic-data",
                DATA_CALLS_PER_SECOND,
                std::time::Duration::from_secs(1),
            ),
            account: Budget::new(
                "rh-agentic-account",
                ACCOUNT_CALLS_PER_SECOND,
                std::time::Duration::from_secs(1),
            ),
            lists: Budget::new(
                "rh-agentic-lists",
                LIST_WRITES_PER_MINUTE,
                std::time::Duration::from_secs(60),
            ),
            lane: Mutex::default(),
            agentic: tokio::sync::OnceCell::new(),
            #[cfg(any(test, feature = "test-endpoint"))]
            test_base: None,
        }
    }

    #[must_use]
    pub fn login(&self) -> &Login {
        &self.login
    }

    /// The access token the login was admitted with counts as fresh until
    /// `expires_at_unix`.
    #[cfg(any(test, feature = "test-endpoint"))]
    #[must_use]
    pub fn seeded(mut self, expires_at_unix: i64) -> Self {
        self.token = Arc::new(tokio::sync::Mutex::new(Some(expires_at_unix)));
        self
    }

    /// The same session on `data` and `account`: the rate probe's unlimited
    /// ones, so it measures the venue rather than this process.
    #[must_use]
    pub fn with_budget(mut self, data: Arc<Budget>, account: Arc<Budget>) -> Self {
        self.data = data;
        self.account = account;
        self
    }

    /// This session dialling `base` for the endpoint and the token: a test's mock server.
    #[cfg(any(test, feature = "test-endpoint"))]
    #[must_use]
    pub fn at_endpoint(mut self, base: &str) -> Self {
        self.test_base = Some(base.to_string());
        self
    }

    /// This session listed as its login's, so [`Self::of`] answers it: a test
    /// binding the arm at a mock endpoint.
    #[cfg(any(test, feature = "test-endpoint"))]
    #[must_use]
    pub fn listed(self) -> Arc<Self> {
        let one = Arc::new(self);
        let mut all = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(one.login.id().clone(), Arc::downgrade(&one));
        one
    }

    /// The endpoint this session posts to. [`MCP_URL`] in every build that ships.
    fn mcp_url(&self) -> String {
        #[cfg(any(test, feature = "test-endpoint"))]
        if let Some(base) = &self.test_base {
            return format!("{base}/mcp/trading");
        }
        MCP_URL.to_string()
    }

    /// The token endpoint this session grants against. [`TOKEN_URL`] in every build
    /// that ships.
    fn token_url(&self) -> String {
        #[cfg(any(test, feature = "test-endpoint"))]
        if let Some(base) = &self.test_base {
            return format!("{base}/oauth2/token/");
        }
        TOKEN_URL.to_string()
    }

    /// How many refresh grants this session has performed, which is the number of
    /// times it spent the single-use refresh token.
    pub fn grants_spent(&self) -> u64 {
        self.grants.load(atomic::Ordering::Relaxed)
    }

    /// Every account this credential LISTS. Exactly one of them may be traded —
    /// the caller picks it off `agentic_allowed` and refuses anything else.
    ///
    /// # Errors
    ///
    /// [`McpError`], whose arms name who fixes what.
    pub async fn accounts(&self) -> Result<Vec<AgenticAccount>, McpError> {
        let value = self.dispatch(&DataCall::Accounts).await?;
        decode_accounts(&value)
    }

    /// The `agentic_allowed` account, off [`Self::accounts`] on the first ask
    /// and held for the session.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::accounts`], or none listed as tradable.
    pub async fn agentic_account(&self) -> Result<AccountRef, McpError> {
        self.agentic
            .get_or_try_init(|| async {
                let listed = self
                    .accounts()
                    .await?
                    .into_iter()
                    .find(|account| account.agentic_allowed)
                    .ok_or_else(|| McpError::Vendor("no account this grant may trade".into()))?;
                AccountRef::new(&listed.number).map_err(McpError::Vendor)
            })
            .await
            .cloned()
    }

    /// One account's money, in the venue's own words.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::accounts`].
    pub async fn portfolio(&self, account: &AccountRef) -> Result<Portfolio, McpError> {
        let value = self.dispatch(&DataCall::Portfolio(account.clone())).await?;
        decode_portfolio(&value)
    }

    /// Every open position on `account`, following `next` until it is absent.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::accounts`].
    pub async fn positions(&self, account: &AccountRef) -> Result<Vec<RawPosition>, McpError> {
        let mut out = Vec::new();
        let mut cursor = None;
        for _ in 0..MAX_PAGES {
            let value = self
                .dispatch(&DataCall::EquityPositions {
                    account: account.clone(),
                    nonzero: None,
                    cursor: cursor.clone(),
                })
                .await?;
            let (page, next) = decode_positions(&value)?;
            out.extend(page);
            match next {
                None => return Ok(out),
                Some(next) => cursor = Some(next),
            }
        }
        Err(McpError::Vendor(format!(
            "get_equity_positions kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    /// The account's orders, narrowed by whichever of the venue's own filters the
    /// caller states, following `next` until it is absent.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::accounts`].
    pub async fn orders(
        &self,
        account: &AccountRef,
        order_id: Option<&str>,
        symbol: Option<&str>,
        created_at_gte: Option<&str>,
    ) -> Result<Vec<RawOrder>, McpError> {
        self.orders_as(Kind::Read, account, order_id, symbol, created_at_gte)
            .await
    }

    /// [`Self::orders`] on `symbol`, read to resolve an ambiguous place: the
    /// write's own read, admitted into debt, so only a hold refuses it.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::accounts`].
    pub async fn orders_resolving_a_place(
        &self,
        account: &AccountRef,
        symbol: &str,
    ) -> Result<Vec<RawOrder>, McpError> {
        self.orders_as(Kind::Write, account, None, Some(symbol), None)
            .await
    }

    /// Every budget's state and what each serves.
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        vec![
            (self.data.spend()).as_scope("data", &["bars", "quotes", "depth", "chains"]),
            (self.account.spend()).as_scope("account", &["orders", "account"]),
            (self.lists.spend()).as_scope("lists", &["watchlists"]),
        ]
    }

    /// Held from an order's entry to its end, read-back included: see [`Ordering`].
    pub(crate) fn ordering(&self) -> Ordering<'_> {
        self.lane().orders += 1;
        Ordering(self)
    }

    /// When the last order's hold on the lane ended.
    #[cfg(test)]
    pub(crate) fn last_order_end(&self) -> Option<Instant> {
        self.lane().last_order_end
    }

    fn lane(&self) -> MutexGuard<'_, LaneState> {
        self.lane.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the lane may admit a write now, budgets aside.
    fn lane_open(&self) -> Result<(), Lane> {
        let lane = self.lane();
        let now = Instant::now();
        if let Some(until) = lane.paused_until.filter(|until| *until > now) {
            return Err(Lane::Paused(until));
        }
        if lane.orders > 0
            || lane
                .last_order_end
                .is_some_and(|end| now < end + LANE_QUIET)
        {
            return Err(Lane::Busy);
        }
        Ok(())
    }

    /// When the later of the two budgets' throttle holds frees, if one is held.
    pub fn hold_release(&self) -> Option<tokio::time::Instant> {
        self.data
            .spend()
            .held_until
            .max(self.account.spend().held_until)
    }

    async fn orders_as(
        &self,
        kind: Kind,
        account: &AccountRef,
        order_id: Option<&str>,
        symbol: Option<&str>,
        created_at_gte: Option<&str>,
    ) -> Result<Vec<RawOrder>, McpError> {
        let mut out = Vec::new();
        let mut cursor = None;
        for _ in 0..MAX_PAGES {
            let value = self
                .dispatch_as(
                    &DataCall::EquityOrders {
                        account: account.clone(),
                        order_id: order_id.map(str::to_string),
                        states: None,
                        state_group: None,
                        symbol: symbol.map(str::to_string),
                        side: None,
                        limit: None,
                        created_at_gte: created_at_gte.map(str::to_string),
                        updated_at_gte: None,
                        placed_agent: None,
                        agent_initiated: None,
                        cursor: cursor.clone(),
                    },
                    kind,
                )
                .await?;
            let (page, next) = decode_orders(&value)?;
            out.extend(page);
            match next {
                None => return Ok(out),
                Some(next) => cursor = Some(next),
            }
        }
        Err(McpError::Vendor(format!(
            "get_equity_orders kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    /// A place, answered as its ack (`data.order.{id,state}`). Every order-shaped
    /// request leaves through [`Self::order_raw`] beneath it.
    ///
    /// Sent once, never re-posted: a 400 or 404 drops the session and is
    /// [`McpError::Transport`]. A place whose send died in transport or was throttled is
    /// [`McpError::Ambiguous`], and the caller reconciles off [`Self::orders`]
    /// by `ref_id` before the book moves — it never assumes either way. A call
    /// with no `ref_id` (a cancel, a review) answers that error as it is;
    /// [`McpError::NotSent`] and [`McpError::Budget`] left nothing.
    ///
    /// # Errors
    ///
    /// [`McpError`]. `Auth` gets ZERO retries here as everywhere: a 401 means the
    /// credential is dead and re-posting cannot help.
    pub async fn order(&self, call: OrderCall) -> Result<OrderAck, McpError> {
        let tool = call.tool_name();
        let value = self.order_raw(call).await?;
        decode_ack(tool, &value)
    }

    /// The same one guarded dispatch, answering the venue's raw frame.
    ///
    /// For the order-shaped tools whose answer is not a place's `data.order` — the
    /// cancels, the reviews, the crypto preview, the exercise verbs — the caller
    /// decodes the frame itself. The send-once discipline is [`Self::order`]'s,
    /// because it lives here.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::order`].
    pub async fn order_raw(&self, call: OrderCall) -> Result<Value, McpError> {
        let _ordering = self.ordering();
        let tool = call.tool_name();
        match (self.dispatch_order(&call).await, call.ref_id()) {
            // A 403 is a refused login, not a proven rejection of this place.
            (Err(e), Some(ref_id))
                if matches!(e, McpError::Transport(_) | McpError::RateLimited(_))
                    || e == login_refused() =>
            {
                Err(McpError::Ambiguous(format!(
                    "{tool} ref_id {ref_id} was sent once and not answered ({e}); the venue may \
                     or may not hold it. Reconcile off get_equity_orders before moving the book."
                )))
            }
            (answer, _) => answer,
        }
    }

    /// Ask for one batch of bars at the request's own interval.
    ///
    /// Takes a constructed [`HistoricalsRequest`] rather than anything a tool name
    /// could be sessioned through; so do [`Self::quotes`] and [`Self::price_book`].
    ///
    /// # Errors
    ///
    /// [`McpError`], whose arms name who fixes what.
    pub async fn historicals(&self, req: HistoricalsRequest) -> Result<RawHistoricals, McpError> {
        let requested: Vec<String> = req.symbols().to_vec();
        let value = self.dispatch(&DataCall::EquityHistoricals(req)).await?;
        decode_historicals(&value, &requested)
    }

    /// [`Self::historicals`]' answer undecoded, with the call as a pull logs it.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::historicals`].
    pub async fn historicals_frame(
        &self,
        req: HistoricalsRequest,
    ) -> Result<(Value, Value), McpError> {
        let requested: Vec<String> = req.symbols().to_vec();
        let call = DataCall::EquityHistoricals(req);
        let request = self.request_entry(&call);
        let frame = self.dispatch(&call).await?;
        tool_error(&frame, &requested).map_or(Ok((frame, request)), Err)
    }

    /// [`Self::read`] with the call as a pull logs it.
    ///
    /// # Errors
    ///
    /// [`McpError`], as [`Self::read`].
    pub async fn read_logged(&self, call: DataCall) -> Result<(Value, Value), McpError> {
        let request = self.request_entry(&call);
        let frame = self.dispatch(&call).await?;
        tool_error(&frame, &[]).map_or(Ok((frame, request)), Err)
    }

    /// `call` as a `{method, url, params}` log entry: the tool and its arguments,
    /// never the token, which travels in a header.
    fn request_entry(&self, call: &DataCall) -> Value {
        json!({
            "method": "POST",
            "url": self.mcp_url(),
            "params": {"tool": call.tool_name(), "arguments": call.arguments()},
        })
    }

    /// `get_equity_quotes` — the venue's own rows, one per REQUESTED symbol. The
    /// vendor omits symbols it cannot resolve without saying so, so a row that did
    /// not come back is a loud refusal naming it rather than a short list.
    ///
    /// # Errors
    ///
    /// [`McpError`], refusals classified as for [`Self::historicals`], plus
    /// [`McpError::Shape`] naming every symbol the venue dropped.
    pub async fn quotes(&self, req: QuoteRequest) -> Result<Vec<Value>, McpError> {
        let requested = req.symbols().to_vec();
        let value = self.dispatch(&DataCall::EquityQuotes(req)).await?;
        decode_quotes(&value, &requested)
    }

    /// `get_equity_quotes` — the rows the venue answered, in the caller's
    /// order; a symbol it dropped is simply absent.
    ///
    /// # Errors
    ///
    /// [`McpError`], refusals classified as for [`Self::historicals`].
    pub async fn quote_rows(&self, req: QuoteRequest) -> Result<Vec<Value>, McpError> {
        let requested = req.symbols().to_vec();
        let value = self.dispatch(&DataCall::EquityQuotes(req)).await?;
        decode_quote_rows(&value, &requested).map(|(answered, _)| answered)
    }

    /// `get_equity_price_book`, the raw JSON-RPC envelope.
    ///
    /// # Errors
    ///
    /// [`McpError`], refusals classified as for [`Self::historicals`].
    pub async fn price_book(&self, req: SymbolsRequest) -> Result<Value, McpError> {
        let requested = req.symbols().to_vec();
        let value = self.dispatch(&DataCall::EquityPriceBook(req)).await?;
        tool_error(&value, &requested).map_or(Ok(value), Err)
    }

    /// Any READ, answered as the venue's own frame.
    ///
    /// The eight typed reads above decode into Taji's shapes because a measured live
    /// frame says what those shapes are. Everything else in [`DataCall`] comes back
    /// undecoded; the caller decodes it (the broker's option and crypto books, off
    /// each tool's `outputSchema`) or an agent reads the JSON.
    ///
    /// # Errors
    ///
    /// [`McpError`], refusals classified as for [`Self::historicals`].
    pub async fn read(&self, call: DataCall) -> Result<Value, McpError> {
        let value = self.dispatch(&call).await?;
        tool_error(&value, &[]).map_or(Ok(value), Err)
    }

    /// A WRITE on the agent's own half: watchlists, alerts, scans.
    ///
    /// Undecoded for the same reason [`Self::read`]'s wider half is, and for one
    /// more: nothing in Taji reads any of these answers.
    ///
    /// # Errors
    ///
    /// [`McpError`], refusals classified as for [`Self::historicals`].
    pub async fn agent(&self, call: AgentCall) -> Result<Value, McpError> {
        let value = self.dispatch_agent(&call).await?;
        tool_error(&value, &[]).map_or(Ok(value), Err)
    }

    /// [`Self::agent`] yielding to orders: admitted only when no order, cancel or
    /// order read-back is in flight, none ended under [`LANE_QUIET`] ago, no
    /// throttle paused the lane in the last [`LANE_PAUSE`], and `rh-agentic-lists`
    /// and `rh-agentic-account` both admit it now. The token, the handshake and a
    /// re-initialize come first and the lane is checked again with no await
    /// before the send, so an order that starts meanwhile turns the write away
    /// unsent. Never waits: [`Lane::Busy`], and the caller retries. A throttle
    /// holds `rh-agentic-lists` alone and pauses the lane [`LANE_PAUSE`].
    ///
    /// # Errors
    ///
    /// [`Lane`].
    pub async fn background(&self, call: AgentCall) -> Result<Value, Lane> {
        self.lane_open()?;
        let body = self.tools_call(agent_tool(&call), &call.arguments());
        self.access_token().await.map_err(Lane::Mcp)?;
        let session = self.session().await.map_err(Lane::Mcp)?;
        self.lane_open()?;
        queue::admit(
            Kind::Read,
            vec![Charge::one(&self.lists), Charge::one(&self.account)],
        )
        .map_err(|_| Lane::Busy)?;
        let mut answer = self.post(Some(&session), &body).await;
        if let Ok((400 | 404, _)) = answer {
            let fresh = self.reinitialize().await.map_err(Lane::Mcp)?;
            self.lane_open()?;
            answer = self.post(Some(&fresh), &body).await;
        }
        let answer = throttle(answer.and_then(answered));
        if matches!(answer, Err(McpError::RateLimited(_))) {
            let until = Instant::now() + LANE_PAUSE;
            self.lists.hold(until);
            self.lane().paused_until = Some(until);
        }
        let value = answer.map_err(Lane::Mcp)?;
        tool_error(&value, &[]).map_or(Ok(value), |e| Err(Lane::Mcp(e)))
    }

    /// A list write the Legend window's page makes, as no tool writes a future's row: admitted as [`Self::background`]
    /// admits one, but spending `rh-agentic-lists` alone, so the page's writes and the lane's share its 6 a minute.
    /// Never waits. Whether it was admitted.
    pub(crate) fn window_list_write(&self) -> bool {
        self.lane_open().is_ok() && queue::admit(Kind::Read, vec![Charge::one(&self.lists)]).is_ok()
    }

    /// Open or hold the connection to the MCP host: one JSON-RPC `ping`, which
    /// calls no tool, on the access token and session held. Holding neither it
    /// sends nothing, so a warm never spends a refresh grant. A failure is
    /// logged at debug.
    pub async fn warm(&self) {
        let now = taji_plugin::clock::now().as_second();
        if !(self.token.lock().await).is_some_and(|at| fresh_beyond_margin(at, now)) {
            return;
        }
        let Some(session) = self.session_id.lock().await.clone() else {
            return;
        };
        let ping = json!({
            "jsonrpc": "2.0",
            "id": self.next_id.fetch_add(1, atomic::Ordering::Relaxed),
            "method": "ping",
        });
        if let Err(e) = self.post(Some(&session), &ping).await {
            log::debug!("rh-mcp: warm: {e}");
        }
    }

    /// THE wire dispatch. Private, and the only place a `tools/call` body is built.
    ///
    /// The `assert!` is the release-mode belt to [`DataCall`]'s braces — see the
    /// [`crate::mcp`] module doc for why it is not a `debug_assert!`.
    async fn dispatch(&self, call: &DataCall) -> Result<Value, McpError> {
        self.dispatch_as(call, Kind::Read).await
    }

    async fn dispatch_as(&self, call: &DataCall, kind: Kind) -> Result<Value, McpError> {
        let tool = call.tool_name();
        assert!(
            ALLOWED_TOOLS.contains(&tool),
            "REFUSING to dispatch {tool:?} on the READ path: it may only ever call \
             {ALLOWED_TOOLS:?}. An order-shaped request leaves through `order` alone."
        );
        let (budget, wait) = match bucket_of(call) {
            Bucket::Data => (&self.data, false),
            Bucket::Account => (&self.account, true),
        };
        self.send(tool, kind, &[budget], wait, call.arguments(), Again::Read)
            .await
    }

    /// THE order dispatch. Private, with its own release-mode assert against its own
    /// list, so the read path cannot name an order tool and this one cannot name a
    /// read. Its single caller is [`Self::order`].
    async fn dispatch_order(&self, call: &OrderCall) -> Result<Value, McpError> {
        let tool = call.tool_name();
        assert!(
            ORDER_TOOLS.contains(&tool),
            "REFUSING to dispatch {tool:?} on the ORDER path: it may only ever call \
             {ORDER_TOOLS:?}."
        );
        // A review or preview moves nothing: a read, refused when short.
        let kind = if tool.starts_with("review_") || tool.starts_with("preview_") {
            Kind::Read
        } else {
            Kind::Write
        };
        // A call with no ref is idempotent (a cancel) or moves no book (a review).
        let again = match call.ref_id() {
            Some(_) => Again::Never,
            None => Again::Session,
        };
        self.send(tool, kind, &[&self.account], true, call.arguments(), again)
            .await
    }

    /// THE agent dispatch. Private, and with [`Self::background`] the only
    /// callers of [`agent_tool`], so neither of the other two can name a
    /// watchlist, alert or scan write and these can name nothing else.
    async fn dispatch_agent(&self, call: &AgentCall) -> Result<Value, McpError> {
        let tool = agent_tool(call);
        self.send(
            tool,
            Kind::Read,
            &[&self.account],
            true,
            call.arguments(),
            Again::Never,
        )
        .await
    }

    /// A call admitted on all of `budgets` at once, and sent. A read refused there under `wait` waits until it frees and asks once
    /// more, so a reconcile pass completes; a market-data call never waits (the
    /// poller's tick is its clock). A
    /// `RATE_LIMITED` answer or an HTTP 429 holds the data and account budgets
    /// [`RATE_LIMIT_HOLD`], pauses the lane [`LANE_PAUSE`], and is the error.
    async fn send(
        &self,
        tool: &str,
        kind: Kind,
        budgets: &[&Arc<Budget>],
        wait: bool,
        arguments: Value,
        again: Again,
    ) -> Result<Value, McpError> {
        let charges = || budgets.iter().map(|b| Charge::one(b)).collect();
        match queue::admit(kind, charges()) {
            Err(held) if wait && kind == Kind::Read => {
                tokio::time::sleep_until(held.until).await;
                queue::admit(kind, charges()).map_err(McpError::Budget)?;
            }
            admitted => {
                admitted.map_err(McpError::Budget)?;
            }
        }
        let answer = throttle(self.exchange(tool, &arguments, again).await);
        if matches!(answer, Err(McpError::RateLimited(_))) {
            let now = Instant::now();
            self.data.hold(now + RATE_LIMIT_HOLD);
            self.account.hold(now + RATE_LIMIT_HOLD);
            self.lane().paused_until = Some(now + LANE_PAUSE);
        }
        answer
    }

    async fn exchange(
        &self,
        tool: &str,
        arguments: &Value,
        again: Again,
    ) -> Result<Value, McpError> {
        let body = self.tools_call(tool, arguments);
        self.access_token().await?;
        let grants_seen = self.grants.load(atomic::Ordering::Acquire);
        let rehandshake = again != Again::Never;
        match self.post_with_session(&body, rehandshake).await {
            // An early-revoked access token on a read gets one refresh under the
            // token mutex and one resend; order and agent writes never retry 401.
            Err(McpError::Auth(_)) if again == Again::Read => {
                self.refresh_after_401(grants_seen).await?;
                self.post_with_session(&body, rehandshake).await
            }
            other => other,
        }
    }

    /// A `tools/call` body, built in this one place so no two paths frame a
    /// request differently.
    fn tools_call(&self, tool: &str, arguments: &Value) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": self.next_id.fetch_add(1, atomic::Ordering::Relaxed),
            "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        })
    }

    /// A server that has forgotten the session answers 400 or 404 rather than a
    /// JSON-RPC error. Under `rehandshake`, one re-handshake and one re-post; else
    /// the call is never re-posted, only its stale session dropped. Either way a
    /// final 400 or 404 is the error: a loop here would turn a dead credential
    /// into a silent spin.
    async fn post_with_session(&self, body: &Value, rehandshake: bool) -> Result<Value, McpError> {
        let session = self.session().await?;
        let mut answer = self.post(Some(&session), body).await?;
        if matches!(answer.0, 400 | 404) {
            if rehandshake {
                let fresh = self.reinitialize().await?;
                answer = self.post(Some(&fresh), body).await?;
            } else {
                *self.session_id.lock().await = None;
            }
        }
        answered(answer)
    }

    /// A fresh access token in the login: the one it holds while that is fresh
    /// beyond [`TOKEN_REFRESH_MARGIN`], else one bought with a refresh grant,
    /// under the `token` mutex, the login's one mint turn.
    pub(super) async fn access_token(&self) -> Result<(), McpError> {
        self.mint(None).await
    }

    /// Drop the access token held when `seen_grants` was read and mint a fresh
    /// one under the `token` mutex. A concurrent caller whose 401 arrived after
    /// another task already refreshed reuses that fresh token rather than
    /// spending the rotated single-use refresh token a second time.
    async fn refresh_after_401(&self, seen_grants: u64) -> Result<(), McpError> {
        self.mint(Some(seen_grants)).await
    }

    /// [`Minter::mint`] on its own task: the server spends the sent refresh
    /// token the moment it answers, so a caller cancelled mid-grant must not
    /// drop the rotated one before it is sealed.
    async fn mint(&self, seen_grants: Option<u64>) -> Result<(), McpError> {
        let minter = Minter {
            http: self.http.clone(),
            login: self.login.clone(),
            token_url: self.token_url(),
            token: Arc::clone(&self.token),
            grants: Arc::clone(&self.grants),
        };
        tokio::spawn(minter.mint(seen_grants))
            .await
            .map_err(|e| McpError::Transport(format!("token refresh task failed: {e}")))?
    }

    /// The MCP session id, opening one if this process has not yet.
    pub(super) async fn session(&self) -> Result<String, McpError> {
        let mut slot = self.session_id.lock().await;
        if let Some(id) = slot.as_ref() {
            return Ok(id.clone());
        }
        let id = self.handshake().await?;
        *slot = Some(id.clone());
        Ok(id)
    }

    /// Drop the remembered session and open a new one.
    async fn reinitialize(&self) -> Result<String, McpError> {
        let id = self.handshake().await?;
        *self.session_id.lock().await = Some(id.clone());
        Ok(id)
    }

    /// `initialize` -> read `Mcp-Session-Id` off the RESPONSE HEADER
    /// (empty when the server issues none) -> `notifications/initialized`.
    ///
    /// Issued here rather than through [`Self::post`] because that function discards
    /// headers and the session id arrives on one.
    async fn handshake(&self) -> Result<String, McpError> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": self.next_id.fetch_add(1, atomic::Ordering::Relaxed),
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": CLIENT_NAME, "version": env!("CARGO_PKG_VERSION")},
            },
        });
        let resp = (self.mcp_send(None, false, &body).await)
            .map_err(|e| unsent(e, "initialize could not be sent", McpError::Transport))?;
        let status = resp.status();
        let session_id = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let content_type = content_type_of(resp.headers());
        let text = resp
            .text()
            .await
            .map_err(|e| McpError::Transport(format!("initialize body could not be read: {e}")))?;
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(McpError::Auth("initialize refused: HTTP 401".to_string()));
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(login_refused());
        }
        if !status.is_success() {
            return Err(McpError::Transport(format!("initialize: HTTP {status}")));
        }
        // Parsed even though only the header is needed: a body that is not JSON-RPC
        // means the endpoint is answering something other than MCP, and continuing
        // would turn that into a confusing tools/call failure one round trip later.
        parse_rpc_body(&content_type, &text).map_err(McpError::Transport)?;
        // A server that issues no id is stateless (measured 2026-10-21): the empty
        // id is held as the session and never echoed.
        let session_id = session_id.unwrap_or_default();

        // No id, no response expected — and measured to return an EMPTY body, which
        // is not JSON-RPC. Its outcome is deliberately not checked: the handshake is
        // complete once the session id is in hand, and refusing here would refuse a
        // boot over a notification.
        let notify = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let _ = self.post(Some(&session_id), &notify).await;
        Ok(session_id)
    }

    /// One POST. Returns the HTTP status alongside the parsed JSON-RPC value.
    ///
    /// The status travels because [`Self::dispatch`] discriminates a forgotten
    /// session on it, and because a non-2xx body is never echoed into an error — the
    /// endpoint's error bodies are the one place a token could plausibly appear.
    async fn post(&self, session_id: Option<&str>, body: &Value) -> Result<(u16, Value), McpError> {
        let resp = (self.mcp_send(session_id, true, body).await)
            .map_err(|e| unsent(e, "request could not be sent", McpError::Transport))?;
        let status = resp.status();
        let content_type = content_type_of(resp.headers());
        let text = resp
            .text()
            .await
            .map_err(|e| McpError::Transport(format!("response body could not be read: {e}")))?;
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(McpError::Auth("HTTP 401 from the MCP endpoint".to_string()));
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(login_refused());
        }
        if !status.is_success() {
            // Status only, never the body: see this function's doc. A caller
            // may re-handshake on 400/404 rather than treating them as terminal,
            // so those two arms carry the status alone.
            if status.as_u16() == 400 || status.as_u16() == 404 {
                return Ok((status.as_u16(), Value::Null));
            }
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                return Err(McpError::RateLimited(
                    "HTTP 429 from the MCP endpoint".to_string(),
                ));
            }
            return Err(McpError::Transport(format!(
                "HTTP {status} from the MCP endpoint"
            )));
        }
        // `notifications/initialized` returns an EMPTY body — accept it. Every other
        // response is SSE.
        if text.trim().is_empty() {
            return Ok((status.as_u16(), Value::Null));
        }
        let value = parse_rpc_body(&content_type, &text).map_err(McpError::Transport)?;
        Ok((status.as_u16(), refusal_masked(value, body)))
    }

    /// One POST to the MCP endpoint, its bearer the login's access-token
    /// marker: the one place a request leaves for the MCP host. `versioned`
    /// names the protocol version, as every request but `initialize` does.
    async fn mcp_send(
        &self,
        session_id: Option<&str>,
        versioned: bool,
        body: &Value,
    ) -> Result<reqwest::Response, SendError> {
        let bearer = format!("Bearer {}", self.login.secret(ACCESS_TOKEN));
        let mut req = (self.http.post(self.mcp_url()))
            .header("Authorization", bearer)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        if versioned {
            req = req.header("MCP-Protocol-Version", PROTOCOL_VERSION);
        }
        if let Some(id) = session_id.filter(|id| !id.is_empty()) {
            req = req.header("Mcp-Session-Id", id);
        }
        self.login.send(req.json(body)).await
    }
}

/// What a call is posted once more after.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Again {
    /// A 401 (one refresh) or a forgotten session: a read.
    Read,
    /// A forgotten session alone: a cancel, a review or a preview.
    Session,
    /// Nothing: a place, which a second post could double, and an agent write.
    Never,
}

/// What a refresh grant needs, owned, so the grant and its seal outlive the
/// caller that asked for them.
struct Minter {
    http: reqwest::Client,
    login: Login,
    token_url: String,
    token: Arc<tokio::sync::Mutex<Option<i64>>>,
    grants: Arc<AtomicU64>,
}

impl Minter {
    /// Under the `token` mutex: the held token while fresh beyond
    /// [`TOKEN_REFRESH_MARGIN`] (after a 401 seen at `seen_grants`, only when
    /// another grant has replaced it since), else one refresh grant.
    async fn mint(self, seen_grants: Option<u64>) -> Result<(), McpError> {
        let mut expires = self.token.lock().await;
        let now = taji_plugin::clock::now().as_second();
        let replaced =
            seen_grants.is_none_or(|seen| self.grants.load(atomic::Ordering::Acquire) != seen);
        if replaced && expires.is_some_and(|at| fresh_beyond_margin(at, now)) {
            return Ok(());
        }
        *expires = None;
        let expires_in = self.refresh_grant().await?;
        self.grants.fetch_add(1, atomic::Ordering::AcqRel);
        // The cast cannot wrap: `expires_in` is a POSITIVE `i64` or the floor.
        *expires = Some(taji_plugin::clock::now().as_second() + expires_in as i64);
        Ok(())
    }

    /// One refresh-token grant, its values the login's markers. Public client,
    /// no secret (`token_endpoint_auth_method: "none"`). `resource` names
    /// [`MCP_URL`], as MCP authorization requires of every token request.
    ///
    /// The answer is sealed into the login before anything reads it, so the
    /// rotated refresh token is the login's, and the host's to keep, at once:
    /// the one sent is spent the moment the server answered (measured
    /// 2026-08-21). An answer with no `refresh_token` keeps the one held, and
    /// the next grant's 401 names the relink. No body reaches a log, an error,
    /// or a refusal detail; only the status line travels.
    ///
    /// # Errors
    ///
    /// [`McpError::Auth`]: HTTP 401 or HTTP 400 `invalid_grant` (the refresh
    /// token is invalid or spent; only a new browser authorization repairs it),
    /// or a 200 body that cannot be sealed or carries no `access_token`.
    /// [`McpError::RateLimited`]: HTTP 429.
    /// [`McpError::Transport`]: every other non-success status and any send
    /// failure after the request left (timeouts included).
    /// [`McpError::NotSent`]: a send that left nothing.
    async fn refresh_grant(&self) -> Result<u64, McpError> {
        let client_id = self.login.secret(CLIENT_ID).to_string();
        let refresh_token = self.login.secret(REFRESH_TOKEN).to_string();
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", client_id.as_str()),
            ("refresh_token", refresh_token.as_str()),
            ("resource", MCP_URL),
        ];
        let request = (self.http.post(&self.token_url))
            .header("Accept", "application/json")
            .form(&form);
        let resp = (self.login.send(request).await)
            .map_err(|e| unsent(e, "token refresh could not be sent", McpError::Transport))?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(McpError::Auth(
                "token refresh refused: HTTP 401 Unauthorized. The stored refresh token is spent \
                 -- the server rotates on every grant -- and only a new browser authorization can \
                 replace it. Link Robinhood again from Taji's window."
                    .to_string(),
            ));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(McpError::RateLimited(format!(
                "token refresh throttled: HTTP {status}"
            )));
        }
        if status == reqwest::StatusCode::BAD_REQUEST {
            // Inspect `error` without echoing any body bytes into errors or logs.
            let invalid_grant = resp
                .json::<Value>()
                .await
                .ok()
                .and_then(|body| {
                    body.get("error")
                        .and_then(Value::as_str)
                        .map(|e| e == "invalid_grant")
                })
                .unwrap_or(false);
            if invalid_grant {
                return Err(McpError::Auth(
                    "token refresh refused: HTTP 400 invalid_grant. The stored refresh token is \
                     invalid or spent -- only a new browser authorization can replace it. Link \
                     Robinhood again from Taji's window."
                        .to_string(),
                ));
            }
            return Err(McpError::Transport(format!(
                "token refresh failed: HTTP {status}"
            )));
        }
        if !status.is_success() {
            // Status line only. See this function's doc.
            return Err(McpError::Transport(format!(
                "token refresh failed: HTTP {status}"
            )));
        }
        let sealed = (self.login.seal(resp, SEALED).await)
            .map_err(|e| McpError::Auth(format!("token refresh body could not be read: {e}")))?;
        if !sealed.fields.iter().any(|(name, _)| name == ACCESS_TOKEN) {
            return Err(McpError::Auth(
                "token refresh returned no access_token".to_string(),
            ));
        }
        Ok(expires_in(&sealed.body))
    }
}

/// A 403: the vendor refuses this login. Not `Auth`, whose refresh would spend
/// the single-use refresh token on an answer a refresh may not cure.
pub(crate) fn login_refused() -> McpError {
    McpError::Vendor("Robinhood refuses this login (HTTP 403); re-link Robinhood".to_string())
}

/// A send that left nothing — refused before any byte, or a connection that
/// never opened — is [`McpError::NotSent`]; any other failure may have been
/// sent, and is `sent`'s.
fn unsent(e: SendError, what: &str, sent: fn(String) -> McpError) -> McpError {
    match &e {
        SendError::Refused(_) => McpError::NotSent(format!("{what}: {e}")),
        SendError::Wire(wire) if wire.is_connect() => McpError::NotSent(format!("{what}: {e}")),
        _ => sent(format!("{what}: {e}")),
    }
}

/// `answer` to `body`: a refusal with the account number sent in `body` [`masked`], as its text becomes an error
/// and a log line; a result as it came.
fn refusal_masked(answer: Value, body: &Value) -> Value {
    if tool_error(&answer, &[]).is_none() {
        return answer;
    }
    ["account_number", "rhs_account_number"]
        .into_iter()
        .filter_map(|key| body.pointer("/params/arguments")?.get(key)?.as_str())
        .fold(answer, |answer, number| {
            read::mask(answer, number, &masked(number))
        })
}

/// A POST's value, or a 400 or 404 as the transport error naming it.
fn answered((status, value): (u16, Value)) -> Result<Value, McpError> {
    match status {
        400 | 404 => Err(McpError::Transport(format!(
            "HTTP {status} from the MCP endpoint"
        ))),
        _ => Ok(value),
    }
}

/// `expires_in` off a grant's answer. Not constant -- two grants five minutes
/// apart differed by 4.1 hours -- so it is read rather than assumed, and a
/// missing or non-positive one is the assumed 5.0-day floor rather than forever.
fn expires_in(body: &Value) -> u64 {
    body.get("expires_in")
        .and_then(Value::as_i64)
        .filter(|s| *s > 0)
        .map_or(5 * 86_400, |s| s as u64)
}

/// `call`'s tool, with the release-mode assert against [`AGENT_TOOLS`].
fn agent_tool(call: &AgentCall) -> &'static str {
    let tool = call.tool_name();
    assert!(
        AGENT_TOOLS.contains(&tool),
        "REFUSING to dispatch {tool:?} on the AGENT path: it may only ever call \
         {AGENT_TOOLS:?}."
    );
    tool
}

/// A `RATE_LIMITED` tool answer as the error an HTTP 429 already is.
fn throttle(answer: Result<Value, McpError>) -> Result<Value, McpError> {
    answer.and_then(|value| match tool_error(&value, &[]) {
        Some(e @ McpError::RateLimited(_)) => Err(e),
        _ => Ok(value),
    })
}

/// Is an access token expiring at `expires_at_unix` still usable at `now_unix`?
fn fresh_beyond_margin(expires_at_unix: i64, now_unix: i64) -> bool {
    expires_at_unix - now_unix > TOKEN_REFRESH_MARGIN.as_secs() as i64
}

pub(crate) fn content_type_of(headers: &reqwest::header::HeaderMap) -> String {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

/// Unwrap the transport, then read the JSON-RPC beneath it.
///
/// Pure `(content_type, body) -> Value`: it cannot reach the wire, so exporting it costs
/// no containment.
///
/// **Liberal in what the transport wraps, strict in the JSON-RPC beneath.** Every
/// measured response — including single-shot `initialize` — arrives as
/// `text/event-stream`, so the `data:` lines are collected and the first one that is
/// a JSON-RPC envelope wins. A client that only handled `application/json` would get
/// nothing at all from this endpoint; one that only handled SSE would break the day
/// the vendor stops framing, which is why the plain-JSON path stays.
pub fn parse_rpc_body(content_type: &str, body: &str) -> Result<Value, String> {
    if content_type.contains("text/event-stream") {
        for line in body.lines() {
            let Some(rest) = line.strip_prefix("data:") else {
                continue;
            };
            let trimmed = rest.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(trimmed)
                && (v.get("result").is_some() || v.get("error").is_some())
            {
                return Ok(v);
            }
        }
        return Err("the SSE body carried no JSON-RPC result or error".to_string());
    }
    serde_json::from_str(body).map_err(|e| format!("body was not JSON: {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::mcp::calls::{
        EquityHours, EquityKind, EquityOrder, EquitySide, EquitySize, EquityTif,
    };

    /// The approvals read gates every place, so a spent market budget must not
    /// refuse it: it spends the account budget, which waits once.
    #[test]
    fn the_trade_approval_reads_spend_the_account_budget() {
        let account = AccountRef::new("RH1EXAMPLE01").expect("a fake number");
        assert_eq!(
            bucket_of(&DataCall::TradeApprovalSetting(account.clone())),
            Bucket::Account
        );
        assert_eq!(
            bucket_of(&DataCall::TradeApprovals {
                account,
                approval_ids: None,
                asset_class: None,
                cursor: None,
            }),
            Bucket::Account
        );
    }

    /// Every read that names an account (or the user's own bank or card) spends the
    /// Account budget, not the Data one the poller's bars and quotes share.
    #[test]
    fn every_account_scoped_read_spends_the_account_budget() {
        use crate::mcp::calls::{
            EquityTaxLots, PnlTradeHistory, RealizedPnl, RhsAccount, Transactions, crypto,
        };
        let acct = || AccountRef::new("RH1EXAMPLE01").expect("a fake number");
        let rhs = || RhsAccount::new("999000006").expect("a fake number");
        let txns = || Transactions::new(None, None, None, None, None, None, None).expect("a page");
        let reads = vec![
            DataCall::Accounts,
            DataCall::Portfolio(acct()),
            DataCall::EquityPositions {
                account: acct(),
                nonzero: None,
                cursor: None,
            },
            DataCall::EquityOrders {
                account: acct(),
                order_id: None,
                states: None,
                state_group: None,
                symbol: None,
                side: None,
                limit: None,
                created_at_gte: None,
                updated_at_gte: None,
                placed_agent: None,
                agent_initiated: None,
                cursor: None,
            },
            DataCall::AdvancedOrders(crate::mcp::calls::AdvancedOrders::new(acct())),
            DataCall::OptionPositions(Box::new(crate::mcp::calls::OptionPositions::new(acct()))),
            DataCall::OptionOrders(Box::new(crate::mcp::calls::OptionOrders::new(acct()))),
            DataCall::CryptoPositions(crypto::CryptoPositions::new(rhs())),
            DataCall::CryptoOrders(Box::new(crypto::CryptoOrders::new(rhs()))),
            DataCall::CryptoOnboardingInfo,
            DataCall::EquityTaxLots(EquityTaxLots::new(acct(), "AAPL")),
            DataCall::PnlTradeHistory(PnlTradeHistory::new(acct())),
            DataCall::RealizedPnl(Box::new(RealizedPnl::new(acct()))),
            DataCall::LimitedMarginUpgradeInfo(acct()),
            DataCall::OptionLevelUpgradeInfo(acct()),
            DataCall::TradeApprovalSetting(acct()),
            DataCall::TradeApprovals {
                account: acct(),
                approval_ids: None,
                asset_class: None,
                cursor: None,
            },
            DataCall::BankAccounts,
            DataCall::BankingTransactions {
                account_id: None,
                filter: txns(),
            },
            DataCall::CreditCardAccount,
            DataCall::CreditTransactions(txns()),
        ];
        for read in reads {
            assert_eq!(bucket_of(&read), Bucket::Account, "{}", read.tool_name());
        }
    }

    /// SSE unwrapping, on the framing every measured response uses.
    #[test]
    fn an_sse_body_yields_the_json_rpc_beneath_it() {
        let body =
            "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n\n";
        let v = parse_rpc_body("text/event-stream", body).expect("SSE unwraps");
        assert_eq!(v["result"]["ok"], true);

        // A plain-JSON body still parses: the endpoint frames everything today, and a
        // client that could ONLY read SSE would break the day it stops.
        let v = parse_rpc_body("application/json", "{\"result\":{\"ok\":1}}").expect("plain JSON");
        assert_eq!(v["result"]["ok"], 1);

        // An SSE body with no JSON-RPC envelope is a transport failure, not an empty
        // answer.
        assert!(parse_rpc_body("text/event-stream", "data: {\"hello\":1}\n").is_err());
    }

    /// The grant-response shapes, on SYNTHETIC bodies.
    ///
    /// They cannot be captured: `TOKEN_URL` is a const HTTPS endpoint and every real
    /// grant irreversibly spends the one live refresh token, so the captured-frame
    /// rule is discharged differently here — and would be the WRONG rule anyway,
    /// since that frame IS credential material (access token, refresh token,
    /// `backup_code`, `mfa_code`, `user_uuid`), and a frame carrying credentials is
    /// the wrong frame to freeze rather than a frame to redact. The shapes below
    /// match what was measured on 2026-08-21 — `expires_in` 502,819 s,
    /// `scope: "internal"`, and the three extra keys — with every value replaced by a
    /// placeholder. The tokens are sealed into the login, so what is read here is
    /// whether a grant stood and when its access token dies.
    #[tokio::test]
    async fn parse_grant_body_shapes() {
        let granted = |body: &'static str| async move {
            let server = wiremock::MockServer::start().await;
            wiremock::Mock::given(wiremock::matchers::any())
                .respond_with(wiremock::ResponseTemplate::new(200).set_body_string(body))
                .mount(&server)
                .await;
            let session = session_at(&server);
            let before = taji_plugin::clock::now().as_second();
            let got = session.access_token().await;
            let expires = *session.token.lock().await;
            (got, expires.map(|at| at - before))
        };
        let full = r#"{"access_token":"synthetic-access","refresh_token":"synthetic-rotated",
            "expires_in":502819,"token_type":"Bearer","scope":"internal","backup_code":"",
            "mfa_code":"","user_uuid":""}"#;
        let (got, lasts) = granted(full).await;
        assert!(got.is_ok(), "the measured shape grants: {got:?}");
        assert!(
            lasts.is_some_and(|s| (502_819..502_821).contains(&s)),
            "{lasts:?}"
        );

        // The deferred arm: no rotation offered. We keep the access token and let the
        // NEXT rotation be the loud failure, rather than refusing a working
        // credential now.
        let no_rotation = r#"{"access_token":"synthetic-access","expires_in":502819}"#;
        assert!(
            granted(no_rotation).await.0.is_ok(),
            "a body without a refresh_token is Ok"
        );

        // No access token is nothing to use: refuse.
        let no_access = r#"{"refresh_token":"synthetic-rotated","expires_in":502819}"#;
        assert!(matches!(granted(no_access).await.0, Err(McpError::Auth(_))));

        // `expires_in` is not constant across grants, and an absent or non-positive
        // one floors at the assumed 5.0-day minimum rather than at forever.
        for body in [
            r#"{"access_token":"synthetic-access"}"#,
            r#"{"access_token":"synthetic-access","expires_in":0}"#,
            r#"{"access_token":"synthetic-access","expires_in":-1}"#,
        ] {
            let lasts = granted(body).await.1;
            assert!(
                lasts.is_some_and(|s| (5 * 86_400..5 * 86_400 + 2).contains(&s)),
                "{lasts:?}"
            );
        }

        assert!(matches!(
            granted("<html>gateway error</html>").await.0,
            Err(McpError::Auth(_))
        ));
    }

    /// A derived `Debug` would put whatever the session holds into any log line
    /// that formatted it.
    #[test]
    fn mcp_session_debug_prints_no_credential() {
        let (_, login) = taji_plugin::vendor::brokerage::egress::harness::fixed(
            "robinhood-agentic",
            &[CLIENT_ID, REFRESH_TOKEN],
            &[
                (CLIENT_ID, "synthetic-client"),
                (REFRESH_TOKEN, "synthetic-refresh"),
                (ACCESS_TOKEN, "synthetic-access-value"),
            ],
        );
        let mut session = McpSession::new(login).seeded(1_700_000_000);
        session.session_id = tokio::sync::Mutex::new(Some("synthetic-session-id".to_string()));
        let debug = format!("{session:?}");
        for secret in [
            "synthetic-access-value",
            "synthetic-session-id",
            "synthetic-refresh",
            "synthetic-client",
            "171",
        ] {
            assert!(!debug.contains(secret), "got: {debug}");
        }
        assert!(debug.contains("McpSession"), "got: {debug}");
    }

    /// The boundary is STRICT: a token expiring exactly one margin from now is
    /// already stale, which is the safe side of the comparison.
    #[test]
    fn fresh_beyond_margin_threshold() {
        let now = 1_700_000_000;
        let margin = TOKEN_REFRESH_MARGIN.as_secs() as i64;
        assert!(fresh_beyond_margin(now + 2 * 3600, now), "2h out is fresh");
        assert!(!fresh_beyond_margin(now + 1800, now), "30min out is stale");
        assert!(
            !fresh_beyond_margin(now + margin, now),
            "exactly one margin out is stale, not fresh"
        );
        assert!(fresh_beyond_margin(now + margin + 1, now));
        assert!(
            !fresh_beyond_margin(now - 1, now),
            "already expired is stale"
        );
    }

    /// A session that has made no wire call has spent nothing: the number counts
    /// real grants and never starts somewhere else.
    #[test]
    fn a_session_that_has_not_reached_the_wire_has_spent_no_grant() {
        let session = McpSession::new(login());
        assert_eq!(session.grants_spent(), 0);
    }

    /// `login`'s one listed session is every holder's, and [`spend`] reads it
    /// while one lives.
    #[test]
    fn one_login_is_one_session() {
        let login = login();
        let one = McpSession::of(login.clone());
        let two = McpSession::of(login.clone());
        assert!(Arc::ptr_eq(&one, &two), "one session per login");
        assert!(spend(login.id()).is_some());
        drop((one, two));
        assert!(spend(login.id()).is_none(), "gone with its last holder");
    }

    /// A refusal or a connection that never opened left nothing; every other
    /// send error may have been sent, and is never read as unsent.
    #[test]
    fn a_send_error_other_than_a_refusal_or_connect_is_never_unsent() {
        let closed = || SendError::Socket(tokio_tungstenite::tungstenite::Error::ConnectionClosed);
        assert!(matches!(
            unsent(closed(), "x", McpError::Transport),
            McpError::Transport(_)
        ));
        assert!(matches!(
            unsent(closed(), "x", McpError::Auth),
            McpError::Auth(_)
        ));
        let refused = SendError::Refused("robinhood-agentic: not granted".into());
        assert!(matches!(
            unsent(refused, "x", McpError::Auth),
            McpError::NotSent(_)
        ));
    }

    /// The refresh token a grant answered with is the one the next grant
    /// sends; an answer with none keeps the one held.
    #[tokio::test]
    async fn a_grant_with_no_refresh_token_keeps_the_held_one() {
        let next_sent = |body: &'static str| async move {
            let server = wiremock::MockServer::start().await;
            wiremock::Mock::given(wiremock::matchers::any())
                .respond_with(wiremock::ResponseTemplate::new(200).set_body_string(body))
                .mount(&server)
                .await;
            let session = session_at(&server);
            session.access_token().await.expect("the first grant");
            *session.token.lock().await = None;
            session.access_token().await.expect("the second grant");
            let sent = server.received_requests().await.expect("recorded");
            let form = String::from_utf8(sent.last().expect("the second grant").body.clone())
                .expect("a form");
            // The query parser reads the form encoding the grant's body uses.
            reqwest::Url::parse(&format!("http://form.invalid/?{form}"))
                .expect("a form")
                .query_pairs()
                .find(|(name, _)| name == "refresh_token")
                .map(|(_, value)| value.into_owned())
        };
        let rotated = r#"{"access_token":"synthetic-access","refresh_token":"synthetic-rotated"}"#;
        assert_eq!(
            next_sent(rotated).await.as_deref(),
            Some("synthetic-rotated")
        );
        let kept = r#"{"access_token":"synthetic-access"}"#;
        assert_eq!(next_sent(kept).await.as_deref(), Some("refresh-1"));
    }

    /// A connection that never opened left nothing; any other wire failure
    /// may have been sent.
    #[tokio::test]
    async fn a_wire_error_is_unsent_only_when_it_never_connected() {
        // Port 1, which nothing binds: a freed port could be taken again.
        let never_opened = reqwest::Client::new()
            .get("http://127.0.0.1:1/")
            .send()
            .await
            .expect_err("nothing listens");
        assert!(never_opened.is_connect(), "{never_opened}");
        assert!(matches!(
            unsent(SendError::Wire(never_opened), "x", McpError::Transport),
            McpError::NotSent(_)
        ));
        let unbuilt = reqwest::Client::new()
            .get("http://[::1")
            .build()
            .expect_err("no url");
        assert!(matches!(
            unsent(SendError::Wire(unbuilt), "x", McpError::Transport),
            McpError::Transport(_)
        ));
    }

    /// A session whose endpoint is a host its login was not granted sends
    /// nothing there, the grant and the MCP POST alike: both refuse unsent.
    #[tokio::test]
    async fn a_send_to_an_ungranted_host_reaches_nothing() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let elsewhere = server.uri().replace("127.0.0.1", "localhost");
        let mut granting = McpSession::new(login());
        granting.test_base = Some(elsewhere.clone());
        let got = granting.access_token().await;
        assert!(matches!(got, Err(McpError::NotSent(_))), "{got:?}");
        let got = session_primed(elsewhere, std::time::Duration::from_secs(5))
            .accounts()
            .await;
        assert!(matches!(got, Err(McpError::NotSent(_))), "{got:?}");
        assert!(
            server
                .received_requests()
                .await
                .expect("recorded")
                .is_empty(),
            "nothing reached the ungranted host"
        );
    }

    // ── The login and the order path, on a mock endpoint ─────────────────────
    //
    // No credential, no network, no venue: `test_base` points the session at an
    // in-process server, and `#[cfg(test)]` keeps the field out of every shipped
    // binary.

    /// Past this a wait is a hang, not a slow machine.
    const HANG: std::time::Duration = std::time::Duration::from_secs(60);

    /// The measured grant shape, with every value a placeholder.
    fn grant(refresh: &str) -> serde_json::Value {
        json!({
            "access_token": format!("access-after-{refresh}"),
            "refresh_token": refresh,
            "expires_in": 502_819,
        })
    }

    pub(crate) async fn mount_grant(server: &wiremock::MockServer, rotated: &str) {
        use wiremock::matchers::{method, path};
        wiremock::Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(grant(rotated)))
            .mount(server)
            .await;
    }

    pub(crate) async fn mount_handshake(server: &wiremock::MockServer) {
        use wiremock::matchers::{body_partial_json, method, path};
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(json!({"method": "initialize"})))
            .respond_with(
                // Plain JSON rather than SSE: the transport unwrapping is pinned by
                // `an_sse_body_yields_the_json_rpc_beneath_it`, and what THIS mock
                // exists for is the session id on the header.
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(json!({"jsonrpc": "2.0", "id": 1, "result": {}}))
                    .insert_header("mcp-session-id", "session-1"),
            )
            .mount(server)
            .await;
    }

    /// A login on the synthetic pair, granted the loopback alone, holding
    /// `access-1` as its access token.
    pub(crate) fn login() -> Login {
        taji_plugin::vendor::brokerage::egress::harness::fixed(
            "robinhood-agentic",
            &[CLIENT_ID, REFRESH_TOKEN],
            &[
                (CLIENT_ID, "client-1"),
                (REFRESH_TOKEN, "refresh-1"),
                (ACCESS_TOKEN, "access-1"),
            ],
        )
        .1
    }

    pub(crate) fn session_at(server: &wiremock::MockServer) -> McpSession {
        let mut session = McpSession::new(login());
        session.test_base = Some(server.uri());
        session
    }

    /// A session already holding its token and MCP session, so its first request
    /// is the tool call itself, bounded by `timeout`.
    pub(crate) fn session_primed(base: String, timeout: std::time::Duration) -> McpSession {
        let mut session =
            McpSession::new(login()).seeded(taji_plugin::clock::now().as_second() + 86_400);
        session.test_base = Some(base);
        session.http = bounded_http(timeout);
        session.session_id = tokio::sync::Mutex::new(Some("session-1".to_string()));
        session
    }

    /// A warm is one `ping` on what the session holds: no grant, no handshake,
    /// no tool; holding no token it sends nothing.
    #[tokio::test]
    async fn warm_sends_only_a_ping() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(json!({"jsonrpc": "2.0", "id": 1, "result": {}})),
            )
            .mount(&server)
            .await;
        let sent = || async {
            server
                .received_requests()
                .await
                .expect("recorded")
                .iter()
                .map(|r| {
                    let body: Value = serde_json::from_slice(&r.body).unwrap_or_default();
                    format!("{} {} {}", r.method, r.url.path(), body["method"])
                })
                .collect::<Vec<_>>()
        };
        session_at(&server).warm().await;
        assert!(sent().await.is_empty(), "no token held: nothing sent");
        session_primed(server.uri(), std::time::Duration::from_secs(5))
            .warm()
            .await;
        assert_eq!(sent().await, [r#"POST /mcp/trading "ping""#]);
    }

    /// A server that takes the request and never answers costs the client's
    /// request timeout, and the call is an `McpError`. Real clock: a paused one
    /// auto-advances past the connect before the socket's IO lands.
    #[tokio::test]
    async fn a_call_the_server_never_answers_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        let bound = std::time::Duration::from_millis(300);
        let session = session_primed(format!("http://{addr}"), bound);
        let started = std::time::Instant::now();
        let err = session.accounts().await.unwrap_err();
        assert!(matches!(err, McpError::Transport(_)), "{err:?}");
        assert!(started.elapsed() >= bound, "{:?}", started.elapsed());
    }

    /// A plain one-share limit buy on a fake account, carrying `ref_id`.
    fn a_place(ref_id: Uuid) -> OrderCall {
        OrderCall::PlaceEquity(
            EquityOrder::new(
                AccountRef::new("RH1EXAMPLE01").expect("a fake number"),
                ref_id,
                "AAPL",
                EquitySide::Buy,
                EquitySize::Shares(rust_decimal::Decimal::from(1)),
                EquityKind::Limit(rust_decimal::Decimal::from(10)),
                EquityTif::Gfd,
                EquityHours::Regular,
            )
            .expect("a plain limit"),
        )
    }

    fn a_cancel() -> OrderCall {
        OrderCall::CancelEquity {
            account: AccountRef::new("RH1EXAMPLE01").expect("a fake number"),
            order_id: "ord-1".to_string(),
        }
    }

    /// A refusal that repeats the account number it was sent names its last four alone, whichever envelope
    /// carries it: its text reaches the log, and a problem report the log.
    #[tokio::test]
    async fn a_refusal_never_repeats_the_account_number_sent() {
        use crate::mcp::calls::{CancelCryptoOrder, RhsAccount};

        let equity = AccountRef::new("RH1EXAMPLE01").expect("a fake number");
        let crypto = RhsAccount::new("999000006").expect("a fake number");
        for (number, last) in [("RH1EXAMPLE01", "****LE01"), ("999000006", "****0006")] {
            let text = format!("API error 500: account {number} is busy");
            for answer in [
                json!({"jsonrpc": "2.0", "id": 2, "result": {"isError": true, "content": [
                    {"type": "text", "text": text}]}}),
                json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -32603, "message": text}}),
            ] {
                let server = wiremock::MockServer::start().await;
                mount_calls(
                    &server,
                    wiremock::ResponseTemplate::new(200).set_body_json(answer),
                )
                .await;
                let session = session_primed(server.uri(), std::time::Duration::from_secs(5));
                let mut said = Vec::new();
                if number == "999000006" {
                    let cancel = CancelCryptoOrder::new(crypto.clone(), "ord-1");
                    let answer = session.order(OrderCall::CancelCrypto(cancel)).await;
                    said.push(answer.expect_err("refused").to_string());
                } else {
                    let placed = session.order(a_place(Uuid::from_u128(7))).await;
                    said.push(placed.expect_err("refused").to_string());
                    let read = session.portfolio(&equity).await;
                    said.push(read.expect_err("refused").to_string());
                }
                for said in said {
                    assert!(!said.contains(number) && said.contains(last), "{said}");
                }
            }
        }
    }

    /// The vendor's own throttle refusal, as `tool_error` classifies one.
    fn throttled() -> Value {
        json!({"jsonrpc": "2.0", "id": 2, "result": {"isError": true, "content": [
            {"type": "text", "text": "RATE_LIMITED: too many requests"}]}})
    }

    /// Every `tools/call` answers `answer`.
    async fn mount_calls(server: &wiremock::MockServer, answer: wiremock::ResponseTemplate) {
        use wiremock::matchers::{body_partial_json, method, path};
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(json!({"method": "tools/call"})))
            .respond_with(answer)
            .mount(server)
            .await;
    }

    /// The `tools/call` bodies the mock saw.
    async fn calls_seen(server: &wiremock::MockServer) -> Vec<Value> {
        server
            .received_requests()
            .await
            .expect("the mock records")
            .iter()
            .filter(|r| r.url.path() == "/mcp/trading")
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .collect()
    }

    fn earnings() -> DataCall {
        DataCall::EarningsResults(super::super::calls::One::earnings_results("AAPL"))
    }

    /// The vendor's `initialize` answers no `Mcp-Session-Id` (measured 2026-10-21,
    /// when every Agentic link died on it): the session proceeds without one and
    /// echoes none.
    #[tokio::test]
    async fn a_server_that_issues_no_session_id_is_a_session_without_one() {
        use wiremock::matchers::{method, path};
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"structuredContent": {"data": {"accounts": [{
                    "account_number": "SYNT0000001",
                    "type": "limited_margin",
                    "agentic_allowed": true,
                }]}}},
            })))
            .mount(&server)
            .await;
        let listed = session_at(&server)
            .accounts()
            .await
            .expect("a stateless server lists");
        assert_eq!(listed.len(), 1);
        let seen: Vec<_> = server
            .received_requests()
            .await
            .expect("recorded")
            .into_iter()
            .filter(|r| r.url.path() == "/mcp/trading")
            .collect();
        assert_eq!(seen.len(), 3, "initialize, initialized, tools/call");
        assert!(
            seen.iter()
                .all(|r| !r.headers.contains_key("mcp-session-id"))
        );
    }

    /// A 403 on `initialize` is the vendor refusing this login: a `Vendor`
    /// refusal naming the re-link, never `Transport` (a dropped feed) nor `Auth`
    /// (which would spend the single-use refresh token).
    #[tokio::test]
    async fn a_403_on_initialize_is_a_vendor_refusal_naming_the_relink() {
        use wiremock::matchers::{method, path};
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .respond_with(wiremock::ResponseTemplate::new(403))
            .mount(&server)
            .await;
        let err = session_at(&server)
            .accounts()
            .await
            .expect_err("the login is refused");
        assert!(
            matches!(&err, McpError::Vendor(why) if why.contains("re-link Robinhood")),
            "{err:?}"
        );
    }

    /// A 401 on a read drops the held access token, runs one refresh grant
    /// under the token mutex and retries once (shared across concurrent 401s);
    /// a 401 on an order never refreshes or retries.
    #[tokio::test]
    async fn a_401_on_a_read_refreshes_once_and_retries_never_an_order() {
        use wiremock::matchers::{body_partial_json, header, method, path};
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(json!({"method": "tools/call"})))
            .and(header("authorization", "Bearer access-1"))
            .respond_with(wiremock::ResponseTemplate::new(401))
            .mount(&server)
            .await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(json!({"method": "tools/call"})))
            .and(header("authorization", "Bearer access-after-refresh-2"))
            .respond_with(empty())
            .mount(&server)
            .await;

        let session = Arc::new(session_primed(
            server.uri(),
            std::time::Duration::from_secs(5),
        ));
        let acct = book();
        let (a, b) = tokio::join!(
            session.orders(&acct, None, None, None),
            session.orders(&acct, None, None, None),
        );
        a.expect("first read succeeds after refresh");
        b.expect("concurrent read reuses the refreshed token");
        assert_eq!(
            session.grants_spent(),
            1,
            "one refresh grant under contention"
        );

        // An order call getting 401 never refreshes and never retries.
        let order_server = wiremock::MockServer::start().await;
        mount_grant(&order_server, "refresh-2").await;
        mount_calls(&order_server, wiremock::ResponseTemplate::new(401)).await;
        let order_session = session_primed(order_server.uri(), std::time::Duration::from_secs(5));
        let err = order_session
            .order(a_place(Uuid::nil()))
            .await
            .expect_err("order 401 stays Auth");
        assert!(matches!(err, McpError::Auth(_)), "{err:?}");
        assert_eq!(order_session.grants_spent(), 0);
        assert_eq!(calls_seen(&order_server).await.len(), 1);

        // A read whose retry also 401s stops after one refresh and returns Auth.
        let dead = wiremock::MockServer::start().await;
        mount_grant(&dead, "refresh-2").await;
        mount_calls(&dead, wiremock::ResponseTemplate::new(401)).await;
        let dead_session = session_primed(dead.uri(), std::time::Duration::from_secs(5));
        let err = dead_session
            .orders(&book(), None, None, None)
            .await
            .expect_err("second 401 is Auth");
        assert!(matches!(err, McpError::Auth(_)), "{err:?}");
        assert_eq!(dead_session.grants_spent(), 1);
        assert_eq!(calls_seen(&dead).await.len(), 2);
    }

    /// Only 401 and 400 `invalid_grant` on the token endpoint are `Auth`; 429
    /// is `RateLimited`, and every other non-success status (503, non-invalid_grant
    /// 400, 403) and post-send timeout is `Transport`.
    #[tokio::test]
    async fn a_503_on_refresh_grant_is_transport_not_auth() {
        let answer = |status: u16, body: &'static str| async move {
            let server = wiremock::MockServer::start().await;
            wiremock::Mock::given(wiremock::matchers::any())
                .respond_with(wiremock::ResponseTemplate::new(status).set_body_string(body))
                .mount(&server)
                .await;
            let session = session_at(&server);
            let err = session.access_token().await.expect_err("grant fails");
            assert_eq!(session.grants_spent(), 0);
            err
        };
        for (status, body) in [
            (503, ""),
            (500, "gateway"),
            (403, ""),
            (400, ""),
            (400, r#"{"error":"temporarily_unavailable"}"#),
        ] {
            let err = answer(status, body).await;
            assert!(
                matches!(err, McpError::Transport(_)),
                "{status} ({body}): {err:?}"
            );
        }
        let err = answer(429, "").await;
        assert!(matches!(err, McpError::RateLimited(_)), "429: {err:?}");

        for (status, body) in [(401, ""), (400, r#"{"error":"invalid_grant"}"#)] {
            let err = answer(status, body).await;
            assert!(
                matches!(err, McpError::Auth(_)),
                "{status} ({body}): {err:?}"
            );
        }

        // A post-send read timeout on the token endpoint is Transport, not Auth.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        let mut session = McpSession::new(login());
        session.test_base = Some(format!("http://{addr}"));
        session.http = bounded_http(std::time::Duration::from_millis(150));
        let err = session.access_token().await.expect_err("grant times out");
        assert!(matches!(err, McpError::Transport(_)), "timeout: {err:?}");
        assert_eq!(session.grants_spent(), 0);
    }

    /// A place whose send died in transport is never re-sent: one attempt,
    /// then `Ambiguous` naming its `ref_id`, and the caller reconciles.
    #[tokio::test]
    async fn a_transport_failed_place_is_sent_once() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(
            &server,
            wiremock::ResponseTemplate::new(503).set_body_string("gateway"),
        )
        .await;
        let ref_id = Uuid::from_u128(0x0199_0000_7000_8000_0000_0000_0000_0007);
        let err = session_at(&server)
            .order(a_place(ref_id))
            .await
            .expect_err("the venue never answered");
        assert!(matches!(err, McpError::Ambiguous(_)), "{err:?}");
        assert!(err.to_string().contains(&ref_id.to_string()), "{err}");
        let placed = calls_seen(&server).await;
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0]["params"]["name"], "place_equity_order");
        assert_eq!(
            placed[0]["params"]["arguments"]["ref_id"],
            ref_id.to_string()
        );
    }

    /// A place answered 403 is `Ambiguous`, never a rejection: a refused login
    /// is not proof the venue took nothing.
    #[tokio::test]
    async fn a_place_answered_403_is_ambiguous() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(&server, wiremock::ResponseTemplate::new(403)).await;
        let ref_id = Uuid::from_u128(0x0199_0000_7000_8000_0000_0000_0000_0008);
        let err = session_at(&server)
            .order(a_place(ref_id))
            .await
            .expect_err("the login is refused");
        assert!(matches!(err, McpError::Ambiguous(_)), "{err:?}");
        assert!(err.to_string().contains(&ref_id.to_string()), "{err}");
        assert_eq!(calls_seen(&server).await.len(), 1);
    }

    /// A throttled place may or may not be held: `Ambiguous`, sent once.
    #[tokio::test]
    async fn a_throttled_place_is_ambiguous_and_sent_once() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/mcp/trading"))
            .and(wiremock::matchers::body_partial_json(
                json!({"method": "tools/call"}),
            ))
            .and(wiremock::matchers::header("mcp-session-id", "session-1"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(throttled()))
            .mount(&server)
            .await;
        let err = session_at(&server)
            .order(a_place(Uuid::nil()))
            .await
            .expect_err("throttled");
        assert!(matches!(err, McpError::Ambiguous(_)), "{err:?}");
        assert_eq!(calls_seen(&server).await.len(), 1);
    }

    /// A throttled cancel carries no `ref_id`: it is the throttle, which the
    /// broker answers as a 5 s wait.
    #[tokio::test]
    async fn a_throttled_cancel_is_rate_limited_and_sent_once() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(
            &server,
            wiremock::ResponseTemplate::new(200).set_body_json(throttled()),
        )
        .await;
        let err = session_at(&server)
            .order_raw(a_cancel())
            .await
            .expect_err("throttled");
        assert!(matches!(err, McpError::RateLimited(_)), "{err:?}");
        assert!(matches!(
            err.rate_limited(),
            Some(
                taji_plugin::vendor::brokerage::BrokerageError::RateLimited {
                    retry_after_ms: 5_000
                }
            )
        ));
        assert_eq!(calls_seen(&server).await.len(), 1);
    }

    /// An answer every read here decodes: no bars, no orders.
    fn empty() -> wiremock::ResponseTemplate {
        wiremock::ResponseTemplate::new(200).set_body_json(json!({
            "jsonrpc": "2.0", "id": 2,
            "result": {"structuredContent": {"data": {"results": [], "orders": []}}},
        }))
    }

    fn bars() -> HistoricalsRequest {
        let end = jiff::Timestamp::from_second(1_767_369_600).expect("a stamp");
        let start = end
            .checked_sub(jiff::SignedDuration::from_hours(24))
            .expect("a stamp");
        HistoricalsRequest::new(
            &["SPY".to_string()],
            start,
            end,
            super::super::calls::Interval::Day,
        )
        .expect("a request")
    }

    fn book() -> AccountRef {
        AccountRef::new("RH1EXAMPLE01").expect("a fake number")
    }

    /// Sixteen market-data calls a window: the seventeenth is refused at once
    /// and never sent, and the account's own budget still admits. The window is
    /// a minute here, so a slow machine's sixteen calls cannot outlast it.
    #[tokio::test]
    async fn a_seventeenth_data_call_in_a_second_is_refused_and_orders_still_admit() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(&server, empty()).await;
        let session = session_at(&server);
        session
            .data
            .set_quota(DATA_CALLS_PER_SECOND, std::time::Duration::from_secs(60));
        for _ in 0..16 {
            session.historicals(bars()).await.expect("the mock answers");
        }
        let err = session
            .historicals(bars())
            .await
            .expect_err("the seventeenth");
        let McpError::Budget(held) = err else {
            panic!("{err:?}");
        };
        assert_eq!(held.budget, "rh-agentic-data");
        session
            .orders(&book(), None, None, None)
            .await
            .expect("the account budget is its own");
        assert_eq!(calls_seen(&server).await.len(), 17);
    }

    /// Five account calls a second: the sixth read waits out the spent second
    /// and completes, and a market-data call admitted meanwhile is not held.
    #[tokio::test]
    async fn a_sixth_account_read_waits_out_the_second() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(&server, empty()).await;
        let session = Arc::new(session_at(&server));
        let began = tokio::time::Instant::now();
        for _ in 0..5 {
            session
                .orders(&book(), None, None, None)
                .await
                .expect("the mock answers");
        }
        let sixth = tokio::spawn({
            let session = session.clone();
            async move {
                session.orders(&book(), None, None, None).await?;
                Ok::<_, McpError>(began.elapsed())
            }
        });
        session
            .historicals(bars())
            .await
            .expect("market data is not the account's budget");
        let waited = sixth.await.expect("joins").expect("the sixth completes");
        assert!(
            waited >= std::time::Duration::from_millis(900),
            "the sixth read took {waited:?}"
        );
        assert_eq!(calls_seen(&server).await.len(), 7);
    }

    /// One `RATE_LIMITED` on a market-data call holds both budgets 5 s: the
    /// next read and the next write are refused unsent.
    #[tokio::test]
    async fn a_rate_limited_frame_holds_every_call_five_seconds() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(
            &server,
            wiremock::ResponseTemplate::new(200).set_body_json(throttled()),
        )
        .await;
        let session = session_at(&server);
        assert!(matches!(
            session.read(earnings()).await,
            Err(McpError::RateLimited(_))
        ));
        for (err, budget) in [
            (
                session.read(earnings()).await.expect_err("held"),
                "rh-agentic-data",
            ),
            (
                session.order_raw(a_cancel()).await.expect_err("held"),
                "rh-agentic-account",
            ),
        ] {
            let McpError::Budget(held) = err else {
                panic!("{err:?}");
            };
            assert_eq!(held.budget, budget);
            assert!(
                (4_000..=5_000).contains(&held.retry_after_ms()),
                "{}",
                held.retry_after_ms()
            );
        }
        assert_eq!(calls_seen(&server).await.len(), 1);
    }

    /// An HTTP 429 is the throttle too: it holds the budgets.
    #[tokio::test]
    async fn every_scope_answers_with_its_draws() {
        let server = wiremock::MockServer::start().await;
        let session = session_at(&server);
        let all = session.spend();
        let names: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.quota)).collect();
        assert_eq!(
            names,
            [
                ("data", Some(DATA_CALLS_PER_SECOND)),
                ("account", Some(ACCOUNT_CALLS_PER_SECOND)),
                ("lists", Some(LIST_WRITES_PER_MINUTE)),
            ]
        );
        assert!(all.iter().all(|s| !s.draws.is_empty()));
    }

    #[tokio::test]
    async fn an_http_429_holds_the_budget() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(&server, wiremock::ResponseTemplate::new(429)).await;
        let session = session_at(&server);
        assert!(matches!(
            session.read(earnings()).await,
            Err(McpError::RateLimited(_))
        ));
        assert!(session.data.spend().held_until.is_some());
        assert!(matches!(
            session.read(earnings()).await,
            Err(McpError::Budget(_))
        ));
        assert_eq!(calls_seen(&server).await.len(), 1);
    }

    /// `add_to_watchlist` of AAPL on `list-1`.
    fn a_list_add() -> AgentCall {
        use crate::mcp::calls::{WatchlistChange, WatchlistItems};
        AgentCall::WatchlistAdd(
            WatchlistChange::new("list-1", WatchlistItems::Symbols(vec!["AAPL".to_string()]))
                .expect("one item"),
        )
    }

    fn ok_frame() -> wiremock::ResponseTemplate {
        wiremock::ResponseTemplate::new(200).set_body_json(
            json!({"jsonrpc": "2.0", "id": 2, "result": {"structuredContent": {"data": {}}}}),
        )
    }

    /// While an order is in flight, and for 2 s after the last one ends, the lane
    /// is busy; nested orders end with the outer one.
    #[tokio::test(start_paused = true)]
    async fn the_lane_is_busy_during_an_order_and_for_two_seconds_after() {
        let session = McpSession::new(login());
        assert_eq!(session.lane_open(), Ok(()));
        let outer = session.ordering();
        let inner = session.ordering();
        assert_eq!(session.lane_open(), Err(Lane::Busy));
        drop(inner);
        tokio::time::advance(std::time::Duration::from_secs(5)).await;
        assert_eq!(session.lane_open(), Err(Lane::Busy), "the outer order runs");
        drop(outer);
        tokio::time::advance(std::time::Duration::from_millis(1_999)).await;
        assert_eq!(session.lane_open(), Err(Lane::Busy));
        tokio::time::advance(std::time::Duration::from_millis(1)).await;
        assert_eq!(session.lane_open(), Ok(()));
    }

    /// A busy lane answers at once and sends nothing, where `agent` would wait
    /// for the account budget to free. Paused, so only a sleep moves the clock.
    #[tokio::test(start_paused = true)]
    async fn a_busy_lane_never_sleeps() {
        let server = wiremock::MockServer::start().await;
        mount_calls(&server, ok_frame()).await;
        let session = session_primed(server.uri(), HANG);
        for _ in 0..ACCOUNT_CALLS_PER_SECOND {
            queue::admit(Kind::Read, vec![Charge::one(&session.account)]).expect("free");
        }
        let started = tokio::time::Instant::now();
        assert!(matches!(
            session.background(a_list_add()).await,
            Err(Lane::Busy)
        ));
        let _order = session.ordering();
        assert!(matches!(
            session.background(a_list_add()).await,
            Err(Lane::Busy)
        ));
        assert_eq!(started.elapsed(), std::time::Duration::ZERO);
        assert!(calls_seen(&server).await.is_empty());
    }

    /// A list write spends `rh-agentic-lists` and `rh-agentic-account` together:
    /// the account's 5 turn the sixth away, and the lists' 6 the seventh. The
    /// windows are an hour here, so no call outlasts one; the account's room is
    /// a wider quota.
    #[tokio::test]
    async fn a_list_write_spends_lists_and_account_six_a_minute() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        mount_calls(&server, ok_frame()).await;
        let session = session_at(&server);
        let hour = std::time::Duration::from_secs(3_600);
        session.account.set_quota(ACCOUNT_CALLS_PER_SECOND, hour);
        session.lists.set_quota(LIST_WRITES_PER_MINUTE, hour);
        for _ in 0..5 {
            session.background(a_list_add()).await.expect("admitted");
        }
        assert_eq!(session.lists.spend().used, 5);
        assert_eq!(session.account.spend().used, 5);
        assert!(matches!(
            session.background(a_list_add()).await,
            Err(Lane::Busy)
        ));
        assert_eq!(session.lists.spend().used, 5, "a refusal charges neither");
        session
            .account
            .set_quota(2 * ACCOUNT_CALLS_PER_SECOND, hour);
        session.background(a_list_add()).await.expect("the sixth");
        assert!(matches!(
            session.background(a_list_add()).await,
            Err(Lane::Busy)
        ));
        assert_eq!(session.account.spend().used, 6, "the account had room");
        assert_eq!(calls_seen(&server).await.len(), 6);
    }

    /// A throttle on a list write, or on any other call, pauses the lane 60 s:
    /// the next write is refused unsent, naming when it reopens.
    #[tokio::test]
    async fn a_throttle_pauses_the_lane_sixty_seconds() {
        for status in [429, 200] {
            let server = wiremock::MockServer::start().await;
            mount_grant(&server, "refresh-2").await;
            mount_handshake(&server).await;
            let answer = wiremock::ResponseTemplate::new(status);
            let answer = if status == 200 {
                answer.set_body_json(throttled())
            } else {
                answer
            };
            mount_calls(&server, answer).await;
            let session = session_at(&server);
            if status == 429 {
                assert!(matches!(
                    session.background(a_list_add()).await,
                    Err(Lane::Mcp(McpError::RateLimited(_)))
                ));
            } else {
                assert!(matches!(
                    session.read(earnings()).await,
                    Err(McpError::RateLimited(_))
                ));
            }
            let Err(Lane::Paused(until)) = session.background(a_list_add()).await else {
                panic!("the lane is open after a throttle");
            };
            let left = until - tokio::time::Instant::now();
            assert!(
                (59_000..=60_000).contains(&left.as_millis()),
                "{}",
                left.as_millis()
            );
            assert_eq!(calls_seen(&server).await.len(), 1);
        }
    }

    /// A throttle on a lane write holds `rh-agentic-lists` alone: a place right
    /// after it is admitted and sent.
    #[tokio::test]
    async fn a_lane_throttle_never_holds_an_order() {
        use wiremock::matchers::{body_partial_json, method, path};
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                json!({"params": {"name": "add_to_watchlist"}}),
            ))
            .respond_with(wiremock::ResponseTemplate::new(429))
            .mount(&server)
            .await;
        mount_calls(
            &server,
            wiremock::ResponseTemplate::new(200).set_body_json(json!({
                "jsonrpc": "2.0", "id": 2,
                "result": {"structuredContent": {"data": {"order": {
                    "id": "ord-1", "state": "confirmed",
                }}}},
            })),
        )
        .await;
        let session = session_at(&server);
        assert!(matches!(
            session.background(a_list_add()).await,
            Err(Lane::Mcp(McpError::RateLimited(_)))
        ));
        let order = EquityOrder::new(
            AccountRef::new("RH1EXAMPLE01").expect("a fake number"),
            Uuid::nil(),
            "AAPL",
            EquitySide::Buy,
            EquitySize::Shares(rust_decimal::Decimal::from(1)),
            EquityKind::Limit(rust_decimal::Decimal::from(10)),
            EquityTif::Gfd,
            EquityHours::Regular,
        )
        .expect("a plain limit");
        let ack = (session.order(OrderCall::PlaceEquity(order)).await).expect("the place goes");
        assert_eq!(ack.order_id, "ord-1");
        assert!(session.lists.spend().held_until.is_some());
        assert_eq!(session.hold_release(), None, "data and account run");
    }

    /// An order that starts while the lane refreshes the token turns the lane's
    /// write away unsent: the lane checks again at the send.
    #[tokio::test]
    async fn an_order_during_the_lanes_refresh_turns_its_write_away_unsent() {
        use wiremock::matchers::{method, path};
        let server = wiremock::MockServer::start().await;
        let session = Arc::new(session_at(&server));
        let ordering = Arc::clone(&session);
        wiremock::Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(move |_: &wiremock::Request| {
                // The order starts with the grant in flight, and never ends.
                std::mem::forget(ordering.ordering());
                wiremock::ResponseTemplate::new(200).set_body_json(grant("refresh-2"))
            })
            .expect(1)
            .mount(&server)
            .await;
        mount_handshake(&server).await;
        mount_calls(&server, ok_frame()).await;
        assert_eq!(session.background(a_list_add()).await, Err(Lane::Busy));
        assert!(calls_seen(&server).await.is_empty());
    }

    /// A place the venue TOOK answers the ack and is sent once.
    #[tokio::test]
    async fn a_place_the_venue_took_is_sent_once() {
        use wiremock::matchers::{body_partial_json, method, path};
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(json!({"method": "tools/call"})))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
                "jsonrpc": "2.0",
                "id": 2,
                "result": {"structuredContent": {"data": {"order": {
                    "id": "ord-1", "state": "confirmed",
                }}}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        let ack = session_at(&server)
            .order(a_place(Uuid::nil()))
            .await
            .expect("the ack");
        assert_eq!(ack.order_id, "ord-1");
        assert_eq!(ack.state, "confirmed");
    }

    /// A caller abandoning a refresh mid-grant (the broker's call budget
    /// firing) never abandons the grant: the rotated refresh token is still
    /// sealed and the next call spends no second grant.
    #[tokio::test]
    async fn a_refresh_its_caller_abandons_still_seals_the_rotation() {
        use wiremock::matchers::{method, path};
        let server = wiremock::MockServer::start().await;
        let (arrived, mut arrival) = tokio::sync::mpsc::unbounded_channel();
        // Every grant is answered once `answer` drops.
        let (answer, gate) = std::sync::mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        wiremock::Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(move |_: &wiremock::Request| {
                let _ = arrived.send(());
                let _ = gate.lock().expect("the gate").recv();
                wiremock::ResponseTemplate::new(200).set_body_json(grant("refresh-2"))
            })
            .mount(&server)
            .await;
        let grants_sent = || async {
            server
                .received_requests()
                .await
                .expect("recorded")
                .into_iter()
                .filter(|r| r.url.path() == "/oauth2/token/")
                .map(|r| String::from_utf8(r.body).expect("a form"))
                .collect::<Vec<_>>()
        };
        let session = session_at(&server);
        // The caller gives up mid-grant: its future drops once the grant arrives.
        tokio::select! {
            got = session.access_token() => panic!("answered: {got:?}"),
            sent = arrival.recv() => sent.expect("the grant arrives"),
        }
        drop(answer);
        // The grant's own task holds the mint turn until its answer is sealed.
        let turn = tokio::time::timeout(HANG, session.token.lock());
        assert!(
            turn.await.expect("the grant ends").is_some(),
            "the grant finished unattended"
        );
        assert_eq!(session.grants_spent(), 1);
        session.access_token().await.expect("the sealed token");
        assert_eq!(grants_sent().await.len(), 1, "no second grant");
        *session.token.lock().await = None;
        session.access_token().await.expect("a fresh grant");
        let sent = grants_sent().await;
        assert!(
            sent.last()
                .expect("the second grant")
                .contains("refresh_token=refresh-2"),
            "the rotated refresh token was sealed"
        );
    }

    /// A read whose re-handshake is answered 400 or 404 again is the transport
    /// error naming the status, never a null answer.
    #[tokio::test]
    async fn a_repeated_400_or_404_is_transport_never_null() {
        for status in [400, 404] {
            let server = wiremock::MockServer::start().await;
            mount_grant(&server, "refresh-2").await;
            mount_handshake(&server).await;
            mount_calls(&server, wiremock::ResponseTemplate::new(status)).await;
            let session = session_primed(server.uri(), std::time::Duration::from_secs(5));
            let err = session.read(earnings()).await.expect_err("no answer");
            assert!(
                matches!(&err, McpError::Transport(d) if d.contains(&status.to_string())),
                "{err:?}"
            );
            assert_eq!(calls_seen(&server).await.len(), 2, "one re-handshake");
            let err = session_at(&server)
                .background(a_list_add())
                .await
                .expect_err("no answer");
            assert!(
                matches!(&err, Lane::Mcp(McpError::Transport(d)) if d.contains(&status.to_string())),
                "{err:?}"
            );
        }
    }

    /// A forgotten session (400 or 404) costs a cancel one re-handshake and one more send, which lands; a place and an
    /// agent write are never posted again. None answers null.
    #[tokio::test]
    async fn a_forgotten_session_resends_a_cancel_but_never_a_place() {
        use wiremock::matchers::{body_partial_json, method, path};
        for status in [400, 404] {
            let server = wiremock::MockServer::start().await;
            mount_grant(&server, "refresh-2").await;
            mount_handshake(&server).await;
            wiremock::Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(json!({"method": "tools/call"})))
                .respond_with(wiremock::ResponseTemplate::new(status))
                .up_to_n_times(1)
                .with_priority(1)
                .mount(&server)
                .await;
            mount_calls(
                &server,
                wiremock::ResponseTemplate::new(200).set_body_json(
                    json!({"jsonrpc": "2.0", "id": 2, "result": {"structuredContent": {"data": {}}}}),
                ),
            )
            .await;
            let session = session_primed(server.uri(), std::time::Duration::from_secs(5));
            session
                .order_raw(a_cancel())
                .await
                .expect("the cancel lands");
            assert_eq!(calls_seen(&server).await.len(), 2, "the cancel twice");

            let server = wiremock::MockServer::start().await;
            mount_grant(&server, "refresh-2").await;
            mount_handshake(&server).await;
            mount_calls(&server, wiremock::ResponseTemplate::new(status)).await;
            let session = session_primed(server.uri(), std::time::Duration::from_secs(5));
            let err = session
                .order_raw(a_place(Uuid::nil()))
                .await
                .expect_err("no answer");
            assert!(matches!(err, McpError::Ambiguous(_)), "{err:?}");
            assert_eq!(calls_seen(&server).await.len(), 1, "the place once");
            let err = session.agent(a_list_add()).await.expect_err("no answer");
            assert!(matches!(err, McpError::Transport(_)), "{err:?}");
            assert_eq!(calls_seen(&server).await.len(), 2, "the list write once");
        }
    }
}
