//! `RhAgenticBroker` — orders on the Robinhood Agentic credential, as
//! `taji_plugin::vendor::brokerage::ExecutionOps`: equities, options of 1–4 legs and crypto, the
//! venue's review of each, and option exercise.
//!
//! The ONE caller of [`McpSession::order`] and [`McpSession::order_raw`], the two
//! functions in this process that emit an order-shaped request. So every order on
//! this credential has passed Taji's risk gate.
//!
//! # Equities
//!
//! Market, limit, stop and stop-limit; BUY and SELL; `gfd`/`gtc`; any of the
//! venue's three sessions (a limit only outside the regular one); shares, or a
//! `dollar_amount` on a regular-session market buy. One account, fixed at
//! construction and stamped into every call.
//!
//! LONG ONLY and no margin: a sell above the held quantity is refused HERE, before
//! any order leaves, because this credential has no short surface and a venue
//! rejection three seconds later is a worse answer than a refusal the caller can
//! read.
//!
//! # Options and crypto
//!
//! [`option`] and [`crypto`]. Their answers' keys were measured on the 2026-09-25
//! walk, except exercise and the crypto preview, which are decoded off the tool's
//! own `outputSchema`.
//!
//! # Exits
//!
//! An equity take-and-stop pair over a held position rests at the venue as its
//! OCO ([`advanced`]). It attaches no pair to an entry, so a bracket is refused
//! here: the kernel places its entry plain and seats its pair as an OCO once the
//! entry is done.

pub mod advanced;
pub mod crypto;
pub mod option;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::intent::Instrument;
use taji_plugin::vendor::brokerage::{
    Asked, AssetCapability, BrokerageError, CapabilityMatrix, EquitySession, Exec, Execution,
    ExecutionOps, ExerciseAction, ExerciseRequest, InstrumentClass, InstrumentPosition, LegState,
    NativeBracket, OrderCoverage, OrderIntent, OrderKind, OrderPreview, OrderSnapshot, OrderWord,
    PositionIntentEffect, ProtectionCapability, ProtectionMatrix, SessionSet, Side, Tif, TifWord,
    Tri, VENUE_CALL_WAIT,
};

use crate::mcp::calls::crypto::{CancelCryptoOrder, RhsAccount};
use crate::mcp::calls::orders::CancelOrder;
use crate::mcp::calls::{
    AccountRef, AdvancedOrders, DataCall, EquityHours, EquityKind, EquityOrder, EquitySide,
    EquitySize, EquityTif, McpError, OcoOrder, OrderAck, OrderCall, RawFill, RawOrder, RawPosition,
    data_of, decode_accepted, decode_approvals_off, is_refusal_text, text, tool_payload,
};
use crate::mcp::session::McpSession;

/// The word the broker map keys this arm under, and what
/// the venue's `broker_id()` spells.
const BROKER_ID: &str = "robinhood-agentic";

/// How long one place or cancel may run, every request inside it included: stadium stops
/// waiting on a venue call at [`VENUE_CALL_WAIT`] and books it unconfirmed, which is what
/// this answers sooner.
const CALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const _: () = assert!(CALL_BUDGET.as_millis() < VENUE_CALL_WAIT.as_millis());

/// The zone the venue's sessions are named in.
const ET_ZONE: &str = "America/New_York";

/// The cap on cursor pages one listing follows.
const MAX_PAGES: usize = 50;

/// The wait before an ambiguous place is read back, for the row to list.
const READBACK_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

/// The word for an order the venue is done with after filling part of it, where
/// the snapshot lists no execution for that fill: `stadium::reconcile` reads it
/// as `TerminalState::PartiallyFilled` and pins this declaration, so a
/// respelling fails its test.
pub const TERMINAL_PARTIAL_STATE: &str = "terminal_partial";

/// The venue's own words for an order that has not reached a terminal state, on
/// all three order books (each tool's `state` description).
///
/// A row here carries no cancel URL, so the working set is named locally
/// instead. Positive and closed: a state
/// this list does not carry reads as terminal, so an unknown word never invites a
/// cancel the venue would refuse.
const WORKING_STATES: &[&str] = &[
    "queued",
    "unconfirmed",
    "confirmed",
    "partially_filled",
    "pending",
    "new",
    // A cancel request pending keeps its open state and can still fill
    // (`get_option_orders`).
    "pending_cancelled",
];

/// Which of the venue's order books an order id lives in: each has its own read
/// and its own cancel, and an id does not say which. An OCO's id is told from an
/// equity one by the book it was placed or found in, never by its spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Book {
    Equity,
    /// An OCO pair (`get_advanced_orders`), its legs equity orders it owns.
    Advanced,
    Option,
    Crypto,
}

/// The adapter, scoped at construction to ONE account under two names: the venue's
/// own number, which every argument carries, and the row id the caller addresses
/// its calls with, which [`Self::check_account`] refuses any other of.
pub struct RhAgenticBroker {
    /// Shared with the account's [`crate::mcp::venue_reads::RhAgenticVenueReads`]:
    /// the refresh token is single-use, so one credential has ONE session.
    session: Arc<McpSession>,
    venue_account: AccountRef,
    /// The same account's numeric id, which the crypto tools route on. `None`
    /// refuses every crypto call.
    crypto_account: Option<RhsAccount>,
    account: String,
    /// The book each id this process placed or found lives in, so a poll reads one
    /// book rather than probing three.
    books: Mutex<HashMap<String, Book>>,
    /// [`CALL_BUDGET`] but in a test that crosses it.
    call_budget: std::time::Duration,
    /// [`READBACK_PAUSE`] but in a test that does not wait for the row to list.
    readback_pause: std::time::Duration,
}

impl RhAgenticBroker {
    #[must_use]
    pub fn new(
        session: Arc<McpSession>,
        venue_account: AccountRef,
        crypto_account: Option<RhsAccount>,
        account: impl Into<String>,
    ) -> Self {
        Self {
            session,
            venue_account,
            crypto_account,
            account: account.into(),
            books: Mutex::new(HashMap::new()),
            call_budget: CALL_BUDGET,
            readback_pause: READBACK_PAUSE,
        }
    }

    /// `call`, or past its call budget an unconfirmed outcome for reconcile to settle.
    async fn within_call<T>(
        &self,
        what: &str,
        call: impl Future<Output = Result<T, BrokerageError>>,
    ) -> Result<T, BrokerageError> {
        tokio::time::timeout(self.call_budget, call)
            .await
            .unwrap_or_else(|_| {
                Err(BrokerageError::AckedUnconfirmed(format!(
                    "robinhood-agentic {what} did not finish in {} s",
                    self.call_budget.as_secs()
                )))
            })
    }

    fn check_account(&self, account: &str) -> Result<(), BrokerageError> {
        if account != self.account {
            return Err(BrokerageError::Provider(format!(
                "RhAgenticBroker is scoped to account {:?} at construction; refusing a call for \
                 {account:?} rather than silently querying a different account",
                self.account
            )));
        }
        Ok(())
    }

    fn crypto_account(&self) -> Result<&RhsAccount, BrokerageError> {
        self.crypto_account.as_ref().ok_or_else(|| {
            BrokerageError::Unsupported(
                "robinhood-agentic: the venue listed no rhs_account_number for this account"
                    .to_string(),
            )
        })
    }

    fn remember(&self, order_id: &str, book: Book) {
        self.books
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(order_id.to_string(), book);
    }

    fn book_hint(&self, order_id: &str) -> Option<Book> {
        self.books
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(order_id)
            .copied()
    }

    /// The checks every order-shaped call shares, before any venue call.
    fn admit(&self, intent: &OrderIntent) -> Result<Book, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        if intent.kind.constraints().is_some() {
            return Err(BrokerageError::unsent(BROKER_ID, "constraints"));
        }
        self.check_account(&intent.account)?;
        book_of(&intent.kind)
    }

    /// `now_et` is a parameter, not a call to the clock, so the session word an
    /// order carries is a test's to choose.
    async fn place_impl(
        &self,
        intent: &OrderIntent,
        now_et: jiff::ZonedDateTime,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let _ordering = self.session.ordering();
        let sent = AtomicBool::new(false);
        self.within_call("place_order", self.place_routed(intent, now_et, &sent))
            .await
            .map_err(|e| {
                if sent.load(Ordering::Relaxed) {
                    e
                } else {
                    e.before_send()
                }
            })
    }

    /// A place's one send: from here on the venue may hold the order.
    async fn send(&self, call: OrderCall, sent: &AtomicBool) -> Result<OrderAck, McpError> {
        sent.store(true, Ordering::Relaxed);
        self.session.order(call).await
    }

    async fn place_routed(
        &self,
        intent: &OrderIntent,
        now_et: jiff::ZonedDateTime,
        sent: &AtomicBool,
    ) -> Result<OrderSnapshot, BrokerageError> {
        self.approvals_off().await?;
        match self.admit(intent)? {
            Book::Equity => self.place_equity(intent, now_et, sent).await,
            Book::Advanced => self.place_advanced(intent, sent).await,
            Book::Option => {
                let (order, snapshot) = option::order(self, intent).await?;
                let ack = self
                    .send(OrderCall::PlaceOption(Box::new(order)), sent)
                    .await
                    .map_err(place_failure)?;
                self.remember(&ack.order_id, Book::Option);
                Ok(acked(snapshot, ack.order_id, ack.state))
            }
            Book::Crypto => {
                let (order, snapshot) = crypto::order(self, intent).await?;
                let ack = self
                    .send(OrderCall::PlaceCrypto(Box::new(order)), sent)
                    .await
                    .map_err(place_failure)?;
                self.remember(&ack.order_id, Book::Crypto);
                Ok(acked(snapshot, ack.order_id, ack.state))
            }
        }
    }

    /// Read per place and exercise, never cached: the user may turn approvals on
    /// mid-session, and an order placed under them waits in the app where Taji
    /// cannot see it.
    async fn approvals_off(&self) -> Result<(), BrokerageError> {
        let unread = |e: McpError| {
            BrokerageError::NotSent(format!(
                "could not read Robinhood's trade approval setting: {e}"
            ))
        };
        let value = self
            .session
            .read(DataCall::TradeApprovalSetting(self.venue_account.clone()))
            .await
            .map_err(unread)?;
        if decode_approvals_off(&value).map_err(unread)? {
            Ok(())
        } else {
            Err(BrokerageError::NotSent(
                "Robinhood trade approvals are on: an order from Taji would wait for your \
                 approval in the Robinhood app. Turn trade approvals off in the Robinhood app \
                 to trade from Taji."
                    .into(),
            ))
        }
    }

    async fn place_equity(
        &self,
        intent: &OrderIntent,
        now_et: jiff::ZonedDateTime,
        sent: &AtomicBool,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let (order, snapshot) = equity_order(&self.venue_account, intent, now_et)?;
        // LONG ONLY: no short surface on this credential, so a sell is bounded by
        // what is held. Read before the order leaves, so nothing leaves on a
        // position this adapter did not see.
        if let OrderKind::Order {
            instrument: Instrument::Equity { symbol },
            side: Side::Sell,
            qty,
            ..
        } = &intent.kind
        {
            self.refuse_a_short(symbol, *qty).await?;
        }
        let t_pre = taji_plugin::clock::now();
        let ack = match self.send(OrderCall::PlaceEquity(order), sent).await {
            Ok(ack) => ack,
            // The POST may have landed: read the book back, never re-POST.
            Err(McpError::Shape(d) | McpError::Ambiguous(d)) => {
                return self
                    .readback_equity(intent, &snapshot, t_pre, &d, None)
                    .await;
            }
            // A refusal in words alone does not prove nothing landed: it stands once the book lists no match.
            Err(McpError::Vendor(d)) if !is_refusal_text(&d) => {
                let refusal = order_failure(McpError::Vendor(d.clone()));
                return self
                    .readback_equity(intent, &snapshot, t_pre, &d, Some(refusal))
                    .await;
            }
            Err(e) => return Err(order_failure(e)),
        };
        self.remember(&ack.order_id, Book::Equity);
        Ok(acked(snapshot, ack.order_id, ack.state))
    }

    /// An OCO over a held position: the venue's review first, refused on any of
    /// its alerts, then the place staking the intent's `ref_id`.
    async fn place_advanced(
        &self,
        intent: &OrderIntent,
        sent: &AtomicBool,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let (order, snapshot) = advanced::order(&self.venue_account, intent)?;
        if let OrderKind::Order {
            instrument: Instrument::Equity { symbol },
            side: Side::Sell,
            qty,
            ..
        } = &intent.kind
        {
            self.refuse_a_short(symbol, *qty).await?;
        }
        let review = self.review_advanced(order.clone(), intent).await?;
        if !review.warnings.is_empty() {
            return Err(BrokerageError::OrderRejected(format!(
                "robinhood-agentic: review_advanced_order: {}",
                review.warnings.join("; ")
            )));
        }
        let ack = match self
            .send(OrderCall::PlaceAdvanced(Box::new(order)), sent)
            .await
        {
            Ok(ack) => ack,
            // Answered, but not as an ack: the pair may rest, under its ref_id.
            Err(McpError::Shape(d)) => {
                return Err(BrokerageError::AckedUnconfirmed(format!(
                    "place_advanced_order: {d}; ref_id {} may rest -- reconcile will settle it before this account trades again",
                    intent.intent_id
                )));
            }
            Err(e) => return Err(place_failure(e)),
        };
        self.remember(&ack.order_id, Book::Advanced);
        Ok(acked(snapshot, ack.order_id, ack.state))
    }

    async fn review_advanced(
        &self,
        order: OcoOrder,
        intent: &OrderIntent,
    ) -> Result<OrderPreview, BrokerageError> {
        let call = OrderCall::ReviewAdvanced(Box::new(order));
        let tool = call.tool_name();
        (self.session.order_raw(call).await)
            .map_err(order_failure)
            .and_then(|value| equity_review(tool, &value, side_asked(intent)))
            .map_err(|e| match e {
                // A review rests nothing, so one that timed out leaves no order to reconcile.
                BrokerageError::AckedUnconfirmed(_) => BrokerageError::NotSent(format!(
                    "robinhood-agentic: {tool} was not answered, so no order was placed"
                )),
                e => e,
            })
    }

    /// After a place whose answer names no order id, adopt the one venue row
    /// matching what was asked and opened since `t_pre`; several is an error
    /// naming every candidate, for the operator to reconcile, and none is
    /// `refusal`, the venue's own where it answered one.
    async fn readback_equity(
        &self,
        intent: &OrderIntent,
        snapshot: &OrderSnapshot,
        t_pre: jiff::Timestamp,
        cause: &str,
        refusal: Option<BrokerageError>,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let OrderKind::Order {
            side,
            entry: Some(exec),
            tif,
            notional,
            ..
        } = &intent.kind
        else {
            return Err(BrokerageError::Unsupported(
                "robinhood-agentic: a spread is no equity order".into(),
            ));
        };
        let symbol = intent.kind.instrument().id().trim().to_uppercase();
        // A throttled place held the budget: the read waits out the hold (5 s
        // at most), never refused by it.
        let ready = tokio::time::Instant::now() + self.readback_pause;
        let release = self
            .session
            .hold_release()
            .map_or(ready, |held| held.max(ready));
        tokio::time::sleep_until(release).await;
        let rows = self
            .session
            .orders_resolving_a_place(&self.venue_account, &symbol)
            .await
            .map_err(|e| {
                BrokerageError::AckedUnconfirmed(format!(
                    "place_equity_order: {cause}; AND the read-back failed ({e}) -- reconcile will settle it before this account trades again"
                ))
            })?;
        // TradeStation's `readback_floor`: the venue stamps whole seconds, and its
        // clock may trail ours.
        let floor = jiff::Timestamp::from_second(t_pre.as_second())
            .expect("truncating to whole seconds never leaves the valid range")
            .saturating_sub(jiff::SignedDuration::from_secs(5))
            .expect("5 seconds is not SignedDuration::MIN");
        // An order another intent already holds is never this one's.
        let held: std::collections::HashSet<String> = self
            .books
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        let stated = |figure: &Option<String>| figure.as_deref()?.parse::<Decimal>().ok();
        // Matched on what was asked, never on `ref_id`: rows state the venue's
        // own, not the one sent (2026-11-20).
        let matches: Vec<&RawOrder> = rows
            .iter()
            .filter(|row| {
                !held.contains(&row.order_id)
                    && row
                        .created_at
                        .as_deref()
                        .and_then(|at| at.parse::<jiff::Timestamp>().ok())
                        .is_some_and(|at| at >= floor)
                    && row.symbol.eq_ignore_ascii_case(&symbol)
                    && side_of(&row.order_id, &row.side).ok() == Some(*side)
                    && matches_readback_order(row, exec, *tif)
                    && match &snapshot.asked {
                        Some(asked) => {
                            stated(&row.quantity) == Some(asked.qty)
                                // A market row states a collar `price`: compare a limit only.
                                && asked.limit.is_none_or(|px| stated(&row.price) == Some(px))
                        }
                        None => notional.is_some() && stated(&row.dollars) == *notional,
                    }
            })
            .collect();
        match matches.as_slice() {
            [row] => {
                self.remember(&row.order_id, Book::Equity);
                log::warn!(
                    "robinhood-agentic: intent {} placed without a readable ack ({cause}); \
                     adopted {} off the read-back",
                    intent.intent_id,
                    row.order_id
                );
                Ok(acked(
                    snapshot.clone(),
                    row.order_id.clone(),
                    row.state.clone(),
                ))
            }
            [] => Err(refusal.unwrap_or_else(|| {
                BrokerageError::AckedUnconfirmed(format!(
                    "place_equity_order: {cause}; read-back after {t_pre} lists no matching {symbol} \
                     order -- the POST may still have landed; reconcile will settle it before \
                     this account trades again"
                ))
            })),
            many => Err(BrokerageError::AckedUnconfirmed(format!(
                "place_equity_order: {cause}; read-back lists {} matching orders [{}]; reconcile will settle it before this account trades again",
                many.len(),
                many.iter()
                    .map(|row| row.order_id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }

    /// Refuse a sell the account cannot cover. The held quantity is read off the
    /// venue, never off a cached book: a stale local net is exactly how a
    /// long-only credential ends up asking for a short.
    async fn refuse_a_short(&self, symbol: &str, qty: Decimal) -> Result<(), BrokerageError> {
        let symbol = symbol.trim().to_uppercase();
        let held = self
            .session
            .positions(&self.venue_account)
            .await
            .map_err(read_failure)?
            .into_iter()
            .find(|row| row.symbol.eq_ignore_ascii_case(&symbol))
            .map(|row| decimal(&row.quantity, "quantity"))
            .transpose()?
            .unwrap_or(Decimal::ZERO);
        if qty > held {
            return Err(BrokerageError::Unsupported(format!(
                "agentic: long only -- selling {qty} {symbol} against {held} held"
            )));
        }
        Ok(())
    }

    /// The venue's review of `intent`: `review_equity_order`, `review_option_order`
    /// or `preview_crypto_order`, each placing nothing.
    async fn preview_impl(
        &self,
        intent: &OrderIntent,
        now_et: jiff::ZonedDateTime,
    ) -> Result<OrderPreview, BrokerageError> {
        match self.admit(intent)? {
            Book::Equity => {
                let (order, _) = equity_order(&self.venue_account, intent, now_et)?;
                let call = OrderCall::ReviewEquity(order);
                let tool = call.tool_name();
                let value = self.session.order_raw(call).await.map_err(order_failure)?;
                equity_review(tool, &value, side_asked(intent))
            }
            Book::Advanced => {
                let (order, _) = advanced::order(&self.venue_account, intent)?;
                self.review_advanced(order, intent).await
            }
            Book::Option => {
                let (order, _) = option::order(self, intent).await?;
                let value = self
                    .session
                    .order_raw(OrderCall::ReviewOption(Box::new(order)))
                    .await
                    .map_err(order_failure)?;
                option::review(&value)
            }
            Book::Crypto => {
                let (order, _) = crypto::order(self, intent).await?;
                let value = self
                    .session
                    .order_raw(OrderCall::PreviewCrypto(Box::new(order)))
                    .await
                    .map_err(order_failure)?;
                crypto::preview(&value)
            }
        }
    }

    /// `exercise_option` on a held contract. `exercise_option` has no
    /// do-not-exercise word, and no quantity is inferred from a position this
    /// adapter does not read.
    async fn exercise_impl(&self, req: &ExerciseRequest) -> Result<(), BrokerageError> {
        self.check_account(&req.account)?;
        self.approvals_off().await?;
        if req.action == ExerciseAction::DoNotExercise {
            return Err(BrokerageError::unsent(BROKER_ID, "do_not_exercise"));
        }
        if req.force {
            return Err(BrokerageError::unsent(BROKER_ID, "override"));
        }
        let qty = req.qty.ok_or_else(|| {
            BrokerageError::Unsupported(
                "robinhood-agentic exercises a stated quantity; qty is required".to_string(),
            )
        })?;
        let exercise = (option::exercise(self, &req.contract, qty).await)
            .map_err(BrokerageError::before_send)?;
        let value = self
            .session
            .order_raw(OrderCall::ExerciseOption(exercise))
            .await
            .map_err(place_failure)?;
        option::exercise_ack(&value)
    }

    /// One order by id, off the book it lives in: the remembered one first, then
    /// each book in turn, remembering where it was found.
    async fn find(&self, order_id: &str) -> Result<Option<OrderSnapshot>, BrokerageError> {
        let mut books = vec![Book::Equity, Book::Advanced, Book::Option];
        if self.crypto_account.is_some() {
            books.push(Book::Crypto);
        }
        if let Some(hint) = self.book_hint(order_id) {
            books.retain(|book| *book != hint);
            books.insert(0, hint);
        }
        for book in books {
            if let Some(found) = self.read_one(book, order_id).await? {
                self.remember(order_id, book);
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    async fn read_one(
        &self,
        book: Book,
        order_id: &str,
    ) -> Result<Option<OrderSnapshot>, BrokerageError> {
        match book {
            Book::Equity => self
                .session
                .orders(&self.venue_account, Some(order_id), None, None)
                .await
                .map_err(read_failure)?
                .first()
                .map(snapshot)
                .transpose(),
            Book::Advanced => match self.advanced_groups(Some(order_id), None).await?.first() {
                Some(group) => self.pair(group, &[]).await.map(Some),
                None => Ok(None),
            },
            Book::Option => Ok(self
                .option_orders(Some(order_id), None)
                .await?
                .into_iter()
                .next()),
            Book::Crypto => Ok(self
                .crypto_orders(Some(order_id), None)
                .await?
                .into_iter()
                .next()),
        }
    }

    /// Every OCO group created at or after `since`, or the one `order_id`
    /// names, following the cursor.
    async fn advanced_groups(
        &self,
        order_id: Option<&str>,
        since: Option<jiff::Timestamp>,
    ) -> Result<Vec<advanced::Group>, BrokerageError> {
        let mut out = Vec::new();
        let mut req = AdvancedOrders::new(self.venue_account.clone());
        req.order_id = order_id.map(str::to_string);
        // Taji places only the pair; an app-placed OTO's legs list as equity orders.
        req.contingency_type = Some("oco".to_string());
        req.created_at_gte = since;
        for _ in 0..MAX_PAGES {
            let value = self
                .session
                .read(DataCall::AdvancedOrders(req.clone()))
                .await
                .map_err(read_failure)?;
            let (page, next) = advanced::groups(&value)?;
            out.extend(page);
            match next {
                None => return Ok(out),
                next => req.cursor = next,
            }
        }
        Err(BrokerageError::Provider(format!(
            "get_advanced_orders kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    /// `group`'s snapshot, each leg named by id alone taken from `equity`, else
    /// read by its id: no read when every leg is hydrated or already listed.
    async fn pair(
        &self,
        group: &advanced::Group,
        equity: &[RawOrder],
    ) -> Result<OrderSnapshot, BrokerageError> {
        let mut legs = Vec::new();
        for id in group.unhydrated() {
            if !equity.iter().any(|row| row.order_id == id) {
                legs.extend(
                    self.session
                        .orders(&self.venue_account, Some(id), None, None)
                        .await
                        .map_err(read_failure)?,
                );
            }
        }
        if legs.is_empty() {
            return group.snapshot(equity);
        }
        legs.extend_from_slice(equity);
        group.snapshot(&legs)
    }

    /// Every option order row created at or after `since`, or the one `order_id`
    /// names, following the cursor.
    async fn option_orders(
        &self,
        order_id: Option<&str>,
        since: Option<&str>,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        let mut out = Vec::new();
        let mut cursor = None;
        for _ in 0..MAX_PAGES {
            let mut req = crate::mcp::calls::options::OptionOrders::new(self.venue_account.clone());
            req.order_id = order_id.map(str::to_string);
            req.created_at_gte = since.map(str::to_string);
            req.cursor = cursor;
            let value = self
                .session
                .read(crate::mcp::DataCall::OptionOrders(Box::new(req)))
                .await
                .map_err(read_failure)?;
            let (page, next) = option::snapshots(&value)?;
            out.extend(page);
            match next {
                None => return Ok(out),
                next => cursor = next,
            }
        }
        Err(BrokerageError::Provider(format!(
            "get_option_orders kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    /// Every crypto order row created at or after `since`, or the one `order_id`
    /// names, following the cursor.
    async fn crypto_orders(
        &self,
        order_id: Option<&str>,
        since: Option<&str>,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        let mut out = Vec::new();
        let mut cursor = None;
        for _ in 0..MAX_PAGES {
            let mut req =
                crate::mcp::calls::crypto::CryptoOrders::new(self.crypto_account()?.clone());
            req.order_id = order_id.map(str::to_string);
            req.created_at_gte = since.map(str::to_string);
            req.cursor = cursor;
            let value = self
                .session
                .read(crate::mcp::DataCall::CryptoOrders(Box::new(req)))
                .await
                .map_err(read_failure)?;
            let (page, next) = crypto::snapshots(&value)?;
            out.extend(page);
            match next {
                None => return Ok(out),
                next => cursor = next,
            }
        }
        Err(BrokerageError::Provider(format!(
            "get_crypto_orders kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    /// Every open contract, following the cursor, each keyed OCC as its fill is.
    async fn option_positions(&self) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        let mut rows = Vec::new();
        let mut req = crate::mcp::calls::options::OptionPositions::new(self.venue_account.clone());
        req.nonzero = Some(true);
        for _ in 0..MAX_PAGES {
            let value = self
                .session
                .read(crate::mcp::DataCall::OptionPositions(Box::new(req.clone())))
                .await
                .map_err(read_failure)?;
            let (page, next) = option::position_rows(&value)?;
            rows.extend(page);
            match next {
                None => return option::positions(self, &rows).await,
                next => req.cursor = next,
            }
        }
        Err(BrokerageError::Provider(format!(
            "get_option_positions kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    /// Every held coin, following the cursor.
    async fn crypto_positions(&self) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        let mut out = Vec::new();
        let mut req =
            crate::mcp::calls::crypto::CryptoPositions::new(self.crypto_account()?.clone());
        for _ in 0..MAX_PAGES {
            let value = self
                .session
                .read(crate::mcp::DataCall::CryptoPositions(req.clone()))
                .await
                .map_err(read_failure)?;
            let (page, next) = crypto::positions(&value)?;
            out.extend(page);
            match next {
                None => return Ok(out),
                next => req.cursor = next,
            }
        }
        Err(BrokerageError::Provider(format!(
            "get_crypto_positions kept answering a cursor past {MAX_PAGES} pages"
        )))
    }

    async fn cancel_impl(&self, order_id: &str) -> Result<(), BrokerageError> {
        let _ordering = self.session.ordering();
        let book = match self.book_hint(order_id) {
            Some(book) => book,
            None => {
                self.find(order_id).await?.ok_or_else(|| {
                    BrokerageError::NotFound(format!("robinhood-agentic lists no order {order_id}"))
                })?;
                self.book_hint(order_id).unwrap_or(Book::Equity)
            }
        };
        let call = match book {
            Book::Equity => OrderCall::CancelEquity {
                account: self.venue_account.clone(),
                order_id: order_id.to_string(),
            },
            Book::Advanced => {
                OrderCall::CancelAdvanced(CancelOrder::new(self.venue_account.clone(), order_id))
            }
            Book::Option => {
                OrderCall::CancelOption(CancelOrder::new(self.venue_account.clone(), order_id))
            }
            Book::Crypto => OrderCall::CancelCrypto(CancelCryptoOrder::new(
                self.crypto_account()?.clone(),
                order_id,
            )),
        };
        let tool = call.tool_name();
        // Idempotent, and "not owned by the account" is the venue's own word,
        // passed through rather than reclassified.
        let value = self.session.order_raw(call).await.map_err(order_failure)?;
        decode_accepted(tool, &value).map_err(order_failure)
    }
}

/// The book that places `kind`: an equity pair with no entry is an OCO; no
/// entry carries exits here (module docs).
fn book_of(kind: &OrderKind) -> Result<Book, BrokerageError> {
    let class = kind.class();
    match kind {
        OrderKind::Order { entry: None, .. } if class == InstrumentClass::Equity => {
            Ok(Book::Advanced)
        }
        OrderKind::Order { exits, .. } if exits.len() > 1 => Err(BrokerageError::Unsupported(
            OrderWord::MultiBracket.wire().into(),
        )),
        OrderKind::Order { exits, .. } if !exits.is_empty() => {
            Err(BrokerageError::Unsupported(format!(
                "robinhood-agentic does not place {} {}",
                class.wire(),
                kind.word().wire()
            )))
        }
        OrderKind::Order { .. } if class == InstrumentClass::Equity => Ok(Book::Equity),
        OrderKind::Order { .. } if class == InstrumentClass::Crypto => Ok(Book::Crypto),
        _ if class == InstrumentClass::Option => Ok(Book::Option),
        _ => Err(BrokerageError::Unsupported(format!(
            "robinhood-agentic does not place {} {}",
            class.wire(),
            kind.word().wire()
        ))),
    }
}

/// The acked order: what was sent, under the venue's id and state.
fn acked(mut snapshot: OrderSnapshot, order_id: String, state: String) -> OrderSnapshot {
    snapshot.native_id = Some(order_id.clone());
    snapshot.order_id = order_id;
    snapshot.cancelable = WORKING_STATES.contains(&state.as_str());
    snapshot.state = book_word(&state, false).to_string();
    snapshot
}

/// Long only: an effect naming a short is refused; the others state what the side already does.
fn check_equity_effect(
    side: Side,
    effect: Option<PositionIntentEffect>,
) -> Result<(), BrokerageError> {
    match (side, effect) {
        (Side::Sell, Some(PositionIntentEffect::Open)) => Err(BrokerageError::unsent(
            BROKER_ID,
            "a short (effect open on a sell)",
        )),
        (Side::Buy, Some(PositionIntentEffect::Close)) => Err(BrokerageError::unsent(
            BROKER_ID,
            "a cover (effect close on a buy)",
        )),
        _ => Ok(()),
    }
}

/// The one equity intent -> the venue's order, and the snapshot of what it asks,
/// shared by the place and the review.
fn equity_order(
    account: &AccountRef,
    intent: &OrderIntent,
    now_et: jiff::ZonedDateTime,
) -> Result<(EquityOrder, OrderSnapshot), BrokerageError> {
    let OrderKind::Order {
        instrument: Instrument::Equity { symbol },
        side,
        qty,
        entry: Some(exec),
        tif,
        session,
        notional,
        effect,
        ..
    } = &intent.kind
    else {
        return Err(BrokerageError::Unsupported(format!(
            "robinhood-agentic: {:?} is not an equity order",
            intent.kind
        )));
    };
    check_equity_effect(*side, *effect)?;
    // A dollar sell has no share count to bound against what is held.
    if notional.is_some() && *side == Side::Sell {
        return Err(BrokerageError::unsent(BROKER_ID, "notional sell"));
    }
    let kind = match exec {
        Exec::Market => EquityKind::Market,
        Exec::Limit(px) => EquityKind::Limit(*px),
        Exec::Stop(px) => EquityKind::StopMarket(*px),
        Exec::StopLimit { stop, limit } => EquityKind::StopLimit {
            stop: *stop,
            limit: *limit,
        },
        Exec::Moc
        | Exec::Moo
        | Exec::TrailingStop(_)
        | Exec::Loo(_)
        | Exec::Loc(_)
        | Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Lit { .. }
        | Exec::Mtl
        | Exec::Auction(_)
        | Exec::Vol { .. } => {
            return Err(BrokerageError::unsent(BROKER_ID, exec.order_word().wire()));
        }
    };
    let venue_tif = venue_tif(*tif)?;
    let hours = match venue_session(*session, now_et) {
        Some("extended_hours") => EquityHours::Extended,
        Some("all_day_hours") => EquityHours::AllDay,
        Some(_) => EquityHours::Regular,
        None => {
            return Err(BrokerageError::unsent(
                BROKER_ID,
                "extended outside 07:00–20:00 ET",
            ));
        }
    };
    let size = match notional {
        Some(usd) => EquitySize::Dollars(*usd),
        None => EquitySize::Shares(*qty),
    };
    let order = EquityOrder::new(
        account.clone(),
        intent.intent_id,
        symbol,
        equity_side(*side),
        size,
        kind,
        venue_tif,
        hours,
    )
    .map_err(BrokerageError::Unsupported)?;
    let symbol = symbol.trim().to_uppercase();
    let snapshot = OrderSnapshot {
        order_id: String::new(),
        native_id: None,
        ref_id: None,
        // A notional order states no share count to ask.
        asked: notional.is_none().then(|| Asked {
            symbol: symbol.clone(),
            side: *side,
            qty: *qty,
            limit: match exec {
                Exec::Limit(px) => Some(*px),
                Exec::StopLimit { limit, .. } => Some(*limit),
                _ => None,
            },
            stop: match exec {
                Exec::Stop(px) => Some(*px),
                Exec::StopLimit { stop, .. } => Some(*stop),
                _ => None,
            },
            tif: Some(*tif),
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        cancelable: false,
        state: String::new(),
        legs: vec![LegState {
            instrument_id: symbol,
            side: *side,
            executions: Vec::new(),
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: None,
            limit: None,
        }],
        why: None,
    };
    Ok((order, snapshot))
}

/// Whether a listed equity row matches the order type, trigger, stop price and
/// time in force of an unread place.
fn matches_readback_order(row: &RawOrder, exec: &Exec, tif: Tif) -> bool {
    let row_stop = row
        .stop_price
        .as_deref()
        .and_then(|p| p.parse::<Decimal>().ok());
    let (stop_ok, type_ok, trigger_ok) = match exec {
        Exec::Market => (
            row.stop_price.is_none(),
            row.order_type
                .as_deref()
                .is_none_or(|t| t.eq_ignore_ascii_case("market")),
            row.trigger
                .as_deref()
                .is_none_or(|t| t.eq_ignore_ascii_case("immediate")),
        ),
        Exec::Limit(_) => (
            row.stop_price.is_none(),
            row.order_type
                .as_deref()
                .is_none_or(|t| t.eq_ignore_ascii_case("limit")),
            row.trigger
                .as_deref()
                .is_none_or(|t| t.eq_ignore_ascii_case("immediate")),
        ),
        Exec::Stop(stop) => (
            row_stop == Some(*stop),
            row.order_type.as_deref().is_none_or(|t| {
                t.eq_ignore_ascii_case("market") || t.eq_ignore_ascii_case("stop_market")
            }),
            row.trigger
                .as_deref()
                .is_none_or(|t| t.eq_ignore_ascii_case("stop")),
        ),
        Exec::StopLimit { stop, .. } => (
            row_stop == Some(*stop),
            row.order_type.as_deref().is_none_or(|t| {
                t.eq_ignore_ascii_case("limit") || t.eq_ignore_ascii_case("stop_limit")
            }),
            row.trigger
                .as_deref()
                .is_none_or(|t| t.eq_ignore_ascii_case("stop")),
        ),
        _ => (false, false, false),
    };
    let want_tif = match venue_tif(tif).ok() {
        Some(EquityTif::Gfd) => Some("gfd"),
        Some(EquityTif::Gtc) => Some("gtc"),
        None => None,
    };
    let tif_ok = want_tif.is_none_or(|want| {
        row.time_in_force
            .as_deref()
            .is_none_or(|got| got.eq_ignore_ascii_case(want))
    });
    stop_ok && type_ok && trigger_ok && tif_ok
}

/// The two tifs the equity, OCO and option tools take: `gfd` and `gtc`.
fn venue_tif(tif: Tif) -> Result<EquityTif, BrokerageError> {
    match tif {
        Tif::Day => Ok(EquityTif::Gfd),
        Tif::Gtc => Ok(EquityTif::Gtc),
        Tif::Gtd(_)
        | Tif::Ioc
        | Tif::Fok
        | Tif::Dtc
        | Tif::Gtx
        | Tif::Minutes
        | Tif::EndOfWeek
        | Tif::EndOfMonth
        | Tif::NextEndOfMonth => Err(BrokerageError::unsent(
            BROKER_ID,
            &format!("tif {}", tif.word()),
        )),
    }
}

/// The side whose touch a review prices; a spread states none.
const fn side_asked(intent: &OrderIntent) -> Side {
    match &intent.kind {
        OrderKind::Order { side, .. } => *side,
        OrderKind::Spread { .. } => Side::Buy,
    }
}

const fn equity_side(side: Side) -> EquitySide {
    match side {
        Side::Buy => EquitySide::Buy,
        Side::Sell => EquitySide::Sell,
    }
}

fn side_of(order_id: &str, word: &str) -> Result<Side, BrokerageError> {
    match word {
        "buy" => Ok(Side::Buy),
        "sell" => Ok(Side::Sell),
        other => Err(BrokerageError::Provider(format!(
            "robinhood-agentic order {order_id} carries side {other:?}, which this adapter does \
             not know how to read"
        ))),
    }
}

/// `review_equity_order` (keys measured 2026-09-25), or `review_advanced_order`
/// (its alert at `data.alert`, measured 2026-11-19), -> the preview. The
/// review states a quote and no cost: the price is the side's touch (the ask to
/// buy, the bid to sell), else the last trade where the book is closed and the
/// touch reads zero; the cost is the echoed `dollar_amount` of a notional order.
fn equity_review(tool: &str, value: &Value, side: Side) -> Result<OrderPreview, BrokerageError> {
    let data = data_of(tool, value).map_err(order_failure)?;
    let quote = data.get("quote_data").filter(|q| !q.is_null());
    let touch = match side {
        Side::Buy => "ask_price",
        Side::Sell => "bid_price",
    };
    let estimated_price = match quote {
        Some(q) => match stated(q, touch)?.filter(|px| *px > Decimal::ZERO) {
            Some(px) => Some(px),
            None => stated(q, "last_trade_price")?,
        },
        None => None,
    };
    Ok(OrderPreview {
        estimated_price,
        estimated_cost: stated(&data, "dollar_amount")?,
        commission: None,
        warnings: alerts(data.get(if tool == "review_advanced_order" {
            "alert"
        } else {
            "order_checks"
        })),
        raw: tool_payload(value),
    })
}

/// A review's `order_checks` or `alert`: `{}` or null is clean, anything else one warning — the
/// alert's type word, then the rest of the object verbatim.
fn alerts(checks: Option<&Value>) -> Vec<String> {
    let Some(Value::Object(map)) = checks else {
        return Vec::new();
    };
    if map.is_empty() {
        return Vec::new();
    }
    let kind = ["alert_type", "alertType"]
        .iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str));
    let rest: serde_json::Map<String, Value> = map
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "alert_type" | "alertType"))
        .map(|(key, v)| (key.clone(), v.clone()))
        .collect();
    vec![match kind {
        Some(kind) => format!("{kind}: {}", Value::Object(rest)),
        None => Value::Object(rest).to_string(),
    }]
}

/// A decimal string a frame may omit or null; present and unreadable is loud.
fn stated(row: &Value, key: &str) -> Result<Option<Decimal>, BrokerageError> {
    crate::mcp::calls::maybe_text(row, key)
        .map(|raw| decimal(&raw, key))
        .transpose()
}

/// A read's refusal, in the venue's own words.
fn read_failure(e: McpError) -> BrokerageError {
    if let Some(wait) = e.rate_limited() {
        return wait;
    }
    match e {
        McpError::Auth(d) => BrokerageError::Auth(d),
        other => BrokerageError::Provider(other.to_string()),
    }
}

/// An ORDER's refusal. The classes are different from a read's and the difference
/// is load-bearing: a vendor refusal created nothing and is a rejection, while
/// [`McpError::Ambiguous`] means the order's fate is UNKNOWN and the operator must
/// reconcile it at the venue before the book moves. A throttle or the
/// session's budget is the wait: refused before the send, or a cancel the pass
/// resolves.
fn order_failure(e: McpError) -> BrokerageError {
    if let Some(wait) = e.rate_limited() {
        return wait;
    }
    match e {
        McpError::Auth(d) => BrokerageError::Auth(d),
        // A refused login proves no rejection of the order.
        e if e == super::session::login_refused() => BrokerageError::Provider(e.to_string()),
        McpError::Vendor(d) => BrokerageError::OrderRejected(format!("robinhood-agentic: {d}")),
        McpError::NotSent(d) => BrokerageError::NotSent(format!("robinhood-agentic: {d}")),
        McpError::Ambiguous(d) => BrokerageError::AckedUnconfirmed(format!(
            "{d} reconcile will settle it before this account trades again."
        )),
        other => BrokerageError::Provider(other.to_string()),
    }
}

/// What a refusal says where nothing proves it.
const UNPROVEN: &str = "Taji could not confirm that no order was placed: check your orders in Robinhood before sending it again";

/// A place's refusal in a book not read back: [`order_failure`], and [`UNPROVEN`] on words that are no 4xx.
fn place_failure(e: McpError) -> BrokerageError {
    let proven = !matches!(&e, McpError::Vendor(d) if !is_refusal_text(d));
    match order_failure(e) {
        BrokerageError::OrderRejected(why) if !proven => {
            BrokerageError::OrderRejected(format!("{}. {UNPROVEN}", why.trim_end_matches('.')))
        }
        e => e,
    }
}

fn decimal(raw: &str, field: &str) -> Result<Decimal, BrokerageError> {
    raw.parse().map_err(|e| {
        BrokerageError::Provider(format!(
            "robinhood-agentic {field} {raw:?} is not a Decimal: {e}"
        ))
    })
}

/// A required string off a frame row, as the adapter's error.
fn field(tool: &str, row: &Value, key: &str) -> Result<String, BrokerageError> {
    text(tool, row, key).map_err(|e| BrokerageError::Provider(e.to_string()))
}

/// One cumulative execution off a row's own aggregates, booked under the ORDER id
/// as on Alpaca: stadium dedupes `(broker, execution_id)` and books a later,
/// larger answer's remainder. Where `average_price` is null the row's `fills` price
/// it, but only when they sum to `filled`; they are never booked beside it —
/// mixing the two id spaces would book the same fill twice.
fn cumulative(
    order_id: &str,
    filled: Decimal,
    average_price: Option<&str>,
    fills: &[RawFill],
    at: Option<&str>,
) -> Result<Vec<Execution>, BrokerageError> {
    if filled <= Decimal::ZERO {
        return Ok(Vec::new());
    }
    let price = match average_price {
        Some(raw) => Some(decimal(raw, "average_price")?),
        None => fills_price(fills, filled)?,
    };
    // Unpriceable: the leg's `filled` still states it, which stadium credits
    // in flight or lowers a booked fill to.
    let Some(price) = price else {
        log::warn!(
            "robinhood-agentic order {order_id} reports {filled} filled with no \
             average_price: booking no execution"
        );
        return Ok(Vec::new());
    };
    Ok(vec![Execution {
        corrects: None,
        price,
        quantity: filled,
        timestamp: at.unwrap_or_default().to_string(),
        execution_id: Some(order_id.to_string()),
        fee: None,
        fee_in_kind: None,
    }])
}

/// The quantity-weighted mean price of `fills`, where their quantities sum exactly
/// to `filled`.
fn fills_price(fills: &[RawFill], filled: Decimal) -> Result<Option<Decimal>, BrokerageError> {
    let mut quantity = Decimal::ZERO;
    let mut notional = Decimal::ZERO;
    for fill in fills {
        let share = decimal(&fill.quantity, "quantity")?;
        quantity += share;
        notional += share * decimal(&fill.price, "price")?;
    }
    Ok((quantity == filled).then(|| notional / filled))
}

/// A row's `cumulative_quantity`, `None` where it states none.
fn filled_of(row: &RawOrder) -> Result<Option<Decimal>, BrokerageError> {
    (row.cumulative_quantity.as_deref())
        .map(|raw| decimal(raw, "cumulative_quantity"))
        .transpose()
}

/// The venue's word for an order's state, but for `failed`, which stadium has no terminal for: `rejected`, or
/// `cancelled` once part of it `filled`, as a rejected order with a fill halts the account.
fn book_word(state: &str, filled: bool) -> &str {
    match state {
        "failed" if filled => "cancelled",
        "failed" => "rejected",
        word => word,
    }
}

/// `state`, or [`TERMINAL_PARTIAL_STATE`] for a cancelled or expired order that
/// filled part of `qty` (any fill, where it asked no share count) and `listed`
/// no execution for it. One claiming it filled all of `qty` contradicts itself
/// and is refused.
fn terminal_word(
    order_id: &str,
    state: &str,
    filled: Decimal,
    qty: Option<Decimal>,
    listed: bool,
) -> Result<String, BrokerageError> {
    if !matches!(state, "cancelled" | "expired") || filled <= Decimal::ZERO {
        return Ok(state.to_string());
    }
    match qty {
        Some(qty) if filled >= qty => Err(BrokerageError::Provider(format!(
            "robinhood-agentic order {order_id} is {state} with {filled} of {qty} filled: \
             the row contradicts itself"
        ))),
        // The fold reads a fill under a cancel only from its executions.
        _ if listed => Ok(state.to_string()),
        _ => Ok(TERMINAL_PARTIAL_STATE.to_string()),
    }
}

/// One equity order row -> the neutral snapshot. `state` is the venue's own word,
/// passed through but for [`book_word`]'s `failed` and [`terminal_word`]'s partial: `stadium::reconcile` is the
/// one legal parse site for it. The fill is the row's `cumulative_quantity` at
/// `average_price` (measured 2026-09-20).
fn snapshot(row: &RawOrder) -> Result<OrderSnapshot, BrokerageError> {
    let side = side_of(&row.order_id, &row.side)?;
    let stated = filled_of(row)?;
    let filled = stated.unwrap_or_default();
    let executions = cumulative(
        &row.order_id,
        filled,
        row.average_price.as_deref(),
        &row.executions,
        row.last_transaction_at.as_deref(),
    )?;
    // A dollar-based row may state no `quantity`: it asked no share count.
    let qty = row
        .quantity
        .as_deref()
        .map(|raw| decimal(raw, "quantity"))
        .transpose()?;
    let state = terminal_word(
        &row.order_id,
        book_word(&row.state, filled > Decimal::ZERO),
        filled,
        qty,
        !executions.is_empty(),
    )?;
    Ok(OrderSnapshot {
        order_id: row.order_id.clone(),
        native_id: Some(row.order_id.clone()),
        // Listed rows echo the venue's own `ref_id`, never the one sent.
        ref_id: None,
        asked: qty.map(|qty| Asked {
            symbol: row.symbol.clone(),
            side,
            qty,
            limit: None,
            stop: None,
            tif: None,
            group: Vec::new(),
            algo: None,
            volatility: None,
            effect: None,
            legs: Vec::new(),
            net: None,
            fixed: None,
        }),
        cancelable: WORKING_STATES.contains(&row.state.as_str()),
        state,
        legs: vec![LegState {
            instrument_id: row.symbol.clone(),
            side,
            executions,
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: stated,
            limit: None,
        }],
        why: None,
    })
}

/// One position row -> the neutral position, or `None` for a row the venue reports
/// flat.
fn position(row: &RawPosition) -> Result<Option<InstrumentPosition>, BrokerageError> {
    let quantity = decimal(&row.quantity, "quantity")?;
    if quantity == Decimal::ZERO {
        return Ok(None);
    }
    Ok(Some(InstrumentPosition {
        instrument_id: row.symbol.clone(),
        side_quantity: quantity,
        avg_entry_price: row
            .average_buy_price
            .as_deref()
            .map(|price| decimal(price, "average_buy_price"))
            .transpose()?,
        current_price: None,
    }))
}

/// What this venue trades, as `place_order` sends it. Free-standing so the
/// coverage map can read it without a credential (declared, never
/// probed). Each shape is the tool's own `inputSchema`
/// (the vendor's `tools/list`).
#[must_use]
pub fn robinhood_agentic_capabilities() -> CapabilityMatrix {
    use OrderWord::{Limit, Market, Oco, Stop, StopLimit};
    let kinds = vec![Market, Limit, Stop, StopLimit];
    CapabilityMatrix {
        equity: AssetCapability {
            trade: true,
            // Bars at every interval `Interval` names.
            data: true,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                // `place_advanced_order`: the pair over a held position.
                kinds: [&kinds[..], &[Oco]].concat(),
                tifs: vec![TifWord::Day, TifWord::Gtc],
                sessions: SessionSet::all(),
                // `dollar_amount` on a market buy; a decimal `quantity` on a
                // regular-hours market.
                notional: true,
                fractional: true,
                // Long only: a sell is bounded by what is held.
                short: Tri::No,
                ..OrderCoverage::default()
            },
        },
        // `place_option_order`: whole contracts, `gfd`/`gtc`; 1 to 4 legs, a
        // spread a limit at its net, opening more than one leg at option level 3
        // on a margin or limited-margin account (the tool's description,
        // 2026-12-17; refused at place on 2026-11-19, not walked since). The
        // regular session and the 24h one, never the extended one; outside
        // regular hours, a limit on an index chain the venue enabled, else the
        // venue refuses; a leg's `position_effect: open` on a sell writes the
        // contract.
        // An index underlying's contracts sit on every chain its `get_option_chains`
        // lists for the expiry (`SPX`/`SPXW`, `NDX`/`NDXP`, `RUT`/`RUTW`).
        option: AssetCapability {
            trade: true,
            data: true,
            multi_leg: true,
            index_underlyings: true,
            orders: OrderCoverage {
                kinds: kinds.clone(),
                tifs: vec![TifWord::Day, TifWord::Gtc],
                sessions: SessionSet {
                    extended: false,
                    ..SessionSet::all()
                },
                short: Tri::Yes,
                ..OrderCoverage::default()
            },
        },
        // `place_crypto_order`: `stop_loss` is the stop, `gfd` a stop's alone,
        // `dollar_amount` or a coin `quantity`, a sell bounded by what is held.
        crypto: AssetCapability {
            trade: true,
            data: false,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds,
                tifs: vec![TifWord::Day, TifWord::Gtc],
                sessions: SessionSet::none(),
                notional: true,
                fractional: true,
                short: Tri::No,
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

/// An equity pair rests as the venue's OCO over a held position, one deep (a
/// floor: the ceiling is unmeasured); no other class rests a pair.
/// `resting_protective` stays undeclared — a standalone stop is a different fact
/// and nobody measured it here.
#[must_use]
pub fn robinhood_agentic_protection() -> ProtectionMatrix {
    let none = ProtectionCapability {
        native_bracket: NativeBracket::None,
        bracket_depth: None,
        oco: false,
        ..ProtectionCapability::default()
    };
    ProtectionMatrix {
        equity: ProtectionCapability {
            native_bracket: NativeBracket::PairOnPosition,
            bracket_depth: Some(1),
            oco: true,
            ..ProtectionCapability::default()
        },
        option: none,
        future: none,
        crypto: none,
        future_option: none,
    }
}

/// The ET clock an order's session word is named off.
fn now_et() -> Result<jiff::ZonedDateTime, BrokerageError> {
    taji_plugin::clock::now().in_tz(ET_ZONE).map_err(|e| {
        BrokerageError::Provider(format!(
            "robinhood-agentic: no {ET_ZONE} clock to name the order's session with: {e}"
        ))
    })
}

impl ExecutionOps for RhAgenticBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        robinhood_agentic_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        robinhood_agentic_protection()
    }

    /// Places send `intent.intent_id` as `ref_id` for upstream dedup, but
    /// listed rows state the venue's own `ref_id`, never the one sent (measured
    /// 2026-11-20), so no ref is echoable.
    fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
        None
    }

    fn place_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let intent = intent.clone();
        Box::pin(async move { self.place_impl(&intent, now_et()?).await })
    }

    fn preview_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderPreview, BrokerageError>> + Send + '_>> {
        let intent = intent.clone();
        Box::pin(async move { self.preview_impl(&intent, now_et()?).await })
    }

    fn exercise(
        &self,
        _token: &str,
        req: &ExerciseRequest,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let req = req.clone();
        Box::pin(async move { self.exercise_impl(&req).await })
    }

    fn order_status(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            self.find(&order_id).await?.ok_or_else(|| {
                BrokerageError::NotFound(format!("robinhood-agentic lists no order {order_id}"))
            })
        })
    }

    /// Every order created at or after `since` on every book: each tool's
    /// `created_at_gte`, the one lower bound all take. An OCO's legs are listed
    /// as its own, never again as equity orders.
    fn orders_since(
        &self,
        _token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        let account = account.to_string();
        Box::pin(async move {
            self.check_account(&account)?;
            let groups = self.advanced_groups(None, Some(since)).await?;
            let since = since.to_string();
            let equity = self
                .session
                .orders(&self.venue_account, None, None, Some(&since))
                .await
                .map_err(read_failure)?;
            let legs: std::collections::HashSet<&str> =
                groups.iter().flat_map(advanced::Group::leg_ids).collect();
            let mut rows = equity
                .iter()
                .filter(|row| !legs.contains(row.order_id.as_str()))
                .map(snapshot)
                .collect::<Result<Vec<_>, _>>()?;
            for group in &groups {
                rows.push(self.pair(group, &equity).await?);
            }
            rows.extend(self.option_orders(None, Some(&since)).await?);
            if self.crypto_account.is_some() {
                rows.extend(self.crypto_orders(None, Some(&since)).await?);
            }
            Ok(rows)
        })
    }

    fn positions(
        &self,
        _token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let account = account.to_string();
        Box::pin(async move {
            self.check_account(&account)?;
            let mut held = self
                .session
                .positions(&self.venue_account)
                .await
                .map_err(read_failure)?
                .iter()
                .filter_map(|row| position(row).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            held.extend(self.option_positions().await?);
            if self.crypto_account.is_some() {
                held.extend(self.crypto_positions().await?);
            }
            Ok(held)
        })
    }

    fn cancel_order(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            self.within_call("cancel_order", self.cancel_impl(&order_id))
                .await
        })
    }
}

/// The venue's own word for the session an order is sent into (`market_hours`;
/// on the wire the body's `extended_hours`
/// bool is just `market_hours != "regular_hours"`).
///
/// `H24` is the venue's 24 Hour Market; `Extended` is its session from
/// 07:00 ET to the day's extended close (20:00, 17:00 on a half day) on a
/// session day, and `None` outside it, where the venue would read the word as
/// a session that is shut.
fn venue_session(session: EquitySession, now_et: jiff::ZonedDateTime) -> Option<&'static str> {
    match session {
        EquitySession::Regular => Some("regular_hours"),
        EquitySession::H24 => Some("all_day_hours"),
        // Schwab's pre- and post-market alone; the venue has no such word.
        EquitySession::Pre | EquitySession::Post => None,
        EquitySession::Extended => {
            let date = chrono::NaiveDate::from_ymd_opt(
                i32::from(now_et.year()),
                u32::try_from(now_et.month()).ok()?,
                u32::try_from(now_et.day()).ok()?,
            )?;
            let (_, close) = taji_plugin::vendor::types::ExchangeCalendar::eth_bounds(
                taji_plugin::vendor::types::UsEquitiesCalendar::INSTANCE,
                date,
            )?;
            let now = chrono::NaiveTime::from_hms_opt(
                u32::try_from(now_et.hour()).ok()?,
                u32::try_from(now_et.minute()).ok()?,
                0,
            )?;
            let open = chrono::NaiveTime::from_hms_opt(7, 0, 0)?;
            (open..close).contains(&now).then_some("extended_hours")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cancel or review answered 403 is no proven rejection: `Provider`.
    #[test]
    fn an_order_call_refused_login_is_no_rejection() {
        assert!(matches!(
            order_failure(super::super::session::login_refused()),
            BrokerageError::Provider(_)
        ));
    }

    use taji_plugin::vendor::brokerage::EquitySession;
    use taji_plugin::vendor::brokerage::InstrumentClass;

    /// The venue holds no pair on an entry: a bracket is refused here, and
    /// the kernel places its entry plain and seats the pair once it is done.
    #[test]
    fn a_bracket_kind_is_still_refused_at_place() {
        use taji_plugin::vendor::brokerage::intent::{OcaMode, Stop, Tranche};
        let exit = |take: &str| Tranche {
            qty: Decimal::from(5),
            take: Some(take.parse().expect("a price")),
            stop: Stop {
                price: Decimal::from(90),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        for (exits, words) in [
            (
                vec![exit("120")],
                "robinhood-agentic does not place equity bracket",
            ),
            (vec![exit("120"), exit("130")], "multi_bracket"),
        ] {
            let mut intent = equity(
                Side::Buy,
                Exec::Limit(Decimal::from(100)),
                Tif::Gtc,
                Decimal::from(5 * exits.len()),
                None,
                None,
            );
            if let OrderKind::Order { exits: at, .. } = &mut intent.kind {
                *at = exits;
            }
            assert!(
                matches!(book_of(&intent.kind), Err(BrokerageError::Unsupported(w)) if w == words),
                "{:?}",
                book_of(&intent.kind)
            );
        }
    }

    /// A Thursday wall-clock instant in ET, `HH:MM`.
    fn thursday(at: &str) -> jiff::ZonedDateTime {
        format!("2026-09-17T{at}:00[{ET_ZONE}]")
            .parse()
            .expect("an ET instant")
    }

    /// A PFE equity intent on the fake live row, priced at 100.
    fn equity(
        side: Side,
        exec: Exec,
        tif: Tif,
        qty: Decimal,
        notional: Option<Decimal>,
        effect: Option<PositionIntentEffect>,
    ) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "robinhood_live_999000008".to_string(),
            source: taji_plugin::vendor::brokerage::OrderSource::Agent("claude".to_string()),
            ref_price: Decimal::from(100),
            ref_price_asof: "2026-09-22T14:30:00Z".parse().expect("an instant"),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "PFE".to_string(),
                },
                side,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif,
                session: EquitySession::Regular,
                notional,
                effect,
                constraints: None,
                chase: None,
            },
        }
    }

    /// Long only: an effect that states what the side already does sends the
    /// same order as no effect at all (one intent id, so one `ref_id`).
    fn assert_sends_the_plain_order(side: Side, effect: PositionIntentEffect) {
        let account = AccountRef::new("RH1EXAMPLE01").expect("a fake number");
        let px = Decimal::from(100);
        let with = equity(
            side,
            Exec::Limit(px),
            Tif::Day,
            Decimal::ONE,
            None,
            Some(effect),
        );
        let plain = OrderIntent {
            intent_id: with.intent_id,
            ..equity(side, Exec::Limit(px), Tif::Day, Decimal::ONE, None, None)
        };
        let (order, _) = equity_order(&account, &with, thursday("10:00"))
            .expect("an effect the side already states");
        let (plain, _) =
            equity_order(&account, &plain, thursday("10:00")).expect("the plain order");
        assert_eq!(order, plain);
    }

    #[test]
    fn a_sell_that_closes_the_long_sends_the_plain_sell() {
        assert_sends_the_plain_order(Side::Sell, PositionIntentEffect::Close);
    }

    #[test]
    fn a_buy_that_opens_is_the_plain_buy() {
        assert_sends_the_plain_order(Side::Buy, PositionIntentEffect::Open);
    }

    /// A `24h` limit is the venue's 24 Hour Market order, `all_day_hours`,
    /// whatever the hour it is sent.
    #[test]
    fn a_24h_limit_is_the_all_day_hours_order() {
        let account = AccountRef::new("RH1EXAMPLE01").expect("a fake number");
        let px = Decimal::from(100);
        let mut intent = equity(
            Side::Buy,
            Exec::Limit(px),
            Tif::Day,
            Decimal::ONE,
            None,
            None,
        );
        if let OrderKind::Order { session, .. } = &mut intent.kind {
            *session = EquitySession::H24;
        }
        let want = EquityOrder::new(
            account.clone(),
            intent.intent_id,
            "PFE",
            EquitySide::Buy,
            EquitySize::Shares(Decimal::ONE),
            EquityKind::Limit(px),
            EquityTif::Gfd,
            EquityHours::AllDay,
        )
        .expect("the order");
        for at in ["03:00", "10:00", "21:00"] {
            let (order, _) = equity_order(&account, &intent, thursday(at)).expect("the order");
            assert_eq!(order, want, "{at}");
        }
    }

    /// The placed order's snapshot carries the venue's order id as its native id.
    #[test]
    fn an_acked_place_carries_the_venue_id_as_its_native_id() {
        let account = AccountRef::new("RH1EXAMPLE01").expect("a fake number");
        let intent = equity(
            Side::Buy,
            Exec::Limit(Decimal::ONE),
            Tif::Day,
            Decimal::ONE,
            None,
            None,
        );
        let (_, snapshot) = equity_order(&account, &intent, thursday("10:00")).expect("the order");
        let placed = acked(snapshot, "rh-ord-1".into(), "queued".into());
        assert_eq!(placed.native_id.as_deref(), Some("rh-ord-1"));
    }

    fn saturday_noon() -> jiff::ZonedDateTime {
        format!("2026-09-19T12:00:00[{ET_ZONE}]")
            .parse()
            .expect("an ET instant")
    }

    /// Each session is the venue's word by name; `Extended` only inside its
    /// 07:00–20:00 ET weekday window.
    #[test]
    fn the_session_word_is_the_venues_by_name() {
        use EquitySession::{Extended, H24, Regular};
        for at in ["06:59", "07:00", "18:30", "20:00", "23:00"] {
            let t = || thursday(at);
            assert_eq!(venue_session(Regular, t()), Some("regular_hours"), "{at}");
            assert_eq!(venue_session(H24, t()), Some("all_day_hours"), "{at}");
        }
        for at in ["07:00", "18:30", "19:59"] {
            assert_eq!(
                venue_session(Extended, thursday(at)),
                Some("extended_hours")
            );
        }
        for at in ["06:59", "20:00", "23:00"] {
            assert_eq!(venue_session(Extended, thursday(at)), None, "{at}");
        }
        assert_eq!(venue_session(Extended, saturday_noon()), None);
        assert_eq!(venue_session(H24, saturday_noon()), Some("all_day_hours"));
        assert_eq!(
            venue_session(Regular, saturday_noon()),
            Some("regular_hours")
        );
    }

    /// The calendar bounds `Extended`: a weekday holiday is shut all day, and
    /// a half day's extended session ends at 17:00 ET.
    #[test]
    fn extended_follows_the_session_calendar() {
        let at = |day: &str, time: &str| -> jiff::ZonedDateTime {
            format!("{day}T{time}:00[{ET_ZONE}]")
                .parse()
                .expect("an ET instant")
        };
        // Thanksgiving, then the half day after it.
        assert_eq!(
            venue_session(EquitySession::Extended, at("2026-11-26", "10:00")),
            None
        );
        for time in ["07:00", "13:30", "16:59"] {
            assert_eq!(
                venue_session(EquitySession::Extended, at("2026-11-27", time)),
                Some("extended_hours"),
                "{time}"
            );
        }
        assert_eq!(
            venue_session(EquitySession::Extended, at("2026-11-27", "17:00")),
            None
        );
    }

    /// The plan gate reads this: an equity pair rests as the venue's OCO over a
    /// held position, nothing else rests, and the adapter trades its three books
    /// and no future.
    #[test]
    fn the_adapter_declares_an_equity_pair_on_position_and_serves_bars() {
        let caps = robinhood_agentic_capabilities();
        assert!(caps.get(InstrumentClass::Equity).trade);
        assert!(caps.get(InstrumentClass::Equity).data);
        assert!(caps.get(InstrumentClass::Equity).orders.notional);
        assert!(
            caps.get(InstrumentClass::Equity)
                .orders
                .kinds
                .contains(&OrderWord::Oco)
        );
        assert!(
            !caps
                .get(InstrumentClass::Equity)
                .orders
                .kinds
                .contains(&OrderWord::Bracket),
            "no entry carries a pair"
        );
        assert!(caps.get(InstrumentClass::Option).trade);
        assert!(caps.get(InstrumentClass::Option).multi_leg);
        assert!(
            !caps
                .get(InstrumentClass::Option)
                .orders
                .kinds
                .contains(&OrderWord::Oco)
        );
        assert!(caps.get(InstrumentClass::Option).index_underlyings);
        assert!(caps.get(InstrumentClass::Crypto).trade);
        assert_eq!(caps.get(InstrumentClass::Crypto).orders.short, Tri::No);
        assert!(!caps.get(InstrumentClass::Future).trade);
        let declared = robinhood_agentic_protection();
        let equity = declared.get(InstrumentClass::Equity);
        assert_eq!(equity.native_bracket, NativeBracket::PairOnPosition);
        assert_eq!(equity.bracket_depth, Some(1));
        assert!(equity.oco);
        assert_eq!(
            equity.resting_protective,
            taji_plugin::vendor::brokerage::RestingProtective::Unverified
        );
        for class in [
            InstrumentClass::Option,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
        ] {
            let cell = declared.get(class);
            assert_eq!(cell.native_bracket, NativeBracket::None, "{class:?}");
            assert_eq!(cell.bracket_depth, None, "{class:?}");
            assert!(!cell.oco, "{class:?}");
        }
    }

    /// Robinhood's equity declaration through the residency compile: an
    /// Order-anchored bracket's entry goes plain with nothing seated, and a
    /// Position-anchored plan seats its one pair.
    #[test]
    fn an_entrys_pair_is_supervised_and_a_held_positions_pair_seats() {
        use taji_plugin::vendor::brokerage::residency::{compile, entry_order};
        use taji_plugin::vendor::brokerage::{
            ExitPlan, PlanAnchor, PositionStructure, ResidencyCtx, Tier, Tranche,
        };
        let cap = *robinhood_agentic_protection().get(InstrumentClass::Equity);
        let ctx = ResidencyCtx {
            class: InstrumentClass::Equity,
            structure: PositionStructure::SingleLeg,
            placement_et_min: Some(600),
        };
        let cents = |n: i64| Decimal::new(n, 2);
        let plan = |anchor| {
            ExitPlan::from_tranches(
                anchor,
                Side::Buy,
                Decimal::ONE,
                vec![
                    Tranche::take("tp1", Decimal::from(5), cents(21_400), cents(20_900)),
                    Tranche::runner("run", Decimal::from(5), cents(20_800)),
                ],
            )
            .expect("a conserving plan")
        };
        let entry = plan(PlanAnchor::Order {
            qty: Decimal::from(10),
        });
        let split = compile(&entry, &cap, &ctx);
        assert_eq!(split.tier, Tier::NativePair);
        assert!(split.native_pairs.is_empty(), "{split:?}");
        let order = entry_order(
            &entry,
            &split,
            "AAPL",
            Exec::Limit(cents(21_000)),
            Tif::Day,
            Some(EquitySession::Regular),
        )
        .expect("an equity plan spells")
        .expect("an order-anchored plan enters");
        assert_eq!(order.kind.word(), OrderWord::Limit, "{order:?}");

        let held = plan(PlanAnchor::Position {
            qty: Decimal::from(10),
        });
        let split = compile(&held, &cap, &ctx);
        let seated: Vec<_> = split
            .native_pairs
            .iter()
            .map(|seat| seat.tranche_id.as_str())
            .collect();
        assert_eq!(seated, ["tp1"], "one deep: the runner's stop is supervised");
    }

    /// A row the venue reports flat is dropped; a held one carries the venue's own
    /// sign and its average cost, unknown while the venue reconciles it.
    #[test]
    fn a_position_decodes_and_a_flat_row_is_dropped() {
        let row = |qty: &str| RawPosition {
            symbol: "AAPL".to_string(),
            quantity: qty.to_string(),
            average_buy_price: Some("189.00".to_string()),
        };
        assert_eq!(position(&row("0.00000000")).expect("flat"), None);
        let held = position(&row("2")).expect("decodes").expect("held");
        assert_eq!(held.instrument_id, "AAPL");
        assert_eq!(held.side_quantity, Decimal::from(2));
        assert_eq!(held.avg_entry_price, Some(Decimal::from(189)));
        assert!(position(&row("two")).is_err(), "a bad number is loud");
        let unknown = RawPosition {
            average_buy_price: None,
            ..row("2")
        };
        let held = position(&unknown).expect("decodes").expect("held");
        assert_eq!(held.avg_entry_price, None);
        let bad = RawPosition {
            average_buy_price: Some("n/a".to_string()),
            ..row("2")
        };
        assert!(
            position(&bad).is_err(),
            "a present non-decimal basis is loud"
        );
    }

    /// A working row is cancelable, a terminal one is not, and an unknown state
    /// reads as terminal rather than inviting a cancel the venue would refuse.
    #[test]
    fn an_order_row_carries_the_venues_own_state_and_a_closed_working_set() {
        let row = |state: &str| RawOrder {
            order_id: "ord-1".to_string(),
            state: state.to_string(),
            symbol: "AAPL".to_string(),
            side: "buy".to_string(),
            quantity: Some("1".to_string()),
            cumulative_quantity: None,
            average_price: None,
            last_transaction_at: None,
            price: None,
            stop_price: None,
            order_type: None,
            trigger: None,
            time_in_force: None,
            created_at: None,
            ref_id: None,
            dollars: None,
            executions: Vec::new(),
        };
        for working in WORKING_STATES {
            assert!(snapshot(&row(working)).expect("decodes").cancelable);
        }
        for done in ["filled", "cancelled", "rejected", "something_new"] {
            let snap = snapshot(&row(done)).expect("decodes");
            assert!(!snap.cancelable, "{done}");
            assert_eq!(snap.state, done, "the venue's own word, verbatim");
        }
        assert!(
            snapshot(&row("filled")).expect("decodes").legs[0]
                .executions
                .is_empty(),
            "a row stating no aggregates books nothing"
        );
        let unknown_side = RawOrder {
            side: "short".to_string(),
            ..row("filled")
        };
        assert!(snapshot(&unknown_side).is_err());
    }

    /// A fill with no `average_price` is priced from the row's own executions when
    /// they sum to the fill, still as the one cumulative execution under the order
    /// id; the venue's own average wins where it states one.
    #[test]
    fn an_unpriced_fill_is_priced_from_its_executions() {
        let fill = |price: &str, quantity: &str| RawFill {
            price: price.to_string(),
            quantity: quantity.to_string(),
        };
        let row = |average: Option<&str>, fills: Vec<RawFill>| RawOrder {
            order_id: "ord-1".to_string(),
            state: "filled".to_string(),
            symbol: "AAPL".to_string(),
            side: "buy".to_string(),
            quantity: Some("3".to_string()),
            cumulative_quantity: Some("3".to_string()),
            average_price: average.map(str::to_string),
            executions: fills,
            last_transaction_at: None,
            price: None,
            stop_price: None,
            order_type: None,
            trigger: None,
            time_in_force: None,
            created_at: None,
            ref_id: None,
            dollars: None,
        };
        let books = snapshot(&row(None, vec![fill("10.00", "1"), fill("13.00", "2")]))
            .expect("decodes")
            .legs
            .remove(0)
            .executions;
        assert_eq!(
            books.len(),
            1,
            "one cumulative row, never one per execution"
        );
        assert_eq!(books[0].execution_id.as_deref(), Some("ord-1"));
        assert_eq!(books[0].quantity, Decimal::new(3, 0));
        assert_eq!(books[0].price, Decimal::new(12, 0));
        let short = snapshot(&row(None, vec![fill("10.00", "1"), fill("13.00", "1")]))
            .expect("decodes")
            .legs
            .remove(0);
        assert!(short.executions.is_empty(), "executions short of the fill");
        assert_eq!(short.filled, Some(Decimal::new(3, 0)));
        let averaged = snapshot(&row(
            Some("11.00"),
            vec![fill("10.00", "1"), fill("13.00", "2")],
        ))
        .expect("decodes")
        .legs
        .remove(0)
        .executions;
        assert_eq!(averaged[0].price, Decimal::new(1100, 2));
        let json = serde_json::json!({"id": "ord-1", "state": "filled", "symbol": "AAPL",
            "side": "buy", "cumulative_quantity": "3",
            "executions": [{"price": "10.00", "quantity": "1"}, {"price": "13.00", "quantity": "2"}]});
        assert_eq!(
            crate::mcp::calls::order_row("get_equity_orders", &json)
                .expect("decodes")
                .executions,
            vec![fill("10.00", "1"), fill("13.00", "2")]
        );
    }

    /// A cancelled or expired row that filled 2 of 5 keeps its own word and its
    /// fill, as does a dollar-based one with a fill, and is a terminal partial
    /// where its fill is unpriced; one claiming all 5 filled contradicts itself
    /// and is refused.
    #[test]
    fn a_cancelled_row_with_part_filled_keeps_its_word() {
        let row = |state: &str, filled: &str| RawOrder {
            order_id: "ord-1".to_string(),
            state: state.to_string(),
            symbol: "AAPL".to_string(),
            side: "buy".to_string(),
            quantity: Some("5".to_string()),
            cumulative_quantity: Some(filled.to_string()),
            average_price: Some("120.00".to_string()),
            last_transaction_at: None,
            price: None,
            stop_price: None,
            order_type: None,
            trigger: None,
            time_in_force: None,
            created_at: None,
            ref_id: None,
            dollars: None,
            executions: Vec::new(),
        };
        for state in ["cancelled", "expired"] {
            let snap = snapshot(&row(state, "2")).expect("decodes");
            assert_eq!(snap.state, state);
            assert!(!snap.cancelable, "{state}");
            assert_eq!(snap.legs[0].executions[0].quantity, Decimal::TWO);
            assert!(snapshot(&row(state, "5")).is_err(), "{state}");
            assert_eq!(snapshot(&row(state, "0")).expect("decodes").state, state);
            let unpriced = RawOrder {
                average_price: None,
                ..row(state, "2")
            };
            assert_eq!(
                snapshot(&unpriced).expect("decodes").state,
                TERMINAL_PARTIAL_STATE,
                "{state}"
            );
        }
        let dollars = RawOrder {
            quantity: None,
            ..row("cancelled", "0.4")
        };
        assert_eq!(snapshot(&dollars).expect("decodes").state, "cancelled");
        assert_eq!(
            snapshot(&row("filled", "5")).expect("decodes").state,
            "filled"
        );
    }

    /// A row's leg states its `cumulative_quantity` as the venue's cumulative, at 0 too, and none where the row states
    /// none: a made-up 0 would have stadium reverse the fills it booked.
    #[test]
    fn a_rows_leg_states_its_cumulative_quantity() {
        let leg = |state: &str, filled: Option<&str>| {
            let row = RawOrder {
                order_id: "ord-1".to_string(),
                state: state.to_string(),
                symbol: "AAPL".to_string(),
                side: "buy".to_string(),
                quantity: Some("5".to_string()),
                cumulative_quantity: filled.map(str::to_string),
                average_price: Some("120.00".to_string()),
                last_transaction_at: None,
                price: None,
                stop_price: None,
                order_type: None,
                trigger: None,
                time_in_force: None,
                created_at: None,
                ref_id: None,
                dollars: None,
                executions: Vec::new(),
            };
            snapshot(&row).expect("decodes").legs.remove(0)
        };
        let none = leg("cancelled", Some("0"));
        assert_eq!(none.filled, Some(Decimal::ZERO));
        assert!(none.executions.is_empty());
        let three = leg("partially_filled", Some("3"));
        assert_eq!(three.filled, Some(Decimal::new(3, 0)));
        assert_eq!(three.executions.len(), 1);
        assert_eq!(leg("confirmed", None).filled, None);
    }

    /// `failed`, a word stadium has no terminal for, reads as `rejected`, or as `cancelled` once part of it filled: a
    /// rejected order with a fill halts the account.
    #[test]
    fn a_failed_order_reads_as_finished() {
        let state = |filled: &str| {
            let row = advanced::tests::leg("ord-1", "failed", false, filled);
            let row = crate::mcp::calls::order_row("get_equity_orders", &row).expect("a row");
            snapshot(&row).expect("decodes").state
        };
        assert_eq!(state("0.00000000"), "rejected");
        assert_eq!(state("2"), "cancelled");
    }

    /// A dollar-based row states `dollar_based_amount` and no `quantity`: it asks
    /// no share count, and no quantity is made up for it.
    #[test]
    fn a_dollar_based_row_asks_no_share_count() {
        let row = RawOrder {
            order_id: "ord-1".to_string(),
            state: "confirmed".to_string(),
            symbol: "AAPL".to_string(),
            side: "buy".to_string(),
            quantity: None,
            cumulative_quantity: None,
            average_price: None,
            last_transaction_at: None,
            price: None,
            stop_price: None,
            order_type: None,
            trigger: None,
            time_in_force: None,
            created_at: None,
            ref_id: None,
            dollars: None,
            executions: Vec::new(),
        };
        let snap = snapshot(&row).expect("decodes");
        assert!(snap.asked.is_none(), "{:?}", snap.asked);
        assert!(snap.cancelable);
    }

    /// Listed equity and OCO rows carry Robinhood's own `ref_id`, never the
    /// `intent_id` sent at place: snapshots drop it and `expected_ref` stakes
    /// none, so reconcile never reads the venue's ref as a refId forgery.
    #[tokio::test]
    async fn listed_orders_never_carry_the_venues_own_ref_id() {
        use advanced::tests::{leg, linked, pair};
        let mut equity_row = leg("plain-1", "confirmed", false, "0.00000000");
        equity_row["ref_id"] = serde_json::json!("venue-minted-equity-ref");
        let server = venue(&[
            (
                "get_advanced_orders",
                serde_json::json!({"advanced_orders": [pair("adv-1", Some("confirmed"), [
                    linked(leg("leg-take", "confirmed", false, "0.00000000")),
                    linked(leg("leg-stop", "confirmed", true, "0.00000000")),
                ])]}),
            ),
            (
                "get_equity_orders",
                serde_json::json!({"orders": [equity_row]}),
            ),
            ("get_option_orders", serde_json::json!({"orders": []})),
        ])
        .await;
        let broker = broker_at(&server);
        assert_eq!(broker.expected_ref(&aapl_limit()), None);
        let rows = broker
            .orders_since(
                "",
                "robinhood_live_999000008",
                "2026-09-22T00:00:00Z".parse().expect("an instant"),
            )
            .await
            .expect("listed");
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert_eq!(
                row.ref_id, None,
                "order {} leaked venue ref_id",
                row.order_id
            );
        }
    }

    /// `get_option_orders`: an order with a cancel request pending can still fill.
    #[test]
    fn a_pending_cancel_is_still_working() {
        assert!(WORKING_STATES.contains(&"pending_cancelled"));
    }

    /// Option orders take the regular and the 24h session, not the extended one.
    #[test]
    fn the_option_capability_omits_the_extended_session() {
        let sessions = robinhood_agentic_capabilities().option.orders.sessions;
        assert!(sessions.regular && sessions.h24 && !sessions.extended);
    }

    fn broker_on(session: McpSession) -> RhAgenticBroker {
        let mut broker = RhAgenticBroker::new(
            Arc::new(session),
            AccountRef::new("RH1EXAMPLE01").expect("a fake number"),
            None,
            "robinhood_live_999000008",
        );
        broker.readback_pause = std::time::Duration::ZERO;
        broker
    }

    /// Every attempt refused at connect: nothing left, so no read-back and no
    /// ambiguity.
    #[tokio::test]
    async fn a_place_whose_connection_is_refused_is_not_sent() {
        let broker = broker_on(crate::mcp::session::tests::session_primed(
            taji_brokerage::egress::harness::REFUSED.to_string(),
            std::time::Duration::from_secs(5),
        ));
        let err = broker
            .place_impl(&aapl_limit(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
    }

    fn intent(kind: OrderKind) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "robinhood_live_999000008".to_string(),
            source: taji_plugin::vendor::brokerage::OrderSource::Agent("claude".to_string()),
            ref_price: Decimal::ONE,
            ref_price_asof: "2026-09-22T14:30:00Z".parse().expect("an instant"),
            kind,
        }
    }

    /// A 1-share AAPL buy limit at 11.11, what every read-back row below is asked.
    fn aapl_limit() -> OrderIntent {
        intent(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".to_string(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::new(1111, 2))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        })
    }

    /// A fake venue answering each named tool `data`, and trade approvals off.
    async fn venue(answers: &[(&str, Value)]) -> wiremock::MockServer {
        let server = wiremock::MockServer::start().await;
        crate::mcp::session::tests::mount_grant(&server, "refresh-2").await;
        crate::mcp::session::tests::mount_handshake(&server).await;
        let approvals = (
            "get_trade_approval_setting",
            serde_json::json!({"setting": {"human_must_approve_trades": false}}),
        );
        for (tool, data) in answers.iter().chain([&approvals]) {
            answer(
                &server,
                serde_json::json!({"name": tool}),
                serde_json::json!({"structuredContent": {"data": data}}),
                5,
            )
            .await;
        }
        server
    }

    /// Every `tools/call` whose params hold `params` answers `result`, ahead of
    /// any answer of a larger `priority`.
    async fn answer(server: &wiremock::MockServer, params: Value, result: Value, priority: u8) {
        use wiremock::matchers::{body_partial_json, method, path};
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call", "params": params}),
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": result}),
                ),
            )
            .with_priority(priority)
            .mount(server)
            .await;
    }

    /// Each tool the fake venue was called with, and its arguments.
    async fn calls(server: &wiremock::MockServer) -> Vec<(String, Value)> {
        server
            .received_requests()
            .await
            .expect("the mock records")
            .iter()
            .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .map(|b| {
                (
                    b["params"]["name"].as_str().unwrap_or_default().to_string(),
                    b["params"]["arguments"].clone(),
                )
            })
            .collect()
    }

    fn broker_at(server: &wiremock::MockServer) -> RhAgenticBroker {
        broker_on(crate::mcp::session::tests::session_at(server))
    }

    /// A place answered without its order: the one row matching what was asked
    /// is adopted, though it states the venue's own `ref_id`, not the one sent.
    #[tokio::test]
    async fn an_unread_place_adopts_the_one_row_matching_what_was_asked() {
        let now = taji_plugin::clock::now().to_string();
        let row = |id: &str, price: &str| {
            serde_json::json!({
                "id": id, "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "quantity": "1", "price": price, "created_at": now,
                "ref_id": "a-ref-the-venue-chose",
            })
        };
        let server = venue(&[
            ("place_equity_order", serde_json::json!({})),
            (
                "get_equity_orders",
                serde_json::json!({"orders": [row("ours", "11.11"), row("other", "12.00")]}),
            ),
        ])
        .await;
        let broker = broker_at(&server);
        let placed = broker
            .place_impl(&aapl_limit(), thursday("10:00"))
            .await
            .expect("adopted off the read-back");
        assert_eq!(placed.order_id, "ours");
        assert_eq!(broker.book_hint("ours"), Some(Book::Equity));
    }

    /// Twenty list writes queued on the lane: none is admitted from the moment a
    /// place starts, through its read-back pause and its read-back, until 2 s
    /// after it ends; then all twenty go.
    #[tokio::test]
    async fn the_lane_admits_no_write_during_a_place_or_two_seconds_after() {
        use crate::mcp::calls::{AgentCall, WatchlistChange, WatchlistItems};
        use crate::mcp::session::Lane;
        use taji_plugin::vendor::brokerage::queue::Budget;
        let now = taji_plugin::clock::now().to_string();
        let server = venue(&[
            ("place_equity_order", serde_json::json!({})),
            (
                "get_equity_orders",
                serde_json::json!({"orders": [{
                    "id": "ours", "state": "confirmed", "symbol": "AAPL", "side": "buy",
                    "quantity": "1", "price": "11.11", "created_at": now,
                }]}),
            ),
            ("add_to_watchlist", serde_json::json!({})),
        ])
        .await;
        let mut session = crate::mcp::session::tests::session_at(&server);
        session.lists = Budget::unlimited("rh-agentic-lists");
        session.account = Budget::unlimited("rh-agentic-account");
        let session = Arc::new(session);
        let mut broker = RhAgenticBroker::new(
            Arc::clone(&session),
            AccountRef::new("RH1EXAMPLE01").expect("a fake number"),
            None,
            "robinhood_live_999000008",
        );
        broker.readback_pause = std::time::Duration::from_millis(300);
        // Each admitted write's call, from before to after.
        let admitted = Arc::new(Mutex::new(Vec::new()));
        let writer = tokio::spawn({
            let (admitted, session) = (Arc::clone(&admitted), Arc::clone(&session));
            async move {
                while admitted.lock().expect("unpoisoned").len() < 20 {
                    let at = tokio::time::Instant::now();
                    let add = AgentCall::WatchlistAdd(
                        WatchlistChange::new(
                            "list-1",
                            WatchlistItems::Symbols(vec!["AAPL".to_string()]),
                        )
                        .expect("one item"),
                    );
                    match session.background(add).await {
                        Ok(_) => {
                            let call = (at, tokio::time::Instant::now());
                            admitted.lock().expect("unpoisoned").push(call);
                        }
                        Err(Lane::Busy) => {}
                        Err(e) => panic!("{e:?}"),
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            }
        });
        while admitted.lock().expect("unpoisoned").len() < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let started = tokio::time::Instant::now();
        let placed = broker
            .place_impl(&aapl_limit(), thursday("10:00"))
            .await
            .expect("adopted off the read-back");
        let ended = session.last_order_end().expect("a place ended");
        let quiet_until = ended + std::time::Duration::from_secs(2);
        assert_eq!(placed.order_id, "ours");
        tokio::time::timeout(std::time::Duration::from_secs(10), writer)
            .await
            .expect("all twenty go")
            .expect("the writer ran");
        let admitted = admitted.lock().expect("unpoisoned").clone();
        let shut: Vec<_> = admitted
            .iter()
            .filter(|(from, to)| *from >= started && *to < quiet_until)
            .collect();
        assert!(shut.is_empty(), "{} admitted while shut", shut.len());
        assert!(
            admitted.iter().any(|(_, to)| *to >= quiet_until),
            "none waited"
        );
        let tools: Vec<String> = calls(&server).await.into_iter().map(|(t, _)| t).collect();
        assert_eq!(
            tools.iter().filter(|t| *t == "add_to_watchlist").count(),
            20
        );
        assert!(
            tools.contains(&"get_equity_orders".to_string()),
            "read back"
        );
    }

    /// A place whose order the venue never answers ends at the call's budget, whatever each
    /// request's own timeout.
    #[tokio::test]
    async fn a_place_the_venue_never_answers_ends_at_the_call_budget() {
        use wiremock::matchers::{body_partial_json, method, path};
        let server = venue(&[]).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(serde_json::json!({
                "method": "tools/call", "params": {"name": "place_equity_order"}
            })))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60)),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        let mut broker = broker_at(&server);
        broker.call_budget = std::time::Duration::from_millis(200);
        let err = broker
            .place_impl(&aapl_limit(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains("place_order did not finish")),
            "{err:?}"
        );
    }

    /// Read-back compares stop price, order type (and trigger) and time in
    /// force so an unread stop place never adopts a different stop, a market
    /// order, a stop-limit or another TIF in the same window.
    #[tokio::test]
    async fn readback_distinguishes_stop_price_order_type_and_tif() {
        let now = taji_plugin::clock::now().to_string();
        let stop_intent = intent(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".to_string(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Stop(Decimal::from(95))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        let wrong_rows = vec![
            // Same symbol/side/qty, wrong stop price.
            serde_json::json!({
                "id": "wrong-stop", "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "quantity": "1", "type": "market", "trigger": "stop", "stop_price": "90.00",
                "time_in_force": "gfd", "created_at": now,
            }),
            // Same symbol/side/qty, plain market order (no stop).
            serde_json::json!({
                "id": "market", "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "quantity": "1", "type": "market", "trigger": "immediate",
                "time_in_force": "gfd", "created_at": now,
            }),
            // Same stop price, wrong order type (stop-limit instead of stop-market).
            serde_json::json!({
                "id": "stop-limit", "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "quantity": "1", "type": "limit", "trigger": "stop", "stop_price": "95.00",
                "price": "96.00", "time_in_force": "gfd", "created_at": now,
            }),
            // Same stop price and type, wrong TIF (gtc instead of gfd).
            serde_json::json!({
                "id": "wrong-tif", "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "quantity": "1", "type": "market", "trigger": "stop", "stop_price": "95.00",
                "time_in_force": "gtc", "created_at": now,
            }),
        ];
        // Each mismatched row alone must NOT be adopted.
        for wrong in &wrong_rows {
            let server = venue(&[
                ("place_equity_order", serde_json::json!({})),
                ("get_equity_orders", serde_json::json!({"orders": [wrong]})),
            ])
            .await;
            let err = broker_at(&server)
                .place_impl(&stop_intent, thursday("10:00"))
                .await
                .unwrap_err();
            assert!(
                matches!(err, BrokerageError::AckedUnconfirmed(_)),
                "mismatched row {wrong} must not be adopted, got {err:?}"
            );
        }

        // Add the exact matching row: only it is adopted.
        let mut with_match = wrong_rows;
        with_match.push(serde_json::json!({
            "id": "ours-stop", "state": "confirmed", "symbol": "AAPL", "side": "buy",
            "quantity": "1", "type": "market", "trigger": "stop", "stop_price": "95.00",
            "time_in_force": "gfd", "created_at": now,
        }));
        let one = venue(&[
            ("place_equity_order", serde_json::json!({})),
            (
                "get_equity_orders",
                serde_json::json!({"orders": with_match}),
            ),
        ])
        .await;
        let adopted = broker_at(&one)
            .place_impl(&stop_intent, thursday("10:00"))
            .await
            .expect("the exact stop row is adopted");
        assert_eq!(adopted.order_id, "ours-stop");
    }

    /// A read that fails before a place's send leaves nothing at the venue: not sent, never "may have landed".
    #[tokio::test]
    async fn a_place_whose_read_before_the_send_fails_is_not_sent() {
        let server = venue(&[]).await;
        answer(
            &server,
            serde_json::json!({"name": "get_equity_positions"}),
            serde_json::json!({"isError": true, "content": [{"type": "text", "text": "API error 500: busy"}]}),
            1,
        )
        .await;
        let mut sell = aapl_limit();
        if let OrderKind::Order { side, .. } = &mut sell.kind {
            *side = Side::Sell;
        }
        let err = (broker_at(&server)
            .place_impl(&sell, thursday("10:00"))
            .await)
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        let sent = calls(&server).await;
        assert!(sent.iter().all(|(tool, _)| tool != "place_equity_order"));
    }

    /// An upstream 5xx, 408 or timeout `isError`, or a JSON-RPC internal error,
    /// on a place classifies as `Ambiguous`, so equity reads back (adopting a
    /// match, else `AckedUnconfirmed`); a 4xx refusal is `OrderRejected` as it
    /// stands, any other refusal once the book read back lists no match.
    #[tokio::test]
    async fn a_place_answered_with_an_upstream_5xx_is_error_is_unconfirmed() {
        use wiremock::matchers::{body_partial_json, method, path};
        let is_err = |text: &str| {
            serde_json::json!({
                "isError": true,
                "content": [{"type": "text", "text": text}],
            })
        };
        // 502 and 408 with no matching row on read-back -> AckedUnconfirmed.
        for text in [
            "API error 502: bad gateway",
            "API error 408: request timeout",
            "upstream deadline exceeded",
            "request timed out",
        ] {
            let server = venue(&[("get_equity_orders", serde_json::json!({"orders": []}))]).await;
            answer(
                &server,
                serde_json::json!({"name": "place_equity_order"}),
                is_err(text),
                1,
            )
            .await;
            let err = broker_at(&server)
                .place_impl(&aapl_limit(), thursday("10:00"))
                .await
                .unwrap_err();
            assert!(
                matches!(err, BrokerageError::AckedUnconfirmed(_)),
                "{text} must be AckedUnconfirmed, got {err:?}"
            );
            assert!(
                calls(&server)
                    .await
                    .iter()
                    .any(|(tool, _)| tool == "get_equity_orders"),
                "{text} equity place must consult read-back"
            );
        }

        // An error where the order did land -> adopted off read-back.
        for text in ["API error 502: bad gateway", "something went wrong"] {
            let now = taji_plugin::clock::now().to_string();
            let landed = venue(&[(
                "get_equity_orders",
                serde_json::json!({"orders": [{
                    "id": "landed-1", "state": "confirmed", "symbol": "AAPL", "side": "buy",
                    "quantity": "1", "price": "11.11", "type": "limit", "trigger": "immediate",
                    "time_in_force": "gfd", "created_at": now,
                }]}),
            )])
            .await;
            answer(
                &landed,
                serde_json::json!({"name": "place_equity_order"}),
                is_err(text),
                1,
            )
            .await;
            let adopted = broker_at(&landed)
                .place_impl(&aapl_limit(), thursday("10:00"))
                .await
                .unwrap_or_else(|e| panic!("{text}: not adopted off read-back: {e:?}"));
            assert_eq!(adopted.order_id, "landed-1");
        }

        // A 4xx is OrderRejected with no read-back, a refusal in words alone once the book lists no match.
        let empty = || ("get_equity_orders", serde_json::json!({"orders": []}));
        for (text, book) in [
            ("API error 400: insufficient buying power", None),
            (
                "multi-leg option orders are not available through this tool yet",
                Some(empty()),
            ),
        ] {
            let refused = venue(book.as_slice()).await;
            answer(
                &refused,
                serde_json::json!({"name": "place_equity_order"}),
                is_err(text),
                1,
            )
            .await;
            let err = broker_at(&refused)
                .place_impl(&aapl_limit(), thursday("10:00"))
                .await
                .unwrap_err();
            assert!(
                matches!(err, BrokerageError::OrderRejected(_)),
                "{text} must be OrderRejected, got {err:?}"
            );
            let read_back =
                (calls(&refused).await.iter()).any(|(tool, _)| tool == "get_equity_orders");
            assert_eq!(read_back, book.is_some(), "{text}");
        }

        // A JSON-RPC error (e.g. Invalid params) stays Vendor -> OrderRejected.
        let rpc_refused = venue(&[empty()]).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(serde_json::json!({
                "method": "tools/call",
                "params": {"name": "place_equity_order"},
            })))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "error": {"code": -32602, "message": "Invalid params: bad price"},
                })),
            )
            .with_priority(1)
            .mount(&rpc_refused)
            .await;
        let err = broker_at(&rpc_refused)
            .place_impl(&aapl_limit(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "JSON-RPC error must be OrderRejected, got {err:?}"
        );

        // A JSON-RPC internal error leaves the place's fate unknown: read back.
        let rpc_internal = venue(&[("get_equity_orders", serde_json::json!({"orders": []}))]).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(serde_json::json!({
                "method": "tools/call",
                "params": {"name": "place_equity_order"},
            })))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "error": {"code": -32603, "message": "Internal error"},
                })),
            )
            .with_priority(1)
            .mount(&rpc_internal)
            .await;
        let err = broker_at(&rpc_internal)
            .place_impl(&aapl_limit(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "JSON-RPC -32603 must be AckedUnconfirmed, got {err:?}"
        );
        assert!(
            calls(&rpc_internal)
                .await
                .iter()
                .any(|(tool, _)| tool == "get_equity_orders"),
            "-32603 equity place must consult read-back"
        );
    }

    /// Two identical places inside the read-back window, the second unanswered:
    /// its read-back never adopts the first's already-acked order, so cancelling
    /// it cannot cancel the first.
    #[tokio::test]
    async fn an_unread_place_never_adopts_an_order_already_acked() {
        use wiremock::matchers::{body_partial_json, method, path};
        let now = taji_plugin::clock::now().to_string();
        let row = |id: &str| {
            serde_json::json!({
                "id": id, "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "quantity": "1", "price": "11.11", "type": "limit", "trigger": "immediate",
                "time_in_force": "gfd", "created_at": now,
            })
        };
        for (listed, adopted) in [
            (vec![row("ord-1")], None),
            (vec![row("ord-1"), row("ord-2")], Some("ord-2")),
        ] {
            let server =
                venue(&[("get_equity_orders", serde_json::json!({"orders": listed}))]).await;
            wiremock::Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(serde_json::json!({
                    "method": "tools/call", "params": {"name": "place_equity_order"}
                })))
                .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": {"structuredContent": {
                        "data": {"order": {"id": "ord-1", "state": "confirmed"}},
                    }}}),
                ))
                .up_to_n_times(1)
                .with_priority(1)
                .mount(&server)
                .await;
            answer(
                &server,
                serde_json::json!({"name": "place_equity_order"}),
                serde_json::json!({
                    "isError": true,
                    "content": [{"type": "text", "text": "API error 502: bad gateway"}],
                }),
                2,
            )
            .await;
            let broker = broker_at(&server);
            let first = broker
                .place_impl(&aapl_limit(), thursday("10:00"))
                .await
                .expect("the first place is acked");
            assert_eq!(first.order_id, "ord-1");
            let second = broker.place_impl(&aapl_limit(), thursday("10:00")).await;
            match adopted {
                None => assert!(
                    matches!(second, Err(BrokerageError::AckedUnconfirmed(_))),
                    "{second:?}"
                ),
                Some(id) => assert_eq!(second.expect("adopted").order_id, id),
            }
        }
    }

    fn held_aapl(qty: &str) -> (&'static str, Value) {
        (
            "get_equity_positions",
            serde_json::json!({"positions": [{
                "symbol": "AAPL", "quantity": qty, "average_buy_price": "100.00",
            }]}),
        )
    }

    /// A sell OCO over a held long: reviewed, then placed with the intent's
    /// `ref_id`, both with the tool's own words.
    #[tokio::test]
    async fn an_oco_is_reviewed_then_placed_under_the_intents_ref() {
        let server = venue(&[
            held_aapl("10"),
            (
                "review_advanced_order",
                serde_json::json!({"alert": null, "customer_approval_required": false}),
            ),
            (
                "place_advanced_order",
                // As measured 2026-11-20: the group, its legs by id alone.
                serde_json::json!({"advanced_order": {
                    "id": "adv-1",
                    "contingency_type": "oco",
                    "state": "new",
                    "advanced_order_links": [
                        {"order_id": "leg-1", "is_primary": false},
                        {"order_id": "leg-2", "is_primary": false},
                    ],
                }}),
            ),
        ])
        .await;
        let broker = broker_at(&server);
        let intent = advanced::tests::sell_oco();
        let placed = broker
            .place_impl(&intent, thursday("10:00"))
            .await
            .expect("placed");
        assert_eq!(placed.order_id, "adv-1");
        assert_eq!(broker.book_hint("adv-1"), Some(Book::Advanced));
        let review = serde_json::json!({
            "account_number": "RH1EXAMPLE01",
            "symbol": "AAPL",
            "side": "sell",
            "quantity": "10",
            "take_profit_limit_price": "120",
            "stop_loss_stop_price": "90",
            "time_in_force": "gtc",
            "market_hours": "regular_hours",
        });
        let mut place = review.clone();
        place["ref_id"] = serde_json::json!(intent.intent_id.to_string());
        let sent: Vec<_> = calls(&server)
            .await
            .into_iter()
            .filter(|(tool, _)| tool.ends_with("advanced_order"))
            .collect();
        assert_eq!(
            sent,
            [
                ("review_advanced_order".to_string(), review),
                ("place_advanced_order".to_string(), place),
            ]
        );
    }

    /// A put vertical sold for a credit, and the read that lists its two contracts.
    fn put_spread() -> (OrderIntent, (&'static str, Value)) {
        use taji_plugin::vendor::brokerage::intent::{Instrument, Leg, NetPrice};
        let contract = |id: &str, strike: &str| {
            serde_json::json!({
                "id": id, "chain_symbol": "SPY", "expiration_date": "2026-10-16",
                "type": "put", "strike_price": strike, "state": "active",
                "tradability": "tradable",
            })
        };
        let listed = serde_json::json!({"instruments": [
            contract("put-500", "500.0000"),
            contract("put-495", "495.0000"),
        ]});
        let leg = |occ: &str, side| Leg {
            instrument: Instrument::of_symbol(occ).expect("an OCC symbol"),
            side,
            ratio: 1,
            effect: None,
        };
        let mut intent = advanced::tests::sell_oco();
        intent.kind = OrderKind::Spread {
            legs: vec![
                leg("SPY261016P00500000", Side::Sell),
                leg("SPY261016P00495000", Side::Buy),
            ],
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::new(120, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        (intent, ("get_option_instruments", listed))
    }

    /// Only an equity's refusal is read back, so another order's keeps Robinhood's words and, where they prove
    /// nothing, says to check there first; a 4xx stands alone.
    #[tokio::test]
    async fn an_unproven_refusal_of_an_order_not_read_back_says_to_check_robinhood() {
        let review = serde_json::json!({"alert": null, "customer_approval_required": false});
        let oco = vec![held_aapl("10"), ("review_advanced_order", review)];
        let (spread, listed) = put_spread();
        for (intent, tool, reads) in [
            (advanced::tests::sell_oco(), "place_advanced_order", oco),
            (spread, "place_option_order", vec![listed]),
        ] {
            for (text, unproven) in [
                ("something went wrong", true),
                ("API error 400: insufficient buying power", false),
            ] {
                let server = venue(&reads).await;
                let refused = serde_json::json!({
                    "isError": true, "content": [{"type": "text", "text": text}],
                });
                answer(&server, serde_json::json!({"name": tool}), refused, 1).await;
                let err = (broker_at(&server)
                    .place_impl(&intent, thursday("10:00"))
                    .await)
                    .expect_err("refused");
                let BrokerageError::OrderRejected(why) = &err else {
                    panic!("{tool} {text}: {err:?}")
                };
                assert!(why.contains(text), "{tool}: {why}");
                assert_eq!(why.contains(UNPROVEN), unproven, "{tool}: {why}");
            }
        }
    }

    /// An exercise is read back nowhere either.
    #[tokio::test]
    async fn an_unproven_refusal_of_an_exercise_says_to_check_robinhood() {
        let (intent, listed) = put_spread();
        let server = venue(&[listed]).await;
        let refused = serde_json::json!({
            "isError": true, "content": [{"type": "text", "text": "Something went wrong."}],
        });
        let tool = serde_json::json!({"name": "exercise_option"});
        answer(&server, tool, refused, 1).await;
        let err = broker_at(&server)
            .exercise_impl(&ExerciseRequest {
                account: intent.account,
                contract: "SPY261016P00500000".into(),
                qty: Some(Decimal::ONE),
                action: ExerciseAction::Exercise,
                force: false,
            })
            .await
            .expect_err("refused");
        let BrokerageError::OrderRejected(why) = &err else {
            panic!("{err:?}")
        };
        let said = format!("robinhood-agentic: Something went wrong. {UNPROVEN}");
        assert_eq!(*why, said);
    }

    /// Both contracts resolved to their ids, one `place_option_order` with both legs, the net as `price` and its
    /// `direction`, under the intent's `ref_id`.
    #[tokio::test]
    async fn a_spread_is_placed_as_one_order_of_its_legs() {
        let (intent, listed) = put_spread();
        let server = venue(&[
            listed,
            (
                "place_option_order",
                serde_json::json!({"order": {"id": "opt-1", "state": "queued"}}),
            ),
        ])
        .await;
        let broker = broker_at(&server);
        let placed = broker
            .place_impl(&intent, thursday("10:00"))
            .await
            .expect("placed");
        assert_eq!(placed.order_id, "opt-1");
        assert_eq!(placed.legs.len(), 2);
        let sent: Vec<_> = calls(&server)
            .await
            .into_iter()
            .filter(|(tool, _)| tool == "place_option_order")
            .collect();
        assert_eq!(
            sent,
            [(
                "place_option_order".to_string(),
                serde_json::json!({
                    "account_number": "RH1EXAMPLE01",
                    "legs": [
                        {"option_id": "put-500", "side": "sell", "position_effect": "open",
                         "ratio_quantity": 1},
                        {"option_id": "put-495", "side": "buy", "position_effect": "open",
                         "ratio_quantity": 1},
                    ],
                    "quantity": "1",
                    "type": "limit",
                    "price": "1.2",
                    "direction": "credit",
                    "time_in_force": "gfd",
                    "market_hours": "regular_hours",
                    "ref_id": intent.intent_id.to_string(),
                }),
            )]
        );
    }

    /// A review's alert refuses the place, which never leaves.
    #[tokio::test]
    async fn an_oco_the_review_alerts_on_is_not_placed() {
        let server = venue(&[
            held_aapl("10"),
            (
                "review_advanced_order",
                serde_json::json!({"alert": {
                    "alert_type": "EQUITY_MAX_SELL_SHARES_EXCEEDED",
                    "alert_name": "equity_max_sell_shares_exceeded",
                    "alert_details": {"instrumentSymbol": "AAPL", "sharesCanSell": "0"},
                }}),
            ),
        ])
        .await;
        let err = broker_at(&server)
            .place_impl(&advanced::tests::sell_oco(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::OrderRejected(text) if text.contains("EQUITY_MAX_SELL_SHARES_EXCEEDED")),
            "{err:?}"
        );
        assert!(
            !calls(&server)
                .await
                .iter()
                .any(|(tool, _)| tool == "place_advanced_order")
        );
    }

    /// A review that timed out placed nothing: `NotSent`, no order to reconcile, and no place follows.
    #[tokio::test]
    async fn an_oco_whose_review_times_out_is_not_sent() {
        let server = venue(&[held_aapl("10")]).await;
        answer(
            &server,
            serde_json::json!({"name": "review_advanced_order"}),
            serde_json::json!({"isError": true, "content": [
                {"type": "text", "text": "request timed out"}]}),
            1,
        )
        .await;
        let err = broker_at(&server)
            .place_impl(&advanced::tests::sell_oco(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        assert!(
            !calls(&server)
                .await
                .iter()
                .any(|(tool, _)| tool == "place_advanced_order")
        );
    }

    /// `tool` answers `reply`, ahead of any other answer.
    async fn answers(server: &wiremock::MockServer, tool: &str, reply: wiremock::ResponseTemplate) {
        use wiremock::matchers::{body_partial_json, method, path};
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(serde_json::json!({
                "method": "tools/call", "params": {"name": tool}
            })))
            .respond_with(reply)
            .with_priority(1)
            .mount(server)
            .await;
    }

    /// A review places nothing, so one the venue answered with a 5xx or a 401 left no order.
    #[tokio::test]
    async fn an_oco_whose_review_fails_is_not_sent() {
        for status in [503, 401] {
            let server = venue(&[held_aapl("10")]).await;
            let failed = wiremock::ResponseTemplate::new(status);
            answers(&server, "review_advanced_order", failed).await;
            let err = broker_at(&server)
                .place_impl(&advanced::tests::sell_oco(), thursday("10:00"))
                .await
                .unwrap_err();
            assert!(
                matches!(err, BrokerageError::NotSent(_)),
                "{status} {err:?}"
            );
            let sent = calls(&server).await;
            assert!(!sent.iter().any(|(t, _)| t == "place_advanced_order"));
        }
    }

    /// A read before the send that stalls past the call's budget sent nothing.
    #[tokio::test]
    async fn a_place_whose_read_before_the_send_stalls_is_not_sent() {
        let server = venue(&[]).await;
        let stalled =
            wiremock::ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60));
        answers(&server, "get_equity_positions", stalled).await;
        let mut sell = aapl_limit();
        if let OrderKind::Order { side, .. } = &mut sell.kind {
            *side = Side::Sell;
        }
        let mut broker = broker_at(&server);
        broker.call_budget = std::time::Duration::from_millis(400);
        let err = broker
            .place_impl(&sell, thursday("10:00"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        let sent = calls(&server).await;
        assert!(!sent.iter().any(|(t, _)| t == "place_equity_order"));
    }

    /// A contract the venue does not list ends the place before its send.
    #[tokio::test]
    async fn a_place_of_an_unlisted_option_is_not_sent() {
        let server = venue(&[(
            "get_option_instruments",
            serde_json::json!({"instruments": []}),
        )])
        .await;
        let mut buy = aapl_limit();
        if let OrderKind::Order {
            instrument, effect, ..
        } = &mut buy.kind
        {
            *instrument = Instrument::of_symbol("AAPL261218C00200000").expect("an option");
            *effect = Some(PositionIntentEffect::Open);
        }
        let err = broker_at(&server)
            .place_impl(&buy, thursday("10:00"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        let sent = calls(&server).await;
        assert!(!sent.iter().any(|(t, _)| t == "place_option_order"));
    }

    /// A dollar buy with a lost answer adopts the row of its own dollars alone.
    #[tokio::test]
    async fn a_dollar_buys_read_back_compares_its_dollars() {
        let now = taji_plugin::clock::now().to_string();
        let row = |id: &str, dollars: &str| {
            serde_json::json!({"id": id, "state": "confirmed", "symbol": "AAPL", "side": "buy",
                "type": "market", "quantity": null,
                "dollar_based_amount": {"amount": dollars}, "created_at": now})
        };
        let mut buy = aapl_limit();
        if let OrderKind::Order {
            entry,
            qty,
            notional,
            ..
        } = &mut buy.kind
        {
            *entry = Some(Exec::Market);
            *qty = Decimal::ZERO;
            *notional = Some(Decimal::new(50, 0));
        }
        for (rows, adopted) in [
            (vec![row("other", "75.00")], None),
            (
                vec![row("other", "75.00"), row("ours", "50.00")],
                Some("ours"),
            ),
        ] {
            let server = venue(&[
                ("place_equity_order", serde_json::json!({})),
                ("get_equity_orders", serde_json::json!({"orders": rows})),
            ])
            .await;
            match (
                broker_at(&server).place_impl(&buy, thursday("10:00")).await,
                adopted,
            ) {
                (Ok(placed), Some(id)) => assert_eq!(placed.order_id, id),
                (Err(BrokerageError::AckedUnconfirmed(_)), None) => {}
                (other, _) => panic!("{other:?}"),
            }
        }
    }

    /// Long only: a sell OCO over more than is held never reaches the review.
    #[tokio::test]
    async fn an_oco_over_more_than_is_held_is_refused() {
        let server = venue(&[held_aapl("5")]).await;
        let err = broker_at(&server)
            .place_impl(&advanced::tests::sell_oco(), thursday("10:00"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Unsupported(_)), "{err:?}");
        assert!(
            !calls(&server)
                .await
                .iter()
                .any(|(tool, _)| tool.ends_with("advanced_order"))
        );
    }

    /// An OCO's legs are its own: listed once, under the pair, never again as
    /// equity orders; a link naming its leg by id alone takes it from the same
    /// equity listing, with no read more; a plain equity order still lists.
    #[tokio::test]
    async fn an_ocos_legs_are_never_listed_twice() {
        use advanced::tests::{by_id, leg, linked, pair};
        let server = venue(&[
            (
                "get_advanced_orders",
                serde_json::json!({"advanced_orders": [pair("adv-1", Some("confirmed"), [
                    linked(leg("leg-take", "confirmed", false, "0.00000000")),
                    by_id("leg-stop"),
                ])]}),
            ),
            (
                "get_equity_orders",
                serde_json::json!({"orders": [
                    leg("leg-take", "confirmed", false, "0.00000000"),
                    leg("leg-stop", "confirmed", true, "0.00000000"),
                    leg("plain-1", "confirmed", false, "0.00000000"),
                ]}),
            ),
            ("get_option_orders", serde_json::json!({"orders": []})),
        ])
        .await;
        let rows = broker_at(&server)
            .orders_since(
                "",
                "robinhood_live_999000008",
                "2026-09-22T00:00:00Z".parse().expect("an instant"),
            )
            .await
            .expect("listed");
        let ids: Vec<_> = rows.iter().map(|row| row.order_id.as_str()).collect();
        assert_eq!(ids, ["plain-1", "adv-1"]);
        let legs: Vec<_> = rows[1]
            .legs
            .iter()
            .map(|leg| leg.order_id.as_deref())
            .collect();
        assert_eq!(legs, [Some("leg-take"), Some("leg-stop")]);
        let asked = calls(&server).await;
        let (_, advanced) = asked
            .iter()
            .find(|(tool, _)| tool == "get_advanced_orders")
            .expect("the pairs were read");
        assert_eq!(advanced["contingency_type"], "oco");
        assert_eq!(advanced["created_at_gte"], "2026-09-22T00:00:00Z");
        let equity_reads = asked
            .iter()
            .filter(|(tool, _)| tool == "get_equity_orders")
            .count();
        assert_eq!(equity_reads, 1, "{asked:?}");
    }

    /// The pairs unread is no listing: the equity rows are not answered alone.
    #[tokio::test]
    async fn an_unread_pair_listing_fails_the_whole_listing() {
        let server = venue(&[
            (
                "get_equity_orders",
                serde_json::json!({"orders": [
                    advanced::tests::leg("plain-1", "confirmed", false, "0.00000000"),
                ]}),
            ),
            ("get_option_orders", serde_json::json!({"orders": []})),
        ])
        .await;
        answer(
            &server,
            serde_json::json!({"name": "get_advanced_orders"}),
            serde_json::json!({"isError": true, "content": [
                {"type": "text", "text": "API error 500: unavailable"},
            ]}),
            1,
        )
        .await;
        let listed = broker_at(&server)
            .orders_since(
                "",
                "robinhood_live_999000008",
                "2026-09-22T00:00:00Z".parse().expect("an instant"),
            )
            .await;
        assert!(listed.is_err(), "{listed:?}");
    }

    /// A pair looked up by its id reads an id-only leg by that leg's id.
    #[tokio::test]
    async fn a_pairs_status_reads_an_id_only_leg_by_its_id() {
        use advanced::tests::{by_id, leg, linked, pair};
        let server = venue(&[
            ("get_equity_orders", serde_json::json!({"orders": []})),
            (
                "get_advanced_orders",
                serde_json::json!({"advanced_orders": [pair("adv-1", Some("confirmed"), [
                    linked(leg("leg-take", "confirmed", false, "0.00000000")),
                    by_id("leg-stop"),
                ])]}),
            ),
        ])
        .await;
        answer(
            &server,
            serde_json::json!({
                "name": "get_equity_orders",
                "arguments": {"order_id": "leg-stop"},
            }),
            serde_json::json!({"structuredContent": {"data": {"orders": [
                leg("leg-stop", "confirmed", true, "0.00000000"),
            ]}}}),
            1,
        )
        .await;
        let snap = broker_at(&server)
            .order_status("", "adv-1")
            .await
            .expect("found");
        assert_eq!(snap.order_id, "adv-1");
        let roles: Vec<_> = snap.legs.iter().map(|leg| leg.role).collect();
        assert_eq!(
            roles,
            [
                Some(taji_plugin::vendor::brokerage::LegRole::Take),
                Some(taji_plugin::vendor::brokerage::LegRole::Stop),
            ]
        );
    }

    /// A pair's id cancels both legs through `cancel_advanced_order`; an equity
    /// id still cancels through `cancel_equity_order`.
    #[tokio::test]
    async fn a_pairs_cancel_is_the_advanced_cancel() {
        use advanced::tests::{leg, linked, pair};
        let server = venue(&[
            ("get_equity_orders", serde_json::json!({"orders": []})),
            (
                "get_advanced_orders",
                serde_json::json!({"advanced_orders": [pair("adv-1", None, [
                    linked(leg("leg-take", "confirmed", false, "0.00000000")),
                    linked(leg("leg-stop", "confirmed", true, "0.00000000")),
                ])]}),
            ),
            (
                "cancel_advanced_order",
                serde_json::json!({"accepted": true}),
            ),
            ("cancel_equity_order", serde_json::json!({"accepted": true})),
        ])
        .await;
        let broker = broker_at(&server);
        broker.cancel_impl("adv-1").await.expect("cancelled");
        broker.remember("ord-1", Book::Equity);
        broker.cancel_impl("ord-1").await.expect("cancelled");
        let cancels: Vec<_> = calls(&server)
            .await
            .into_iter()
            .filter(|(tool, _)| tool.starts_with("cancel_"))
            .map(|(tool, args)| (tool, args["order_id"].clone()))
            .collect();
        assert_eq!(
            cancels,
            [
                (
                    "cancel_advanced_order".to_string(),
                    serde_json::json!("adv-1")
                ),
                (
                    "cancel_equity_order".to_string(),
                    serde_json::json!("ord-1")
                ),
            ]
        );
    }
}
