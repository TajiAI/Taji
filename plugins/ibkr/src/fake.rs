//! A scripted [`Tws`]: what each call answers is set by the test, and every
//! call that changes the venue is recorded. Where the Gateway's own behaviour
//! hides a bug, the fake behaves like it: `reqIds` answers the same id until
//! an order uses it, a completed order carries `order_id` -1 (its `Order`
//! keeps the order id and the client id IB lists, which may be 0), and the
//! open list holds every client's orders.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::time::Duration;

use ibapi::accounts::{AccountSummary, PnL, PnLSingle, Position};
use ibapi::contracts::tick_types::TickType;
use ibapi::contracts::{
    Contract, ContractDescription, ContractDetails, MarketRule, OptionChain, OptionComputation,
    PriceIncrement, SecurityType, SmartComponent, TagValue,
};
use ibapi::market_data::historical::{
    Bar, BarSize, Duration as IbDuration, HistogramEntry, Schedule, TickBidAsk, TickLast,
    WhatToShow,
};
use ibapi::market_data::realtime::{
    Bar as RealtimeBar, DepthMarketDataDescription, MarketDepths, TickTypes,
};
use ibapi::market_data::{MarketDataType, TradingHours};
use ibapi::news::{NewsArticleBody, NewsHeadline, NewsProvider};
use ibapi::notices::Notice;
use ibapi::orders::{
    CompletedOrder, Executions, ExerciseAction, Order, OrderData, OrderState, OrderUpdate, Orders,
    PlaceOrder,
};
use ibapi::scanner::{ScannerData, ScannerSubscription};
use ibapi::wsh::{WshEventData, WshMetadata};
use time::OffsetDateTime;
use tokio::sync::mpsc;

use crate::tws::{OrderEvent, Summary};
use crate::{BatchFut, Frame, Frames, Greeks, IbkrError, Snapshot, Tws, TwsFut};

/// One historical request as the fake heard it; `end` is `None` for a window
/// ending now.
#[derive(Debug, Clone)]
pub struct Asked {
    pub end: Option<OffsetDateTime>,
    pub size: BarSize,
    pub duration: IbDuration,
    pub what: WhatToShow,
    pub hours: TradingHours,
    pub exchange: String,
    pub at: tokio::time::Instant,
}

/// One `(daily, unrealized, realized)` account frame.
pub type PnlFrame = (f64, Option<f64>, Option<f64>);

/// An exercise asked: contract, action, quantity, account and override.
pub type Exercised = (Contract, ExerciseAction, i32, String, bool);

/// The client id the fake connection places under.
pub const CLIENT: i32 = 7;

/// One `option_chain` row in plain fields (`OptionChain` is not `Clone`).
#[derive(Debug, Clone, Default)]
pub struct ChainRow {
    pub trading_class: String,
    pub multiplier: String,
    pub exchange: String,
    pub expirations: Vec<String>,
    pub strikes: Vec<f64>,
}

/// The key an OPT `contract_details` ask is answered under:
/// `<symbol> <YYYYMMDD> <C|P>`.
#[must_use]
pub fn option_key(contract: &Contract) -> String {
    format!(
        "{} {} {}",
        contract.symbol,
        crate::contract::expiry_text(contract.last_trade_date_or_contract_month.as_ref()),
        contract.right.map_or("", |r| r.as_str())
    )
}

#[derive(Default)]
pub struct FakeTws {
    pub accounts: Mutex<Vec<String>>,
    details: Mutex<Vec<ContractDetails>>,
    /// An OPT or FOP ask's rows by [`option_key`], ahead of `details`; each ask
    /// heard, in order.
    pub option_details: Mutex<Vec<(String, Vec<ContractDetails>)>>,
    pub details_asked: Mutex<Vec<Contract>>,
    /// A conid ask's row, ahead of every other.
    pub by_conid: Mutex<Vec<ContractDetails>>,
    /// An ask nothing above answers is IB's 200, not `details`: paper's
    /// answer to a FOP asked by its fields on no exchange (2026-10-01).
    pub refuse_unmatched: std::sync::atomic::AtomicBool,
    /// `option_chain`'s rows, and each ask as (symbol, type, conid, exchange).
    pub chains: Mutex<Vec<ChainRow>>,
    pub chains_asked: Mutex<Vec<(String, SecurityType, i32, String)>>,
    /// What `implied_volatility` and `option_price` answer (`None`: an
    /// error), and each ask as `<iv|price> <conid> <input> <underlying>`.
    pub computed: Mutex<Option<Greeks>>,
    pub computed_asked: Mutex<Vec<String>>,
    /// `(account, tag, value, currency)`.
    pub summary: Mutex<Vec<[String; 4]>>,
    pub pages: Mutex<VecDeque<Result<Vec<Bar>, IbkrError>>>,
    pub asked: Mutex<Vec<Asked>>,
    pub placed: Mutex<Vec<(i32, Contract, Order)>>,
    /// What the next `place_order` or `place_orders` answers instead of `Ok`.
    pub place_err: Mutex<Option<IbkrError>>,
    /// A Gateway that takes the order and never answers.
    pub place_hangs: std::sync::atomic::AtomicBool,
    /// How many of a failing batch's orders were written before `place_err`.
    pub written: AtomicUsize,
    /// Each `place_orders` batch, as the ids it sent.
    pub batches: Mutex<Vec<Vec<i32>>>,
    /// What `what_if` answers (`None`: no frame), and each order it was
    /// shown.
    pub what_if: Mutex<Option<OrderState>>,
    pub previewed: Mutex<Vec<(i32, Contract, Order)>>,
    pub cancelled: Mutex<Vec<i32>>,
    pub exercised: Mutex<Vec<Exercised>>,
    /// What the next exercise's stream carries before it ends; empty is a
    /// Gateway that never answers.
    pub exercise_frames: Mutex<Vec<Frame<PlaceOrder>>>,
    /// What the next `cancel_order` answers instead of `Ok`; the attempt is
    /// still recorded.
    pub cancel_err: Mutex<Option<IbkrError>>,
    /// Ids handed out so far.
    ids: AtomicI32,
    placing: tokio::sync::Mutex<()>,
    pub open: Mutex<Vec<(OrderData, ibapi::orders::OrderStatus)>>,
    pub completed: Mutex<Vec<OrderData>>,
    pub executions: Mutex<Vec<Executions>>,
    /// What a filter reaching back past today answers, and each `since` it
    /// was asked with.
    pub executions_back: Mutex<Vec<Executions>>,
    pub reached: Mutex<Vec<String>>,
    /// How many times the open list was read.
    pub lists: AtomicUsize,
    updates: Mutex<Option<mpsc::UnboundedSender<OrderEvent>>>,
    pub positions: Mutex<Option<Result<Vec<Position>, IbkrError>>>,
    /// `None` hangs until the caller's timeout; `snapshots` by conid first.
    pub snapshot: Mutex<Option<Snapshot>>,
    pub snapshots: Mutex<Vec<(i32, Snapshot)>>,
    /// A conid-less ask's snapshot by its contract's symbol, after `snapshots`.
    pub symbol_snapshots: Mutex<Vec<(String, Snapshot)>>,
    /// Each snapshot's conid, in the order asked.
    pub snapshot_asked: Mutex<Vec<i32>>,
    /// What the next `market_data_ticks` answers, taken by it.
    pub generic: Mutex<Vec<TickTypes>>,
    /// What `histogram` answers, and each ask as `<symbol> <period>`.
    pub histogram: Mutex<Vec<HistogramEntry>>,
    pub histogram_asked: Mutex<Vec<String>>,
    /// The next tick pages, one per request, and each request's start.
    pub prints: Mutex<VecDeque<Vec<TickLast>>>,
    pub quotes: Mutex<VecDeque<Vec<TickBidAsk>>>,
    pub tick_starts: Mutex<Vec<OffsetDateTime>>,
    /// Each tick request's exchange and hours.
    pub tick_asked: Mutex<Vec<(String, TradingHours)>>,
    /// The `(end, count)` of each quote tail asked.
    pub tick_ends: Mutex<Vec<(OffsetDateTime, i32)>>,
    /// `matching_symbols`: each contract and its derivative types.
    pub symbols: Mutex<Vec<(Contract, Vec<String>)>>,
    /// `market_rule`: `(low_edge, increment)` per band.
    pub rule: Mutex<Vec<(f64, f64)>>,
    /// `market_depth_exchanges`: `(exchange, security_type)`.
    pub depth: Mutex<Vec<(String, String)>>,
    pub schedule: Mutex<Option<Schedule>>,
    /// Each schedule request's duration, as IB words it.
    pub schedule_asked: Mutex<Vec<String>>,
    /// `None` answers as a Gateway that sent no frame.
    pub pnl: Mutex<Option<PnlFrame>>,
    /// Per conid `(position, daily, unrealized, realized, value)`, and each
    /// conid asked, in order.
    pub singles: Mutex<Vec<(i32, [f64; 5])>>,
    pub singles_asked: Mutex<Vec<i32>>,
    /// What `server_time` answers, and how many times it was asked.
    pub now: Mutex<Option<OffsetDateTime>>,
    pub time_asked: Mutex<u32>,
    /// Each live stream opened, as `<call> <symbol> <detail>` (a generic-tick
    /// read too, as `market_data_ticks <symbol> <ticks>`), and the
    /// newest one of each kind, fed by the `push_*` below.
    pub streams: Mutex<Vec<String>>,
    bars: Mutex<Option<mpsc::UnboundedSender<Frame<RealtimeBar>>>>,
    ticks: Mutex<Option<mpsc::UnboundedSender<Frame<TickTypes>>>>,
    trades: Mutex<Option<mpsc::UnboundedSender<Frame<TickLast>>>>,
    books: Mutex<Option<mpsc::UnboundedSender<Frame<MarketDepths>>>>,
    /// Every option quote stream, by its contract's local symbol (a future
    /// option's Taji spelling where it has none).
    option_ticks: Mutex<Vec<(String, mpsc::UnboundedSender<Frame<TickTypes>>)>>,
    /// Each quote stream a newer one displaced, kept open as the Gateway
    /// keeps concurrent requests.
    displaced: Mutex<Vec<mpsc::UnboundedSender<Frame<TickTypes>>>>,
    pub providers: Mutex<Vec<NewsProvider>>,
    /// `historical_news`' headlines, and each ask as `(conid, codes, total)`.
    pub articles: Mutex<Vec<NewsHeadline>>,
    pub news_asked: Mutex<Vec<(i32, Vec<String>, u8)>>,
    /// Bodies by `(provider code, article id)`; one absent never answers.
    pub bodies: Mutex<BTreeMap<(String, String), NewsArticleBody>>,
    /// `(metadata, events)` json; `None` answers as a Gateway that sent no
    /// frame.
    pub wsh: Mutex<Option<(String, String)>>,
    /// Each WSH call in order: `metadata`, `contract <conid> <limit>`,
    /// `filter <limit>`; each filter as sent.
    pub wsh_asked: Mutex<Vec<String>>,
    pub wsh_filters: Mutex<Vec<String>>,
    /// What every scan answers, and each scan asked with its filter.
    pub scans: Mutex<Vec<ScannerData>>,
    pub scanned: Mutex<Vec<(ScannerSubscription, Vec<TagValue>)>>,
    /// `scanner_parameters`' XML.
    pub params: Mutex<String>,
    /// What `smart_components` answers, whatever the alphabet, unless
    /// `smart_err` is set; each alphabet asked.
    pub smart: Mutex<Vec<SmartComponent>>,
    pub smart_err: Mutex<Option<IbkrError>>,
    pub smart_asked: Mutex<Vec<String>>,
    /// What `link_lost` answers; [`FakeTws::push_notice`] moves it as ibapi does.
    pub link_lost: std::sync::atomic::AtomicBool,
    /// Each `notice_stream`'s sender, fed by [`FakeTws::push_notice`].
    notices: Mutex<Vec<mpsc::UnboundedSender<Notice>>>,
}

/// The Gateway's answer when a stream sends nothing in time.
fn silent() -> IbkrError {
    IbkrError::Api("the Gateway sent no frame in 10 s".into())
}

fn push<T>(held: &Mutex<Option<mpsc::UnboundedSender<Frame<T>>>>, frame: Frame<T>) -> bool {
    lock(held).as_ref().is_some_and(|tx| tx.send(frame).is_ok())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl FakeTws {
    pub fn details(&self, details: Vec<ContractDetails>) {
        *lock(&self.details) = details;
    }

    /// What the order stream delivers next.
    pub fn push(&self, event: OrderEvent) {
        if let Some(tx) = lock(&self.updates).as_ref() {
            tx.send(event).expect("the broker listens");
        }
    }

    /// What the newest realtime-bars stream delivers next; `false` once its
    /// reader is gone.
    pub fn push_bar(&self, frame: Frame<RealtimeBar>) -> bool {
        push(&self.bars, frame)
    }

    pub fn push_tick(&self, frame: Frame<TickTypes>) -> bool {
        push(&self.ticks, frame)
    }

    /// What the option quote stream on `local_symbol` delivers next.
    pub fn push_option_tick(&self, local_symbol: &str, frame: Frame<TickTypes>) -> bool {
        lock(&self.option_ticks)
            .iter()
            .find(|(held, _)| held == local_symbol)
            .is_some_and(|(_, tx)| tx.send(frame).is_ok())
    }

    pub fn push_trade(&self, frame: Frame<TickLast>) -> bool {
        push(&self.trades, frame)
    }

    pub fn push_depth(&self, frame: Frame<MarketDepths>) -> bool {
        push(&self.books, frame)
    }

    /// A request-less notice of `code` to every open `notice_stream`.
    pub fn push_notice(&self, code: i32) {
        match code {
            1100 | 2110 => self.link_lost.store(true, Ordering::Relaxed),
            1101 | 1102 | crate::tws::RECONNECT_CODE => {
                self.link_lost.store(false, Ordering::Relaxed);
            }
            _ => {}
        }
        lock(&self.notices).retain(|tx| tx.send(crate::tws::synthesized(code)).is_ok());
    }

    fn open<T: Send + 'static>(
        &self,
        held: &Mutex<Option<mpsc::UnboundedSender<Frame<T>>>>,
        asked: String,
    ) -> TwsFut<'_, Frames<T>> {
        lock(&self.streams).push(asked);
        let (tx, rx) = mpsc::unbounded_channel();
        *lock(held) = Some(tx);
        Box::pin(async move { Ok(rx) })
    }

    fn events(&self) -> TwsFut<'_, WshEventData> {
        let held = lock(&self.wsh).clone();
        Box::pin(async move {
            let (_, data_json) = held.ok_or_else(silent)?;
            Ok(WshEventData { data_json })
        })
    }

    fn compute(&self, asked: String) -> TwsFut<'_, OptionComputation> {
        lock(&self.computed_asked).push(asked);
        let held = *lock(&self.computed);
        Box::pin(async move {
            let g = held.ok_or_else(|| IbkrError::Api("no computation".into()))?;
            Ok(OptionComputation {
                implied_volatility: g.iv,
                delta: g.delta,
                gamma: g.gamma,
                vega: g.vega,
                theta: g.theta,
                option_price: g.option_price,
                underlying_price: g.underlying_price,
                ..OptionComputation::default()
            })
        })
    }

    fn page(
        &self,
        contract: Contract,
        size: BarSize,
        end: Option<OffsetDateTime>,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        lock(&self.asked).push(Asked {
            end,
            size,
            duration,
            what,
            hours,
            exchange: contract.exchange.as_str().to_string(),
            at: tokio::time::Instant::now(),
        });
        let page = lock(&self.pages).pop_front().unwrap_or(Ok(Vec::new()));
        Box::pin(async move { page })
    }
}

impl Tws for FakeTws {
    fn managed_accounts(&self) -> TwsFut<'_, Vec<String>> {
        let accounts = lock(&self.accounts).clone();
        Box::pin(async move { Ok(accounts) })
    }

    fn account_summary(&self, _tags: &'static [&'static str]) -> TwsFut<'_, Summary> {
        let rows = lock(&self.summary)
            .iter()
            .cloned()
            .map(|[account, tag, value, currency]| AccountSummary {
                account,
                tag,
                value,
                currency,
            })
            .collect();
        Box::pin(async move {
            Ok(Summary {
                rows,
                asof_utc: taji_plugin::clock::now().as_second(),
            })
        })
    }

    fn contract_details(&self, contract: Contract) -> TwsFut<'_, Vec<ContractDetails>> {
        let by_conid: Vec<_> = lock(&self.by_conid)
            .iter()
            .filter(|d| contract.contract_id != 0 && d.contract.contract_id == contract.contract_id)
            .cloned()
            .collect();
        if !by_conid.is_empty() {
            lock(&self.details_asked).push(contract);
            return Box::pin(async move { Ok(by_conid) });
        }
        let key = option_key(&contract);
        let keyed = matches!(
            contract.security_type,
            Some(SecurityType::Option | SecurityType::FuturesOption)
        )
        .then(|| {
            lock(&self.option_details)
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, rows)| {
                    // IB answers the one strike asked, as its chain quotes it, every
                    // strike for none.
                    rows.iter()
                        .filter(|r| {
                            contract.strike.is_none()
                                || crate::contract::as_quoted(r).strike == contract.strike
                        })
                        .cloned()
                        .collect()
                })
        })
        .flatten();
        lock(&self.details_asked).push(contract);
        if keyed.is_none() && self.refuse_unmatched.load(Ordering::Relaxed) {
            return Box::pin(async move {
                Err(IbkrError::Notice {
                    code: 200,
                    message: "No security definition has been found for the request".into(),
                })
            });
        }
        let details = keyed.unwrap_or_else(|| lock(&self.details).clone());
        Box::pin(async move { Ok(details) })
    }

    fn historical_data(
        &self,
        contract: Contract,
        bar_size: BarSize,
        end: OffsetDateTime,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        self.page(contract, bar_size, Some(end), duration, what, hours)
    }

    fn historical_data_to_now(
        &self,
        contract: Contract,
        bar_size: BarSize,
        duration: IbDuration,
        what: WhatToShow,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<Bar>> {
        self.page(contract, bar_size, None, duration, what, hours)
    }

    fn historical_ticks_trades(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        _count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickLast>> {
        lock(&self.tick_starts).push(start);
        lock(&self.tick_asked).push((contract.exchange.to_string(), hours));
        let page = lock(&self.prints).pop_front().unwrap_or_default();
        Box::pin(async move { Ok(page) })
    }

    fn historical_ticks_bid_ask(
        &self,
        contract: Contract,
        start: OffsetDateTime,
        _count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        lock(&self.tick_starts).push(start);
        lock(&self.tick_asked).push((contract.exchange.to_string(), hours));
        let page = lock(&self.quotes).pop_front().unwrap_or_default();
        Box::pin(async move { Ok(page) })
    }

    fn historical_ticks_bid_ask_ending(
        &self,
        contract: Contract,
        end: OffsetDateTime,
        count: i32,
        hours: TradingHours,
    ) -> TwsFut<'_, Vec<TickBidAsk>> {
        lock(&self.tick_ends).push((end, count));
        lock(&self.tick_asked).push((contract.exchange.to_string(), hours));
        let page = lock(&self.quotes).pop_front().unwrap_or_default();
        Box::pin(async move { Ok(page) })
    }

    fn matching_symbols(&self, _pattern: String) -> TwsFut<'_, Vec<ContractDescription>> {
        let found = lock(&self.symbols)
            .iter()
            .map(
                |(contract, derivative_security_types)| ContractDescription {
                    contract: contract.clone(),
                    derivative_security_types: derivative_security_types
                        .iter()
                        .map(|t| t.parse().expect("a wire security type"))
                        .collect(),
                },
            )
            .collect();
        Box::pin(async move { Ok(found) })
    }

    fn option_chain(
        &self,
        symbol: String,
        security_type: SecurityType,
        conid: i32,
        exchange: String,
    ) -> TwsFut<'_, Vec<OptionChain>> {
        lock(&self.chains_asked).push((symbol, security_type, conid, exchange));
        let rows = lock(&self.chains)
            .iter()
            .map(|row| OptionChain {
                underlying_contract_id: conid,
                trading_class: row.trading_class.clone(),
                multiplier: row.multiplier.clone(),
                exchange: row.exchange.clone(),
                expirations: row
                    .expirations
                    .iter()
                    .map(|e| e.parse().expect("an expiry"))
                    .collect(),
                strikes: row.strikes.clone(),
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn implied_volatility(
        &self,
        contract: Contract,
        option_price: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        self.compute(format!(
            "iv {} {option_price} {underlying_price}",
            contract.contract_id
        ))
    }

    fn option_price(
        &self,
        contract: Contract,
        volatility: f64,
        underlying_price: f64,
    ) -> TwsFut<'_, OptionComputation> {
        self.compute(format!(
            "price {} {volatility} {underlying_price}",
            contract.contract_id
        ))
    }

    fn market_rule(&self, id: i32) -> TwsFut<'_, MarketRule> {
        let rule = MarketRule {
            market_rule_id: id,
            price_increments: lock(&self.rule)
                .iter()
                .map(|&(low_edge, increment)| PriceIncrement {
                    low_edge,
                    increment,
                })
                .collect(),
        };
        Box::pin(async move { Ok(rule) })
    }

    fn market_depth_exchanges(&self) -> TwsFut<'_, Vec<DepthMarketDataDescription>> {
        let rows = lock(&self.depth)
            .iter()
            .map(|(exchange, kind)| DepthMarketDataDescription {
                exchange: exchange.clone(),
                security_type: kind.parse().ok(),
                ..DepthMarketDataDescription::default()
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn historical_schedules(
        &self,
        _contract: Contract,
        duration: IbDuration,
        _end: OffsetDateTime,
    ) -> TwsFut<'_, Schedule> {
        lock(&self.schedule_asked).push(duration.to_string());
        let held = lock(&self.schedule).clone();
        Box::pin(async move { held.ok_or_else(silent) })
    }

    fn pnl(&self, _account: String) -> TwsFut<'_, PnL> {
        let held = *lock(&self.pnl);
        Box::pin(async move {
            let (daily_pnl, unrealized_pnl, realized_pnl) = held.ok_or_else(silent)?;
            Ok(PnL {
                daily_pnl: Some(daily_pnl),
                unrealized_pnl,
                realized_pnl,
            })
        })
    }

    fn pnl_single(&self, _account: String, conid: i32) -> TwsFut<'_, PnLSingle> {
        lock(&self.singles_asked).push(conid);
        let held = lock(&self.singles)
            .iter()
            .find(|(id, _)| *id == conid)
            .map(|(_, frame)| *frame);
        Box::pin(async move {
            let [position, daily_pnl, unrealized_pnl, realized_pnl, value] =
                held.ok_or_else(silent)?;
            Ok(PnLSingle {
                position,
                daily_pnl: Some(daily_pnl),
                unrealized_pnl: Some(unrealized_pnl),
                realized_pnl: Some(realized_pnl),
                value: Some(value),
            })
        })
    }

    fn head_timestamp(
        &self,
        _contract: Contract,
        _what: WhatToShow,
        _hours: TradingHours,
    ) -> TwsFut<'_, OffsetDateTime> {
        Box::pin(async { Ok(OffsetDateTime::UNIX_EPOCH) })
    }

    /// As ibapi's client counter: a fresh id each ask, from 100.
    fn next_order_id(&self) -> TwsFut<'_, i32> {
        let id = 100 + self.ids.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            tokio::task::yield_now().await;
            Ok(id)
        })
    }

    fn client_id(&self) -> i32 {
        CLIENT
    }

    fn placing(&self) -> &tokio::sync::Mutex<()> {
        &self.placing
    }

    fn executions(&self, since: Option<String>) -> TwsFut<'_, Vec<Executions>> {
        let held = match since {
            Some(since) => {
                lock(&self.reached).push(since);
                &self.executions_back
            }
            None => &self.executions,
        };
        // `Executions` is not `Clone`; its payloads are.
        let rows = lock(held)
            .iter()
            .map(|row| match row {
                Executions::ExecutionData(e) => Executions::ExecutionData(e.clone()),
                Executions::CommissionAndFeesReport(c) => {
                    Executions::CommissionAndFeesReport(c.clone())
                }
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn place_order(&self, order_id: i32, contract: Contract, mut order: Order) -> TwsFut<'_, ()> {
        if self.place_hangs.load(std::sync::atomic::Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        if let Some(err) = lock(&self.place_err).take() {
            return Box::pin(async move { Err(err) });
        }
        order.order_id = order_id;
        order.client_id = CLIENT;
        lock(&self.placed).push((order_id, contract, order));
        Box::pin(async { Ok(()) })
    }

    fn place_orders(&self, orders: Vec<(i32, Contract, Order)>) -> BatchFut<'_> {
        if self.place_hangs.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        let err = lock(&self.place_err).take();
        let written = match err {
            Some(_) => self.written.load(Ordering::SeqCst),
            None => {
                lock(&self.batches).push(orders.iter().map(|(id, _, _)| *id).collect());
                orders.len()
            }
        };
        for (order_id, contract, mut order) in orders.into_iter().take(written) {
            order.order_id = order_id;
            order.client_id = CLIENT;
            lock(&self.placed).push((order_id, contract, order));
        }
        Box::pin(async move { err.map_or(Ok(()), |e| Err((written, e))) })
    }

    /// ibapi fans the answer out to the order-update stream as well, as an
    /// open order flagged `what_if`.
    fn what_if(&self, order_id: i32, contract: Contract, order: Order) -> TwsFut<'_, OrderState> {
        lock(&self.previewed).push((order_id, contract.clone(), order.clone()));
        let held = lock(&self.what_if).clone();
        if let Some(state) = &held {
            self.push(OrderEvent::Update(Box::new(OrderUpdate::OpenOrder(
                OrderData {
                    contract,
                    order: Order {
                        order_id,
                        client_id: CLIENT,
                        what_if: true,
                        ..order
                    },
                    order_state: state.clone(),
                },
            ))));
        }
        Box::pin(async move { held.ok_or_else(silent) })
    }

    /// Takes an id off the counter, as ibapi does.
    fn exercise_options(
        &self,
        contract: Contract,
        action: ExerciseAction,
        qty: i32,
        account: String,
        ovrd: bool,
    ) -> TwsFut<'_, Frames<PlaceOrder>> {
        self.ids.fetch_add(1, Ordering::SeqCst);
        lock(&self.exercised).push((contract, action, qty, account, ovrd));
        let (tx, rx) = mpsc::unbounded_channel();
        for frame in lock(&self.exercise_frames).drain(..) {
            tx.send(frame).expect("held");
        }
        Box::pin(async move { Ok(rx) })
    }

    fn cancel_order(&self, order_id: i32) -> TwsFut<'_, ()> {
        lock(&self.cancelled).push(order_id);
        let err = lock(&self.cancel_err).take();
        Box::pin(async move { err.map_or(Ok(()), Err) })
    }

    fn all_open_orders(&self) -> TwsFut<'_, Vec<Orders>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let rows = lock(&self.open)
            .iter()
            .flat_map(|(data, status)| {
                [
                    Orders::OpenOrder(data.clone()),
                    ibapi::orders::Orders::OrderStatus(status.clone()),
                ]
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn completed_orders(&self, _api_only: bool) -> TwsFut<'_, Vec<CompletedOrder>> {
        let rows = lock(&self.completed)
            .iter()
            .cloned()
            .map(|data| CompletedOrder {
                contract: data.contract,
                order: data.order,
                order_state: data.order_state,
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn order_updates(&self) -> TwsFut<'_, mpsc::UnboundedReceiver<OrderEvent>> {
        let (tx, rx) = mpsc::unbounded_channel();
        *lock(&self.updates) = Some(tx);
        Box::pin(async move { Ok(rx) })
    }

    fn positions(&self) -> TwsFut<'_, Vec<Position>> {
        let answer = lock(&self.positions)
            .clone()
            .unwrap_or_else(|| Ok(Vec::new()));
        Box::pin(async move { answer })
    }

    fn switch_market_data_type(&self, _kind: MarketDataType) -> TwsFut<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn market_data_snapshot(&self, contract: Contract, timeout: Duration) -> TwsFut<'_, Snapshot> {
        let conid = contract.contract_id;
        lock(&self.snapshot_asked).push(conid);
        let held = lock(&self.snapshots)
            .iter()
            .find(|(id, _)| *id == conid)
            .map(|(_, snap)| snap.clone())
            .or_else(|| {
                lock(&self.symbol_snapshots)
                    .iter()
                    .find(|(symbol, _)| conid == 0 && symbol == contract.symbol.as_str())
                    .map(|(_, snap)| snap.clone())
            })
            .or_else(|| lock(&self.snapshot).clone());
        Box::pin(async move {
            match held {
                Some(snapshot) => Ok(snapshot),
                None => {
                    tokio::time::sleep(timeout).await;
                    Ok(Snapshot::default())
                }
            }
        })
    }

    fn market_data_ticks(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
        _timeout: Duration,
        _done: &'static [TickType],
    ) -> TwsFut<'_, Vec<TickTypes>> {
        lock(&self.streams).push(format!(
            "market_data_ticks {} {}",
            contract.symbol,
            generic.join(",")
        ));
        let ticks = std::mem::take(&mut *lock(&self.generic));
        Box::pin(async move { Ok(ticks) })
    }

    fn histogram(
        &self,
        contract: Contract,
        _hours: TradingHours,
        period: BarSize,
    ) -> TwsFut<'_, Vec<HistogramEntry>> {
        lock(&self.histogram_asked).push(format!("{} {period:?}", contract.symbol));
        let rows = lock(&self.histogram).clone();
        Box::pin(async move { Ok(rows) })
    }

    fn realtime_bars(
        &self,
        contract: Contract,
        hours: TradingHours,
    ) -> TwsFut<'_, Frames<RealtimeBar>> {
        let asked = format!(
            "realtime_bars {} {hours:?} {}",
            contract.symbol,
            crate::tws::realtime_what(&contract)
        );
        self.open(&self.bars, asked)
    }

    fn market_data_stream(
        &self,
        contract: Contract,
        generic: &'static [&'static str],
    ) -> TwsFut<'_, Frames<TickTypes>> {
        if matches!(
            contract.security_type,
            Some(SecurityType::Option | SecurityType::FuturesOption)
        ) {
            // A future option built off a chain has no local symbol: its
            // Taji spelling keys it.
            let key = if contract.local_symbol.is_empty() {
                crate::contract::spell(&contract)
            } else {
                contract.local_symbol
            };
            lock(&self.streams).push(format!("market_data {key}"));
            let (tx, rx) = mpsc::unbounded_channel();
            lock(&self.option_ticks).push((key, tx));
            return Box::pin(async move { Ok(rx) });
        }
        let mut asked = format!("market_data {}", contract.symbol);
        if !generic.is_empty() {
            asked = format!("{asked} {}", generic.join(","));
        }
        if let Some(held) = lock(&self.ticks).take() {
            lock(&self.displaced).push(held);
        }
        self.open(&self.ticks, asked)
    }

    fn tick_by_tick_last(&self, contract: Contract) -> TwsFut<'_, Frames<TickLast>> {
        let asked = format!("tick_by_tick {}", contract.symbol);
        self.open(&self.trades, asked)
    }

    fn market_depth(&self, contract: Contract, rows: i32) -> TwsFut<'_, Frames<MarketDepths>> {
        let smart = crate::tws::smart_depth(&contract);
        let asked = format!("market_depth {} {rows} {smart:?}", contract.symbol);
        self.open(&self.books, asked)
    }

    fn news_providers(&self) -> TwsFut<'_, Vec<NewsProvider>> {
        let providers = lock(&self.providers).clone();
        Box::pin(async move { Ok(providers) })
    }

    fn historical_news(
        &self,
        conid: i32,
        codes: Vec<String>,
        _start: OffsetDateTime,
        _end: OffsetDateTime,
        total: u8,
    ) -> TwsFut<'_, Vec<NewsHeadline>> {
        lock(&self.news_asked).push((conid, codes, total));
        let articles = lock(&self.articles).clone();
        Box::pin(async move { Ok(articles) })
    }

    fn news_article(&self, code: String, id: String) -> TwsFut<'_, NewsArticleBody> {
        let body = lock(&self.bodies).get(&(code, id)).cloned();
        Box::pin(async move {
            match body {
                Some(body) => Ok(body),
                None => std::future::pending().await,
            }
        })
    }

    fn wsh_metadata(&self) -> TwsFut<'_, WshMetadata> {
        lock(&self.wsh_asked).push("metadata".into());
        let held = lock(&self.wsh).clone();
        Box::pin(async move {
            let (data_json, _) = held.ok_or_else(silent)?;
            Ok(WshMetadata { data_json })
        })
    }

    fn wsh_events(&self, conid: i32, limit: i32) -> TwsFut<'_, WshEventData> {
        lock(&self.wsh_asked).push(format!("contract {conid} {limit}"));
        self.events()
    }

    fn wsh_events_by_filter(&self, filter: String, limit: i32) -> TwsFut<'_, WshEventData> {
        lock(&self.wsh_asked).push(format!("filter {limit}"));
        lock(&self.wsh_filters).push(filter);
        self.events()
    }

    fn scan(
        &self,
        sub: ScannerSubscription,
        filter: Vec<TagValue>,
    ) -> TwsFut<'_, Vec<ScannerData>> {
        lock(&self.scanned).push((sub, filter));
        let rows = lock(&self.scans).clone();
        Box::pin(async move { Ok(rows) })
    }

    fn scanner_parameters(&self) -> TwsFut<'_, String> {
        let xml = lock(&self.params).clone();
        Box::pin(async move { Ok(xml) })
    }

    fn smart_components(&self, bbo: String) -> TwsFut<'_, Vec<SmartComponent>> {
        lock(&self.smart_asked).push(bbo);
        let answer = match lock(&self.smart_err).clone() {
            Some(e) => Err(e),
            None => Ok(lock(&self.smart).clone()),
        };
        Box::pin(async move { answer })
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn link_lost(&self) -> bool {
        self.link_lost.load(Ordering::Relaxed)
    }

    fn server_time(&self) -> TwsFut<'_, OffsetDateTime> {
        *lock(&self.time_asked) += 1;
        let now = lock(&self.now).unwrap_or(OffsetDateTime::UNIX_EPOCH);
        Box::pin(async move { Ok(now) })
    }

    fn time_zone(&self) -> Option<String> {
        Some("America/New_York".into())
    }

    fn notice_stream(&self) -> Result<mpsc::UnboundedReceiver<Notice>, IbkrError> {
        let (tx, rx) = mpsc::unbounded_channel();
        lock(&self.notices).push(tx);
        Ok(rx)
    }
}
