//! The schema gate: every tool the server lists is spellable here or named as not
//! Taji's, every argument this crate emits conforms to the tool's `inputSchema`,
//! and every property the server declares is one this crate can send.
//!
//! `tests/fixtures/tools-list.json` is the endpoint's `tools/list` input schemas
//! (names, types, required and nested objects; descriptions left out), read off
//! the live server on 2026-12-17. Every `inputSchema` is `additionalProperties:
//! false`, so an argument this crate invented is a `-32602` at runtime and a
//! failure here. Refresh the file when the server's list moves; these tests then
//! name every drift.
//!
//! [`examples`] builds instances of every variant of the three request enums with
//! fake ids, between them setting every optional argument.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_robinhood::mcp::calls::{
    AccountRef, AgentCall, DataCall, HistoricalsRequest, Interval, One, OrderCall, QuoteRequest,
    SymbolsRequest, account, agent, crypto, equity, options, orders,
};
use taji_robinhood::mcp::{AGENT_TOOLS, ALLOWED_TOOLS, ORDER_TOOLS};
use uuid::Uuid;

fn account() -> AccountRef {
    AccountRef::new("RH1EXAMPLE01").expect("a fake account number")
}

fn rhs_account() -> crypto::RhsAccount {
    crypto::RhsAccount::new("999000006").expect("a fake numeric account")
}

fn syms(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| (*s).to_string()).collect()
}

fn ids() -> Vec<String> {
    syms(&["11111111-2222-3333-4444-555555555555"])
}

fn ts() -> jiff::Timestamp {
    "2026-09-01T00:00:00Z".parse().expect("a timestamp")
}

fn indicator(kind: equity::IndicatorKind, tuning: equity::Tuning) -> DataCall {
    let mut r = equity::TechnicalIndicators::new("AAPL", kind, Interval::Day, ts())
        .and_then(|r| r.tuned(tuning))
        .and_then(|r| r.with_bounds(equity::Bounds::Extended))
        .and_then(|r| r.with_adjustment(equity::Adjustment::Split))
        .expect("a study the tool accepts");
    r.end_time = Some("2026-09-08T00:00:00Z".parse().expect("a timestamp"));
    r.output = Some("latest".to_string());
    DataCall::TechnicalIndicators(Box::new(r))
}

fn leg() -> options::ComboLeg {
    options::ComboLeg::new(
        "11111111-2222-3333-4444-555555555555",
        orders::EquitySide::Buy,
        taji_brokerage::PositionIntentEffect::Open,
    )
}

fn equity_order() -> orders::EquityOrder {
    orders::EquityOrder::new(
        account(),
        Uuid::nil(),
        "AAPL",
        orders::EquitySide::Buy,
        orders::EquitySize::Shares(Decimal::ONE),
        orders::EquityKind::Limit(Decimal::from(100)),
        orders::EquityTif::Gfd,
        orders::EquityHours::Regular,
    )
    .expect("a plain limit")
}

fn dollar_order() -> orders::EquityOrder {
    orders::EquityOrder::new(
        account(),
        Uuid::nil(),
        "AAPL",
        orders::EquitySide::Buy,
        orders::EquitySize::Dollars(Decimal::ONE),
        orders::EquityKind::Market,
        orders::EquityTif::Gfd,
        orders::EquityHours::Regular,
    )
    .expect("a dollar of it")
}

fn option_order() -> options::OptionOrder {
    options::OptionOrder::new(
        account(),
        Uuid::nil(),
        vec![leg()],
        1,
        options::OptionKind::Limit(Decimal::new(150, 2)),
        None,
    )
    .expect("a single-leg limit")
}

fn crypto_order() -> crypto::CryptoOrder {
    crypto::CryptoOrder::new(
        rhs_account(),
        Uuid::nil(),
        "BTC-USD",
        orders::EquitySide::Buy,
        crypto::CryptoKind::Limit(Decimal::from(50_000)),
        crypto::CryptoSize::Quantity(Decimal::new(25, 2)),
    )
    .expect("a quarter of a coin")
}

fn watchlist_change() -> agent::WatchlistChange {
    agent::WatchlistChange::new("list-1", agent::WatchlistItems::Symbols(syms(&["AAPL"])))
        .expect("one symbol")
}

fn option_watchlist_change() -> agent::OptionWatchlistChange {
    agent::OptionWatchlistChange::new(&ids()).expect("one contract")
}

/// An expression filter, and an enum filter carrying every optional it can.
fn expression_filter() -> Value {
    json!({
        "expression": "dayVolume",
        "predicate": ">",
        "values": ["1000000"],
        "display_title": "Volume"
    })
}

fn enum_filter() -> Value {
    json!({
        "filter_type": "FILTER_TYPE_RSI",
        "predicate": ">",
        "values": ["70"],
        "interval": "1d",
        "length": 14,
        "plot": "close"
    })
}

fn expression_column() -> Value {
    json!({
        "display_name": "Put/call volume",
        "expression": "optionsPutDayVolume / optionsCallDayVolume",
        "visible": true,
        "order": 1
    })
}

fn oco() -> orders::OcoOrder {
    orders::OcoOrder::new(
        account(),
        Uuid::nil(),
        "AAPL",
        orders::EquitySide::Sell,
        Decimal::from(10),
        Decimal::from(120),
        Decimal::from(90),
        orders::EquityTif::Gtc,
    )
    .expect("a sell OCO")
}

fn transactions() -> account::Transactions {
    account::Transactions::new(
        Some("2026-01-01".to_string()),
        Some("2026-09-01".to_string()),
        Some("Payroll".to_string()),
        Some(100),
        Some(Decimal::new(-10_000, 2)),
        Some(Decimal::from(5_000)),
        Some("page-2".to_string()),
    )
    .expect("a page of 100")
}

/// One of every variant of the three enums, as `(tool_name, arguments)`.
fn examples() -> Vec<(&'static str, Value)> {
    let reads = vec![
        DataCall::Accounts,
        DataCall::Portfolio(account()),
        DataCall::EquityPositions {
            account: account(),
            nonzero: Some(false),
            cursor: Some("page-2".to_string()),
        },
        DataCall::EquityOrders {
            account: account(),
            order_id: Some("ord-1".to_string()),
            states: Some(syms(&["confirmed", "filled"])),
            state_group: Some("open".to_string()),
            symbol: Some("AAPL".to_string()),
            side: Some("buy".to_string()),
            limit: Some(50),
            created_at_gte: Some("2026-09-01T00:00:00Z".to_string()),
            updated_at_gte: Some("2026-09-01T00:00:00Z".to_string()),
            placed_agent: Some("agentic".to_string()),
            agent_initiated: Some(true),
            cursor: Some("page-2".to_string()),
        },
        DataCall::AdvancedOrders({
            let mut r = orders::AdvancedOrders::new(account());
            r.order_id = Some("ord-1".to_string());
            r.contingency_type = Some("oco".to_string());
            r.created_at_gte = Some(ts());
            r.cursor = Some("page-2".to_string());
            r
        }),
        DataCall::EquityQuotes(QuoteRequest::new(&syms(&["AAPL"])).expect("one symbol")),
        DataCall::EquityHistoricals(
            HistoricalsRequest::new(
                &syms(&["AAPL"]),
                ts(),
                "2026-09-08T00:00:00Z".parse().expect("a timestamp"),
                Interval::Day,
            )
            .expect("an ordered window"),
        ),
        DataCall::EquityPriceBook(SymbolsRequest::new(&syms(&["AAPL"]), 4).expect("one symbol")),
        DataCall::EquityTradability(
            equity::EquityTradability::new(account(), &syms(&["AAPL"])).expect("one symbol"),
        ),
        DataCall::EquityFundamentals({
            equity::EquityFundamentals::new(&syms(&["AAPL"]))
                .expect("one symbol")
                .with_bounds(equity::Bounds::Regular)
                .expect("a listed session")
        }),
        DataCall::Financials({
            let mut r = equity::Financials::new(&syms(&["AAPL"])).expect("one symbol");
            r.period = Some(equity::FinancialsPeriod::Annual);
            r.limit = Some(4);
            r
        }),
        DataCall::AnalystRatings(
            equity::AnalystRatings::new(&syms(&["AAPL"])).expect("one symbol"),
        ),
        indicator(
            equity::IndicatorKind::BollingerBands,
            equity::Tuning {
                period: Some(20),
                num_std: Some(2.0),
                ..equity::Tuning::default()
            },
        ),
        indicator(
            equity::IndicatorKind::Macd,
            equity::Tuning {
                fast_period: Some(12),
                slow_period: Some(26),
                signal_period: Some(9),
                ..equity::Tuning::default()
            },
        ),
        indicator(
            equity::IndicatorKind::Supertrend,
            equity::Tuning {
                multiplier: Some(3.0),
                ..equity::Tuning::default()
            },
        ),
        indicator(
            equity::IndicatorKind::PivotPoints,
            equity::Tuning {
                method: Some("classic".to_string()),
                ..equity::Tuning::default()
            },
        ),
        DataCall::EarningsCalendar(
            equity::EarningsCalendar::new(
                Some("2026-09-21"),
                Some(7),
                None,
                Some("high_market_cap"),
            )
            .expect("a week of large caps"),
        ),
        DataCall::EarningsCalendar({
            let mut r =
                equity::EarningsCalendar::new(Some("2026-09-21"), None, Some("2026-09-30"), None)
                    .expect("a window to an end date");
            r.symbols = Some(syms(&["AAPL"]));
            r
        }),
        DataCall::EarningsResults(One::earnings_results("AAPL")),
        DataCall::SecFilingIndex({
            let mut r = equity::SecFilingIndex::new("AAPL");
            r.form_type = Some(syms(&["10-K"]));
            r.since = Some("2026-01-01".to_string());
            r.until = Some("2026-09-01".to_string());
            r.cursor = Some("page-2".to_string());
            r
        }),
        DataCall::SecFiling({
            let mut r = equity::SecFiling::new("filing-1");
            r.section = Some("item1a".to_string());
            r
        }),
        DataCall::SecFilingFacts(
            equity::SecFilingFacts::new(&syms(&["filing-1"]), &syms(&["Assets"]))
                .expect("one filing, one concept"),
        ),
        DataCall::SecFilingFactsCatalog({
            let mut r = equity::SecFilingFactsCatalog::new("filing-1");
            r.concept_contains = Some("Debt".to_string());
            r.axis_name_in = Some(syms(&["BusinessAcquisitionAxis"]));
            r.offset = Some(100);
            r
        }),
        DataCall::Search({
            let mut r = equity::Search::new("apple");
            r.asset_type = Some("instrument".to_string());
            r.limit = Some(10);
            r
        }),
        DataCall::PoliticianTrades(
            equity::PoliticianTrades::new(Some("Nancy Pelosi"), Some("NVDA"))
                .expect("a name and a symbol"),
        ),
        DataCall::Indexes(equity::Indexes {
            symbols: Some("SPX,NDX".to_string()),
        }),
        DataCall::IndexQuotes(equity::InstrumentIds::new(&ids()).expect("one id")),
        DataCall::IndexQuotesBySymbol(
            equity::IndexSymbols::new(&syms(&["SPX", "NDX"])).expect("two symbols"),
        ),
        DataCall::IndexHistoricals({
            let mut r =
                equity::IndexHistoricals::new(&ids(), ts(), Interval::FourHour).expect("one id");
            r.end_time = Some("2026-09-08T00:00:00Z".parse().expect("a timestamp"));
            r
        }),
        DataCall::OptionChains(options::OptionChains {
            ids: Some("chain-1".to_string()),
            underlying_symbol: Some("AAPL".to_string()),
        }),
        DataCall::OptionInstruments(Box::new(options::OptionInstruments {
            chain_id: Some("chain-1".to_string()),
            chain_symbol: Some("AAPL".to_string()),
            expiration_dates: Some("2026-10-16".to_string()),
            strike_price: Some("150.0000".to_string()),
            kind: Some("call".to_string()),
            state: Some("active".to_string()),
            tradability: Some("tradable".to_string()),
            ids: Some("opt-1".to_string()),
            cursor: Some("page-2".to_string()),
        })),
        DataCall::OptionQuotes(equity::InstrumentIds::new(&ids()).expect("one id")),
        DataCall::OptionHistoricals({
            let mut r = options::OptionHistoricals::new(&ids(), ts())
                .expect("one id")
                .with_bounds(equity::Bounds::Hours24x5)
                .expect("a listed session");
            r.end_time = Some("2026-09-08T00:00:00Z".parse().expect("a timestamp"));
            r.interval = Some(Interval::TenMinute);
            r
        }),
        DataCall::OptionPositions(Box::new({
            let mut r = options::OptionPositions::new(account());
            r.nonzero = Some(true);
            r.chain_ids = Some("chain-1".to_string());
            r.option_ids = Some("opt-1".to_string());
            r.kind = Some("long".to_string());
            r.option_type = Some("call".to_string());
            r.expiration_date = Some("2026-10-16".to_string());
            r.expiration_date_lte = Some("2026-12-31".to_string());
            r.expiration_date_gte = Some("2026-01-01".to_string());
            r.cursor = Some("page-2".to_string());
            r
        })),
        DataCall::OptionOrders(Box::new({
            let mut r = options::OptionOrders::new(account());
            r.order_id = Some("ord-1".to_string());
            r.state = Some("filled".to_string());
            r.state_group = Some("closed".to_string());
            r.created_at_gte = Some("2026-09-01".to_string());
            r.updated_at_gte = Some("2026-09-01".to_string());
            r.chain_ids = Some("chain-1".to_string());
            r.underlying_type = Some("equity".to_string());
            r.placed_agent = Some("agentic".to_string());
            r.agent_initiated = Some(true);
            r.cursor = Some("page-2".to_string());
            r
        })),
        DataCall::OptionWatchlist,
        DataCall::CryptoOnboardingInfo,
        DataCall::CurrencyPairs(crypto::CurrencyPairs {
            cursor: Some("page-2".to_string()),
            limit: Some(25),
        }),
        DataCall::CryptoQuotes({
            let mut r = crypto::CryptoQuotes::new(&syms(&["BTC-USD"])).expect("one pair");
            r.timezone = Some("America/New_York".to_string());
            r.account = Some(rhs_account());
            r
        }),
        DataCall::CryptoPositions({
            let mut r = crypto::CryptoPositions::new(rhs_account());
            r.cursor = Some("page-2".to_string());
            r
        }),
        DataCall::CryptoOrders(Box::new({
            let mut r = crypto::CryptoOrders::new(rhs_account());
            r.order_id = Some("ord-1".to_string());
            r.state = Some("filled".to_string());
            r.state_group = Some("closed".to_string());
            r.side = Some(orders::EquitySide::Buy);
            r.symbol = Some("BTC".to_string());
            r.created_at_gte = Some("2026-09-01T00:00:00Z".to_string());
            r.updated_at_gte = Some("2026-09-01T00:00:00Z".to_string());
            r.cursor = Some("page-2".to_string());
            r
        })),
        DataCall::EquityTaxLots({
            let mut r = account::EquityTaxLots::new(account(), "AAPL");
            r.cursor = Some("page-2".to_string());
            r
        }),
        DataCall::PnlTradeHistory({
            let mut r = account::PnlTradeHistory::new(account())
                .span("month")
                .expect("a listed span");
            r.symbol = Some("AAPL".to_string());
            r.asset_classes = Some(syms(&["equity", "option"]));
            r.cursor = Some("page-2".to_string());
            r
        }),
        DataCall::RealizedPnl(Box::new({
            let mut r = account::RealizedPnl::new(account())
                .over("2026-01-01", "2026-03-31")
                .expect("an ordered window");
            r.asset_classes = Some(syms(&["equity", "option"]));
            r.display_currency = Some("USD".to_string());
            r.timezone = Some("America/New_York".to_string());
            r
        })),
        DataCall::RealizedPnl(Box::new(
            account::RealizedPnl::new(account())
                .span("ytd")
                .expect("a listed span"),
        )),
        DataCall::LimitedMarginUpgradeInfo(account()),
        DataCall::OptionLevelUpgradeInfo(account()),
        DataCall::TradeApprovalSetting(account()),
        DataCall::TradeApprovals {
            account: account(),
            approval_ids: Some(
                taji_robinhood::mcp::calls::ApprovalIds::new(&syms(&["approval-1"]))
                    .expect("one id"),
            ),
            asset_class: Some("ASSET_CLASS_EQUITY".to_string()),
            cursor: Some("page-2".to_string()),
        },
        DataCall::Watchlists,
        DataCall::WatchlistItems(One::list("list-1")),
        DataCall::PopularWatchlists,
        DataCall::Alerts(agent::Alerts {
            symbol: Some("AAPL".to_string()),
            asset_class: Some("equity".to_string()),
            cursor: Some("page-2".to_string()),
        }),
        DataCall::AlertLog(agent::AlertLog {
            asset_class: Some("equity".to_string()),
            since: Some("2026-09-01T00:00:00Z".to_string()),
            cursor: Some("page-2".to_string()),
            limit: Some(100),
        }),
        DataCall::Scans,
        DataCall::ScannerFilterSpecs,
        DataCall::ScannerDatapoints(One::scanner_category("technical")),
        DataCall::RunScan(One::scan("scan-1")),
        DataCall::BankAccounts,
        DataCall::BankingTransactions {
            account_id: Some("bank-1".to_string()),
            filter: transactions(),
        },
        DataCall::CreditCardAccount,
        DataCall::CreditTransactions(transactions()),
        DataCall::LegendLayouts,
        DataCall::LegendCharts,
        DataCall::LegendIndicators,
        DataCall::LegendIndicatorCatalog,
    ];

    let mut exercise =
        options::OptionExercise::new(account(), Uuid::nil(), "opt-1", 1).expect("one contract");
    exercise.reason = Some("buying_stocks".to_string());
    exercise.allow_shorts = Some(false);
    let mut crypto_place = crypto_order();
    crypto_place.time_in_force = Some("gtc".to_string());
    let mut crypto_preview = crypto_order();
    crypto_preview.time_in_force = Some("gtc".to_string());
    let crypto_stop = crypto::CryptoOrder::new(
        rhs_account(),
        Uuid::nil(),
        "BTC-USD",
        orders::EquitySide::Sell,
        crypto::CryptoKind::StopLimit {
            stop: Decimal::from(48_000),
            limit: Decimal::from(47_900),
        },
        crypto::CryptoSize::DollarAmount(Decimal::from(100)),
    )
    .expect("a dollar stop-limit");
    let lots = || {
        vec![
            orders::TaxLot::new("lot-1", Decimal::from(3)).expect("a lot"),
            orders::TaxLot::new("lot-2", Decimal::from(2)).expect("a lot"),
        ]
    };
    let equity_lots = orders::EquityOrder::new(
        account(),
        Uuid::nil(),
        "AAPL",
        orders::EquitySide::Sell,
        orders::EquitySize::Shares(Decimal::from(5)),
        orders::EquityKind::Limit(Decimal::from(100)),
        orders::EquityTif::Gfd,
        orders::EquityHours::Regular,
    )
    .and_then(|order| order.with_tax_lots(lots()))
    .expect("a lot-selected limit sell");
    let crypto_lots = crypto::CryptoOrder::new(
        rhs_account(),
        Uuid::nil(),
        "BTC-USD",
        orders::EquitySide::Sell,
        crypto::CryptoKind::Market,
        crypto::CryptoSize::Quantity(Decimal::from(5)),
    )
    .and_then(|order| order.with_tax_lots(lots()))
    .expect("a lot-selected market sell");
    let equity_stop = orders::EquityOrder::new(
        account(),
        Uuid::nil(),
        "AAPL",
        orders::EquitySide::Sell,
        orders::EquitySize::Shares(Decimal::ONE),
        orders::EquityKind::StopLimit {
            stop: Decimal::from(90),
            limit: Decimal::from(89),
        },
        orders::EquityTif::Gtc,
        orders::EquityHours::Regular,
    )
    .expect("a stop-limit");
    let option_stop = options::OptionOrder::new(
        account(),
        Uuid::nil(),
        vec![options::ComboLeg::new(
            "11111111-2222-3333-4444-555555555555",
            orders::EquitySide::Sell,
            taji_brokerage::PositionIntentEffect::Close,
        )],
        1,
        options::OptionKind::StopMarket(Decimal::ONE),
        None,
    )
    .expect("a sell-to-close stop");
    let spread = options::OptionOrder::new(
        account(),
        Uuid::nil(),
        vec![
            leg(),
            options::ComboLeg::new(
                "66666666-7777-8888-9999-000000000000",
                orders::EquitySide::Sell,
                taji_brokerage::PositionIntentEffect::Open,
            ),
        ],
        1,
        options::OptionKind::Limit(Decimal::new(50, 2)),
        Some(options::OptionDirection::Debit),
    )
    .expect("a debit vertical");

    let orders_ = vec![
        OrderCall::PlaceEquity(equity_order()),
        OrderCall::CancelEquity {
            account: account(),
            order_id: "ord-1".to_string(),
        },
        OrderCall::ReviewEquity(equity_order()),
        OrderCall::PlaceEquity(dollar_order()),
        OrderCall::ReviewEquity(dollar_order()),
        OrderCall::PlaceOption(Box::new(option_order())),
        OrderCall::ReviewOption(Box::new(option_order())),
        OrderCall::CancelOption(orders::CancelOrder::new(account(), "ord-1")),
        OrderCall::ExerciseOption(exercise),
        OrderCall::CancelOptionExercise(options::CancelOptionExercise::new(account(), "opt-1")),
        OrderCall::PlaceCrypto(Box::new(crypto_place)),
        OrderCall::PreviewCrypto(Box::new(crypto_order())),
        OrderCall::CancelCrypto(crypto::CancelCryptoOrder::new(rhs_account(), "ord-1")),
        OrderCall::PlaceEquity(equity_lots.clone()),
        OrderCall::ReviewEquity(equity_lots),
        OrderCall::PlaceCrypto(Box::new(crypto_lots.clone())),
        OrderCall::PreviewCrypto(Box::new(crypto_lots)),
        OrderCall::PlaceEquity(equity_stop.clone()),
        OrderCall::ReviewEquity(equity_stop),
        OrderCall::PlaceOption(Box::new(option_stop.clone())),
        OrderCall::ReviewOption(Box::new(option_stop)),
        OrderCall::PlaceOption(Box::new(spread.clone())),
        OrderCall::ReviewOption(Box::new(spread)),
        OrderCall::PlaceCrypto(Box::new(crypto_stop.clone())),
        OrderCall::PreviewCrypto(Box::new(crypto_stop)),
        OrderCall::PreviewCrypto(Box::new(crypto_preview)),
        OrderCall::PlaceAdvanced(Box::new(oco())),
        OrderCall::ReviewAdvanced(Box::new(oco())),
        OrderCall::CancelAdvanced(orders::CancelOrder::new(account(), "ord-1")),
        OrderCall::DeclineTradeApproval {
            account: account(),
            approval_id: "approval-1".to_string(),
        },
    ];

    let watchlist_update =
        agent::WatchlistUpdate::new("list-1", Some("Movers"), Some("rocket"), Some("today"))
            .expect("a field");
    let mut watchlist_create = agent::WatchlistCreate::new("Movers").expect("a name");
    watchlist_create.icon_emoji = Some("rocket".to_string());
    watchlist_create.display_description = Some("today".to_string());
    let mut option_remove = option_watchlist_change();
    option_remove.position_type = Some("short".to_string());
    let pairs =
        agent::WatchlistChange::new("list-1", agent::WatchlistItems::CurrencyPairIds(ids()))
            .expect("one pair");
    let indexes = agent::WatchlistChange::new("list-1", agent::WatchlistItems::IndexIds(ids()))
        .expect("one index");
    let mut option_add = option_watchlist_change();
    option_add.position_type = Some("long".to_string());
    let mut alert_create = agent::AlertCreate::new("AAPL", "price_above");
    alert_create.asset_class = Some("equity".to_string());
    alert_create.threshold = Some("250.00".to_string());
    alert_create.indicator = Some(json!({"period": 50, "interval_secs": 300}));
    let mut macd_alert = agent::AlertCreate::new("AAPL", "macd_above_signal");
    macd_alert.indicator = Some(
        json!({"interval_secs": 86400, "fast_period": 12, "slow_period": 26, "signal_period": 9}),
    );
    let mut boll_alert = agent::AlertCreate::new("AAPL", "price_above_boll_upper");
    boll_alert.indicator =
        Some(json!({"interval_secs": 3600, "period": 20, "std_dev": 2.0, "ma_type": "ema"}));
    let mut alert_delete = agent::AlertDelete::new("alert-1");
    alert_delete.confirm = Some(true);
    let scan_create = agent::ScanCreate::new(
        vec![expression_filter(), enum_filter()],
        Some(vec![expression_column()]),
        Some("scan-1"),
        Some("INITIAL"),
        Some("Volume"),
    )
    .expect("an INITIAL version with an expression");
    let mut scan_preview =
        agent::ScanPreview::new(vec![expression_filter(), enum_filter()]).expect("a filter");
    scan_preview.columns = Some(vec![expression_column()]);

    let mut legend_chart = agent::LegendChartSettings::new("chart-1").expect("a chart");
    legend_chart.interval = Some(agent::LegendInterval {
        amount: 1,
        unit: "minute".to_string(),
    });
    legend_chart.timeframe = Some("1D".to_string());
    legend_chart.chart_type = Some("candles".to_string());

    let agents = vec![
        AgentCall::WatchlistAdd(watchlist_change()),
        AgentCall::WatchlistRemove(watchlist_change()),
        AgentCall::WatchlistCreate(watchlist_create),
        AgentCall::WatchlistUpdate(watchlist_update),
        AgentCall::WatchlistFollow(One::list("list-1")),
        AgentCall::WatchlistUnfollow(One::list("list-1")),
        AgentCall::OptionWatchlistAdd(option_add),
        AgentCall::OptionWatchlistRemove(option_watchlist_change()),
        AgentCall::OptionWatchlistRemove(option_remove),
        AgentCall::WatchlistAdd(pairs.clone()),
        AgentCall::WatchlistAdd(indexes.clone()),
        AgentCall::WatchlistRemove(pairs),
        AgentCall::WatchlistRemove(indexes),
        AgentCall::AlertCreate(alert_create),
        AgentCall::AlertCreate(macd_alert),
        AgentCall::AlertCreate(boll_alert),
        AgentCall::AlertUpdate(
            agent::AlertUpdate::new(
                "alert-1",
                Some(true),
                Some("price_below"),
                Some("240.00"),
                Some(json!({"period": 50, "interval_secs": 300})),
            )
            .expect("a change"),
        ),
        AgentCall::AlertUpdate(
            agent::AlertUpdate::new(
                "alert-1",
                None,
                Some("macd_above_signal"),
                None,
                Some(json!({
                    "interval_secs": 86400, "fast_period": 12, "slow_period": 26, "signal_period": 9
                })),
            )
            .expect("a macd change"),
        ),
        AgentCall::AlertUpdate(
            agent::AlertUpdate::new(
                "alert-1",
                None,
                Some("price_above_boll_upper"),
                None,
                Some(
                    json!({"interval_secs": 3600, "period": 20, "std_dev": 2.0, "ma_type": "ema"}),
                ),
            )
            .expect("a bollinger change"),
        ),
        AgentCall::AlertDelete(alert_delete),
        AgentCall::AlertsMarkRead(agent::AlertsRead::events(&syms(&["evt-1"])).expect("one event")),
        AgentCall::AlertsMarkRead(
            agent::AlertsRead::through("2026-09-01T00:00:00Z").expect("an instant"),
        ),
        AgentCall::ScanCreate(Box::new(scan_create)),
        AgentCall::ScanUpdateConfig(
            agent::ScanConfig::new(
                "scan-1",
                Some(("Volume", "desc")),
                Some(vec![expression_column()]),
            )
            .expect("a sort and columns"),
        ),
        AgentCall::ScanUpdateFilters(
            agent::ScanFilters::new("scan-1", vec![enum_filter()]).expect("a typed filter"),
        ),
        AgentCall::ScanPreview(scan_preview),
        AgentCall::LegendChartSettings(legend_chart),
        AgentCall::AddLegendIndicator(
            agent::AddLegendIndicator::new("chart-1", "Level 2").expect("both named"),
        ),
    ];

    let mut out: Vec<(&'static str, Value)> = Vec::new();
    out.extend(reads.iter().map(|c| (c.tool_name(), c.arguments())));
    out.extend(orders_.iter().map(|c| (c.tool_name(), c.arguments())));
    out.extend(agents.iter().map(|c| (c.tool_name(), c.arguments())));
    out
}

/// Every example dispatches through its OWN list and neither of the others — the
/// tripwire, over the same instances the schema checks use.
#[test]
fn every_variant_dispatches_through_exactly_one_list() {
    for (name, _) in examples() {
        let membership = [
            ALLOWED_TOOLS.contains(&name),
            ORDER_TOOLS.contains(&name),
            AGENT_TOOLS.contains(&name),
        ];
        assert_eq!(
            membership.iter().filter(|m| **m).count(),
            1,
            "{name} is in {membership:?} of (reads, orders, agent); it must be in exactly one"
        );
    }
}

fn schema() -> Vec<Value> {
    serde_json::from_str(include_str!("fixtures/tools-list.json"))
        .expect("the server's own tools/list parses")
}

fn input_schema<'a>(tools: &'a [Value], name: &str) -> &'a Value {
    tools
        .iter()
        .find(|t| t.get("name").and_then(Value::as_str) == Some(name))
        .and_then(|t| t.get("inputSchema"))
        .unwrap_or_else(|| panic!("{name} is not in the server's list"))
}

fn names(tools: &[Value]) -> BTreeSet<String> {
    tools
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// The user's Legend UI state but Taji's own layout's: listed, not Taji's to call. No request type spells
/// them and no dispatch list holds them.
const LEGEND_TOOLS: &[&str] = &[
    "add_legend_drawing",
    "create_legend_custom_indicator",
    "delete_legend_drawing",
    "get_legend_chart_values",
    "get_legend_custom_indicators",
    "get_legend_drawings",
    "get_legend_script_reference",
    "remove_legend_indicator",
    "update_legend_custom_indicator",
    "update_legend_drawing",
    "update_legend_indicator",
];

/// Declared properties this crate never sends, each with why: `(tool, path, why)`,
/// the path dotted into nested objects and `[]` for array items.
const NOT_SENT: &[(&str, &str, &str)] = &[
    (
        "add_legend_indicator",
        "parameters",
        "omitted so the indicator takes the vendor's defaults (Level 2: maxRows 100, AUTO)",
    ),
    (
        "add_legend_indicator",
        "parameters[].name",
        "omitted so the indicator takes the vendor's defaults (Level 2: maxRows 100, AUTO)",
    ),
    (
        "add_legend_indicator",
        "parameters[].value",
        "omitted so the indicator takes the vendor's defaults (Level 2: maxRows 100, AUTO)",
    ),
    (
        "get_equity_technical_indicators",
        "symbol",
        "deprecated for `symbols`; the schema takes one or the other",
    ),
    (
        "update_scan_filters",
        "filters[].expression",
        "the tool rejects expression filters here: `ScanFilters::new` refuses them (create_scan carries them)",
    ),
    (
        "update_scan_filters",
        "filters[].display_title",
        "only used with an expression filter, which this tool rejects",
    ),
    (
        "review_option_order",
        "chain_symbol",
        "the schema says do not send: review reads it off the legs",
    ),
    (
        "review_option_order",
        "underlying_type",
        "the schema says do not send: review reads it off the legs",
    ),
];

/// `value` against the subset of JSON Schema the server's schemas use: `type` (a
/// word or a union), `properties`, `required`, `additionalProperties` and `items`.
fn conform(schema: &Value, value: &Value, path: &str, out: &mut Vec<String>) {
    let kinds: Vec<&str> = match schema.get("type") {
        Some(Value::String(one)) => vec![one.as_str()],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let fits = |kind: &str| match kind {
        "null" => value.is_null(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => false,
    };
    if !kinds.is_empty() && !kinds.iter().any(|kind| fits(kind)) {
        out.push(format!("{path}: {value} is not {kinds:?}"));
        return;
    }
    if let Some(object) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);
        for key in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !object.contains_key(key) {
                out.push(format!("{path}: missing required {key:?}"));
            }
        }
        for (key, field) in object {
            let at = format!("{path}.{key}");
            match (
                properties.and_then(|p| p.get(key)),
                schema.get("additionalProperties"),
            ) {
                (Some(declared), _) => conform(declared, field, &at, out),
                (None, Some(Value::Bool(false))) => out.push(format!("{at}: not declared")),
                (None, _) => {}
            }
        }
    }
    if let (Some(rows), Some(items)) = (value.as_array(), schema.get("items")) {
        for (i, row) in rows.iter().enumerate() {
            conform(items, row, &format!("{path}[{i}]"), out);
        }
    }
}

/// Every tool the server lists is spellable or a Legend tool, and nothing here
/// names a tool it does not list.
#[test]
fn every_tool_the_server_lists_is_spellable_and_nothing_else_is() {
    let listed = names(&schema());
    let spelled: BTreeSet<String> = examples()
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect();
    let unported: Vec<&String> = listed
        .difference(&spelled)
        .filter(|name| !LEGEND_TOOLS.contains(&name.as_str()))
        .collect();
    let invented: Vec<&String> = spelled.difference(&listed).collect();
    assert!(
        unported.is_empty() && invented.is_empty(),
        "not ported: {unported:?}\nnot on the server: {invented:?}"
    );
}

/// Every example's arguments conform to its tool's input schema: no undeclared
/// key, no missing required one, every value of the declared type, nested
/// objects included.
#[test]
fn every_emitted_argument_conforms_to_the_input_schema() {
    let tools = schema();
    let mut out = Vec::new();
    for (name, arguments) in examples() {
        conform(input_schema(&tools, name), &arguments, name, &mut out);
    }
    assert!(out.is_empty(), "{}", out.join("\n"));
}

/// Every declared property's dotted path, nested objects and array items
/// included: `legs[].side` is `side` on each element of `legs`.
fn declared_paths(schema: &Value, prefix: &str, out: &mut Vec<String>) {
    for (key, field) in schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        out.push(format!("{prefix}{key}"));
        declared_paths(field, &format!("{prefix}{key}."), out);
        if let Some(items) = field.get("items") {
            declared_paths(items, &format!("{prefix}{key}[]."), out);
        }
    }
}

/// Every path an argument value sends, in the same spelling.
fn sent_paths(value: &Value, prefix: &str, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (key, field) in object {
                out.insert(format!("{prefix}{key}"));
                sent_paths(field, &format!("{prefix}{key}."), out);
            }
        }
        Value::Array(rows) => {
            for row in rows {
                let element = format!("{}[].", prefix.trim_end_matches('.'));
                sent_paths(row, &element, out);
            }
        }
        _ => {}
    }
}

/// The JSON pointer of a dotted path into a tool's input schema.
fn schema_pointer(path: &str) -> String {
    path.split('.')
        .map(|part| match part.strip_suffix("[]") {
            Some(name) => format!("/properties/{name}/items"),
            None => format!("/properties/{part}"),
        })
        .collect()
}

/// Every property the server declares, at any depth, is one some example sends, or
/// is in [`NOT_SENT`] with its reason: a parameter the server added is a failure
/// here.
#[test]
fn every_declared_property_is_one_this_crate_can_send() {
    let tools = schema();
    let mut sent: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (name, arguments) in examples() {
        sent_paths(&arguments, "", sent.entry(name).or_default());
    }
    let mut unsent = Vec::new();
    for (name, paths) in &sent {
        let mut declared = Vec::new();
        declared_paths(input_schema(&tools, name), "", &mut declared);
        for path in declared {
            let excused = NOT_SENT.iter().any(|(t, p, _)| t == name && *p == path);
            if !paths.contains(&path) && !excused {
                unsent.push(format!("{name}.{path}"));
            }
        }
    }
    for (tool, path, _) in NOT_SENT {
        assert!(
            input_schema(&tools, tool)
                .pointer(&schema_pointer(path))
                .is_some(),
            "NOT_SENT names {tool}.{path}, which the server no longer declares"
        );
    }
    assert!(unsent.is_empty(), "never sent: {unsent:?}");
}

/// The three dispatch lists are the server's names, disjoint, and with the
/// Legend tools (in none of them) cover the whole list.
#[test]
fn the_three_lists_partition_the_servers_own_list() {
    let listed = names(&schema());
    let mut union: BTreeSet<&str> = BTreeSet::new();
    for (label, list) in [
        ("ALLOWED_TOOLS", ALLOWED_TOOLS),
        ("ORDER_TOOLS", ORDER_TOOLS),
        ("AGENT_TOOLS", AGENT_TOOLS),
        ("LEGEND_TOOLS", LEGEND_TOOLS),
    ] {
        for name in list {
            assert!(
                listed.contains(*name),
                "{label} names {name:?}, which the server does not list"
            );
            assert!(union.insert(name), "{name:?} is in two lists");
        }
    }
    assert_eq!(
        union.len(),
        listed.len(),
        "the lists cover {} of the server's {} tools",
        union.len(),
        listed.len()
    );
}
