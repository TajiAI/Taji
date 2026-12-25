//! Alpaca's reads: what `READS` names, one substrate call each off the linked
//! key, and the account reads under `trading/<acct>/`. Nothing here computes
//! or joins — each vendor row goes out as one row, stamped `ts_utc`, but a
//! `trades` or `quotes` span's, each its tick.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::aggregator;
use crate::corporate_actions::{self, parse_pages};
use crate::live::{Channel, TickFrame, Ticks};
use crate::reads::{
    self, CHAINS_FORMAT, ChainFilter, INSTRUMENT_FORMAT, NEWS_FORMAT, SCREENER_FORMAT,
    STATISTICS_FORMAT,
};
use crate::{AlpacaClient, HistoryFeed, provider};
use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{
    Access, CostClass, Depth, Interval, ProviderCap,
};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::facts::{self, Facts, Style};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::reference::{self, knowable};
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw};
use taji_plugin::vendor::brokerage::{
    Aggressor, DataProduct, EquitySession, InstrumentClass, OptionRight, QuoteTick, ReadError,
    Trade, TradeTick,
};
use tokio::sync::broadcast;

use taji_plugin::Cx;
use taji_plugin::vendor::book::{BookSide, PriceBook};
use taji_plugin::vendor::brokerage::Subject;
use taji_plugin::vendor::chain::{self, ChainWindow};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start, px};
use taji_plugin::vendor::{
    ClassGrant, Day, Env, Hotlist, Pair, Plan, Pulled, Rows, Seated, Source, Span, TickAsk,
    TickEvent, TickTx, Unit, VendorError, Words, read, ticks, vendor_error,
};

/// Each measured on the paper key (`plugins/alpaca/README.md`). Bars ride the
/// hub's cache-first history for every class; the live half is its seat's
/// stream: the equity tape, and the crypto socket. Alpaca's
/// option stream serves trades and quotes, no bars. A point quote is the
/// snapshot, and the crypto book the vendor's latest, streamed or read now;
/// equity quote history is SIP's, never IEX. Equity search narrows the store's
/// day-held `/v2/assets` ([`roster`]), and `instrument` reads its row; a pair's `instrument` is its own
/// `/v2/assets/{symbol}` row, which alone carries the pair's increments, and an option's
/// its `/v2/options/contracts/{symbol}` row. Alpaca's published order rules (an
/// equity's price ladder and share step, a USD pair's $10 minimum) are stated
/// in that row's `facts` and `min_notional`.
/// How close to now the SIP feed refuses a bars read outright — measured, not
/// documented by the vendor. An ask inside the window is clipped rather than
/// refused.
pub const SIP_CLIP_SECS: i64 = 960;

/// What a batch read answers: each item's pair or its refusal.
type Rowed = Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError>;

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Trades, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::History),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::News, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Status, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Trades, Span::Live),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Trades, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Depth, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Depth, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::History),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::History),
    (
        InstrumentClass::Crypto,
        DataProduct::Screener,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
];

const BAR: &[&str] = &["vwap", "trade_count"];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]).
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (InstrumentClass::Equity, DataProduct::Bars, BAR),
    (InstrumentClass::Option, DataProduct::Bars, BAR),
    (InstrumentClass::Crypto, DataProduct::Bars, BAR),
    (
        InstrumentClass::Equity,
        DataProduct::Trades,
        &[
            "size",
            "conditions",
            "delayed",
            "last_eligible",
            "off_exchange",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Trades,
        &["size", "conditions", "delayed"],
    ),
    // Only a coin's print states its taker side (`tks`).
    (
        InstrumentClass::Crypto,
        DataProduct::Trades,
        &["size", "delayed", "aggressor"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Quotes,
        &[
            "bid",
            "ask",
            "bid_size",
            "ask_size",
            "delayed",
            "last",
            "last_conditions",
        ],
    ),
    // plan: `opra` is the book as quoted; `indicative` (no OPRA agreement) modifies it and delays the last.
    (
        InstrumentClass::Option,
        DataProduct::Quotes,
        &[
            "bid",
            "ask",
            "bid_size",
            "ask_size",
            "delayed",
            "last",
            "last_conditions",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size", "delayed", "last"],
    ),
    // Contract facts and open interest off `/v2/options/contracts`, the book, last, volume, IV and
    // greeks off `OptionSnapshot` (docs.alpaca.markets/reference/optionchain and
    // /reference/optionsnapshots, fetched 2026-12-03: no open interest there).
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "tradable",
            "multiplier",
            "ticks",
            "style",
            "open_interest",
            "bid", // plan: `indicative` modifies the book, as the option quotes'
            "ask",
            "last",
            "volume",
            "iv",
            "delta",
            "gamma",
            "theta",
            "vega",
            "rho",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &[
            "class",
            "exchange",
            "tick_size",
            "quantity_step",
            "tradable",
            "shortable",
            "easy_to_borrow",
            "fractionable",
            "marginable",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "tick_size",
            "quantity_step",
            "min_quantity",
            "tradable",
            "shortable",
            "fractionable",
            "marginable",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class", "exchange", "active"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "name",
            "exchange",
            "cusip",
            "tradable",
            "shortable",
            "fractionable",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "tradable",
            "shortable",
            "fractionable",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::News,
        &[
            "updated_utc",
            "summary",
            "body",
            "url",
            "author",
            "source",
            "image_url",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        &[
            "ex_date",
            "record_date",
            "pay_date",
            "effective_date",
            "amount",
            "ratio_from",
            "ratio_to",
            "new_symbol",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        &[
            "last",
            "change",
            "change_pct",
            "volume",
            "list",
            "trade_count",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Screener,
        &[
            "last",
            "change",
            "change_pct",
            "volume",
            "list",
            "trade_count",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &["auction_open", "auction_close", "call_volume", "put_volume"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Status,
        &[
            "action",
            "reason",
            "is_trading",
            "is_quoting",
            "is_short_restricted",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Depth,
        &["side", "price", "size"],
    ),
];

/// The products it reads without `symbols`.
pub(crate) const MARKET_WIDE: &[DataProduct] = &[DataProduct::News];

/// The reads [`details_rows`] maps.
pub(crate) const DETAILS_FROM: &[DataProduct] = &[DataProduct::Instrument];

/// The raw formats [`parse`] reads.
const FORMATS: [&str; 7] = [
    NEWS_FORMAT,
    corporate_actions::FORMAT,
    STATISTICS_FORMAT,
    SCREENER_FORMAT,
    INSTRUMENT_FORMAT,
    SEARCH_FORMAT,
    CHAINS_FORMAT,
];

/// Alpaca's bars row.
static CAP: ProviderCap = ProviderCap {
    // `StockBars`, `OptionBars` and `CryptoBars`, measured 2026-09-23
    // (`plugins/alpaca/README.md`).
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Option,
        InstrumentClass::Crypto,
    ],
    intervals: &Interval::FROM_MINUTE,
    // A read's latency follows the minutes it spans, whatever its bars: flat
    // to about 1,000 (`plugins/alpaca/README.md`). `1Hour` is flat to about two
    // extended sessions (32 bars), then grows with the span and pages (M 2026-11-03).
    first: &[
        (Interval::OneMinute, 1_000),
        (Interval::FiveMinute, 200),
        (Interval::HalfHour, 33),
        (Interval::Hour, 32),
        (Interval::FourHour, 20),
    ],
    narrowed: &[],
    // Probed 2026-10-25: equity 1m and 1D from
    // 2016-01-04, option 1D from 2024-01-01, crypto 1m and 1D from 2021-01-01.
    // Option 1m: first bar 2024-01-18 on SPY240119C00470000 and SPY240315C00510000
    // (probed 2026-10-31); the 2024-01-01 floor is the option history's.
    depth: &[
        (
            InstrumentClass::Equity,
            Interval::OneMinute,
            Depth::Since(1_451_865_600),
        ),
        (
            InstrumentClass::Equity,
            Interval::Daily,
            Depth::Since(1_451_865_600),
        ),
        (
            InstrumentClass::Option,
            Interval::Daily,
            Depth::Since(1_704_067_200),
        ),
        (
            InstrumentClass::Option,
            Interval::OneMinute,
            Depth::Since(1_704_067_200),
        ),
        (
            InstrumentClass::Crypto,
            Interval::OneMinute,
            Depth::Since(1_609_459_200),
        ),
        (
            InstrumentClass::Crypto,
            Interval::Daily,
            Depth::Since(1_609_459_200),
        ),
    ],
    // `adjustment` takes `raw`, `split`, `dividend`, `spin-off`, `all` or a comma list
    // (docs.alpaca.markets/reference/stockbars, fetched 2026-10-16).
    adjustments: &[
        Adjustment::Raw,
        Adjustment::Split,
        Adjustment::SplitSpinoff,
        Adjustment::SplitDividendSpinoff,
    ],
    volumeless: &[],
    cost: CostClass::Free,
    rate_per_min: 200,
    // 5m and 30m native in every class; 1h on the equity tape's extended and
    // 24h grids, crypto's every tier.
    native: &[
        (
            InstrumentClass::Equity,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Index,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Future,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Option,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::FutureOption,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Forex,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Equity,
            &[EquitySession::Extended, EquitySession::H24],
            &[Interval::Hour],
        ),
        (
            InstrumentClass::Crypto,
            &EquitySession::ALL,
            &[
                Interval::FiveMinute,
                Interval::HalfHour,
                Interval::Hour,
                Interval::FourHour,
            ],
        ),
    ],
    // A Basic key's history stops its plan's lateness short of now (the hub
    // reads it off the grant); ATP's and crypto's run to now.
    clip_s: &[],
    basisless: false,
    forms_day: true,
};

/// What it serves of an equity past the regular session.
const BARS_AND_TRADES: &[DataProduct] = &[DataProduct::Bars, DataProduct::Trades];

/// What Alpaca declares.
pub static FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
    id: "alpaca",
    seat: taji_plugin::vendor::Seat::Venue,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    market_wide: MARKET_WIDE,
    hotlists: HOTLISTS,
    details_from: DETAILS_FROM,
    sessions: &[
        (
            InstrumentClass::Equity,
            EquitySession::Extended,
            BARS_AND_TRADES,
        ),
        (InstrumentClass::Equity, EquitySession::H24, BARS_AND_TRADES),
        (InstrumentClass::Equity, EquitySession::Pre, BARS_AND_TRADES),
        (
            InstrumentClass::Equity,
            EquitySession::Post,
            BARS_AND_TRADES,
        ),
    ],
    lists: &[InstrumentClass::Equity],
    formats: &FORMATS,
    // A Basic key's reach_share, 20.
    permits: 40,
    tiers: &[("atp", || plan(true)), ("basic", || plan(false))],
    // Its overnight socket beside SIP.
    overnight_live: true,
    // The tier marker's grants.
    gated: &[
        InstrumentClass::Equity,
        InstrumentClass::Option,
        InstrumentClass::Crypto,
    ],
    now_only: &[
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Crypto, DataProduct::Instrument),
        (InstrumentClass::Option, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Crypto, DataProduct::Screener),
        (InstrumentClass::Crypto, DataProduct::Depth),
        (InstrumentClass::Equity, DataProduct::Fundamentals),
        (InstrumentClass::Index, DataProduct::Fundamentals),
        (InstrumentClass::Future, DataProduct::Fundamentals),
        (InstrumentClass::Option, DataProduct::Fundamentals),
        (InstrumentClass::Crypto, DataProduct::Fundamentals),
        (InstrumentClass::FutureOption, DataProduct::Fundamentals),
        (InstrumentClass::Forex, DataProduct::Fundamentals),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    parse,
    rows,
    bars: Some((crate::BARS_FORMAT, bars)),
    bars_cap: Some(&CAP),
    quote_batch: crate::reads::MAX_SNAPSHOT_SYMBOLS,
    delayed_feeds: DELAYED_FEEDS,
    stamps_book: true,
    offer: Some(&crate::offer::OFFER),
    // The crypto book is `us-1`'s (Kraken US, `CRYPTO_PATH`) whole server-side book; its docs name no
    // level count and Kraken US has no ISO 10383 MIC
    // (docs.alpaca.markets/docs/real-time-crypto-pricing-data and /reference/cryptolatestorderbooks-1,
    // fetched 2026-12-01).
    book: &[(
        InstrumentClass::Crypto,
        taji_plugin::vendor::BookScope {
            levels: None,
            venues: None,
        },
    )],
    ..taji_plugin::vendor::Facts::NONE
};

/// `raw`'s typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Instrument => Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Search => Rows::Search(search_rows(raw, seen)),
        DataProduct::Details => Rows::Details(details_rows(raw, seen)),
        DataProduct::News => Rows::News(news_rows(raw, seen)),
        DataProduct::CorporateActions => Rows::CorporateActions(corporate_actions_rows(raw, seen)),
        DataProduct::Screener => Rows::Screener(screener_rows(raw, seen)),
        DataProduct::Statistics => Rows::Statistics(statistics_rows(raw, seen)),
        DataProduct::Depth => Rows::Depth(depth_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// `item`'s bars in `pages`; a pair's volume is fractional.
fn bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    _pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    let coin = item.class() == Some(InstrumentClass::Crypto);
    crate::parse_bars(format, pages, &item.key(), coin).map_err(|e| e.to_string())
}

/// Alpaca as a [`Source`]: the client the hub holds as its seat, which every
/// read goes through, and the trading host, which its venue arm resolves too,
/// handed in at registration.
pub struct Alpaca {
    /// The hub holds it (its REST client and stream, one socket per key): a
    /// relink that drops them ends the socket, and the next ask builds again
    /// off the login the hub admitted.
    seated: Mutex<Weak<AlpacaClient>>,
    /// The trading host a key of an env answers on.
    host: fn(Env) -> &'static str,
    /// The client a test seats, which every read goes through.
    #[cfg(any(test, feature = "test-support"))]
    held: Option<Arc<AlpacaClient>>,
    /// The data and streaming host a test's clients dial instead of Alpaca's.
    #[cfg(any(test, feature = "test-support"))]
    data: Option<&'static str>,
}

impl Default for Alpaca {
    fn default() -> Self {
        Alpaca::new(crate::venue::trading_url)
    }
}

impl Alpaca {
    pub fn new(host: fn(Env) -> &'static str) -> Self {
        Self {
            seated: Mutex::default(),
            host,
            #[cfg(any(test, feature = "test-support"))]
            held: None,
            #[cfg(any(test, feature = "test-support"))]
            data: None,
        }
    }

    /// An Alpaca whose clients dial `trading` for an env's trading host and
    /// `data` for market data and the stream, each still built off the
    /// vault's pair. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn on_hosts(trading: fn(Env) -> &'static str, data: &'static str) -> Self {
        Self {
            data: Some(data),
            ..Self::new(trading)
        }
    }

    /// An Alpaca whose every read goes through `client`. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn over(client: AlpacaClient) -> Self {
        Self {
            held: Some(Arc::new(client)),
            ..Self::new(|_| crate::PAPER_TRADING_URL)
        }
    }

    /// The hub's login on the pair and its own trading host: paper's, else
    /// live's. Either answers the data host and the socket, the same on both;
    /// a trading-host read (`/v2/assets`, `/v2/calendar`) goes to the host of
    /// the env that answered, because paper and live keys are separate pairs.
    pub fn login(&self, cx: &Cx) -> Result<(Login, &'static str), VendorError> {
        [Env::Paper, Env::Live]
            .into_iter()
            .find_map(|env| Some((cx.login(Some(env))?, (self.host)(env))))
            .ok_or(VendorError::NoStoredCredentials)
    }

    /// A client over the pair's login, its data and trading hosts kept warm
    /// while it lives, a data connection per bulk read the gate holds at once.
    /// Inside a runtime: the client spawns its request reporter on it.
    fn build(&self, cx: &Cx) -> Result<Arc<AlpacaClient>, VendorError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(held) = &self.held {
            return Ok(held.clone());
        }
        let (login, host) = self.login(cx)?;
        let limits = crate::ratelimit::limits(&login);
        let client = AlpacaClient::new(login, host, limits);
        #[cfg(any(test, feature = "test-support"))]
        let client = match self.data {
            Some(url) => client.with_data_url(url).with_stream_url(url),
            None => client,
        };
        let client = Arc::new(client);
        let connections = FACTS.permits / 2;
        cx.keep_warm(&client, crate::WARM_EVERY, move |c| async move {
            c.warm(connections).await;
        });
        Ok(client)
    }

    /// The client the hub holds as this source's seat. A read builds none:
    /// only [`Source::seat`] and [`Source::history`] do, inside the hub's
    /// runtime.
    fn client(&self) -> Result<Arc<AlpacaClient>, VendorError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(held) = &self.held {
            return Ok(held.clone());
        }
        lock(&self.seated)
            .upgrade()
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for Alpaca {
    fn facts(&self) -> &'static taji_plugin::vendor::Facts {
        &FACTS
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::ratelimit::rate_limits()
    }

    /// The data and streaming hosts; each env's trading host is its arm's.
    fn hosts(&self) -> Vec<String> {
        crate::HOSTS.iter().map(|&host| host.to_owned()).collect()
    }

    /// A client over the vault's pair, both the hub's REST client and its
    /// stream: a key gets one socket, which the bars and the ticks share.
    /// Built anew at each seat, so a relink's pair is the one read. No pair,
    /// nothing.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let mut seated = lock(&self.seated);
        match self.build(cx) {
            Ok(client) => {
                *seated = Arc::downgrade(&client);
                Some(Seated {
                    history: Some(client.clone()),
                    live: Some(client),
                    kept: false,
                })
            }
            Err(why) => {
                log::warn!("hub: alpaca streams nothing ({why})");
                *seated = Weak::new();
                None
            }
        }
    }

    /// The tier marker's plan: `link/venue/redetect` asked the vendor.
    async fn probe(&self, cx: &Cx) -> Option<Plan> {
        Some(tiered(cx.tier().as_deref()))
    }

    /// The tier marker's plan, which a redetect may have rewritten.
    fn replan(&self, cx: &Cx) -> Option<Plan> {
        Some(tiered(cx.tier().as_deref()))
    }

    /// The seated client, else one built off the login the hub admitted; a
    /// build that failed is not kept, so a pair admitted since (a seat, an
    /// unlock, a relink) answers the next ask.
    fn history(&self, cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        let mut seated = lock(&self.seated);
        if let Some(client) = seated.upgrade() {
            return Ok(client);
        }
        let built = self.build(cx)?;
        *seated = Arc::downgrade(&built);
        Ok(built)
    }

    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        let (class, feed, snapshot) = snapshot(self, cx, item).await?;
        Ok(quote_ticks(&item.key(), class, &snapshot, feed, now))
    }

    async fn quotes_now(
        &self,
        cx: &Cx,
        class: InstrumentClass,
        items: &[Subject],
        now: i64,
    ) -> Rowed {
        quotes_now(self, cx, class, items, now).await
    }

    async fn quote_legs(
        &self,
        cx: &Cx,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        quote_legs(self, cx, rows).await.map(Some)
    }

    async fn forming_day(
        &self,
        cx: &Cx,
        item: &Subject,
        open: i64,
    ) -> Result<Option<Day>, VendorError> {
        let (_, _, snapshot) = snapshot(self, cx, item).await?;
        Ok(day_of(&snapshot, open))
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        read(self, cx, ask).await
    }

    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        raw_read(self, cx, ask).await
    }

    fn open_ticks(
        &self,
        cx: &Cx,
        ask: &TickAsk,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        open_ticks(self, cx, ask, tx)
    }
}

/// What the key's plan grants, off the tier word `link/venue/redetect` wrote
/// ([`Cx::tier`]): `atp` is real time on equities and options, any other
/// tier (a null one, no marker) the 15-minute `delayed_sip` floor every key
/// holds.
pub fn tiered(word: Option<&str>) -> Plan {
    plan(word == Some("atp"))
}

/// [`tiered`] for a key on `atp` or not. Crypto is real time on every tier.
pub fn plan(atp: bool) -> Plan {
    let grant = |access| {
        Some(ClassGrant {
            access: Some(access),
            ..ClassGrant::default()
        })
    };
    let stocks = if atp {
        Access::Realtime
    } else {
        Access::Delayed { late_s: 900 }
    };
    BTreeMap::from([
        (InstrumentClass::Equity, grant(stocks)),
        (InstrumentClass::Option, grant(stocks)),
        (InstrumentClass::Crypto, grant(Access::Realtime)),
    ])
}

/// The assets of an `instrument` or `search` body: an instrument row's `raw`,
/// a search row itself.
fn asset_rows(body: &Value) -> impl Iterator<Item = &Value> {
    body["rows"].as_array().into_iter().flatten().map(|row| {
        if row["raw"].is_object() {
            &row["raw"]
        } else {
            row
        }
    })
}

/// An asset's Taji class and kind. Alpaca lists a fund and a company alike
/// as `us_equity`, so an equity states no kind.
fn class_kind(asset: &Value) -> (Option<String>, Option<String>) {
    let (class, kind) = match asset["class"].as_str() {
        Some("us_equity") => ("equity", None),
        Some("crypto") => ("crypto", Some("crypto")),
        Some("us_option") => ("option", Some("option")),
        // A contract row states no `class`.
        None if asset["underlying_symbol"].is_string() => ("option", Some("option")),
        _ => return (None, None),
    };
    (Some(class.into()), kind.map(Into::into))
}

/// Each asset of an `instrument` body as its row: the increments, the
/// flags, the venue, an option contract's terms; known when fetched.
pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    asset_rows(raw)
        .filter_map(|a| {
            let (class, kind) = class_kind(a);
            Some(reference::instrument::Row {
                symbol: read::text(&a["symbol"])?,
                knowable_utc: knowable(None, None, first_seen),
                class,
                kind,
                exchange: read::text(&a["exchange"]),
                tick_size: px::from_json(&a["price_increment"]),
                multiplier: px::from_json(&a["multiplier"]),
                quantity_step: px::from_json(&a["min_trade_increment"]),
                min_quantity: px::from_json(&a["min_order_size"]),
                tradable: a["tradable"].as_bool(),
                shortable: a["shortable"].as_bool(),
                easy_to_borrow: match a["borrow_status"].as_str() {
                    Some("easy_to_borrow") => Some(true),
                    Some("hard_to_borrow") => Some(false),
                    _ => None,
                },
                fractionable: a["fractionable"].as_bool(),
                marginable: a["marginable"].as_bool(),
                expiry_date: a["expiration_date"]
                    .as_str()
                    .and_then(|d| d.parse::<chrono::NaiveDate>().ok()),
                underlying: read::text(&a["underlying_symbol"]),
                strike: px::from_json(&a["strike_price"]),
                right: read::text(&a["type"]),
                style: read::text(&a["style"]),
                ..Default::default()
            })
        })
        .collect()
}

/// Each asset of a `search` body as its row, `active` off its `status`.
pub(crate) fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
    asset_rows(raw)
        .filter_map(|a| {
            let (class, kind) = class_kind(a);
            Some(reference::search::Row {
                symbol: read::text(&a["symbol"])?,
                knowable_utc: knowable(None, None, first_seen),
                provider: Some(provider().wire().into()),
                name: read::text(&a["name"]),
                class,
                kind,
                exchange: read::text(&a["exchange"]),
                active: a["status"].as_str().map(|status| status == "active"),
                ..Default::default()
            })
        })
        .collect()
}

/// Each asset of an `instrument` body as its `details` row: name, venue,
/// CUSIP and flags.
pub(crate) fn details_rows(raw: &Value, first_seen: i64) -> Vec<reference::details::Row> {
    asset_rows(raw)
        .filter_map(|a| {
            Some(reference::details::Row {
                symbol: read::text(&a["symbol"])?,
                knowable_utc: knowable(None, None, first_seen),
                name: read::text(&a["name"]),
                kind: class_kind(a).1,
                exchange: read::text(&a["exchange"]),
                cusip: read::text(&a["cusip"]),
                tradable: a["tradable"].as_bool(),
                shortable: a["shortable"].as_bool(),
                fractionable: a["fractionable"].as_bool(),
                ..Default::default()
            })
        })
        .collect()
}

/// A body row's RFC 3339 key as UTC seconds, a fraction rounded up: a
/// floored second would be knowable before it was.
fn instant(row: &Value, key: &str) -> Option<i64> {
    let at: jiff::Timestamp = row[key].as_str()?.parse().ok()?;
    Some(at.as_second() + i64::from(at.subsec_nanosecond() > 0))
}

/// Each `news` body row ([`news_row`]), knowable at the later of its
/// `created_at` and `updated_at`.
pub(crate) fn news_rows(raw: &Value, _first_seen: i64) -> Vec<reference::news::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let published_utc = instant(row, "created_at")?;
            let updated_utc = instant(row, "updated_at");
            Some(reference::news::Row {
                id: match &row["id"] {
                    Value::Number(id) => id.to_string(),
                    id => read::text(id)?,
                },
                symbols: row["symbols"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(read::text)
                    .collect(),
                knowable_utc: updated_utc.map_or(published_utc, |u| u.max(published_utc)),
                published_utc,
                updated_utc,
                headline: read::text(&row["headline"])?,
                summary: read::text(&row["summary"]),
                body: read::html_text(&row["content"]),
                url: read::text(&row["url"]),
                author: read::text(&row["author"]),
                source: read::text(&row["source"]),
                image_url: largest_image(&row["images"]),
                provider: None,
                category: None,
                kind: None,
                popularity: None,
                reactions: None,
            })
        })
        .collect()
}

/// The `url` of a story's `images` entry in the largest size present: `large`,
/// else `small`, else `thumb`.
fn largest_image(images: &Value) -> Option<String> {
    let images = images.as_array()?;
    ["large", "small", "thumb"]
        .iter()
        .find_map(|size| images.iter().find(|image| image["size"] == *size))
        .and_then(|image| read::text(&image["url"]))
}

/// Each `corporate_actions` body row ([`action_rows`]): a cash dividend
/// `DVCA`, a stock dividend `DVSE`, a split `SPLF` or `SPLR`, a spin-off `SOFF`
/// (its parent the symbol), a merger `MRGR` (the acquiree the symbol, the
/// acquirer `new_symbol`, the cash per share `amount`, acquiree and acquirer
/// shares the ratio), a rename `CHAN` (the old symbol the symbol) and a
/// worthless removal `WRTH`. Alpaca states no announcement, so a row is
/// knowable at the end of its key date (ex, else effective, else process) or
/// when fetched, whichever is first; its id is the symbol, event (a merger's
/// with its kind) and key date (the substrate keeps no vendor id).
pub(crate) fn corporate_actions_rows(
    raw: &Value,
    first_seen: i64,
) -> Vec<reference::corporate_actions::Row> {
    use reference::Caev;
    let day = |v: &Value| v.as_str().and_then(|d| d.parse::<chrono::NaiveDate>().ok());
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            type Fields = (
                Caev,
                &'static str,
                Option<&'static str>,
                Option<(&'static str, &'static str)>,
            );
            let (caev, symbol, amount, ratio): Fields = match row["type"].as_str()? {
                "cash_dividend" => (Caev::Dvca, "symbol", Some("rate"), None),
                "stock_dividend" => (Caev::Dvse, "symbol", None, None),
                "split" => (
                    match row["kind"].as_str()? {
                        "forward" => Caev::Splf,
                        "reverse" => Caev::Splr,
                        _ => return None,
                    },
                    "symbol",
                    None,
                    Some(("old_rate", "new_rate")),
                ),
                "spin_off" => (
                    Caev::Soff,
                    "source_symbol",
                    None,
                    Some(("source_rate", "new_rate")),
                ),
                "merger" => (
                    Caev::Mrgr,
                    "acquiree_symbol",
                    Some("cash_rate"),
                    Some(("acquiree_rate", "acquirer_rate")),
                ),
                "name_change" => (Caev::Chan, "old_symbol", None, None),
                "worthless_removal" => (Caev::Wrth, "symbol", None, None),
                _ => return None,
            };
            let symbol = read::text(&row[symbol])?;
            let key = day(&row["ex_date"])
                .or_else(|| day(&row["effective_date"]))
                .or_else(|| day(&row["process_date"]))?;
            Some(reference::corporate_actions::Row {
                id: match caev {
                    Caev::Mrgr => format!("alpaca:{symbol}:MRGR-{}:{key}", row["kind"].as_str()?),
                    _ => format!("alpaca:{symbol}:{}:{key}", caev.word()),
                },
                symbol,
                knowable_utc: knowable(None, Some(key), first_seen).min(first_seen),
                caev: Some(caev),
                ex_date: day(&row["ex_date"]),
                record_date: day(&row["record_date"]),
                pay_date: day(&row["payable_date"]),
                effective_date: day(&row["effective_date"]),
                amount: amount.and_then(|field| px::from_json(&row[field])),
                ratio_from: ratio.and_then(|(from, _)| px::from_json(&row[from])),
                ratio_to: ratio.and_then(|(_, to)| px::from_json(&row[to])),
                new_symbol: read::text(&row["new_symbol"])
                    .or_else(|| read::text(&row["acquirer_symbol"])),
                ..Default::default()
            })
        })
        .collect()
}

/// A `screener` body's rows, knowable when fetched: each of the movers'
/// `gainers` and `losers` (price, change, percent change) and the
/// `most_actives` (volume, trade count), ranked within its list from 1, the
/// `list` its hotlist (`most_actives` by the body's `most_actives_by`, which
/// [`screener_body`] stamps from the `sort` word, default volume).
pub(crate) fn screener_rows(raw: &Value, first_seen: i64) -> Vec<reference::screener::Row> {
    let actives = if raw["most_actives_by"] == "trades" {
        "trade_count_leaders"
    } else {
        "share_volume_leaders"
    };
    [
        ("gainers", "percent_change_gainers"),
        ("losers", "percent_change_losers"),
        ("most_actives", actives),
    ]
    .into_iter()
    .flat_map(|(key, list)| {
        raw[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| Some((read::text(&m["symbol"])?, m)))
            .zip(1_i64..)
            .map(move |((symbol, m), rank)| reference::screener::Row {
                rank,
                symbol,
                item: String::new(),
                knowable_utc: knowable(None, None, first_seen),
                name: None,
                last: px::from_json(&m["price"]),
                change: px::from_json(&m["change"]),
                change_pct: px::from_json(&m["percent_change"]),
                volume: px::from_json(&m["volume"]),
                list: Some(list.into()),
                trade_count: px::from_json(&m["trade_count"]),
            })
    })
    .collect()
}

/// A `statistics` body's auction prints ([`auction_rows`]) of its `symbol`,
/// each an `auction_open` or `auction_close` at its own `t`, which is also
/// its `ts_init`: the SIP prints it then, and a history span states no
/// receive instant; and its daily option volumes ([`option_volume_rows`]), known
/// from their session's close.
pub(crate) fn statistics_rows(raw: &Value, _first_seen: i64) -> Vec<reference::statistics::Row> {
    let Some(symbol) = read::text(&raw["symbol"]) else {
        return Vec::new();
    };
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let at = row["timestamp_ns"].as_i64()?;
            Some(reference::statistics::Row {
                symbol: symbol.clone(),
                ts_event: at,
                ts_init: row["knowable_ns"].as_i64().unwrap_or(at),
                stat: Some(match (row["stat"].as_str(), row["auction"].as_str()) {
                    (Some(word), _) => reference::Stat::of_word(word)?,
                    (None, Some("open")) => reference::Stat::AuctionOpen,
                    (None, Some("close")) => reference::Stat::AuctionClose,
                    _ => return None,
                }),
                price: px::from_json(&row["price"]),
                quantity: px::from_json(&row["size"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The words this source honours that not every provider does.
pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Screener, Span::History, "market"),
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "sort"),
    // A past day's listing; a source serving chains at now
    // only takes no span.
    (DataProduct::Chains, Span::History, "from"),
    (DataProduct::Chains, Span::History, "to"),
];

/// Where Alpaca is asked a hotlist it ranks: first, its rows carry price
/// and change.
const HOTLIST_RANK: u8 = 0;

/// The hotlists Alpaca ranks over every US listing: `/v1beta1/screener/stocks/movers`
/// (gainers and losers by percent change) and `.../most-actives` `by` volume or
/// trades (docs.alpaca.markets/us/openapi/market-data-api.json).
pub(crate) const HOTLISTS: &[Hotlist] = &[
    Hotlist {
        list: "percent_change_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "gainers")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "losers")],
    },
    Hotlist {
        list: "share_volume_leaders",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "most_actives"), ("sort", "VOLUME")],
    },
    Hotlist {
        list: "trade_count_leaders",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "most_actives"), ("sort", "TRADES")],
    },
];

/// An Alpaca scan as its `scan` and `sort` words ask it: no `scan` is the
/// movers' two lists and the most actives by volume; `gainers` or `losers`
/// that list alone ([`screener_body`]); `most_actives` ranked by `sort`
/// (`VOLUME`, the default, or `TRADES`), a word no other scan takes.
async fn screener(
    client: &AlpacaClient,
    class: InstrumentClass,
    words: &BTreeMap<String, String>,
    top: usize,
) -> Result<Raw, VendorError> {
    let (scan, sort) = (words.get("scan"), words.get("sort"));
    if class == InstrumentClass::Crypto {
        if scan.is_some() || sort.is_some() {
            return Err(VendorError::Ask(
                "crypto movers take neither scan nor sort".into(),
            ));
        }
        return client.movers_raw("crypto", top).await.map_err(vendor_error);
    }
    let by = match sort.map(|s| s.to_ascii_uppercase()).as_deref() {
        None | Some("VOLUME") => "volume",
        Some("TRADES") => "trades",
        Some(other) => {
            return Err(VendorError::Ask(format!(
                "sort: VOLUME or TRADES, not {other}"
            )));
        }
    };
    if sort.is_some() && scan.map(String::as_str) != Some("most_actives") {
        return Err(VendorError::Ask(
            "sort: only beside scan most_actives".into(),
        ));
    }
    match scan.map(String::as_str) {
        None => {
            let mut raw = client
                .movers_raw("stocks", top)
                .await
                .map_err(vendor_error)?;
            let actives = client
                .most_actives_raw(top, "volume")
                .await
                .map_err(vendor_error)?;
            raw.request.extend(actives.request);
            raw.pages.extend(actives.pages);
            Ok(raw)
        }
        Some("gainers" | "losers") => client.movers_raw("stocks", top).await.map_err(vendor_error),
        Some("most_actives") => client.most_actives_raw(top, by).await.map_err(vendor_error),
        Some(other) => Err(VendorError::Ask(format!(
            "scan: gainers, losers or most_actives, not {other}"
        ))),
    }
}

/// [`screener`]'s answers as the scan's body: with no `scan`, the movers beside
/// the most actives; `gainers` or `losers`, that list alone. `most_actives_by`
/// is the asked `sort`, which no answer states.
fn screener_body(words: &BTreeMap<String, String>, pages: &[Bytes]) -> Result<Value, String> {
    let mut answers = reads::answers(pages)
        .map_err(|e| e.to_string())?
        .into_iter();
    let mut body = answers.next().ok_or("no answer")?;
    let scan = words.get("scan").map(String::as_str);
    if let Some(fields) = body.as_object_mut() {
        let by = words.get("sort").map_or("volume", |s| {
            if s.eq_ignore_ascii_case("trades") {
                "trades"
            } else {
                "volume"
            }
        });
        fields.insert("most_actives_by".into(), by.into());
        match scan {
            None => {
                if let Some(actives) = answers.next() {
                    fields.insert("most_actives".into(), actives["most_actives"].clone());
                }
            }
            Some("gainers") => drop(fields.remove("losers")),
            Some("losers") => drop(fields.remove("gainers")),
            Some(_) => {}
        }
    }
    Ok(body)
}

/// `item`'s class, the `feed` that answered and Alpaca's snapshot: SIP else
/// delayed SIP for a stock (a forming day's too, never IEX), OPRA else
/// indicative for an OCC contract, the crypto snapshot for a pair
/// (`AlpacaClient::snapshot`). This device holding no Alpaca key is the
/// refusal, and so is a symbol the vendor holds no snapshot for.
async fn snapshot(
    alpaca: &Alpaca,
    cx: &Cx,
    item: &Subject,
) -> Result<(InstrumentClass, &'static str, Value), VendorError> {
    let symbol = &spelled(item)?;
    let class =
        (item.class()).ok_or_else(|| VendorError::Vendor(format!("{item} is no instrument")))?;
    let (feed, snapshot) = cx
        .call(async {
            (alpaca.client()?)
                .snapshot(class, symbol)
                .await
                .map_err(vendor_error)
        })
        .await?;
    if !snapshot.is_object() {
        return Err(VendorError::Vendor(format!(
            "Alpaca holds no snapshot for {symbol}"
        )));
    }
    Ok((class, feed, snapshot))
}

/// The snapshot's `dailyBar` where it is the day of the session opening at
/// `open` (pre-market it is still the day before), as sent; `as_of` the
/// latest trade's second, else the bar's.
fn day_of(snapshot: &Value, open: i64) -> Option<Day> {
    let bar = &snapshot["dailyBar"];
    let second = |t: &Value| ticks::rfc3339_ns(t).map(|ns| ns.div_euclid(1_000_000_000));
    let time = second(&bar["t"])?;
    if bar_start(time, Timeframe::Daily) != bar_start(open, Timeframe::Daily) {
        return None;
    }
    let figure = |key| px::from_json(&bar[key]);
    Some(Day {
        bar: OHLCV {
            time,
            open: figure("o")?,
            high: figure("h")?,
            low: figure("l")?,
            close: figure("c")?,
            volume: figure("v")?,
            ..OHLCV::default()
        },
        provider: provider(),
        as_of: second(&snapshot["latestTrade"]["t"]).unwrap_or(time),
    })
}

/// `symbols`' snapshots off one [`AlpacaClient::snapshots`] call as rows; a
/// symbol the vendor holds none for is left out. Equity and crypto only: an
/// option is quoted per symbol.
async fn quotes_now(
    alpaca: &Alpaca,
    cx: &Cx,
    class: InstrumentClass,
    items: &[Subject],
    now: i64,
) -> Rowed {
    if !matches!(class, InstrumentClass::Equity | InstrumentClass::Crypto) {
        return Err(VendorError::NoSource(format!(
            "alpaca reads no {} quote list",
            class.wire()
        )));
    }
    let (items, symbols): (Vec<&Subject>, Vec<String>) = items
        .iter()
        .filter_map(|item| Some((item, spell(item)?)))
        .unzip();
    let (feed, snapshots) = cx
        .call(async {
            (alpaca.client()?)
                .snapshots(class, &symbols)
                .await
                .map_err(vendor_error)
        })
        .await?;
    Ok(items
        .iter()
        .zip(&symbols)
        .filter(|(_, symbol)| snapshots[symbol.as_str()].is_object())
        .map(|(item, symbol)| {
            let pair = quote_ticks(symbol, class, &snapshots[symbol.as_str()], feed, now);
            ((*item).clone(), Ok(pair))
        })
        .collect())
}

/// Every leg's `OptionSnapshots` book onto its row off one
/// `GET /v1beta1/options/snapshots?symbols=` (comma-joined, up to 100), opra
/// else indicative: the feed that answered.
async fn quote_legs(
    alpaca: &Alpaca,
    cx: &Cx,
    rows: &mut [ChainRow],
) -> Result<&'static str, VendorError> {
    let symbols: Vec<String> = rows.iter().map(|row| row.contract.clone()).collect();
    let (feed, snapshots) = cx
        .call(async {
            (alpaca.client()?)
                .snapshots(InstrumentClass::Option, &symbols)
                .await
                .map_err(vendor_error)
        })
        .await?;
    for row in rows {
        let refused = quoted(row, &snapshots[&row.contract]);
        unquoted(row, refused);
    }
    Ok(feed)
}

/// `item` as Alpaca's paths name it: its key, which lands in the vendor's
/// path (`/` only in a crypto pair); `None` for a key no path carries.
fn spell(item: &Subject) -> Option<String> {
    let (key, pair) = (item.key(), item.class() == Some(InstrumentClass::Crypto));
    let carried = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-' || (pair && c == '/');
    (!key.is_empty() && key.chars().all(carried)).then_some(key)
}

/// [`spell`], or why Alpaca names no such symbol.
fn spelled(item: &Subject) -> Result<String, VendorError> {
    spell(item).ok_or_else(|| VendorError::Vendor(format!("{item} is not a symbol")))
}

/// One product off the linked Alpaca key that [`raw_read`] keeps no answer of: a
/// point product's body, else a range product's `rows` over the whole ask.
/// `get/bars` is the hub's history, never here.
async fn read(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let item =
        || (ask.asked.as_ref()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()));
    let symbol = || asked_symbol(ask);
    let range = || asked_span(ask);
    let sip = |span| sip_span(cx, span);
    let class = ask.class;
    let rows = match ask.product {
        DataProduct::Quotes => {
            let symbol = symbol()?;
            let (span, tail) = quote_span(ask)?;
            let span = if class == InstrumentClass::Equity {
                sip(span)
            } else {
                Some(span)
            };
            let Some((from, to)) = span else {
                return Ok(json!({ "rows": [] }));
            };
            let quotes = cx
                .call(async {
                    alpaca
                        .client()?
                        .quotes_of(class, &symbol, &rfc3339(from)?, &rfc3339(to)?, tail)
                        .await
                        .map_err(vendor_error)
                })
                .await?;
            let of = (symbol.as_str(), class, provider());
            ticks::span_rows(of, ask.product, quotes.iter().map(|q| quote_at(of, q)))
        }
        DataProduct::Depth if class == InstrumentClass::Crypto => {
            let symbol = symbol()?;
            let books = cx
                .call(async {
                    alpaca
                        .client()?
                        .latest_orderbooks(std::slice::from_ref(&symbol))
                        .await
                        .map_err(vendor_error)
                })
                .await?;
            return Ok(json!({ "orderbooks": books }));
        }
        DataProduct::Trades if class == InstrumentClass::Equity => {
            let (item, span) = (item()?, range()?);
            // `24h` is SIP's day and Blue Ocean's night; only SIP's end is clipped.
            let night =
                (read::session(ask) == EquitySession::H24).then_some((HistoryFeed::Boats, span));
            let spans: Vec<_> = (sip(span).map(|s| (HistoryFeed::Sip, s)).into_iter())
                .chain(night)
                .collect();
            trades(cx, &*alpaca.client()?, &spans, item).await?
        }
        DataProduct::Trades => {
            let (symbol, (from, to)) = (symbol()?, range()?);
            let prints = cx
                .call(async {
                    alpaca
                        .client()?
                        .trades_of(class, &symbol, &rfc3339(from)?, &rfc3339(to)?)
                        .await
                        .map_err(vendor_error)
                })
                .await?;
            let of = (symbol.as_str(), class, provider());
            ticks::span_rows(of, ask.product, prints.iter().map(|p| print_at(of, p)))
        }
        _ => return Err(VendorError::NoSource(ask.product.wire().to_string())),
    };
    Ok(json!({ "rows": rows }))
}

/// A span `to` a Basic key's SIP history answers, `None` if nothing is left of it:
/// that history 403s an `end` inside the last 16 min.
fn sip_span(cx: &Cx, span: (i64, i64)) -> Option<(i64, i64)> {
    clipped(cx, InstrumentClass::Equity, span)
}

/// [`sip_span`] of `class`'s history: OPRA's `end` is refused inside the last
/// 15 min the same way.
fn clipped(cx: &Cx, class: InstrumentClass, (from, to): (i64, i64)) -> Option<(i64, i64)> {
    let late = cx.access(class, None);
    let to = if matches!(late, Some(Access::Delayed { .. })) {
        to.min(taji_plugin::clock::now().as_second() - SIP_CLIP_SECS)
    } else {
        to
    };
    (from < to).then_some((from, to))
}

/// [`Raw::format`] of a `search` answer: the array of rows it narrowed the held
/// `/v2/assets` to, or [`roster`]'s whole.
pub const SEARCH_FORMAT: &str = "alpaca.search.v1";

/// `rows` kept as the pull's answer: [`roster`]'s, or what a read cut from it
/// (no call of its own).
fn held_raw(format: &'static str, rows: &Value) -> Raw {
    Raw {
        format,
        request: vec![json!({ "op": "assets" })],
        pages: vec![Bytes::from(rows.to_string())],
    }
}

/// [`read`]'s product answered raw where the store keeps it (`products::kept`):
/// one arm per product, [`parse`] its other half.
async fn raw_read(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    let class = ask.class;
    Some(match ask.product {
        DataProduct::News => news_raw(alpaca, cx, ask).await,
        DataProduct::CorporateActions => actions_raw(alpaca, cx, ask).await,
        DataProduct::Chains => chains_raw(alpaca, cx, ask).await,
        DataProduct::Statistics if class == InstrumentClass::Equity => {
            statistics_raw(alpaca, cx, ask).await
        }
        DataProduct::Screener => screener_raw(alpaca, cx, ask).await,
        DataProduct::Instrument
            if matches!(
                class,
                InstrumentClass::Equity | InstrumentClass::Crypto | InstrumentClass::Option
            ) =>
        {
            instrument_raw(alpaca, cx, ask).await
        }
        DataProduct::Search if class == InstrumentClass::Equity => {
            search_raw(alpaca, cx, ask).await
        }
        _ => return None,
    })
}

/// `ask`'s item as Alpaca spells it.
fn asked_symbol(ask: &Unit) -> Result<String, VendorError> {
    spelled(
        ask.asked
            .as_ref()
            .ok_or_else(|| VendorError::Vendor("a symbol is required".into()))?,
    )
}

/// `ask`'s span.
fn asked_span(ask: &Unit) -> Result<(i64, i64), VendorError> {
    ask.from
        .zip(ask.to)
        .ok_or_else(|| VendorError::Vendor("from and to are required".into()))
}

/// 2016-01-01T00:00:00Z, no later than any quote history here. A tail names it
/// because the vendor's own `start` is the current day.
const QUOTES_SINCE: i64 = 1_451_606_400;

/// A span and, of a tail, how many rows.
type QuoteSpan = ((i64, i64), Option<usize>);

/// A quote ask's span: a tail (`to` and `limit`, no `from`) reaches back to
/// [`QUOTES_SINCE`].
fn quote_span(ask: &Unit) -> Result<QuoteSpan, VendorError> {
    match (ask.from, ask.to, ask.limit) {
        (None, Some(to), Some(limit)) => Ok(((QUOTES_SINCE, to), Some(limit))),
        _ => Ok((asked_span(ask)?, None)),
    }
}

async fn news_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    // No symbol is the market's feed.
    let symbol = ask.asked.as_ref().map(|_| asked_symbol(ask)).transpose()?;
    let (from, to) = asked_span(ask)?;
    cx.call(async {
        alpaca
            .client()?
            .news_raw(symbol.as_deref(), &rfc3339(from)?, &rfc3339(to)?)
            .await
            .map_err(vendor_error)
    })
    .await
}

async fn actions_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let symbol = asked_symbol(ask)?;
    let (from, to) = asked_span(ask)?;
    let (from, _, end) = actions_span(from, to)?;
    cx.call(async {
        alpaca
            .client()?
            .corporate_actions_raw(std::slice::from_ref(&symbol), &from, &end)
            .await
            .map_err(vendor_error)
    })
    .await
}

/// The longest span one `statistics` ask reads: a year of SPY's daily
/// expiries is on the order of a thousand option bars calls, past what a Basic
/// key's 200 a minute answers in one read, so a longer one is read a window at
/// a time ([`windowed`]).
const STATISTICS_WINDOW: i64 = 45 * 86_400;

/// `(from, to)` cut to its newest [`STATISTICS_WINDOW`], and the cut's start
/// where it cut: the body's `reach_utc`, so the store claims nothing before it
/// and a read of the older span asks the window before.
fn windowed((from, to): (i64, i64)) -> ((i64, i64), Option<i64>) {
    let start = to - STATISTICS_WINDOW;
    if from < start {
        ((start, to), Some(start))
    } else {
        ((from, to), None)
    }
}

/// A `statistics` ask's every vendor call over its newest window ([`windowed`]):
/// the auction prints, then the daily option volumes ([`option_volume_raw`]).
async fn statistics_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let symbol = asked_symbol(ask)?;
    let (span, reach) = windowed(asked_span(ask)?);
    let client = alpaca.client()?;
    let mut raw = Raw {
        format: STATISTICS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    };
    if let Some((from, to)) = sip_span(cx, span) {
        let auctions = cx
            .call(async {
                client
                    .auctions_raw(&symbol, &rfc3339(from)?, &rfc3339(to)?)
                    .await
                    .map_err(vendor_error)
            })
            .await?;
        joined(&mut raw, auctions);
    }
    if let Some((from, until)) = clipped(cx, InstrumentClass::Option, span) {
        let volumes = option_volume_raw(&client, cx, &symbol, from, until).await?;
        joined(&mut raw, volumes);
    }
    if let Some(reach) = reach {
        raw.pages
            .push(Bytes::from(json!({ "reach_utc": reach }).to_string()));
    }
    Ok(raw)
}

/// The last expiry a contract listing is asked for: the vendor's default stops
/// at the next weekend (`get-options-contracts`, 2026-12-04).
const LISTED_THROUGH: &str = "9999-12-31";

/// What an underlying's daily option volume is summed from over `[from, until]`:
/// every contract expiring on or after `from`'s New York day, listed `active` and
/// `inactive` (expired), then those contracts' daily bars 100 a call. A listing
/// that fails fails the read, as does a bars call the key's budget refuses (to be
/// asked again). Any other failed bars call leaves its contracts unanswered, as
/// does a listed symbol the bars endpoint refuses ([`bars_symbol`]), said
/// with `until` in the last page, which [`option_volume_rows`] reads.
async fn option_volume_raw(
    client: &AlpacaClient,
    cx: &Cx,
    underlying: &str,
    from: i64,
    until: i64,
) -> Result<Raw, VendorError> {
    let (day, start, _) = past_day(from).map_err(VendorError::Ask)?;
    let mut raw = no_chain_answer();
    for status in ["active", "inactive"] {
        let filter = ChainFilter {
            expiry_from: Some(day.to_string()),
            expiry_to: Some(LISTED_THROUGH.into()),
            status: Some(status.into()),
            ..ChainFilter::default()
        };
        let contracts = cx
            .call(async {
                client
                    .option_contracts_raw(underlying, &filter)
                    .await
                    .map_err(vendor_error)
            })
            .await?;
        joined(&mut raw, contracts);
    }
    let answers = reads::answers(&raw.pages).map_err(vendor_error)?;
    let (contracts, mut unanswered): (Vec<String>, Vec<String>) = listed(&answers)
        .map_err(VendorError::Vendor)?
        .into_keys()
        .partition(|symbol| bars_symbol(symbol));
    let (mut refusal, mut answered) = (None, 0);
    for batch in contracts.chunks(reads::MAX_OPTION_BARS_SYMBOLS) {
        let bars = cx
            .call(async {
                client
                    .option_bars_raw(batch, start, until)
                    .await
                    .map_err(vendor_error)
            })
            .await;
        match bars {
            Ok(bars) => {
                answered += 1;
                joined(&mut raw, bars);
            }
            Err(e @ VendorError::RateLimited { .. }) => return Err(e),
            Err(e) => {
                log::warn!(
                    "alpaca: {underlying} option bars of {} contracts: {e}",
                    batch.len()
                );
                unanswered.extend_from_slice(batch);
                refusal.get_or_insert(e);
            }
        }
    }
    if let (0, Some(e)) = (answered, refusal) {
        return Err(e);
    }
    let told = json!({"option_volume": {"until": until, "unanswered": unanswered}});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// Whether the option bars endpoint takes `symbol`: its pattern
/// `^[A-Z]{1,5}\d{6,7}[CP]\d{8}$`, which an adjusted contract's listed symbol
/// (a digit-led root) fails, refusing every contract batched with it.
fn bars_symbol(symbol: &str) -> bool {
    let root = symbol.bytes().take_while(u8::is_ascii_uppercase).count();
    let rest = &symbol.as_bytes()[root..];
    let date = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    (1..=5).contains(&root)
        && (6..=7).contains(&date)
        && rest.len() == date + 9
        && matches!(rest[date], b'C' | b'P')
        && rest[date + 1..].iter().all(u8::is_ascii_digit)
}

async fn screener_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let top = ask.limit.unwrap_or(10);
    let client = alpaca.client()?;
    cx.call(screener(&client, ask.class, &ask.words, top)).await
}

async fn instrument_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    match ask.class {
        InstrumentClass::Equity => {
            let asset = asset(cx, &asked_symbol(ask)?)
                .await?
                .ok_or_else(|| VendorError::NoSource(ask.product.wire().to_string()))?;
            Ok(held_raw(INSTRUMENT_FORMAT, &asset))
        }
        InstrumentClass::Crypto => {
            let item = ask
                .asked
                .as_ref()
                .ok_or_else(|| VendorError::Vendor("a symbol is required".into()))?;
            cx.call(async { alpaca.client()?.asset_raw(item).await.map_err(vendor_error) })
                .await
        }
        _ => {
            let symbol = asked_symbol(ask)?;
            cx.call(async {
                alpaca
                    .client()?
                    .option_contract_raw(&symbol)
                    .await
                    .map_err(vendor_error)
            })
            .await
        }
    }
}

/// The word of the listing that is the whole `/v2/assets` roster ([`roster`]).
pub(crate) use taji_plugin::vendor::read::ROSTER;
use taji_plugin::vendor::read::{listed_keys, member};

/// The rows of `assets` (Alpaca `/v2/assets`) that `ask`'s `symbols` or
/// `exchanges` (comma lists) name and that trade, in listing order, each
/// `{symbol, exchange, name, tradable}`, a null `expiry` and no vendor
/// `facts`; the first `limit`.
#[must_use]
fn listing_rows(assets: &[Value], ask: &Unit) -> Vec<Value> {
    let list = |word: &str| -> Option<Vec<String>> {
        ask.words.get(word).map(|v| {
            v.split(',')
                .map(|s| s.trim().to_ascii_uppercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
    };
    let (symbols, exchanges) = (listed_keys(ask), list("exchanges"));
    let field = |asset: &Value, key: &str| asset[key].as_str().unwrap_or("").to_ascii_uppercase();
    assets
        .iter()
        .filter(|asset| asset["tradable"].as_bool() == Some(true))
        .filter(|asset| {
            symbols
                .as_ref()
                .is_none_or(|s| s.contains(&field(asset, "symbol")))
                && exchanges
                    .as_ref()
                    .is_none_or(|e| e.contains(&field(asset, "exchange")))
        })
        .take(ask.limit.unwrap_or(usize::MAX))
        .map(|asset| member(&asset["symbol"], &asset["exchange"], &asset["name"]))
        .collect()
}

/// The listing every equity search and `instrument` narrows: one `/v2/assets`
/// read, its rows kept in the store's `assets` ([`crate::hub::assets`]) and
/// read again once a day old ([`pulled`]).
pub fn roster() -> Unit {
    Unit {
        product: DataProduct::Search,
        class: InstrumentClass::Equity,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: [(ROSTER.to_string(), "us_equity".to_string())].into(),
        refresh: false,
    }
}

/// How long a held roster answers before the vendor is asked again: a roster
/// changes daily at most.
const FRESH: i64 = 86_400;

/// The roster held in the store's `assets`, read again through [`roster`] (its
/// pull logged) once [`FRESH`] old: `None` where the store holds it
/// fresh, else the rows pulled, which this read answers off while the hub
/// queues their write.
///
/// # Errors
/// The store's words, or the vendor's refusal where no fresh roster is held.
async fn pulled(cx: &Cx) -> Result<Option<Vec<Value>>, VendorError> {
    let now = taji_plugin::clock::now().as_second();
    let held = cx.roster_read_at()?;
    if held.is_some_and(|at| now - at < FRESH) {
        return Ok(None);
    }
    let ask = Unit {
        refresh: true,
        ..roster()
    };
    let mut body = cx.serve(&ask).await?;
    Ok(Some(match body["rows"].take() {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    }))
}

/// The listed row whose symbol is `symbol`, case-blind.
///
/// # Errors
/// As [`pulled`].
pub async fn asset(cx: &Cx, symbol: &str) -> Result<Option<Value>, VendorError> {
    let pulled = pulled(cx).await?;
    cx.roster_row(pulled.as_deref(), symbol)
}

async fn search_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    if ask.words.contains_key(ROSTER) {
        let rows = assets(cx, &*alpaca.client()?).await?;
        return Ok(held_raw(SEARCH_FORMAT, &Value::from(rows)));
    }
    let pulled = pulled(cx).await?;
    let pulled = pulled.as_deref();
    let rows = match ask.words.get("search") {
        Some(search) => found(cx, pulled, search, ask.limit.unwrap_or(25))?,
        None => listing_rows(&cx.roster_tradable(pulled)?, ask),
    };
    Ok(held_raw(SEARCH_FORMAT, &Value::from(rows)))
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live read's
/// and a replay's one parse, one arm per product.
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let words = |e: taji_plugin::vendor::brokerage::BrokerageError| e.to_string();
    let rows: Vec<Value> = match format {
        NEWS_FORMAT => reads::rows_under(pages, "news", None)
            .map_err(words)?
            .iter()
            .filter_map(news_row)
            .collect(),
        corporate_actions::FORMAT => {
            let (from, to) = asked_span(ask).map_err(|e| e.to_string())?;
            let (from, to, _) = actions_span(from, to).map_err(|e| e.to_string())?;
            action_rows(&parse_pages(pages).map_err(words)?, &from, &to)
        }
        STATISTICS_FORMAT => {
            let symbol = asked_symbol(ask).map_err(|e| e.to_string())?;
            let mut rows =
                auction_rows(&reads::rows_under(pages, "auctions", Some(&symbol)).map_err(words)?);
            rows.extend(option_volume_rows(pages)?);
            rows.sort_by_key(|row| row["timestamp_ns"].as_i64());
            let reach = (reads::answers(pages).map_err(words)?)
                .iter()
                .find_map(|answer| answer["reach_utc"].as_i64());
            let mut body = json!({ "rows": rows });
            if let Some(reach) = reach {
                body["reach_utc"] = reach.into();
            }
            return Ok(body);
        }
        SCREENER_FORMAT => return screener_body(&ask.words, pages),
        CHAINS_FORMAT => return chain_answer(pages, ask, at_utc),
        INSTRUMENT_FORMAT => {
            let asset = reads::answers(pages)
                .map_err(words)?
                .into_iter()
                .next()
                .ok_or("no answer")?;
            vec![instrument(asset, at_utc)]
        }
        SEARCH_FORMAT => {
            let rows = reads::answers(pages)
                .map_err(words)?
                .into_iter()
                .next()
                .ok_or("no answer")?;
            let Value::Array(rows) = rows else {
                return Err("no rows".to_string());
            };
            rows
        }
        _ => return Err(format!("no parser for {format}")),
    };
    Ok(json!({ "rows": rows }))
}

/// One row per auction print off `StockAuctions`' `{d, o, c}` days, ascending.
fn auction_rows(days: &[Value]) -> Vec<Value> {
    let mut rows: Vec<Value> = days
        .iter()
        .flat_map(|day| {
            [("open", &day["o"]), ("close", &day["c"])]
                .into_iter()
                .flat_map(move |(auction, prints)| {
                    prints
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(move |print| {
                            let (ts_utc, timestamp_ns) = stamp(&print["t"])?;
                            Some(json!({
                                "ts_utc": ts_utc,
                                "timestamp_ns": timestamp_ns,
                                "date": day["d"],
                                "auction": auction,
                                "exchange": print["x"],
                                "price": print["p"],
                                "size": print["s"],
                                "condition": print["c"],
                            }))
                        })
                })
        })
        .collect();
    rows.sort_by_key(|row| row["timestamp_ns"].as_i64());
    rows
}

/// Each contract in a listing's `answers`, by OCC symbol, with its side and its
/// last day; an `active` and an `inactive` listing may both state one.
///
/// # Errors
/// A contract with no symbol, side or expiry: the set is no longer known whole.
fn listed(answers: &[Value]) -> Result<BTreeMap<String, (OptionRight, jiff::civil::Date)>, String> {
    let mut contracts = BTreeMap::new();
    for c in (answers.iter())
        .filter_map(|answer| answer.get("option_contracts")?.as_array())
        .flatten()
    {
        let side = match c["type"].as_str() {
            Some("call") => OptionRight::Call,
            Some("put") => OptionRight::Put,
            _ => return Err(format!("contract {} has no side", c["symbol"])),
        };
        let expiry = (c["expiration_date"].as_str())
            .and_then(|d| d.parse().ok())
            .ok_or_else(|| format!("contract {} has no expiry", c["symbol"]))?;
        let symbol = c["symbol"].as_str().ok_or("a contract has no symbol")?;
        contracts.insert(symbol.to_string(), (side, expiry));
    }
    Ok(contracts)
}

/// A `call_volume` and a `put_volume` row for each New York session of
/// [`option_volume_raw`]'s `pages` that closed by its `until`, summed over every
/// listed contract's daily bar (a contract with none that day trades none). A
/// session is skipped where no contract has a bar (a holiday, or before the
/// vendor's history) or where an unanswered contract was still alive (expiring
/// on or after it): never a partial sum. Stamped at the session date's UTC
/// midnight, `knowable_ns` its close. No rows where the pages hold no
/// `option_volume` page.
///
/// # Errors
/// A listing that is not whole ([`listed`]) or a bar without a whole volume.
pub fn option_volume_rows(pages: &[Bytes]) -> Result<Vec<Value>, String> {
    let answers = reads::answers(pages).map_err(|e| e.to_string())?;
    let Some(told) = answers
        .iter()
        .find_map(|answer| answer.get("option_volume"))
    else {
        return Ok(Vec::new());
    };
    let until = told["until"].as_i64().ok_or("no until in option_volume")?;
    let contracts = listed(&answers)?;
    let unanswered: Vec<jiff::civil::Date> = told["unanswered"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|symbol| Some(contracts.get(symbol.as_str()?)?.1))
        .collect();
    let mut days: BTreeMap<jiff::civil::Date, (u64, u64)> = BTreeMap::new();
    for bars in (answers.iter()).filter_map(|answer| answer.get("bars")?.as_object()) {
        for (symbol, bars) in bars {
            let Some((side, _)) = contracts.get(symbol) else {
                continue;
            };
            for bar in bars.as_array().into_iter().flatten() {
                let (at, _) = stamp(&bar["t"]).ok_or("a bar without a time")?;
                let day = jiff::Timestamp::from_second(at)
                    .and_then(|at| at.in_tz("America/New_York"))
                    .map_err(|e| e.to_string())?
                    .date();
                let volume = read::count(&bar["v"])?.ok_or("a bar without a volume")?;
                let (calls, puts) = days.entry(day).or_default();
                match side {
                    OptionRight::Call => *calls += volume,
                    OptionRight::Put => *puts += volume,
                }
            }
        }
    }
    let mut rows = Vec::new();
    for (day, (calls, puts)) in days {
        let closed = taji_plugin::vendor::brokerage::calendar::session_end_utc(day)
            .map(|end| end.as_second())
            .filter(|end| *end <= until);
        let Some(closed) = closed else { continue };
        if unanswered.iter().any(|expiry| *expiry >= day) {
            continue;
        }
        let midnight = day
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .map_err(|e| e.to_string())?
            .timestamp()
            .as_second();
        for (stat, volume) in [("call_volume", calls), ("put_volume", puts)] {
            rows.push(json!({
                "ts_utc": midnight,
                "timestamp_ns": midnight * 1_000_000_000,
                "knowable_ns": closed * 1_000_000_000,
                "date": day,
                "stat": stat,
                "price": volume,
            }));
        }
    }
    Ok(rows)
}

/// `part`'s calls after `raw`'s.
fn joined(raw: &mut Raw, part: Raw) {
    raw.request.extend(part.request);
    raw.pages.extend(part.pages);
}

fn no_chain_answer() -> Raw {
    Raw {
        format: CHAINS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    }
}

/// A chain ask's every vendor call, in order: the underlying's snapshot, the
/// contracts' pages, the snapshots' pages each expiry's, then what no answer states,
/// the feed that spoke, each refused expiry and the instant the last call answered. A spot the vendor refuses is no spot.
async fn chains_raw(alpaca: &Alpaca, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let (underlying, _) = read::underlying(ask)?;
    if let Some(from) = ask.from {
        return past_chain_raw(alpaca, cx, ask, &underlying, from).await;
    }
    let window = read::chain_window(ask, taji_plugin::clock::now().as_second())?;
    let client = alpaca.client()?;
    let filter = chain_filter(&window);
    // Only a stock has a last trade to centre on.
    let spot_of = ask
        .asked
        .as_ref()
        .filter(|item| item.class() == Some(InstrumentClass::Equity))
        .map(spelled)
        .transpose()?;
    let (spot, contracts) = tokio::join!(
        async {
            let symbol = spot_of.as_deref()?;
            cx.call(async { client.chain_spot_raw(symbol).await.map_err(vendor_error) })
                .await
                .ok()
        },
        cx.call(async {
            client
                .option_contracts_raw(&underlying, &filter)
                .await
                .map_err(vendor_error)
        }),
    );
    let mut raw = no_chain_answer();
    if let Some(spot) = spot {
        joined(&mut raw, spot);
    }
    joined(&mut raw, contracts?);
    let answers = reads::answers(&raw.pages).map_err(vendor_error)?;
    let spot = chain_spot(&answers);
    let rows = contract_rows(&underlying, &answers);
    let (mut feed, mut warnings) = (None, Vec::new());
    match window.strikes {
        Some(0) => {}
        Some(n) => {
            // Each expiry's snapshots asked over the strikes it keeps.
            let rows = chain::windowed(rows, &window, spot);
            let groups: Vec<(String, Vec<ChainRow>)> = rows
                .chunk_by(|a, b| a.expiry == b.expiry && a.root == b.root)
                .map(|g| (g[0].expiry.to_string(), g.to_vec()))
                .collect();
            let (client, underlying, filter) = (&client, &underlying, &filter);
            let (answered, refused) =
                chain::per_expiry(groups, |group: Vec<ChainRow>| async move {
                    let kept = chain::centred(group.clone(), spot, n);
                    let filter = ChainFilter {
                        expiry: Some(group[0].expiry.to_string()),
                        expiry_from: None,
                        expiry_to: None,
                        strike_min: kept.iter().map(|r| r.strike).min().map(|s| s.to_string()),
                        strike_max: kept.iter().map(|r| r.strike).max().map(|s| s.to_string()),
                        ..filter.clone()
                    };
                    let answer = cx
                        .call(async {
                            client
                                .option_chain_raw(underlying, &filter)
                                .await
                                .map_err(vendor_error)
                        })
                        .await?;
                    Ok(vec![answer])
                })
                .await?;
            for (fed, answer) in answered {
                feed = Some(fed);
                joined(&mut raw, answer);
            }
            warnings = refused;
        }
        None => {
            let (fed, answer) = cx
                .call(async {
                    client
                        .option_chain_raw(&underlying, &filter)
                        .await
                        .map_err(vendor_error)
                })
                .await?;
            feed = Some(fed);
            joined(&mut raw, answer);
        }
    }
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let told =
        json!({"chain_read": {"feed": feed, "warnings": warnings, "answered_us": answered_us}});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// The New York day `from` falls on and its midnights.
fn past_day(from: i64) -> Result<(jiff::civil::Date, i64, i64), String> {
    let start = jiff::Timestamp::from_second(from).map_err(|e| e.to_string())?;
    let day = start
        .in_tz("America/New_York")
        .map_err(|e| e.to_string())?
        .date();
    let (midnight, next) = read::ny_day(day).ok_or_else(|| format!("{day}: no New York day"))?;
    Ok((day, midnight, next))
}

/// The answers of the listing of `underlying` as of the New York day `from` falls
/// on (Alpaca sells no option quote history), its daily closes then its contracts.
/// A day with no session asks nothing.
///
/// # Errors
/// `Ask` for a span past the day's next midnight or missing its open;
/// `NoSource` for no close to centre on; the vendor's refusal.
async fn past_chain_raw(
    alpaca: &Alpaca,
    cx: &Cx,
    ask: &Unit,
    underlying: &str,
    from: i64,
) -> Result<Raw, VendorError> {
    let (day, midnight, next) = past_day(from).map_err(VendorError::Ask)?;
    if ask.to.is_some_and(|to| to > next) {
        return Err(VendorError::Ask("a past chain is one New York day".into()));
    }
    let now = taji_plugin::clock::now();
    let window = read::chain_window(
        &Unit {
            to: Some(from),
            ..ask.clone()
        },
        now.as_second(),
    )?;
    let mut raw = no_chain_answer();
    let Some(open) = taji_plugin::vendor::brokerage::calendar::session_open_utc(day) else {
        return Ok(raw);
    };
    if from > open.as_second() || ask.to.is_some_and(|to| to <= open.as_second()) {
        return Err(VendorError::Ask(
            "a past chain's span holds its day's open".into(),
        ));
    }
    let client = alpaca.client()?;
    let item = ask
        .asked
        .as_ref()
        .ok_or_else(|| VendorError::Vendor("a symbol is required".into()))?;
    let closes = cx
        .call(async {
            client
                .feed_raw(
                    HistoryFeed::Sip,
                    item,
                    taji_plugin::vendor::types::Timeframe::Daily,
                    midnight - 10 * 86_400,
                    midnight,
                    taji_plugin::vendor::types::Adjustment::Raw,
                )
                .await
                .map_err(vendor_error)
        })
        .await?;
    joined(&mut raw, closes);
    let answers = reads::answers(&raw.pages).map_err(vendor_error)?;
    if past_close(&answers, ask, midnight).is_none() {
        return Err(VendorError::NoSource(format!(
            "alpaca: no {underlying} close before {day}"
        )));
    }
    let mut statuses = vec!["inactive"];
    let today = now.in_tz("America/New_York").map(|z| z.date());
    if window.to != jiff::civil::Date::MAX && today.is_ok_and(|today| window.to >= today) {
        statuses.push("active");
    }
    for status in statuses {
        let filter = ChainFilter {
            status: Some(status.into()),
            ..chain_filter(&window)
        };
        let contracts = cx
            .call(async {
                client
                    .option_contracts_raw(underlying, &filter)
                    .await
                    .map_err(vendor_error)
            })
            .await?;
        joined(&mut raw, contracts);
    }
    Ok(raw)
}

/// The underlying's last trade in a chain pull's snapshot answer.
fn chain_spot(answers: &[Value]) -> Option<rust_decimal::Decimal> {
    answers
        .iter()
        .find_map(|answer| answer.get("latestTrade"))
        .and_then(|trade| px::from_json(&trade["p"]))
}

/// The underlying's last raw daily close before `midnight` in a past chain's answers.
fn past_close(answers: &[Value], ask: &Unit, midnight: i64) -> Option<rust_decimal::Decimal> {
    let symbol = asked_symbol(ask).ok()?;
    let bars: Vec<Bytes> = answers
        .iter()
        .filter(|answer| answer.get("bars").is_some())
        .map(|answer| Bytes::from(answer.to_string()))
        .collect();
    crate::parse_bars(crate::BARS_FORMAT, &bars, &symbol, false)
        .ok()?
        .iter()
        .rev()
        .find(|bar| bar.time < midnight)
        .map(|bar| bar.close)
}

/// Every contract row in a chain pull's answers, in order.
fn contract_rows(underlying: &str, answers: &[Value]) -> Vec<ChainRow> {
    answers
        .iter()
        .filter_map(|answer| answer.get("option_contracts")?.as_array())
        .flatten()
        .filter_map(|c| contract_row(underlying, c))
        .collect()
}

/// The chain [`chains_raw`]'s `pages` answer, windowed at `at_utc` and stamped when
/// its last call answered, so nothing reads it knowable before it was: a
/// past chain at its day's open, unquoted, its strikes centred on the close before
/// it, open interest and tradability dropped as the vendor states now's; else the
/// rows quoted off the snapshot pages, the later page's quote of a contract winning.
fn chain_answer(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let (underlying, _) = read::underlying(ask).map_err(|e| e.to_string())?;
    let answers = reads::answers(pages).map_err(|e| e.to_string())?;
    let provider = provider();
    let Some(from) = ask.from else {
        let window = read::chain_window(ask, at_utc).map_err(|e| e.to_string())?;
        let mut snapshots = serde_json::Map::new();
        for answer in &answers {
            if let Some(part) = answer.get("snapshots").and_then(Value::as_object) {
                snapshots.extend(part.clone());
            }
        }
        let told = answers
            .iter()
            .find_map(|answer| answer.get("chain_read"))
            .ok_or("no chain_read in the answer")?;
        let answered_us = told["answered_us"]
            .as_i64()
            .ok_or("no answered_us in the answer")?;
        let warnings =
            serde_json::from_value(told["warnings"].clone()).map_err(|e| e.to_string())?;
        let rows = quoted_rows(contract_rows(&underlying, &answers), &snapshots.into());
        let mut body = chain::chain_body(
            &underlying,
            provider,
            chain_spot(&answers),
            rows,
            &window,
            warnings,
        );
        body["ts"] =
            json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
        if !told["feed"].is_null() {
            body["feed"] = told["feed"].clone();
        }
        return Ok(body);
    };
    let window = read::chain_window(
        &Unit {
            to: Some(from),
            ..ask.clone()
        },
        at_utc,
    )
    .map_err(|e| e.to_string())?;
    let (day, midnight, _) = past_day(from)?;
    let (spot, rows, ts) = match taji_plugin::vendor::brokerage::calendar::session_open_utc(day) {
        None => (
            None,
            Vec::new(),
            jiff::Timestamp::from_second(from).map_err(|e| e.to_string())?,
        ),
        Some(open) => {
            let rows = contract_rows(&underlying, &answers)
                .into_iter()
                .map(|row| ChainRow {
                    open_interest: None,
                    tradable: None,
                    ..row
                })
                .collect();
            let spot = past_close(&answers, ask, midnight).ok_or("no close in the answer")?;
            (Some(spot), rows, open)
        }
    };
    let mut body = chain::chain_body(&underlying, provider, spot, rows, &window, Vec::new());
    body["ts"] = json!(ts);
    Ok(body)
}

/// The contracts endpoint's narrowing of `window`: its expiries and right.
fn chain_filter(window: &ChainWindow) -> ChainFilter {
    ChainFilter {
        expiry_from: Some(window.from.to_string()),
        expiry_to: (window.to != jiff::civil::Date::MAX).then(|| window.to.to_string()),
        right: window.right.map(|r| right_word(r).to_string()),
        ..ChainFilter::default()
    }
}

fn right_word(right: OptionRight) -> &'static str {
    match right {
        OptionRight::Call => "call",
        OptionRight::Put => "put",
    }
}

/// A contract's ladder: the non-penny one where `ppind` (the penny program)
/// is false; a penny class states nothing, so Taji's table decides.
fn contract_ticks(c: &Value) -> Option<facts::Ticks> {
    (c["ppind"] == false).then(facts::Ticks::nickel_dime)
}

/// An `/v2/options/contracts` row as a listing: its multiplier, style,
/// [`contract_ticks`], tradability and open interest as stated.
fn contract_row(underlying: &str, c: &Value) -> Option<ChainRow> {
    let mut row = ChainRow::listing(underlying, c["symbol"].as_str()?)?;
    row.facts.multiplier = px::from_json(&c["multiplier"]);
    row.facts.ticks = contract_ticks(c);
    row.facts.style = match c["style"].as_str() {
        Some("american") => Some(Style::American),
        Some("european") => Some(Style::European),
        _ => None,
    };
    row.tradable = c["tradable"].as_bool();
    row.open_interest = read::count(&c["open_interest"]).ok()?;
    Some(row)
}

/// `rows` each [`quoted`] off its contract's snapshot in `snapshots`.
fn quoted_rows(mut rows: Vec<ChainRow>, snapshots: &Value) -> Vec<ChainRow> {
    for row in &mut rows {
        let refused = quoted(row, &snapshots[&row.contract]);
        unquoted(row, refused);
    }
    rows
}

/// A row [`quoted`] refused stays a listing, said in the log.
fn unquoted(row: &ChainRow, quoted: Result<(), String>) {
    if let Err(why) = quoted {
        log::warn!("alpaca: {} stays a listing ({why})", row.contract);
    }
}

/// A contract's `OptionSnapshot` onto its row: the book stamped its own `t`.
///
/// # Errors
/// A fractional count ([`read::count`]), the row untouched.
fn quoted(row: &mut ChainRow, snapshot: &Value) -> Result<(), String> {
    let volume = read::count(&snapshot["dailyBar"]["v"])?;
    let book = &snapshot["latestQuote"];
    row.ts = book["t"].as_str().and_then(|t| t.parse().ok());
    row.bid = px::from_json(&book["bp"]);
    row.ask = px::from_json(&book["ap"]);
    row.last = px::from_json(&snapshot["latestTrade"]["p"]);
    row.volume = volume;
    row.iv = px::from_json(&snapshot["impliedVolatility"]);
    let greeks = &snapshot["greeks"];
    row.delta = px::from_json(&greeks["delta"]);
    row.gamma = px::from_json(&greeks["gamma"]);
    row.theta = px::from_json(&greeks["theta"]);
    row.vega = px::from_json(&greeks["vega"]);
    row.rho = px::from_json(&greeks["rho"]);
    Ok(())
}

/// UTC seconds as the vendor's RFC 3339 bound.
fn rfc3339(secs: i64) -> Result<String, VendorError> {
    jiff::Timestamp::from_second(secs)
        .map(|at| at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
        .map_err(|_| VendorError::Vendor(format!("{secs} is not UTC seconds")))
}

/// A vendor RFC 3339 stamp as `(seconds, nanoseconds)` since the epoch.
fn stamp(t: &Value) -> Option<(i64, i64)> {
    let at: jiff::Timestamp = t.as_str()?.parse().ok()?;
    let ns = i64::try_from(at.as_nanosecond()).ok()?;
    Some((at.as_second(), ns))
}

/// The one tick upstream for `ask` on the client whose socket also carries the
/// bars: each vendor envelope one [`tick_event`], the socket's end one [`ended`].
fn open_ticks(
    alpaca: &Alpaca,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let channels = channels(ask.product, ask.class)?;
    let (client, class, item) = (alpaca.client()?, ask.class, ask.asked.clone());
    let symbol = item.key();
    Ok(cx.spawn(async move {
        let subscribe = |channel| {
            let (client, item) = (client.clone(), item.clone());
            async move {
                client
                    .subscribe_ticks(channel, &item)
                    .await
                    .map(frames)
                    .map_err(|e| e.to_string())
            }
        };
        let held = match hold(channels, &symbol, subscribe).await {
            Ok(held) => held,
            Err(why) => {
                let _ = tx.send(ended(why));
                return;
            }
        };
        let frames = futures_util::stream::select_all(held);
        if let Some(end) = relay(frames, &symbol, class, &tx).await {
            let _ = tx.send(end);
        }
    }))
}

/// The channels one `product` upstream holds, the first its own.
fn channels(
    product: DataProduct,
    class: InstrumentClass,
) -> Result<&'static [Channel], VendorError> {
    Ok(match product {
        DataProduct::Trades => &[Channel::Trades],
        // The prints are `last`, as `get/quotes`' snapshot states it.
        DataProduct::Quotes => &[Channel::Quotes, Channel::Trades],
        // LULD bands are trading state: `status` carries them beside halts,
        // and only a stock has them.
        DataProduct::Status if class == InstrumentClass::Equity => {
            &[Channel::Statuses, Channel::Lulds]
        }
        DataProduct::Status => &[Channel::Statuses],
        DataProduct::Depth => &[Channel::Orderbooks],
        product => return Err(VendorError::NoSource(product.wire().to_string())),
    })
}

/// Each of `channels` held off `subscribe`, in order. A refused channel after
/// the first (`lulds` beside statuses, prints beside quotes) is one log line,
/// not a lapse: the first still streams.
async fn hold<Fut>(
    channels: &[Channel],
    symbol: &str,
    subscribe: impl Fn(Channel) -> Fut,
) -> Result<Vec<Frames>, String>
where
    Fut: std::future::Future<Output = Result<Frames, String>>,
{
    let mut held = Vec::new();
    for &channel in channels {
        match subscribe(channel).await {
            Ok(frames) => held.push(frames),
            Err(why) if !held.is_empty() => {
                log::warn!(
                    "hub: alpaca {symbol} {channel:?} refused ({why}); {:?} streams alone",
                    channels[0]
                );
            }
            Err(why) => return Err(why),
        }
    }
    Ok(held)
}

type Frames =
    std::pin::Pin<Box<dyn Stream<Item = Result<TickFrame, broadcast::error::RecvError>> + Send>>;

fn frames(ticks: Ticks) -> Frames {
    Box::pin(futures_util::stream::unfold(
        ticks,
        |mut ticks| async move { Some((ticks.recv().await, ticks)) },
    ))
}

/// How a stream ended: the venue's "insufficient subscription" is the plan's
/// refusal, which the hub learns; any other end is a lapse.
fn ended(why: String) -> TickEvent {
    if why.contains("insufficient subscription") {
        TickEvent::PlanRefused(format!("alpaca: {why}"))
    } else {
        TickEvent::Lapsed(why)
    }
}

/// Rows off every held channel into `tx` until one ends, answering how: a
/// [`ended`] with its words, or a `Refused` where the venue refused the symbol
/// past its plan's limit; `None` once no consumer listens. A book (`o`) folds into the one held
/// here, so each frame is the whole book.
async fn relay(
    mut frames: impl Stream<Item = Result<TickFrame, broadcast::error::RecvError>> + Unpin,
    symbol: &str,
    class: InstrumentClass,
    tx: &TickTx,
) -> Option<TickEvent> {
    let mut book = Book::default();
    loop {
        match frames.next().await {
            Some(Ok(TickFrame::Envelope(env))) => {
                let now = ticks::now_ns();
                let event = if env["T"] == "o" {
                    book.frame(symbol, &env, now)
                } else {
                    tick_event(symbol, class, &env, now)
                };
                if let Some(event) = event
                    && tx.send(event).is_err()
                {
                    return None;
                }
            }
            Some(Ok(TickFrame::Dropped(why))) => {
                let shut = TickEvent::Shut(format!("reconnecting: {why}"));
                if tx.send(shut).is_err() {
                    return None;
                }
            }
            Some(Ok(TickFrame::Ended(why))) => return Some(ended(why)),
            Some(Ok(TickFrame::Refused(why))) => {
                return Some(TickEvent::Refused { status: 400, why });
            }
            Some(Err(broadcast::error::RecvError::Lagged(n))) => tx.lost(n),
            Some(Err(broadcast::error::RecvError::Closed)) | None => {
                return Some(TickEvent::Lapsed("the Alpaca stream closed".to_string()));
            }
        }
    }
}

/// Cancels and errors (`x`) the tape took back since the process started.
static RETRACTIONS: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
fn retractions() -> u64 {
    RETRACTIONS.load(Ordering::Relaxed)
}

/// One stream envelope as an event taken at `ts_init`: a print (`t`; on the
/// equity tape a correction `c`, the corrected print) at its own `t`; a
/// cancel or error (`x`) takes a print back and is no row, counted in [`retractions`]; a quote (`q`) as
/// `symbol`'s [`quote_tick`], undated when the vendor sends no `t`; each
/// `delayed` off its `feed`; a status or band its [`status_rows`] frame.
pub fn tick_event(
    symbol: &str,
    class: InstrumentClass,
    env: &Value,
    ts_init: i64,
) -> Option<TickEvent> {
    let of = (symbol, class, provider());
    let times = (ticks::rfc3339_ns(&env["t"]), ts_init);
    let delayed = delayed(env["feed"].as_str().unwrap_or_default());
    let equity = class == InstrumentClass::Equity;
    let print = match env["T"].as_str()? {
        "t" => ticks::print(env, of, ("p", "s", "c"), times),
        "c" if equity => ticks::print(env, of, ("cp", "cs", "cc"), times),
        "x" => {
            let total = RETRACTIONS.fetch_add(1, Ordering::Relaxed) + 1;
            log::warn!(
                "hub: alpaca {symbol}: dropped the retraction of print {} (cancel or error, {total} so far)",
                env["i"]
            );
            return None;
        }
        "q" => {
            return quote_tick(of, env, (delayed, ts_init)).map(TickEvent::Quote);
        }
        _ => {
            return ticks::batched(
                "alpaca status",
                reference::status::to_batch(&status_rows(env, ts_init)),
            );
        }
    };
    print.map(|print| {
        TickEvent::Trade(TradeTick {
            delayed: Some(delayed),
            last_eligible: equity.then(|| aggregator::last_eligible(&print.conditions)),
            off_exchange: env["x"].as_str().filter(|_| equity).map(|x| x == "D"),
            aggressor: taker(class, env),
            ..print
        })
    })
}

/// A trading-status (`s`) or LULD band (`l`) envelope as its `status` row at
/// its own `t`, taken at `ts_init` (ns). A status's `action` and `reason` are
/// the vendor's codes (`sc`, `rc`): a halt or pause (`2`, `H`, `P`) is not
/// trading, a resumption (`3`, `T`) is, a quotation resumption (`Q`) is
/// quoting, a short-sale restriction (`E`) restricted, as the real-time stock
/// data page lists them (fetched 2026-10-21); any other code states none. A
/// band states none.
pub(crate) fn status_rows(env: &Value, ts_init: i64) -> Vec<reference::status::Row> {
    let (Some(symbol), Some(ts_event)) = (read::text(&env["S"]), ticks::rfc3339_ns(&env["t"]))
    else {
        return Vec::new();
    };
    let row = reference::status::Row {
        symbol,
        ts_event,
        ts_init,
        ..Default::default()
    };
    let row = match env["T"].as_str() {
        Some("s") => {
            let code = read::text(&env["sc"]);
            let is = |codes: &[&str]| code.as_deref().is_some_and(|c| codes.contains(&c));
            reference::status::Row {
                is_trading: if is(&["2", "H", "P"]) {
                    Some(false)
                } else {
                    is(&["3", "T"]).then_some(true)
                },
                is_quoting: is(&["Q"]).then_some(true),
                is_short_restricted: is(&["E"]).then_some(true),
                action: code,
                reason: read::text(&env["rc"]),
                ..row
            }
        }
        Some("l") => row,
        _ => return Vec::new(),
    };
    vec![row]
}

/// A crypto book folded off the `orderbooks` frames: one with `r` resets it,
/// each level then sets its price's size, a zero size removing it.
#[derive(Debug, Default)]
struct Book(PriceBook);

impl Book {
    fn apply(&mut self, frame: &Value) {
        if frame["r"] == true {
            self.0.clear();
        }
        for (side, key) in [(BookSide::Bid, "b"), (BookSide::Ask, "a")] {
            for level in frame[key].as_array().into_iter().flatten() {
                let (Some(price), Some(size)) =
                    (px::from_json(&level["p"]), px::from_json(&level["s"]))
                else {
                    continue;
                };
                self.0.set(side, price, size);
            }
        }
    }

    /// `frame` folded in, then the whole book as `symbol`'s depth frame at
    /// the frame's `t`, taken at `ts_init` (ns).
    fn frame(&mut self, symbol: &str, frame: &Value, ts_init: i64) -> Option<TickEvent> {
        self.apply(frame);
        let ts_event = ticks::rfc3339_ns(&frame["t"])?;
        ticks::batched(
            "alpaca book",
            reference::depth::to_batch(&self.rows(symbol, ts_event, ts_init)),
        )
    }

    fn rows(&self, symbol: &str, ts_event: i64, ts_init: i64) -> Vec<reference::depth::Row> {
        self.0.rows(symbol, ts_event, ts_init)
    }
}

/// A `latest_orderbooks` body as `depth` rows, one per level, best first, levels
/// from 0; known when fetched.
pub(crate) fn depth_rows(raw: &Value, first_seen: i64) -> Vec<reference::depth::Row> {
    let ts_init = first_seen.saturating_mul(1_000_000_000);
    (raw["orderbooks"].as_object().into_iter().flatten())
        .filter_map(|(symbol, frame)| {
            let mut book = Book::default();
            book.apply(frame);
            Some(book.rows(symbol, ticks::rfc3339_ns(&frame["t"])?, ts_init))
        })
        .flatten()
        .collect()
}

/// One historical quote `{t, bp, bs, ap, as, …}` as its tick at `t`; `None`
/// without a `t`.
fn quote_at(of: ticks::Of<'_>, quote: &Value) -> Option<QuoteTick> {
    let ts = ticks::rfc3339_ns(&quote["t"])?;
    quote_tick(of, quote, (false, ts))
}

/// The roster's first `limit` rows `search` finds ([`Cx::roster_found`]),
/// less the flags `instrument` answers.
pub fn found(
    cx: &Cx,
    pulled: Option<&[Value]>,
    search: &str,
    limit: usize,
) -> Result<Vec<Value>, VendorError> {
    let mut rows = cx.roster_found(pulled, search, limit)?;
    for row in &mut rows {
        if let Some(fields) = row.as_object_mut() {
            for flag in ["shortable", "borrow_status", "fractionable"] {
                fields.remove(flag);
            }
        }
    }
    Ok(rows)
}

/// One option or crypto print as its tick at `t`: `OptionTrades`
/// `{t, x, p, s, c}`, `CryptoTrades` `{t, p, s, i, tks}`, `c` its conditions;
/// `None` without a `t` or a price.
pub fn print_at(of: ticks::Of<'_>, print: &Value) -> Option<TradeTick> {
    let ts = ticks::rfc3339_ns(&print["t"])?;
    ticks::print(print, of, ("p", "s", "c"), (Some(ts), ts)).map(|tick| TradeTick {
        aggressor: taker(of.1, print),
        ..tick
    })
}

/// A crypto print's aggressor off its taker side `tks` (`B` buyer, `S` seller,
/// `-` unknown; docs.alpaca.markets/us/reference/cryptotrades-1); no other
/// class's print states one.
fn taker(class: InstrumentClass, print: &Value) -> Option<Aggressor> {
    match (class, print["tks"].as_str()) {
        (InstrumentClass::Crypto, Some("B")) => Some(Aggressor::Buy),
        (InstrumentClass::Crypto, Some("S")) => Some(Aggressor::Sell),
        _ => None,
    }
}

/// One `News` story as a row at its `created_at`.
pub fn news_row(story: &Value) -> Option<Value> {
    let (ts_utc, _) = stamp(&story["created_at"])?;
    Some(json!({
        "ts_utc": ts_utc,
        "id": story["id"],
        "headline": story["headline"],
        "summary": story["summary"],
        "content": story["content"],
        "author": story["author"],
        "source": story["source"],
        "url": story["url"],
        "symbols": story["symbols"],
        "created_at": story["created_at"],
        "updated_at": story["updated_at"],
        "images": story["images"],
    }))
}

/// `YYYY-MM-DD` in UTC, which is how both dated endpoints take a bound.
fn date(secs: i64) -> Result<String, VendorError> {
    jiff::Timestamp::from_second(secs)
        .map_err(|_| VendorError::Vendor(format!("{secs} is not UTC seconds")))
        .map(|at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .strftime("%Y-%m-%d")
                .to_string()
        })
}

/// A vendor `YYYY-MM-DD` as its New York midnight, the row's `ts_utc`: an
/// ex-date is a session date, so the wire's `from=D&to=D` holds it.
pub fn day_ny(date: &str) -> Option<i64> {
    let date: jiff::civil::Date = date.parse().ok()?;
    let midnight = date.in_tz("America/New_York").ok()?;
    Some(midnight.timestamp().as_second())
}

/// The whole listed search, one `/v2/assets` body: [`roster`]'s answer.
pub async fn assets(cx: &Cx, client: &AlpacaClient) -> Result<Vec<Value>, VendorError> {
    let listed = cx
        .call(async {
            client
                .list_assets("active", "us_equity")
                .await
                .map_err(vendor_error)
        })
        .await?;
    Ok(listed
        .iter()
        .map(|asset| {
            json!({
                "symbol": asset.symbol,
                "name": asset.name,
                "exchange": asset.exchange,
                "class": asset.class,
                "status": asset.status,
                "tradable": asset.tradable,
                "shortable": asset.shortable,
                "borrow_status": asset.borrow_status,
                "fractionable": asset.fractionable,
                "marginable": asset.marginable,
                "cusip": asset.cusip,
            })
        })
        .collect())
}

fn rung(from: i64, increment: Decimal) -> facts::Rung {
    facts::Rung {
        from: Decimal::from(from),
        increment,
    }
}

/// A held `/v2/assets` row, or an option contract, as the `instrument` row: its
/// flags, a contract's multiplier, and the order rules Alpaca states: a pair's
/// own tick, size step and minimum with a $10 minimum order on a USD pair
/// (docs.alpaca.markets/us/docs/crypto-trading-1.md: "10/USD asset price"); an
/// equity's ladder, 4 decimals under $1 and 2 from it (orders-at-alpaca), and
/// its share step, 9 decimals where fractionable else whole
/// (fractional-trading); a contract's [`contract_ticks`].
fn instrument(asset: Value, now: i64) -> Value {
    let mut facts = Facts {
        multiplier: px::from_json(&asset["multiplier"]),
        ..Facts::default()
    };
    let mut min_notional = Value::Null;
    if asset["class"] == "us_equity" {
        facts.ticks = Some(facts::Ticks(vec![
            rung(0, Decimal::new(1, 4)),
            rung(1, Decimal::new(1, 2)),
        ]));
        facts.qty_step = px::from_json(&asset["min_trade_increment"]).or_else(|| {
            asset["fractionable"].as_bool().map(|fractionable| {
                if fractionable {
                    Decimal::new(1, 9)
                } else {
                    Decimal::ONE
                }
            })
        });
        facts.min_qty = px::from_json(&asset["min_order_size"]).or(facts.qty_step);
    } else {
        facts.ticks = px::from_json(&asset["price_increment"])
            .map(facts::Ticks::one)
            .or_else(|| contract_ticks(&asset));
        facts.qty_step = px::from_json(&asset["min_trade_increment"]);
        facts.min_qty = px::from_json(&asset["min_order_size"]);
        if asset["symbol"]
            .as_str()
            .is_some_and(|symbol| symbol.ends_with("/USD"))
        {
            min_notional = json!("10");
        }
    }
    json!({
        "ts_utc": now,
        "symbol": asset["symbol"],
        "facts": facts,
        "max_qty": null,
        "min_notional": min_notional,
        "tradable": asset["tradable"],
        "halted": null,
        "shortable": asset["shortable"],
        "easy_to_borrow": match asset["borrow_status"].as_str() {
            Some("easy_to_borrow") => Some(true),
            Some("hard_to_borrow") => Some(false),
            _ => None,
        },
        "fractionable": asset["fractionable"],
        "raw": asset,
    })
}

/// A stock's prints over each `(feed, span)` in one ascending series, as
/// ticks at their nanosecond: the SIP conditions, and the exchange, tape and
/// update flag under Alpaca's keys (`x`, `z`, `u`) the tick's own.
async fn trades(
    cx: &Cx,
    client: &AlpacaClient,
    spans: &[(HistoryFeed, (i64, i64))],
    item: &Subject,
) -> Result<Vec<Value>, VendorError> {
    let mut prints = Vec::new();
    for &(feed, (from, to)) in spans {
        let (Some(from), Some(to)) = (
            chrono::DateTime::from_timestamp(from, 0),
            chrono::DateTime::from_timestamp(to, 0),
        ) else {
            return Err(VendorError::Vendor(
                "from and to are not UTC seconds".into(),
            ));
        };
        prints.extend(
            cx.call(async {
                client
                    .trades_on(feed, item, from, to)
                    .await
                    .map_err(vendor_error)
            })
            .await?,
        );
    }
    prints.sort_by_key(|p| p.timestamp_ns);
    let symbol = &item.key();
    let of = (symbol.as_str(), InstrumentClass::Equity, provider());
    let ticks = prints.iter().map(|print| history_tick(of, print));
    Ok(ticks::span_rows(of, DataProduct::Trades, ticks))
}

/// One stock history print as its tick at its nanosecond, `off_exchange` where
/// its exchange is `D`, FINRA's ADF (Alpaca staff, forum.alpaca.markets
/// t/17728, fetched 2026-12-02).
pub fn history_tick(of: ticks::Of<'_>, print: &Trade) -> Option<TradeTick> {
    let ns = print.timestamp_ns;
    let figures = (print.price, Some(print.size.into()));
    let mut tick = ticks::trade_tick(of, figures, (Some(ns), ns), None)?;
    tick.conditions.clone_from(&print.conditions);
    tick.off_exchange = Some(print.exchange == 'D');
    Some(tick)
}

/// The answer's rows whose key date (ex, else effective, else process) is in
/// `[from, to]`, ascending, each the substrate's own struct with the bucket it
/// came from as `type`; dates are the vendor's `YYYY-MM-DD`, never converted. The
/// ask ran a quarter past `to`, so later dates come back too.
pub fn action_rows(
    actions: &crate::corporate_actions::CorporateActions,
    from: &str,
    to: &str,
) -> Vec<Value> {
    let mut rows: Vec<(String, Value)> = Vec::new();
    for row in &actions.dividends {
        rows.push((
            row.ex_date.to_string(),
            json!({
                "ts_utc": day_ny(&row.ex_date.to_string()),
                "type": "cash_dividend",
                "symbol": row.symbol,
                "ex_date": row.ex_date.to_string(),
                "record_date": row.record_date.map(|d| d.to_string()),
                "payable_date": row.payable_date.map(|d| d.to_string()),
                "rate": row.rate,
                "special": row.special,
                "foreign": row.foreign,
                "process_date": row.process_date.to_string(),
                "cusip": row.cusip,
            }),
        ));
    }
    for row in &actions.splits {
        rows.push((
            row.ex_date.to_string(),
            json!({
                "ts_utc": day_ny(&row.ex_date.to_string()),
                "type": "split",
                "symbol": row.symbol,
                "ex_date": row.ex_date.to_string(),
                "old_rate": row.old_rate,
                "new_rate": row.new_rate,
                "kind": row.kind.as_str(),
                "record_date": row.record_date.map(|d| d.to_string()),
                "payable_date": row.payable_date.map(|d| d.to_string()),
                "process_date": row.process_date.to_string(),
                "cusip": row.cusip,
            }),
        ));
    }
    for row in &actions.spinoffs {
        rows.push((
            row.ex_date.to_string(),
            json!({
                "ts_utc": day_ny(&row.ex_date.to_string()),
                "type": "spin_off",
                "source_symbol": row.source_symbol,
                "new_symbol": row.new_symbol,
                "ex_date": row.ex_date.to_string(),
                "source_rate": row.source_rate,
                "new_rate": row.new_rate,
                "record_date": row.record_date.map(|d| d.to_string()),
                "payable_date": row.payable_date.map(|d| d.to_string()),
                "process_date": row.process_date.to_string(),
                "source_cusip": row.source_cusip,
                "new_cusip": row.new_cusip,
            }),
        ));
    }
    for row in &actions.stock_dividends {
        rows.push((
            row.ex_date.to_string(),
            json!({
                "ts_utc": day_ny(&row.ex_date.to_string()),
                "type": "stock_dividend",
                "symbol": row.symbol,
                "ex_date": row.ex_date.to_string(),
                "record_date": row.record_date.map(|d| d.to_string()),
                "payable_date": row.payable_date.map(|d| d.to_string()),
                "rate": row.rate,
                "process_date": row.process_date.to_string(),
                "cusip": row.cusip,
            }),
        ));
    }
    for row in &actions.mergers {
        let key = row.effective_date.unwrap_or(row.process_date).to_string();
        rows.push((
            key.clone(),
            json!({
                "ts_utc": day_ny(&key),
                "type": "merger",
                "kind": row.kind.as_str(),
                "acquiree_symbol": row.acquiree_symbol,
                "acquirer_symbol": row.acquirer_symbol,
                "acquiree_rate": row.acquiree_rate,
                "acquirer_rate": row.acquirer_rate,
                "cash_rate": row.cash_rate,
                "effective_date": row.effective_date.map(|d| d.to_string()),
                "payable_date": row.payable_date.map(|d| d.to_string()),
                "process_date": row.process_date.to_string(),
            }),
        ));
    }
    for row in &actions.name_changes {
        let key = row.process_date.to_string();
        rows.push((
            key.clone(),
            json!({
                "ts_utc": day_ny(&key),
                "type": "name_change",
                "old_symbol": row.old_symbol,
                "new_symbol": row.new_symbol,
                "process_date": key,
            }),
        ));
    }
    for row in &actions.worthless_removals {
        let key = row.process_date.to_string();
        rows.push((
            key.clone(),
            json!({
                "ts_utc": day_ny(&key),
                "type": "worthless_removal",
                "symbol": row.symbol,
                "process_date": key,
            }),
        ));
    }
    rows.retain(|(key, _)| (from..=to).contains(&key.as_str()));
    rows.sort_by(|(left, _), (right, _)| left.cmp(right));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// How far past an action's ex-date Alpaca may process it: a dividend's process
/// date is its payable date, SPY's six weeks on (ex 2026-09-18, paid 2026-10-30).
const ACTIONS_LAG_SECS: i64 = 92 * 86_400;

/// The ask's first and last ex-date, and the end the vendor is asked to: Alpaca
/// bounds `start`/`end` on the process date, so the end runs a quarter on and
/// the rows are kept by ex-date.
pub fn actions_span(from: i64, to: i64) -> Result<(String, String, String), VendorError> {
    Ok((date(from)?, date(to)?, date(to + ACTIONS_LAG_SECS)?))
}

/// The feeds that serve late; crypto's `us` is real-time.
const DELAYED_FEEDS: &[&str] = &["delayed_sip", "indicative"];

/// Whether `feed` serves late ([`DELAYED_FEEDS`]).
fn delayed(feed: &str) -> bool {
    DELAYED_FEEDS.contains(&feed)
}

/// A quote (`latestQuote`, or a `q` frame) as `of`'s tick at its own `t`;
/// `None` where a size is no [`ticks::whole_quote`].
fn quote_tick(
    (symbol, class, provider): ticks::Of<'_>,
    book: &Value,
    (delayed, ts_init): (bool, i64),
) -> Option<QuoteTick> {
    ticks::whole_quote(QuoteTick {
        volume: None,
        symbol: symbol.to_string(),
        class,
        provider,
        bid_price: px::from_json(&book["bp"]),
        ask_price: px::from_json(&book["ap"]),
        bid_size: px::from_json(&book["bs"]),
        ask_size: px::from_json(&book["as"]),
        ts_event: ticks::rfc3339_ns(&book["t"]),
        ts_init,
        delayed: Some(delayed),
        halted: None,
        session: None,
    })
}

/// The snapshot as a `quotes` pair (`docs/architecture/data.md` § How do live bars and ticks arrive?): `latestQuote` the
/// quote, `latestTrade` the trade, each at its own `t` to the nanosecond; a
/// half the vendor omits `None`, each figure exactly as sent; `delayed_sip` and
/// `indicative` delayed.
fn quote_ticks(
    symbol: &str,
    class: InstrumentClass,
    snapshot: &Value,
    feed: &str,
    ts_init: i64,
) -> Pair {
    let (of, delayed) = ((symbol, class, provider()), delayed(feed));
    let (trade, book) = (&snapshot["latestTrade"], &snapshot["latestQuote"]);
    let times = (ticks::rfc3339_ns(&trade["t"]), ts_init);
    let trade = ticks::print(trade, of, ("p", "s", "c"), times).map(|print| TradeTick {
        delayed: Some(delayed),
        last_eligible: (class == InstrumentClass::Equity)
            .then(|| aggregator::last_eligible(&print.conditions)),
        ..print
    });
    let quote = book
        .is_object()
        .then(|| quote_tick(of, book, (delayed, ts_init)))
        .flatten();
    (quote, trade)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The bars endpoint's own pattern (its 400 names it): an adjusted
    /// contract's listed symbol, its root led by a digit, is never asked, so it
    /// cannot fail the 99 contracts batched beside it.
    #[test]
    fn only_symbols_the_bars_endpoint_takes_are_batched() {
        assert!(bars_symbol("SPY241205C00600000"));
        assert!(bars_symbol("SPXW261204P05000000"));
        assert!(!bars_symbol("1SPY240621P00370010"));
        assert!(!bars_symbol("SPY241205X00600000"));
        assert!(!bars_symbol("SPY241205C0060000"));
    }
    use taji_plugin::vendor::brokerage::read::Filled;

    const NOW: i64 = 1_800_000_000;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    /// Every span's ticks of a class off the frames the tests below
    /// read: the socket's ([`tick_event`]), history's ([`quote_at`], [`print_at`],
    /// [`history_tick`]) and a snapshot's ([`quote_ticks`]).
    #[test]
    fn each_spans_ticks_fill_what_facts_declares() {
        let trade_of = |e: Option<TickEvent>| match e {
            Some(TickEvent::Trade(t)) => t,
            other => panic!("{other:?}"),
        };
        let quote_of = |e: Option<TickEvent>| match e {
            Some(TickEvent::Quote(q)) => q,
            other => panic!("{other:?}"),
        };
        let (equity, option, crypto) = (
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Crypto,
        );
        let of = |class| ("X", class, provider());

        let live = json!({"T":"t","S":"AAPL","x":"D","p":100.5,"s":1,"t":"2021-02-22T15:51:44.208Z","c":["@","I"],"z":"C","feed":"delayed_sip"});
        let past = Trade {
            timestamp_ns: 1_614_009_104_208_000_000,
            exchange: 'D',
            price: "100.5".parse().unwrap(),
            size: 100,
            conditions: vec!["@".into()],
            tape: 'C',
            update_status: None,
        };
        let trades = [
            trade_of(tick_event("AAPL", equity, &live, 7)),
            history_tick(of(equity), &past).unwrap(),
        ];
        holds(equity, DataProduct::Trades, &trades);
        let book = json!({"T":"q","S":"AMD","bx":"U","bp":50.5,"bs":1,"ax":"Q","ap":50.6,"as":4,"t":"2021-02-22T15:51:45.100000001Z","c":["R"],"z":"C","feed":"sip"});
        let past = json!({"ap": 100.6, "as": 10, "ax": "Q", "bp": 100.5, "bs": 10, "bx": "Q", "c": ["R"], "t": "2022-01-03T09:00:00.100000001Z", "z": "C"});
        // A stock snapshot's two halves, as `StockSnapshot` shapes them.
        let snapshot = json!({"latestTrade": {"t": "2021-05-11T20:00:00.100000001Z", "x": "Q", "p": 100.5, "s": 100, "c": ["@", "M"], "i": 1002, "z": "C"},
            "latestQuote": {"t": "2021-05-11T22:05:02.100000001Z", "ax": "P", "ap": 100.6, "as": 10, "bx": "P", "bp": 100.5, "bs": 20, "c": ["R"], "z": "C"}});
        let quotes = [
            (Some(quote_of(tick_event("AMD", equity, &book, 7))), None),
            (quote_at(of(equity), &past), None),
            quote_ticks("AAPL", equity, &snapshot, "sip", 7),
        ];
        holds(equity, DataProduct::Quotes, &quotes);

        let live = json!({"T":"t","S":"AAPL240315C00172500","t":"2024-03-11T13:35:35.100000001Z","p":2.5,"s":1,"x":"N","c":"S","feed":"indicative"});
        let past =
            json!({"c": "g", "p": 100.5, "s": 1, "t": "2026-09-21T16:04:00.100000001Z", "x": "I"});
        let trades = [
            trade_of(tick_event("AAPL240315C00172500", option, &live, 7)),
            print_at(of(option), &past).unwrap(),
        ];
        holds(option, DataProduct::Trades, &trades);
        let book = json!({"T":"q","S":"SPXW240327P04925000","t":"2024-03-12T11:59:38.100000001Z","bx":"C","bp":5.5,"bs":10,"ax":"C","ap":5.6,"as":20,"c":"A","feed":"opra"});
        let quotes = [
            (
                Some(quote_of(tick_event(
                    "SPXW240327P04925000",
                    option,
                    &book,
                    7,
                ))),
                None,
            ),
            quote_ticks("AAPL240426C00162500", option, &option_snapshot(), "opra", 7),
        ];
        holds(option, DataProduct::Quotes, &quotes);

        let live = json!({"S":"BTC/USD","T":"t","feed":"us-1","i":10000000000000001u64,"p":50000.5,"s":0.5,"t":"2026-09-24T08:16:28.100000001Z","tks":"B"});
        let past = json!({"i": 5, "p": 50001.5, "s": 1.5, "t": "2026-09-23T15:03:14.100000001Z", "tks": "B"});
        let trades = [
            trade_of(tick_event("BTC/USD", crypto, &live, 7)),
            print_at(of(crypto), &past).unwrap(),
        ];
        holds(crypto, DataProduct::Trades, &trades);
        let book = json!({"S":"BTC/USD","T":"q","ap":50001,"as":0.5,"bp":50000,"bs":1.5,"feed":"us-1","t":"2026-09-24T08:14:45.100000001Z"});
        let past = json!({"ap": 40001, "as": 1.5, "bp": 40000, "bs": 0.5, "t": "2022-05-26T11:47:18.100000001Z"});
        let snapshot = json!({"latestTrade": {"p": 50001.5, "s": 1.5, "t": "2026-09-23T15:03:14.100000001Z", "i": 5, "tks": "B"},
            "latestQuote": {"ap": 40001, "as": 1.5, "bp": 40000, "bs": 0.5, "t": "2022-05-26T11:47:18.100000001Z"}});
        let quotes = [
            (
                Some(quote_of(tick_event("BTC/USD", crypto, &book, 7))),
                None,
            ),
            (quote_at(of(crypto), &past), None),
            quote_ticks("BTC/USD", crypto, &snapshot, "us-1", 7),
        ];
        holds(crypto, DataProduct::Quotes, &quotes);
    }

    /// An AAPL240426C00162500 snapshot shaped as `optionsnapshots`', its figures
    /// made up, with the `dailyBar` its schema names.
    fn option_snapshot() -> Value {
        json!({
            "greeks": {"delta": 0.5, "gamma": 0.05, "rho": 0.01,
                       "theta": -0.25, "vega": 0.05},
            "impliedVolatility": 0.25,
            "latestQuote": {"ap": 2.5, "as": 10, "ax": "B", "bp": 2.4, "bs": 20, "bx": "C", "c": "A",
                            "t": "2024-04-22T19:59:59.100000001Z"},
            "latestTrade": {"c": "I", "p": 2.45, "s": 1, "t": "2024-04-22T19:57:32.100000001Z", "x": "A"},
            "dailyBar": {"c": 2.45, "h": 2.5, "l": 2.4, "n": 12, "o": 2.4, "t": "2024-04-22T04:00:00Z", "v": 20, "vw": 2.45}
        })
    }

    /// A contract off `/v2/options/contracts` (its documented fields, its
    /// figures made up) quoted off its snapshot: the vendor's figures, none of
    /// Taji's model.
    #[test]
    fn a_chain_row_is_its_contract_and_its_snapshot() {
        let contract = json!({"id": "c1", "symbol": "AAPL240426C00162500", "name": "AAPL Apr 26 2024 162.5 Call",
            "status": "active", "tradable": true, "expiration_date": "2024-04-26", "root_symbol": "AAPL",
            "underlying_symbol": "AAPL", "type": "call", "style": "american", "strike_price": "162.5",
            "multiplier": "100", "size": "100", "ppind": false, "open_interest": "100",
            "open_interest_date": "2024-04-19", "close_price": "2.45", "close_price_date": "2024-04-19"});
        let rows = contract_rows("AAPL", &[json!({"option_contracts": [contract]})]);
        let snapshots = json!({"AAPL240426C00162500": option_snapshot()});
        let rows = quoted_rows(rows, &snapshots);
        let [row] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!(
            (row.open_interest, row.volume, row.iv.is_some()),
            (Some(100), Some(20), true)
        );
        assert!(row.computed.is_empty());
        holds(InstrumentClass::Option, DataProduct::Chains, &rows);
    }

    /// `ppind` false is the non-penny ladder; true states nothing, so Taji's table (SPY's 0.01 at every price) decides.
    /// The contract's `instrument` row states the ladder its chain row does.
    #[test]
    fn a_contracts_chain_and_instrument_rows_state_the_ladder_off_ppind() {
        let ticks = |c: Value| contract_row("XYZ", &c).unwrap().facts.ticks;
        let contract = |extra: Value| {
            let mut c =
                json!({"symbol": "XYZ240426C00100000", "multiplier": "100", "open_interest": "1"});
            c.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            c
        };
        let off = ticks(contract(json!({"ppind": false}))).expect("a stated ladder");
        let at = |px: &str| off.at(px.parse().unwrap()).to_string();
        assert_eq!((at("2.95"), at("3.00")), ("0.05".into(), "0.10".into()));
        assert_eq!(ticks(contract(json!({"ppind": true}))), None, "penny");
        assert_eq!(ticks(contract(json!({}))), None, "unstated");

        let held = |ppind: bool| {
            instrument(
                json!({"symbol": "XYZ240426C00100000", "underlying_symbol": "XYZ",
                       "multiplier": "100", "ppind": ppind}),
                NOW,
            )["facts"]
                .clone()
        };
        assert_eq!(
            held(false),
            json!({"multiplier": "100",
                   "ticks": [{"from": "0", "increment": "0.05"}, {"from": "3", "increment": "0.10"}]})
        );
        assert_eq!(held(true), json!({"multiplier": "100"}));
    }

    #[test]
    fn crypto_depth_states_its_book_scope() {
        use taji_plugin::vendor::BookScope;
        assert_eq!(
            FACTS.book,
            &[(
                InstrumentClass::Crypto,
                BookScope {
                    levels: None,
                    venues: None
                }
            )]
        );
    }

    /// Alpaca bounds an ask on the process date, so one ending 2026-10-08 must reach past SPY's
    /// 2026-09-18 dividend, processed 2026-10-30. The quarter past `to` answers later ex-dates
    /// too: only `[from, to]`'s are kept. A rename states no ex or effective date; its process
    /// date keys the span. The wire's `from=D&to=D` is `[D, D+1)` at New York midnights: a row
    /// whose ex-date is D is stamped in it, D-1's and D+1's out.
    #[test]
    fn a_corporate_action_is_kept_and_stamped_by_its_ex_else_process_date() {
        use crate::corporate_actions::{CashDividend, CorporateActions, NameChange};
        let dividends = |dates: [(&str, &str); 3]| CorporateActions {
            dividends: dates
                .map(|(ex, process)| CashDividend {
                    symbol: "SPY".into(),
                    ex_date: ex.parse().unwrap(),
                    record_date: None,
                    payable_date: None,
                    rate: 1.0,
                    special: false,
                    foreign: false,
                    process_date: process.parse().unwrap(),
                    cusip: None,
                })
                .into(),
            ..CorporateActions::default()
        };
        let (from, to) = (day_ny("2026-03-26").unwrap(), day_ny("2026-10-08").unwrap());
        let (first, last, end) = actions_span(from, to).unwrap();
        assert_eq!(
            (first.as_str(), last.as_str()),
            ("2026-03-26", "2026-10-08")
        );
        assert!(end.as_str() >= "2026-10-30", "the vendor is asked to {end}");
        let actions = dividends([
            ("2026-12-18", "2027-01-30"),
            ("2026-09-18", "2026-10-30"),
            ("2026-03-20", "2026-04-30"),
        ]);
        let rows = action_rows(&actions, &first, &last);
        let kept: Vec<&str> = rows
            .iter()
            .map(|row| row["ex_date"].as_str().unwrap())
            .collect();
        assert_eq!(kept, ["2026-09-18"]);

        let actions = CorporateActions {
            name_changes: vec![NameChange {
                old_symbol: "FB".into(),
                new_symbol: "META".into(),
                process_date: "2026-08-03".parse().unwrap(),
            }],
            ..CorporateActions::default()
        };
        assert_eq!(action_rows(&actions, "2026-08-01", "2026-08-31").len(), 1);
        assert!(action_rows(&actions, "2026-08-04", "2026-08-31").is_empty());

        let ny = |date: &str| {
            let day: jiff::civil::Date = date.parse().unwrap();
            day.in_tz("America/New_York")
                .unwrap()
                .timestamp()
                .as_second()
        };
        let actions = dividends(["2026-09-15", "2026-09-16", "2026-09-17"].map(|ex| (ex, ex)));
        let rows = action_rows(&actions, "2026-09-15", "2026-09-17");
        let day = (ny("2026-09-16"), ny("2026-09-17"));
        let inside: Vec<&str> = rows
            .iter()
            .filter(|row| (day.0..day.1).contains(&row["ts_utc"].as_i64().unwrap()))
            .map(|row| row["ex_date"].as_str().unwrap())
            .collect();
        assert_eq!(inside, ["2026-09-16"], "stamped in its New York day");
    }

    fn d(text: &str) -> rust_decimal::Decimal {
        text.parse().expect("a decimal")
    }

    /// A print frame's event taken at 7: `env`'s symbol, its `conditions`,
    /// at the vendor's `ts_event`, `last_eligible` as stated.
    fn print(
        env: &Value,
        class: InstrumentClass,
        [price, size]: [&str; 2],
        (conditions, ts_event, last_eligible): (&[&str], i64, Option<bool>),
    ) -> TickEvent {
        TickEvent::Trade(TradeTick {
            symbol: env["S"].as_str().expect("a symbol").to_string(),
            class,
            provider: crate::provider(),
            price: d(price),
            size: Some(d(size)),
            exchange: None,
            conditions: conditions.iter().map(ToString::to_string).collect(),
            ts_event: Some(ts_event),
            ts_init: 7,
            delayed: Some(delayed(env["feed"].as_str().unwrap_or_default())),
            last_eligible,
            aggressor: match env["tks"].as_str() {
                Some("B") => Some(Aggressor::Buy),
                Some("S") => Some(Aggressor::Sell),
                _ => None,
            },
            off_exchange: env["x"]
                .as_str()
                .filter(|_| class == InstrumentClass::Equity)
                .map(|x| x == "D"),
            bid: None,
            ask: None,
            side: None,
        })
    }

    /// A quote frame's event taken at 7: its book at the vendor's
    /// `ts_event`.
    fn quote(env: &Value, class: InstrumentClass, book: [&str; 4], ts_event: i64) -> TickEvent {
        TickEvent::Quote(QuoteTick {
            volume: None,
            symbol: env["S"].as_str().expect("a symbol").to_string(),
            class,
            provider: crate::provider(),
            bid_price: Some(d(book[0])),
            ask_price: Some(d(book[1])),
            bid_size: Some(d(book[2])),
            ask_size: Some(d(book[3])),
            ts_event: Some(ts_event),
            ts_init: 7,
            delayed: Some(env["feed"] == "delayed_sip"),
            halted: None,
            session: None,
        })
    }

    /// The equity tape's frames, shaped as
    /// docs.alpaca.markets/docs/real-time-stock-pricing-data, as the socket
    /// hands them on with `feed`: a print, correction or cancel a trade at its
    /// own second, a quote its book, one the vendor dates not a tick with no
    /// `ts_event`, a status or band one row.
    #[test]
    fn equity_stream_frames_are_events() {
        let event = |env: &Value| {
            let symbol = env["S"].as_str().unwrap_or("AAPL");
            tick_event(symbol, InstrumentClass::Equity, env, 7)
        };
        let trade = json!({"T":"t","i":1001,"S":"AAPL","x":"D","p":100.5,"s":1,"t":"2021-02-22T15:51:44.208Z","c":["@","I"],"z":"C","feed":"delayed_sip"});
        assert_eq!(
            event(&trade),
            Some(print(
                &trade,
                InstrumentClass::Equity,
                ["100.5", "1"],
                (&["@", "I"], 1_614_009_104_208_000_000, Some(false))
            ))
        );
        let book = json!({"T":"q","S":"AMD","bx":"U","bp":50.5,"bs":1,"ax":"Q","ap":50.6,"as":4,"t":"2021-02-22T15:51:45.100000001Z","c":["R"],"z":"C","feed":"sip"});
        assert_eq!(
            event(&book),
            Some(quote(
                &book,
                InstrumentClass::Equity,
                ["50.5", "50.6", "1", "4"],
                1_614_009_105_100_000_001
            ))
        );
        let delayed = json!({"T":"q","S":"AMD","bp":50.5,"ap":50.6,"t":"2021-02-22T15:51:45Z","feed":"delayed_sip"});
        assert!(
            matches!(event(&delayed), Some(TickEvent::Quote(tick)) if tick.delayed == Some(true))
        );
        let undated = json!({"T":"q","S":"AMD","bx":"U","bp":50.5,"bs":1,"ax":"Q","ap":50.6,"as":4,"c":["R"],"z":"C","feed":"sip"});
        let Some(TickEvent::Quote(tick)) = event(&undated) else {
            panic!("an undated quote is a tick");
        };
        assert_eq!((tick.ts_event, tick.ts_init), (None, 7));
        assert_eq!(tick.bid_price, Some(d("50.5")));
        let halt = json!({"T":"s","S":"AAPL","sc":"H","sm":"Trading Halt","rc":"T12","rm":"Trading Halted; For information requested by NASDAQ","t":"2021-02-22T19:15:00Z","z":"C","feed":"sip"});
        assert!(matches!(event(&halt), Some(TickEvent::Batch(b)) if b.num_rows() == 1));
        let [status] = status_rows(&halt, 7).try_into().expect("a status");
        assert_eq!(
            (
                status.symbol.as_str(),
                status.ts_event,
                status.ts_init,
                status.action.as_deref(),
                status.reason.as_deref(),
                status.is_trading
            ),
            (
                "AAPL",
                1_614_021_300_000_000_000,
                7,
                Some("H"),
                Some("T12"),
                Some(false)
            )
        );
        // SDEV's band as the socket sends it.
        let band = json!({"T":"l","S":"SDEV","u":5.5,"d":4.5,"i":"A","t":"2026-09-29T16:27:12.100000001Z","z":"B","feed":"delayed_sip"});
        let [band] = status_rows(&band, 7).try_into().expect("a band");
        assert_eq!(
            (band.ts_event, band.action.clone(), band.is_trading),
            (1_790_699_232_100_000_001, None, None)
        );
        let coded = |sc: &str| {
            status_rows(
                &json!({"T":"s","S":"AAPL","sc":sc,"rc":"","t":"2021-02-22T19:15:00Z"}),
                7,
            )
        };
        let statuses = [status, band, coded("Q").remove(0), coded("E").remove(0)];
        holds(InstrumentClass::Equity, DataProduct::Status, &statuses);
        assert_eq!(event(&json!({"T":"u"})), None);

        let correction = json!({"T":"c","S":"EEM","x":"M","oi":10000000000001u64,"op":40.5,"os":1000,"oc":[" ","7"],"ci":10000000000002u64,"cp":40.6,"cs":1000,"cc":[" ","7"],"z":"B","t":"2023-04-06T14:25:06.100000001Z","feed":"sip"});
        assert_eq!(
            event(&correction),
            Some(print(
                &correction,
                InstrumentClass::Equity,
                ["40.6", "1000"],
                (&[" ", "7"], 1_680_791_106_100_000_001, Some(false))
            ))
        );
        let cancel = json!({"T":"x","S":"GOOGL","i":1003,"x":"D","p":100.5,"s":100,"a":"C","z":"C","t":"2023-04-06T13:15:42.100000001Z","feed":"sip"});
        let before = retractions();
        assert_eq!(event(&cancel), None, "a retraction is no print");
        assert_eq!(retractions(), before + 1, "a dropped retraction is counted");
    }

    /// A stock print is off-exchange where its `x` is `D` (FINRA ADF, which
    /// carries the TRFs), on-exchange for any other, unstated with no `x`; a
    /// history print reads it off its exchange; no print states an aggressor.
    /// It sets the last only where Alpaca's condition table says it does: a
    /// regular sale does, an odd lot does not.
    #[test]
    fn a_stock_print_states_its_venue_and_whether_it_sets_the_last() {
        for (stated, off_exchange, last_eligible) in [
            (json!({"s":100,"c":["@"],"x":"D"}), Some(true), true),
            (json!({"s":100,"c":["@"],"x":"V"}), Some(false), true),
            (json!({"s":100,"c":["@"]}), None, true),
            (json!({"s":1,"c":["@"]}), None, true),
            (json!({"s":1,"c":["@", "I"]}), None, false),
            (json!({"s":1,"c":["@", "Z"]}), None, false),
        ] {
            let mut env =
                json!({"T":"t","S":"AAPL","p":100.5,"t":"2021-02-22T15:51:44Z","feed":"sip"});
            env.as_object_mut()
                .unwrap()
                .extend(stated.as_object().unwrap().clone());
            let Some(TickEvent::Trade(t)) = tick_event("AAPL", InstrumentClass::Equity, &env, 7)
            else {
                panic!("{env}: no print");
            };
            assert_eq!(
                (t.off_exchange, t.last_eligible, t.aggressor),
                (off_exchange, Some(last_eligible), None),
                "{env}"
            );
        }

        let of = ("AAPL", InstrumentClass::Equity, provider());
        let history = |exchange| {
            let print = Trade {
                timestamp_ns: 1_614_009_104_208_000_000,
                exchange,
                price: d("100.5"),
                size: 100,
                conditions: vec!["@".into()],
                tape: 'C',
                update_status: None,
            };
            history_tick(of, &print).expect("a print").off_exchange
        };
        assert_eq!((history('D'), history('V')), (Some(true), Some(false)));

        let coin = json!({"S":"BTC/USD","T":"t","p":50000.5,"s":0.5,"t":"2026-09-24T08:16:28.100000001Z","x":"D"});
        match tick_event("BTC/USD", InstrumentClass::Crypto, &coin, 7) {
            Some(TickEvent::Trade(t)) => assert_eq!(t.off_exchange, None),
            other => panic!("{other:?}"),
        }
    }

    /// A crypto print's aggressor is its taker side `tks`: `B` buy, `S` sell,
    /// anything else or none unstated; on the socket and in history alike.
    #[test]
    fn a_crypto_print_states_its_taker_side() {
        let print = |tks: Option<&str>| {
            let mut env = json!({"S":"BTC/USD","T":"t","p":50000.5,"s":0.5,"t":"2026-09-24T08:16:28.100000001Z"});
            if let Some(tks) = tks {
                env["tks"] = json!(tks);
            }
            let socket = match tick_event("BTC/USD", InstrumentClass::Crypto, &env, 7) {
                Some(TickEvent::Trade(t)) => t.aggressor,
                other => panic!("{env}: {other:?}"),
            };
            let of = ("BTC/USD", InstrumentClass::Crypto, provider());
            (socket, print_at(of, &env).expect("a print").aggressor)
        };
        assert_eq!(
            print(Some("B")),
            (Some(Aggressor::Buy), Some(Aggressor::Buy))
        );
        assert_eq!(
            print(Some("S")),
            (Some(Aggressor::Sell), Some(Aggressor::Sell))
        );
        assert_eq!(print(Some("-")), (None, None));
        assert_eq!(print(None), (None, None));
    }

    /// A live quote or print sized in a fraction of a share is rounded (10.5
    /// to 10, half to even); a coin's keeps its half.
    #[test]
    fn a_fractional_live_size_is_rounded_but_a_coins() {
        let quote = json!({"T":"q","bp":50.5,"bs":10.5,"ap":50.6,"as":4,"t":"2021-02-22T15:51:45Z","feed":"sip"});
        let trade = json!({"T":"t","p":100.5,"s":10.5,"t":"2021-02-22T15:51:44Z","feed":"sip"});
        let size = |class, env: &Value| match tick_event("AAPL", class, env, 7) {
            Some(TickEvent::Quote(q)) => q.bid_size,
            Some(TickEvent::Trade(t)) => t.size,
            other => panic!("{env}: {other:?}"),
        };
        for env in [&quote, &trade] {
            assert_eq!(size(InstrumentClass::Equity, env), Some(d("10")), "{env}");
            assert_eq!(size(InstrumentClass::Crypto, env), Some(d("10.5")), "{env}");
        }
    }

    /// The crypto socket's frames as read 2026-09-24 (`plugins/alpaca/README.md`),
    /// and the option socket's, shaped as
    /// docs.alpaca.markets/docs/real-time-option-data, `t` as the msgpack
    /// decode renders it.
    #[test]
    fn crypto_and_option_stream_frames_are_events() {
        let (coin, option) = (InstrumentClass::Crypto, InstrumentClass::Option);
        let coin_trade = json!({"S":"BTC/USD","T":"t","feed":"us-1","i":10000000000000001u64,"p":50000.5,"s":0.5,"t":"2026-09-24T08:16:28.100000001Z","tks":"B"});
        let coin_book = json!({"S":"BTC/USD","T":"q","ap":50001,"as":0.5,"bp":50000,"bs":1.5,"feed":"us-1","t":"2026-09-24T08:14:45.100000001Z"});
        let option_trade = json!({"T":"t","S":"AAPL240315C00172500","t":"2024-03-11T13:35:35.100000001Z","p":2.5,"s":1,"x":"N","c":"S","feed":"indicative"});
        let option_book = json!({"T":"q","S":"SPXW240327P04925000","t":"2024-03-12T11:59:38.100000001Z","bx":"C","bp":5.5,"bs":10,"ax":"C","ap":5.6,"as":20,"c":"A","feed":"opra"});
        for (symbol, class, env, event) in [
            (
                "BTC/USD",
                coin,
                &coin_trade,
                print(
                    &coin_trade,
                    coin,
                    ["50000.5", "0.5"],
                    (&[], 1_790_237_788_100_000_001, None),
                ),
            ),
            (
                "BTC/USD",
                coin,
                &coin_book,
                quote(
                    &coin_book,
                    coin,
                    ["50000", "50001", "1.5", "0.5"],
                    1_790_237_685_100_000_001,
                ),
            ),
            (
                "AAPL240315C00172500",
                option,
                &option_trade,
                print(
                    &option_trade,
                    option,
                    ["2.5", "1"],
                    (&["S"], 1_710_164_135_100_000_001, None),
                ),
            ),
            (
                "SPXW240327P04925000",
                option,
                &option_book,
                quote(
                    &option_book,
                    option,
                    ["5.5", "5.6", "10", "20"],
                    1_710_244_778_100_000_001,
                ),
            ),
        ] {
            assert_eq!(tick_event(symbol, class, env, 7), Some(event), "{env}");
        }
        // The first book resets with every level; a delta sets one level and
        // a zero size removes one, each frame then the whole book.
        let mut held = Book::default();
        let levels = |event: Option<TickEvent>| {
            use arrow::array::AsArray;
            let Some(TickEvent::Batch(batch)) = event else {
                panic!("a depth frame");
            };
            assert_eq!(batch.schema(), reference::depth::schema());
            let sides = batch.column_by_name("side").unwrap().as_string::<i32>();
            let prices = batch.column_by_name("price").unwrap();
            (0..batch.num_rows())
                .map(|i| {
                    let price = taji_plugin::vendor::brokerage::read::dec_at(
                        prices.as_any().downcast_ref().unwrap(),
                        i,
                    );
                    format!("{} {}", sides.value(i), price.unwrap())
                })
                .collect::<Vec<_>>()
        };
        let reset = json!({"T":"o","S":"BTC/USD","t":"2026-09-24T08:14:45Z","b":[{"p":50000,"s":1.5},{"p":49999.5,"s":1}],"a":[{"p":50001,"s":0.5}],"r":true,"feed":"us-1"});
        assert_eq!(
            levels(held.frame("BTC/USD", &reset, 7)),
            ["bid 50000", "bid 49999.5", "ask 50001"]
        );
        let rows = held.rows("BTC/USD", 1, 7);
        holds(InstrumentClass::Crypto, DataProduct::Depth, &rows);
        let delta = json!({"T":"o","S":"BTC/USD","t":"2026-09-24T08:14:46Z","b":[{"p":50000,"s":0}],"a":[{"p":50000.5,"s":2}],"feed":"us-1"});
        assert_eq!(
            levels(held.frame("BTC/USD", &delta, 8)),
            ["bid 49999.5", "ask 50000.5", "ask 50001"]
        );
    }

    /// `status` holds statuses and bands as one upstream: both channels' rows
    /// reach the one sender, and either channel ending lapses it with its words. A
    /// symbol the venue refused past its plan's limit is a refusal, not a lapse:
    /// the same `Refused` a capped TradeStation stream answers, 400.
    #[tokio::test]
    async fn a_relay_carries_every_channel_until_one_ends_or_refuses() {
        let (statuses_tx, statuses) = broadcast::channel(8);
        let (lulds_tx, lulds) = broadcast::channel(8);
        let stream = |rx: broadcast::Receiver<TickFrame>| -> Frames {
            Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
                Some((rx.recv().await, rx))
            }))
        };
        let (tx, mut rows) = taji_plugin::vendor::tick_channel(8);
        statuses_tx
            .send(TickFrame::Envelope(
                json!({"T":"s","S":"AAPL","sc":"H","t":"2021-02-22T19:15:00Z","feed":"sip"}),
            ))
            .unwrap();
        lulds_tx
            .send(TickFrame::Envelope(json!({"T":"l","S":"AAPL","u":1.1,"d":0.9,"i":"B","t":"2021-02-22T19:15:01Z","feed":"sip"})))
            .unwrap();
        lulds_tx
            .send(TickFrame::Ended("insufficient subscription".into()))
            .unwrap();
        let why = relay(
            futures_util::stream::select_all([stream(statuses), stream(lulds)]),
            "AAPL",
            InstrumentClass::Equity,
            &tx,
        )
        .await;
        assert_eq!(
            why,
            Some(TickEvent::PlanRefused(
                "alpaca: insufficient subscription".into()
            ))
        );
        let mut actions = Vec::new();
        while let Ok(TickEvent::Batch(frame)) = rows.try_recv() {
            let action = frame.column_by_name("action").unwrap();
            actions.push(
                arrow::array::AsArray::as_string::<i32>(action)
                    .iter()
                    .next()
                    .flatten()
                    .map(str::to_string),
            );
        }
        actions.sort();
        assert_eq!(actions, [None, Some("H".to_string())], "the band, the halt");

        let (frames_tx, frames) = broadcast::channel(2);
        frames_tx
            .send(TickFrame::Refused(
                "Alpaca refused AAPL: 405 symbol limit exceeded on this plan".into(),
            ))
            .unwrap();
        let (tx, _rows) = taji_plugin::vendor::tick_channel(2);
        let end = relay(stream(frames), "AAPL", InstrumentClass::Equity, &tx).await;
        assert_eq!(
            end,
            Some(TickEvent::Refused {
                status: 400,
                why: "Alpaca refused AAPL: 405 symbol limit exceeded on this plan".into()
            })
        );
    }

    /// What a consumer hears of a frame: a print's price, a break, prints counted lost.
    fn said(heard: Result<TickEvent, broadcast::error::RecvError>) -> String {
        match heard {
            Ok(TickEvent::Trade(print)) => format!("print {}", print.price),
            Ok(TickEvent::Shut(_)) => "shut".into(),
            Err(broadcast::error::RecvError::Lagged(n)) => format!("lost {n}"),
            other => format!("{other:?}"),
        }
    }

    /// Every frame `rows` holds, its senders gone.
    async fn all_said(mut rows: taji_plugin::vendor::TickRx) -> Vec<String> {
        let mut heard = Vec::new();
        loop {
            match rows.recv().await {
                Err(broadcast::error::RecvError::Closed) => return heard,
                got => heard.push(said(got)),
            }
        }
    }

    /// One Alpaca session on `listener`: signed in, subscribed, one AAPL print at `price`.
    async fn vendor_printing(
        listener: &tokio::net::TcpListener,
        price: u32,
    ) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
        use futures_util::SinkExt as _;
        let text = |v: Value| tokio_tungstenite::tungstenite::Message::text(v.to_string());
        // Past this a wait is a hang, not a slow machine.
        let dialled = tokio::time::timeout(std::time::Duration::from_secs(60), listener.accept());
        let (tcp, _) = dialled.await.expect("the feed dials").unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let success = |msg: &str| text(json!([{"T": "success", "msg": msg}]));
        ws.send(success("connected")).await.unwrap();
        ws.next().await.unwrap().unwrap();
        ws.send(success("authenticated")).await.unwrap();
        ws.next().await.unwrap().unwrap();
        ws.send(text(
            json!([{"T": "t", "i": price, "S": "AAPL", "x": "D", "p": price, "s": 100,
            "t": "2026-12-16T17:00:00Z", "c": ["@"], "z": "C"}]),
        ))
        .await
        .unwrap();
        ws
    }

    /// A feed that dropped and was redialled says so between the two sessions' prints: what
    /// printed meanwhile is unknown.
    #[tokio::test]
    async fn a_redialled_feed_says_it_broke() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = AlpacaClient::new(
            crate::test_login(),
            crate::PAPER_TRADING_URL,
            Arc::default(),
        )
        .with_stream_url(&format!("ws://{}", listener.local_addr().unwrap()));
        let ticks = client
            .subscribe_ticks(Channel::Trades, &"equity:AAPL".parse().unwrap())
            .await
            .unwrap();
        let (tx, mut rows) = taji_plugin::vendor::tick_channel(8);
        let relayed = tokio::spawn(async move {
            relay(frames(ticks), "AAPL", InstrumentClass::Equity, &tx).await
        });
        let hang = std::time::Duration::from_secs(60);
        let mut heard = Vec::new();
        for price in [101, 102] {
            let _session = vendor_printing(&listener, price).await;
            let last = format!("print {price}");
            while heard.last() != Some(&last) {
                let next = tokio::time::timeout(hang, rows.recv()).await;
                heard.push(said(next.expect("a frame")));
            }
        }
        relayed.abort();
        assert_eq!(heard, ["print 101", "shut", "print 102"]);
    }

    /// Prints that overran the relay are counted to the consumer, never skipped unsaid.
    #[tokio::test]
    async fn a_bursts_lost_prints_are_counted() {
        let (prints, burst) = broadcast::channel(2);
        for price in 101..=105 {
            prints
                .send(TickFrame::Envelope(
                    json!({"T": "t", "i": price, "S": "AAPL", "x": "D", "p": price, "s": 100,
                    "t": "2026-12-16T17:00:00Z", "c": ["@"], "z": "C"}),
                ))
                .unwrap();
        }
        drop(prints);
        let burst: Frames = Box::pin(futures_util::stream::unfold(burst, |mut rx| async move {
            Some((rx.recv().await, rx))
        }));
        let (tx, rows) = taji_plugin::vendor::tick_channel(8);
        relay(burst, "AAPL", InstrumentClass::Equity, &tx).await;
        drop(tx);
        assert_eq!(all_said(rows).await, ["lost 3", "print 104", "print 105"]);
    }

    /// A quotes upstream holds the prints beside the book, so its rows carry
    /// `last` as `get/quotes`' snapshot does.
    #[test]
    fn a_quotes_upstream_holds_the_prints_too() {
        for class in [InstrumentClass::Equity, InstrumentClass::Crypto] {
            assert_eq!(
                channels(DataProduct::Quotes, class).ok(),
                Some(&[Channel::Quotes, Channel::Trades][..])
            );
        }
    }

    /// A refused `lulds` keeps the held statuses; a refused `statuses` is the
    /// lapse. Only the plan's words are a refusal; a closed socket lapses.
    #[tokio::test]
    async fn a_refused_luld_keeps_the_statuses_and_only_the_plans_words_are_a_refusal() {
        let subscribe = |refused: Channel| {
            move |channel: Channel| async move {
                if channel == refused {
                    return Err("insufficient subscription".to_string());
                }
                let frames: Frames = Box::pin(futures_util::stream::empty());
                Ok(frames)
            }
        };
        let both = [Channel::Statuses, Channel::Lulds];
        let held = hold(&both, "AAPL", subscribe(Channel::Lulds)).await;
        assert_eq!(held.map(|held| held.len()), Ok(1));
        let held = hold(&both, "AAPL", subscribe(Channel::Statuses)).await;
        let refused = held.map(|held| held.len());
        assert_eq!(refused, Err("insufficient subscription".to_string()));
        assert_eq!(
            ended(refused.unwrap_err()),
            TickEvent::PlanRefused("alpaca: insufficient subscription".into())
        );
        assert_eq!(
            ended("the Alpaca stream closed".into()),
            TickEvent::Lapsed("the Alpaca stream closed".into())
        );
    }

    /// A day shaped as `StockAuctions`' (`market-data-api.json`), its figures
    /// made up: each print one row, open before close, by its stamp.
    #[test]
    fn auction_prints_are_rows() {
        let days = [json!({"d": "2022-10-13",
            "o": [{"c": "O", "p": 100, "s": 12, "t": "2022-10-13T13:30:01.100000001Z", "x": "Q"}],
            "c": [{"c": "M", "p": 101.5, "t": "2022-10-13T20:00:00.200000001Z", "x": "P"},
                  {"c": "6", "p": 101.5, "t": "2022-10-13T20:00:00.100000001Z", "x": "P"}]})];
        let rows = auction_rows(&days);
        assert_eq!(
            rows[0],
            json!({"ts_utc": 1_665_667_801, "timestamp_ns": 1_665_667_801_100_000_001i64,
                   "date": "2022-10-13", "auction": "open", "exchange": "Q", "price": 100,
                   "size": 12, "condition": "O"})
        );
        assert_eq!(
            rows.iter()
                .map(|r| (r["auction"].as_str(), r["condition"].as_str()))
                .collect::<Vec<_>>(),
            [
                (Some("open"), Some("O")),
                (Some("close"), Some("6")),
                (Some("close"), Some("M"))
            ]
        );
        assert_eq!(rows[1]["size"], Value::Null);
        let stats = statistics_rows(&json!({"symbol": "AAPL", "rows": rows}), NOW);
        assert_eq!(stats.len(), 3);
        assert!(auction_rows(&[json!({"d": "2022-10-14", "o": [], "c": []})]).is_empty());
    }

    fn pages(answers: &[Value]) -> Vec<Bytes> {
        answers.iter().map(|a| Bytes::from(a.to_string())).collect()
    }

    fn contract(symbol: &str, side: &str, expiry: &str) -> Value {
        json!({"symbol": symbol, "type": side, "expiration_date": expiry,
               "underlying_symbol": "SPY", "status": "active"})
    }

    fn at(utc: &str) -> i64 {
        utc.parse::<jiff::Timestamp>().unwrap().as_second()
    }

    /// SPY's statistics rows off `pages`, through [`parse`] then [`statistics_rows`].
    fn statistics_of(pages: &[Bytes]) -> Vec<reference::statistics::Row> {
        let ask = Unit {
            product: DataProduct::Statistics,
            class: InstrumentClass::Equity,
            asked: Some("equity:SPY".parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let body = parse(STATISTICS_FORMAT, pages, &ask, NOW).unwrap();
        statistics_rows(&json!({"symbol": "SPY", "rows": body["rows"]}), NOW)
    }

    /// A span past [`STATISTICS_WINDOW`] is read over its newest window alone,
    /// whose start the body states as its reach, so the store keeps what landed
    /// and the next older read asks the window before it.
    #[test]
    fn a_long_statistics_span_reads_its_newest_window_and_states_its_reach() {
        let to = at("2026-12-04T21:00:00Z");
        let short = (to - 10 * 86_400, to);
        assert_eq!(windowed(short), (short, None));
        let from = at("2024-02-01T00:00:00Z");
        let start = to - STATISTICS_WINDOW;
        assert_eq!(windowed((from, to)), ((start, to), Some(start)));
        let ask = Unit {
            product: DataProduct::Statistics,
            class: InstrumentClass::Equity,
            asked: Some("equity:SPY".parse().unwrap()),
            from: Some(from),
            to: Some(to),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let pages = [Bytes::from(json!({ "reach_utc": start }).to_string())];
        let body = parse(STATISTICS_FORMAT, &pages, &ask, NOW).unwrap();
        assert_eq!(body["reach_utc"].as_i64(), Some(start));
        let body = parse(STATISTICS_FORMAT, &[], &ask, NOW).unwrap();
        assert!(body.get("reach_utc").is_none());
    }

    /// `/v2/options/contracts`' and `OptionBars`' documented shapes (docs.alpaca.markets,
    /// fetched 2026-12-04): an `active` and an `inactive` listing (one contract in
    /// both), bars over two pages. A session's volume is its listed contracts' bars
    /// summed by side; a holiday's bar and a session not closed by `until` are
    /// no rows. A day's auction rides the same body.
    #[test]
    fn option_volumes_sum_the_listed_contracts_per_closed_session() {
        let pages = pages(&[
            json!({"auctions": {"SPY": [{"d": "2024-12-02",
                "o": [{"c": "O", "p": 100.5, "s": 12, "t": "2024-12-02T14:30:01.5Z", "x": "Q"}],
                "c": [{"c": "M", "p": 101.1, "t": "2024-12-02T21:00:00.5Z", "x": "P"}]}]}}),
            json!({"option_contracts": [
                contract("SPY241205C00600000", "call", "2024-12-05"),
                contract("SPY241205P00600000", "put", "2024-12-05")]}),
            json!({"option_contracts": [
                contract("SPY241202C00600000", "call", "2024-12-02"),
                contract("SPY241205C00600000", "call", "2024-12-05")]}),
            json!({"bars": {
                "SPY241205C00600000": [
                    {"t": "2024-11-28T05:00:00Z", "v": 1}, {"t": "2024-12-02T05:00:00Z", "v": 10},
                    {"t": "2024-12-03T05:00:00Z", "v": 20}],
                "SPY241202C00600000": [{"t": "2024-12-02T05:00:00Z", "v": 5}]},
                "next_page_token": "x"}),
            json!({"bars": {"SPY241205P00600000": [
                {"t": "2024-12-02T05:00:00Z", "v": 7}, {"t": "2024-12-03T05:00:00Z", "v": 8},
                {"t": "2024-12-04T05:00:00Z", "v": 3}]}, "next_page_token": null}),
            json!({"option_volume": {"until": at("2024-12-04T15:00:00Z"), "unanswered": []}}),
        ]);
        let rows = statistics_of(&pages);
        holds(InstrumentClass::Equity, DataProduct::Statistics, &rows);
        let sums: Vec<_> = (rows.iter())
            .filter(|r| r.stat.is_some_and(|s| s.word().ends_with("_volume")))
            .map(|r| (r.stat.unwrap().word(), r.ts_event, r.price.unwrap()))
            .collect();
        let sum = |stat, day: &str, volume: i64| {
            let ns = at(&format!("{day}T00:00:00Z")) * 1_000_000_000;
            (stat, ns, Decimal::from(volume))
        };
        assert_eq!(
            sums,
            [
                sum("call_volume", "2024-12-02", 15),
                sum("put_volume", "2024-12-02", 7),
                sum("call_volume", "2024-12-03", 20),
                sum("put_volume", "2024-12-03", 8),
            ]
        );
        let known = (rows.iter()).find(|r| r.stat == Some(reference::Stat::CallVolume));
        assert_eq!(
            known.map(|r| r.ts_init),
            Some(at("2024-12-02T21:00:00Z") * 1_000_000_000)
        );
    }

    /// An underlying with no listed contract has no option rows, and no error. A
    /// contract whose bars call failed voids the sessions it was alive in, and
    /// no later one.
    #[test]
    fn an_unlisted_or_unanswered_contract_sums_no_session() {
        let day = at("2024-12-03T00:00:00Z") * 1_000_000_000;
        for (case, answers, sums) in [
            (
                "none listed",
                vec![
                    json!({"option_contracts": [], "next_page_token": null}),
                    json!({"option_volume": {"until": at("2024-12-04T15:00:00Z"), "unanswered": []}}),
                ],
                vec![],
            ),
            (
                "one unanswered",
                vec![
                    json!({"option_contracts": [
                        contract("SPY241202C00600000", "call", "2024-12-02"),
                        contract("SPY241205P00600000", "put", "2024-12-05")]}),
                    json!({"bars": {"SPY241205P00600000": [
                        {"t": "2024-12-02T05:00:00Z", "v": 7}, {"t": "2024-12-03T05:00:00Z", "v": 8}]}}),
                    json!({"option_volume": {"until": at("2024-12-04T15:00:00Z"),
                                              "unanswered": ["SPY241202C00600000"]}}),
                ],
                vec![
                    ("call_volume", day, Decimal::ZERO),
                    ("put_volume", day, Decimal::from(8)),
                ],
            ),
        ] {
            assert_eq!(
                (statistics_of(&pages(&answers)).iter())
                    .map(|r| (r.stat.unwrap().word(), r.ts_event, r.price.unwrap()))
                    .collect::<Vec<_>>(),
                sums,
                "{case}"
            );
        }
    }

    /// Rows shaped as `/v2/stocks/quotes` and `/v1beta3/crypto/{loc}/quotes`'
    /// (`market-data-api.json`) and the option and crypto prints, their figures
    /// made up: each a tick at its own nanosecond, figures exact.
    #[test]
    fn span_rows_are_ticks() {
        let of = |class| ("X", class, crate::provider());
        let stock = quote_at(
            of(InstrumentClass::Equity),
            &json!({"ap": 100.6, "as": 10, "ax": "Q", "bp": 100.5, "bs": 10, "bx": "Q", "c": ["R"], "t": "2022-01-03T09:00:00.100000001Z", "z": "C"}),
        )
        .expect("a quote");
        assert_eq!(
            (
                stock.bid_price,
                stock.ask_price,
                stock.bid_size,
                stock.ask_size
            ),
            (
                Some(d("100.5")),
                Some(d("100.6")),
                Some(d("10")),
                Some(d("10"))
            )
        );
        assert_eq!(
            (stock.ts_event, stock.ts_init),
            (Some(1_641_200_400_100_000_001), 1_641_200_400_100_000_001)
        );
        let pair = quote_at(
            of(InstrumentClass::Crypto),
            &json!({"ap": 40001, "as": 1.5, "bp": 40000, "bs": 0.5, "t": "2022-05-26T11:47:18.100000001Z"}),
        )
        .expect("a quote");
        assert_eq!(
            (pair.bid_size, pair.ts_event),
            (Some(d("0.5")), Some(1_653_565_638_100_000_001))
        );
        assert_eq!(quote_at(of(InstrumentClass::Equity), &json!({})), None);

        let option = print_at(
            of(InstrumentClass::Option),
            &json!({"c": "g", "p": 100.5, "s": 1, "t": "2026-09-21T16:04:00.100000001Z", "x": "I"}),
        )
        .expect("a print");
        assert_eq!(
            (option.price, option.size, option.conditions.as_slice()),
            (d("100.5"), Some(d("1")), &["g".to_string()][..])
        );
        assert_eq!(option.ts_event, Some(1_790_006_640_100_000_001));
        assert_eq!(option.exchange, None);
        let crypto = print_at(
            of(InstrumentClass::Crypto),
            &json!({"i": 5, "p": 50001.5, "s": 1.5, "t": "2026-09-23T15:03:14.100000001Z", "tks": "B"}),
        )
        .expect("a print");
        assert_eq!(crypto.size, Some(d("1.5")));
        assert!(crypto.conditions.is_empty());
        assert_eq!(print_at(of(InstrumentClass::Crypto), &json!({})), None);
    }

    #[test]
    fn an_instrument_row_is_the_held_assets_flags() {
        // `Assets.borrow_status` replaced `easy_to_borrow` in the trading spec.
        let asset = json!({"symbol": "AAPL", "tradable": true, "shortable": true,
                           "borrow_status": "hard_to_borrow", "fractionable": true, "marginable": true});
        let row = instrument(asset.clone(), NOW);
        assert_eq!(
            [
                &row["tradable"],
                &row["shortable"],
                &row["easy_to_borrow"],
                &row["fractionable"]
            ],
            [&json!(true), &json!(true), &json!(false), &json!(true)]
        );
        assert_eq!(row["facts"], json!({}));
        assert!(row["halted"].is_null());
        assert_eq!((&row["raw"], &row["ts_utc"]), (&asset, &json!(NOW)));

        // `get-v2-assets-symbol_or_asset_id`: "Field available for crypto only."
        let btc = json!({"symbol": "BTC/USD", "min_order_size": "0.0001",
                         "min_trade_increment": "0.000000001", "price_increment": "1"});
        let row = instrument(btc, NOW);
        assert_eq!(
            row["facts"],
            json!({"ticks": [{"from": "0", "increment": "1"}],
                   "qty_step": "0.000000001", "min_qty": "0.0001"})
        );
        assert!(row["easy_to_borrow"].is_null());

        for (asset, shortable, easy_to_borrow) in [
            (
                json!({"symbol": "AAPL", "tradable": true, "shortable": true,
                       "borrow_status": "hard_to_borrow", "fractionable": true}),
                Some(true),
                false,
            ),
            (
                json!({"symbol": "SPY", "borrow_status": "easy_to_borrow"}),
                None,
                true,
            ),
        ] {
            let body = json!({ "rows": [instrument(asset, NOW)] });
            let [row] = instrument_rows(&body, NOW).try_into().unwrap();
            assert_eq!(
                (row.shortable, row.easy_to_borrow),
                (shortable, Some(easy_to_borrow)),
                "{body}"
            );
        }
    }

    /// `orders-at-alpaca`: "at most 2 decimals at or above $1.00 and 4 below";
    /// `fractional-trading`: "up to 9 decimal places"; `crypto-trading-1`: "For
    /// USD pairs, the minimum order size calculation is: 10/USD asset price".
    #[test]
    fn an_instrument_row_states_the_order_rules_alpaca_publishes() {
        let ladder =
            json!([{"from": "0", "increment": "0.0001"}, {"from": "1", "increment": "0.01"}]);
        for (case, asset, facts, min_notional) in [
            (
                "a fractionable share",
                json!({"symbol": "F", "class": "us_equity", "fractionable": true,
                       "price_increment": "0.01"}),
                json!({"ticks": ladder, "qty_step": "0.000000001", "min_qty": "0.000000001"}),
                Value::Null,
            ),
            (
                "a whole share",
                json!({"symbol": "F", "class": "us_equity", "fractionable": false,
                       "price_increment": "0.01"}),
                json!({"ticks": ladder, "qty_step": "1", "min_qty": "1"}),
                Value::Null,
            ),
            (
                "a USD pair",
                json!({"symbol": "BTC/USD", "class": "crypto"}),
                json!({}),
                json!("10"),
            ),
            (
                "a cross",
                json!({"symbol": "ETH/BTC", "class": "crypto"}),
                json!({}),
                Value::Null,
            ),
        ] {
            let row = instrument(asset, NOW);
            assert_eq!(row["facts"], facts, "{case}");
            assert_eq!(row["min_notional"], min_notional, "{case}");
        }
    }

    #[test]
    fn an_asset_is_its_instrument_search_and_details_rows() {
        let asset = json!({"symbol": "SPY", "name": "SPDR S&P 500 ETF Trust", "exchange": "ARCA",
            "class": "us_equity", "status": "active", "tradable": true, "shortable": true,
            "borrow_status": "easy_to_borrow", "fractionable": true, "marginable": true,
            "cusip": "000000AA0", "price_increment": "0.01", "min_trade_increment": "0.000000001"});
        let body = json!({ "rows": [instrument(asset.clone(), NOW)] });
        let [row] = instrument_rows(&body, NOW).try_into().unwrap();
        assert_eq!(
            (
                row.symbol.as_str(),
                row.knowable_utc,
                row.class.as_deref(),
                row.kind.as_deref()
            ),
            ("SPY", NOW, Some("equity"), None)
        );
        assert_eq!(row.tick_size, Some("0.01".parse().unwrap()));
        assert_eq!(row.quantity_step, Some("0.000000001".parse().unwrap()));
        assert_eq!(
            (
                row.tradable,
                row.shortable,
                row.fractionable,
                row.marginable
            ),
            (Some(true), Some(true), Some(true), Some(true))
        );

        let [hit] = search_rows(&json!({ "rows": [asset] }), NOW)
            .try_into()
            .unwrap();
        assert_eq!(
            (hit.provider.as_deref(), hit.name.as_deref(), hit.active),
            (Some("alpaca"), Some("SPDR S&P 500 ETF Trust"), Some(true))
        );

        let [details] = details_rows(&body, NOW).try_into().unwrap();
        assert_eq!(
            (
                details.exchange.as_deref(),
                details.cusip.as_deref(),
                details.kind.as_deref()
            ),
            (Some("ARCA"), Some("000000AA0"), None)
        );
        holds(InstrumentClass::Equity, DataProduct::Instrument, &[row]);
        holds(InstrumentClass::Equity, DataProduct::Search, &[hit]);
        holds(InstrumentClass::Equity, DataProduct::Details, &[details]);

        // `get-v2-assets-symbol_or_asset_id`'s required fields and its crypto-only ones.
        let btc = json!({"symbol": "BTC/USD", "name": "Bitcoin / US Dollar", "class": "crypto",
            "exchange": "CRYPTO", "status": "active", "tradable": true, "marginable": false,
            "shortable": false, "fractionable": true, "min_order_size": "0.0001",
            "min_trade_increment": "0.000000001", "price_increment": "1"});
        let body = json!({ "rows": [instrument(btc, NOW)] });
        let [pair] = instrument_rows(&body, NOW).try_into().unwrap();
        assert_eq!(
            (pair.class.as_deref(), pair.kind.as_deref()),
            (Some("crypto"), Some("crypto"))
        );
        holds(InstrumentClass::Crypto, DataProduct::Instrument, &[pair]);
        let details = details_rows(&body, NOW);
        holds(InstrumentClass::Crypto, DataProduct::Details, &details);
    }

    #[test]
    fn a_vendor_date_is_its_new_york_midnight() {
        assert_eq!(day_ny("2026-09-16"), Some(1_789_516_800 + 4 * 3600), "EDT");
        assert_eq!(day_ny("2026-12-16"), Some(1_797_379_200 + 5 * 3600), "EST");
        assert_eq!(day_ny("soon"), None);
    }

    /// A story (`News`' shape in `market-data-api.json`, asked with
    /// `include_content`) keeps its body as sent; updated after it was published
    /// it is knowable at its update; its HTML content is plain-text paragraphs.
    #[test]
    fn a_news_row_is_knowable_at_its_update() {
        let story = news_row(&json!({
            "id": 1001, "headline": "Example headline", "summary": "", "author": "Example Author",
            "content": "<p>AT&amp;T</p><p>b</p><script>x</script>", "source": "example", "url": null,
            "symbols": ["AAPL"], "created_at": "2026-01-02T00:00:00Z",
            "updated_at": "2026-01-02T01:00:00Z",
        }))
        .unwrap();
        assert_eq!(story["ts_utc"], 1_767_312_000, "{story}");
        assert_eq!(
            story["content"], "<p>AT&amp;T</p><p>b</p><script>x</script>",
            "{story}"
        );
        let [row] = news_rows(&json!({ "rows": [story] }), NOW)
            .try_into()
            .unwrap();
        assert_eq!(
            (
                row.id.as_str(),
                row.published_utc,
                row.updated_utc,
                row.knowable_utc
            ),
            ("1001", 1_767_312_000, Some(1_767_315_600), 1_767_315_600)
        );
        assert_eq!(row.symbols, ["AAPL"]);
        assert_eq!(row.body.as_deref(), Some("AT&T\n\nb"));
        assert_eq!(row.summary, None);
        reference::news::to_batch(std::slice::from_ref(&row)).unwrap();

        // Every `News` field the story schema names, stated.
        let full = news_row(&json!({
            "id": 1, "headline": "h", "summary": "s", "author": "a", "content": "<p>c</p>",
            "source": "example", "url": "https://u", "symbols": ["AAPL"],
            "created_at": "2026-01-02T00:00:00Z", "updated_at": "2026-01-02T00:00:01Z",
            "images": [{"size": "large", "url": "https://img/large.jpg"}],
        }))
        .unwrap();
        let rows = news_rows(&json!({ "rows": [full] }), NOW);
        holds(
            InstrumentClass::Equity,
            DataProduct::News,
            &[rows, vec![row]].concat(),
        );
    }

    #[test]
    fn a_news_row_takes_the_largest_image() {
        let image_of = |images: Value| {
            let story = news_row(&json!({
                "id": 1, "headline": "h", "symbols": ["AAPL"],
                "created_at": "2026-01-02T00:00:00Z", "images": images,
            }))
            .unwrap();
            news_rows(&json!({ "rows": [story] }), NOW)
                .remove(0)
                .image_url
        };
        let thumb = json!({"size": "thumb", "url": "https://img/thumb.jpg"});
        let large = json!({"size": "large", "url": "https://img/large.jpg"});
        let small = json!({"size": "small", "url": "https://img/small.jpg"});
        assert_eq!(
            image_of(json!([thumb, large, small])).as_deref(),
            Some("https://img/large.jpg")
        );
        assert_eq!(
            image_of(json!([thumb])).as_deref(),
            Some("https://img/thumb.jpg")
        );
        assert_eq!(image_of(json!([])), None);
        assert_eq!(image_of(Value::Null), None);
        assert_eq!(image_of(json!([{"size": "large", "url": ""}])), None);
        assert_eq!(
            image_of(json!([{"size": "huge", "url": "https://img/huge.jpg"}])),
            None
        );
        let story = news_row(&json!({
            "id": 1, "headline": "h", "symbols": ["AAPL"],
            "created_at": "2026-01-02T00:00:00Z", "images": [large],
        }))
        .unwrap();
        let rows = news_rows(&json!({ "rows": [story] }), NOW);
        reference::news::to_batch(&rows).unwrap();
    }

    /// A dividend, a split and a spin-off as CAEV rows, each knowable at the
    /// end of its ex date in New York, or when fetched if that is sooner.
    #[test]
    fn corporate_action_rows_are_caev_rows_known_by_their_ex_date() {
        use crate::corporate_actions::{
            CashDividend, CorporateActions, SpinOff, SplitKind, StockSplit,
        };
        let day = |d: &str| d.parse::<chrono::NaiveDate>().unwrap();
        let actions = CorporateActions {
            dividends: vec![CashDividend {
                symbol: "AAPL".into(),
                ex_date: day("2026-05-11"),
                record_date: Some(day("2026-05-11")),
                payable_date: Some(day("2026-05-14")),
                rate: 0.27,
                special: false,
                foreign: false,
                process_date: day("2026-05-14"),
                cusip: Some("000000011".into()),
            }],
            splits: vec![StockSplit {
                symbol: "AAPL".into(),
                ex_date: day("2026-03-02"),
                old_rate: 1.0,
                new_rate: 4.0,
                kind: SplitKind::Forward,
                record_date: None,
                payable_date: None,
                process_date: day("2026-03-02"),
                cusip: None,
            }],
            spinoffs: vec![SpinOff {
                source_symbol: "GE".into(),
                new_symbol: "GEHC".into(),
                ex_date: day("2026-02-03"),
                source_rate: 3.0,
                new_rate: 1.0,
                record_date: None,
                payable_date: None,
                process_date: day("2026-02-03"),
                source_cusip: None,
                new_cusip: None,
            }],
            ..CorporateActions::default()
        };
        let body = json!({ "rows": action_rows(&actions, "2020-01-01", "2026-12-31") });
        // 2026-05-11 13:00 UTC: the dividend's ex date has not ended.
        let seen = 1_778_504_400;
        let rows = corporate_actions_rows(&body, seen);
        let by = |caev| rows.iter().find(|r| r.caev == Some(caev)).unwrap();
        let dividend = by(reference::Caev::Dvca);
        assert_eq!(dividend.id, "alpaca:AAPL:DVCA:2026-05-11");
        assert_eq!(dividend.knowable_utc, seen);
        assert_eq!(dividend.amount, Some("0.27".parse().unwrap()));
        assert_eq!(dividend.pay_date, Some(day("2026-05-14")));
        assert_eq!((dividend.ratio_from, dividend.ratio_to), (None, None));
        let split = by(reference::Caev::Splf);
        // The end of 2026-03-02 in New York, EDT.
        assert_eq!(split.knowable_utc, 1_772_514_000);
        assert_eq!(
            (split.ratio_from, split.ratio_to, split.amount),
            (Some(1.into()), Some(4.into()), None)
        );
        let spin = by(reference::Caev::Soff);
        assert_eq!(
            (spin.symbol.as_str(), spin.new_symbol.as_deref()),
            ("GE", Some("GEHC"))
        );
        reference::corporate_actions::to_batch(&rows).unwrap();
    }

    /// A stock dividend, two mergers, a rename and a worthless removal as CAEV
    /// rows, each keyed by its ex, else effective, else process date.
    #[test]
    fn new_action_types_are_caev_rows() {
        use crate::corporate_actions::{
            CorporateActions, Merger, MergerKind, NameChange, StockDividend, WorthlessRemoval,
        };
        let day = |d: &str| d.parse::<chrono::NaiveDate>().unwrap();
        let actions = CorporateActions {
            stock_dividends: vec![StockDividend {
                symbol: "SD".into(),
                ex_date: day("2024-03-01"),
                record_date: Some(day("2024-03-02")),
                payable_date: Some(day("2024-03-05")),
                rate: 0.05,
                process_date: day("2024-03-05"),
                cusip: None,
            }],
            mergers: vec![
                Merger {
                    kind: MergerKind::Cash,
                    acquiree_symbol: "TWTR".into(),
                    acquirer_symbol: None,
                    acquiree_rate: None,
                    acquirer_rate: None,
                    cash_rate: Some(50.5),
                    effective_date: Some(day("2026-06-01")),
                    payable_date: None,
                    process_date: day("2026-06-01"),
                },
                Merger {
                    kind: MergerKind::Stock,
                    acquiree_symbol: "XLNX".into(),
                    acquirer_symbol: Some("AMD".into()),
                    acquiree_rate: Some(1.0),
                    acquirer_rate: Some(1.5),
                    cash_rate: None,
                    effective_date: Some(day("2026-07-01")),
                    payable_date: None,
                    process_date: day("2026-07-01"),
                },
            ],
            name_changes: vec![NameChange {
                old_symbol: "FB".into(),
                new_symbol: "META".into(),
                process_date: day("2026-08-03"),
            }],
            worthless_removals: vec![WorthlessRemoval {
                symbol: "WR".into(),
                process_date: day("2024-07-01"),
            }],
            ..CorporateActions::default()
        };
        let body = json!({ "rows": action_rows(&actions, "2020-01-01", "2026-12-31") });
        let rows = corporate_actions_rows(&body, NOW);
        assert_eq!(rows.len(), 5);
        let by = |id: &str| rows.iter().find(|r| r.id == id).unwrap();

        let sd = by("alpaca:SD:DVSE:2024-03-01");
        assert_eq!(sd.caev, Some(reference::Caev::Dvse));
        assert_eq!(
            (sd.ex_date, sd.record_date, sd.pay_date),
            (
                Some(day("2024-03-01")),
                Some(day("2024-03-02")),
                Some(day("2024-03-05"))
            )
        );
        assert_eq!((sd.amount, sd.ratio_from, sd.ratio_to), (None, None, None));

        let twtr = by("alpaca:TWTR:MRGR-cash:2026-06-01");
        assert_eq!(twtr.amount, Some("50.5".parse().unwrap()));
        assert_eq!(twtr.effective_date, Some(day("2026-06-01")));
        assert_eq!(
            (twtr.ratio_from, twtr.ratio_to, &twtr.new_symbol),
            (None, None, &None)
        );

        let xlnx = by("alpaca:XLNX:MRGR-stock:2026-07-01");
        assert_eq!(xlnx.new_symbol.as_deref(), Some("AMD"));
        assert_eq!(
            (xlnx.ratio_from, xlnx.ratio_to, xlnx.amount),
            (Some(1.into()), Some("1.5".parse().unwrap()), None)
        );

        let fb = by("alpaca:FB:CHAN:2026-08-03");
        assert_eq!(fb.new_symbol.as_deref(), Some("META"));
        assert_eq!((fb.effective_date, fb.ex_date), (None, None));
        // The end of 2026-08-03 in New York, EDT.
        assert_eq!(fb.knowable_utc, 1_785_816_000);

        let wr = by("alpaca:WR:WRTH:2024-07-01");
        assert_eq!(wr.caev, Some(reference::Caev::Wrth));

        reference::corporate_actions::to_batch(&rows).unwrap();
        holds(
            InstrumentClass::Equity,
            DataProduct::CorporateActions,
            &rows,
        );
    }

    /// The corporate-actions query never asks `data_quality` beyond
    /// `complete`, so no unprocessed row reaches a past read.
    #[test]
    fn the_corporate_actions_query_asks_complete_rows_only() {
        let url = crate::corporate_actions::query_url(
            "https://data.alpaca.markets",
            "AAPL",
            "2024-01-01",
            "2024-03-31",
        );
        let url = reqwest::Url::parse(&url).unwrap();
        assert!(
            url.query_pairs()
                .filter(|(key, _)| key == "data_quality")
                .all(|(_, value)| value == "complete"),
            "{url}"
        );
    }

    /// A client whose market-data host is a wiremock server, never the vendor.
    fn stubbed(server: &wiremock::MockServer) -> AlpacaClient {
        let pair = [("key", "k"), ("secret", "s")];
        let login =
            taji_plugin::vendor::brokerage::egress::harness::fixed("alpaca", &["key"], &pair).1;
        let limits = Arc::new(crate::ratelimit::RateLimits::new());
        AlpacaClient::new(login, crate::PAPER_TRADING_URL, limits).with_data_url(&server.uri())
    }

    fn scan_words(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
            .collect()
    }

    /// A scan asks its own screener and answers its list alone: `scan=most_actives` with
    /// `sort=TRADES` the most actives `by=trades`, `scan=gainers` the movers' gainers. What
    /// Alpaca has no word for (an unknown scan, a sort outside VOLUME/TRADES or beside another
    /// scan, either word on crypto) the vendor is never sent, and its 429 reaches the hub as a
    /// rate limit, not as the vendor's words.
    #[tokio::test]
    async fn a_scan_asks_its_screener_alone_or_is_refused_unsent() {
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let client = stubbed(&server);
        for (asked, screen, (key, value), answer, listed, left_out) in [
            (
                &[("scan", "most_actives"), ("sort", "trades")][..],
                "/v1beta1/screener/stocks/most-actives",
                ("by", "trades"),
                json!({
                    "most_actives": [{"symbol": "SPY", "volume": 10, "trade_count": 9}],
                    "last_updated": "2026-10-26T14:00:00Z"
                }),
                ("SPY", 1, Some("trade_count_leaders")),
                ["gainers", "losers"],
            ),
            (
                &[("scan", "gainers")][..],
                "/v1beta1/screener/stocks/movers",
                ("top", "5"),
                json!({
                    "gainers": [{"symbol": "UP", "price": 2, "change": 1, "percent_change": 100}],
                    "losers": [{"symbol": "DN", "price": 1, "change": -1, "percent_change": -50}],
                    "market_type": "stocks"
                }),
                ("UP", 1, Some("percent_change_gainers")),
                ["losers", "most_actives"],
            ),
        ] {
            Mock::given(method("GET"))
                .and(path(screen))
                .and(query_param(key, value))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .expect(1)
                .mount(&server)
                .await;
            let words = scan_words(asked);
            let raw = screener(&client, InstrumentClass::Equity, &words, 5)
                .await
                .unwrap();
            let body = screener_body(&words, &raw.pages).unwrap();
            assert!(
                left_out.iter().all(|list| body.get(list).is_none()),
                "{body}"
            );
            assert_eq!(
                (screener_rows(&body, NOW).iter())
                    .map(|r| (r.symbol.as_str(), r.rank, r.list.as_deref()))
                    .collect::<Vec<_>>(),
                [listed],
                "{asked:?}"
            );
        }

        for (class, pairs) in [
            (InstrumentClass::Equity, vec![("scan", "halts")]),
            (
                InstrumentClass::Equity,
                vec![("scan", "most_actives"), ("sort", "PRICE")],
            ),
            (
                InstrumentClass::Equity,
                vec![("scan", "gainers"), ("sort", "VOLUME")],
            ),
            (InstrumentClass::Equity, vec![("sort", "VOLUME")]),
            (InstrumentClass::Crypto, vec![("scan", "gainers")]),
        ] {
            let refused = screener(&client, class, &scan_words(&pairs), 5).await;
            assert!(matches!(refused, Err(VendorError::Ask(_))), "{pairs:?}");
        }
        let sent = server.received_requests().await.unwrap().len();
        assert_eq!(sent, 2, "the two scans alone were sent");
        server.verify().await;

        server.reset().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        let words = scan_words(&[("scan", "gainers")]);
        let err = screener(&client, InstrumentClass::Equity, &words, 5)
            .await
            .unwrap_err();
        assert!(matches!(err, VendorError::RateLimited { .. }), "{err:?}");
    }

    /// A quote tail of one is one newest-first request whose page token is not
    /// followed; a span's request is ascending and names no other row count.
    #[tokio::test]
    async fn a_quote_tail_of_one_is_one_newest_first_request() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let to = at("2026-12-04T21:00:00Z");
        let ask = |class: InstrumentClass, symbol: &str, from, limit| Unit {
            product: DataProduct::Quotes,
            class,
            asked: Some(symbol.parse().unwrap()),
            from,
            to: Some(to),
            limit,
            words: BTreeMap::new(),
            refresh: false,
        };
        for (class, item, symbol, path, feed) in [
            (
                InstrumentClass::Equity,
                "equity:SPY",
                "SPY",
                "/v2/stocks/quotes",
                "&feed=sip",
            ),
            (
                InstrumentClass::Crypto,
                "crypto:BTC/USD",
                "BTC/USD",
                "/v1beta3/crypto/us-1/quotes",
                "",
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "quotes": {symbol: [{"t": "2026-12-04T20:59:59Z", "bp": 1, "ap": 2}]},
                    "next_page_token": null
                })))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(wiremock::matchers::query_param("sort", "desc"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "quotes": {symbol: [{"t": "2026-12-04T20:59:59Z", "bp": 1, "ap": 2}]},
                    "next_page_token": "older"
                })))
                .with_priority(1)
                .mount(&server)
                .await;
            let client = stubbed(&server);
            for unit in [
                ask(class, item, None, Some(1)),
                ask(class, item, Some(to - 10), None),
            ] {
                let ((from, to), tail) = quote_span(&unit).unwrap();
                let (from, to) = (rfc3339(from).unwrap(), rfc3339(to).unwrap());
                let rows = client.quotes_of(class, symbol, &from, &to, tail).await;
                assert_eq!(rows.unwrap().len(), 1);
            }
            let asked: Vec<(String, String)> = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|r| {
                    let pairs: Vec<String> = r
                        .url
                        .query_pairs()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    (r.url.path().to_string(), pairs.join("&"))
                })
                .collect();
            let line = |start: &str, limit: &str, sort: &str| {
                let query = format!(
                    "symbols={symbol}&start={start}&end=2026-12-04T21:00:00Z&limit={limit}&sort={sort}{feed}"
                );
                (path.to_string(), query)
            };
            assert_eq!(
                asked,
                [
                    line("2016-01-01T00:00:00Z", "1", "desc"),
                    line("2026-12-04T20:59:50Z", "10000", "asc"),
                ]
            );
        }
    }

    /// The movers' two lists and the most actives, each ranked from 1 and
    /// named by its hotlist; a mover carries price and change, an active its
    /// volume and trade count.
    #[test]
    fn screener_rows_name_their_list() {
        let mut body = json!({
            "gainers": [{"symbol": "AAA", "price": 12.5, "change": 2.5, "percent_change": 25.0}],
            "losers": [{"symbol": "BBB", "price": 8.0, "change": -2.0, "percent_change": -20.0},
                       {"symbol": "CCC", "price": 9.0, "change": -1.0, "percent_change": -10.0}],
            "most_actives": [{"symbol": "AAA", "volume": 1000, "trade_count": 50}],
            "market_type": "stocks", "last_updated": "2026-10-21T15:00:00Z",
        });
        let rows = screener_rows(&body, NOW);
        let listed: Vec<(i64, &str, &str)> = rows
            .iter()
            .map(|r| (r.rank, r.symbol.as_str(), r.list.as_deref().unwrap()))
            .collect();
        assert_eq!(
            listed,
            [
                (1, "AAA", "percent_change_gainers"),
                (1, "BBB", "percent_change_losers"),
                (2, "CCC", "percent_change_losers"),
                (1, "AAA", "share_volume_leaders"),
            ]
        );
        assert_eq!(
            (rows[0].last, rows[0].change_pct, rows[0].volume),
            (
                Some("12.5".parse().unwrap()),
                Some("25.0".parse().unwrap()),
                None
            )
        );
        assert_eq!(
            (rows[3].last, rows[3].volume, rows[3].trade_count),
            (None, Some(1000.into()), Some(50.into()))
        );
        assert!(rows.iter().all(|r| r.knowable_utc == NOW));
        reference::screener::to_batch(&rows).unwrap();
        // A coin's movers and actives come back in the stocks' shape.
        holds(InstrumentClass::Equity, DataProduct::Screener, &rows);
        holds(InstrumentClass::Crypto, DataProduct::Screener, &rows);

        body["most_actives_by"] = "trades".into();
        assert_eq!(
            screener_rows(&body, NOW)[3].list.as_deref(),
            Some("trade_count_leaders")
        );
    }

    /// Tradable rows only, in listing order, narrowed by either word.
    #[test]
    fn a_listing_is_the_assets_tradable_rows_its_words_name() {
        let asset = |s: &str, x: &str, tradable: bool| json!({"symbol": s, "exchange": x, "name": s, "tradable": tradable, "shortable": true});
        let assets = [
            asset("KO", "NYSE", true),
            asset("ZZZ", "NYSE", false),
            asset("PFE", "NYSE", true),
            asset("INTC", "NASDAQ", true),
        ];
        let named = |rows: Vec<Value>| -> Vec<String> {
            rows.iter()
                .map(|r| r["symbol"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(
            named(listing_rows(
                &assets,
                &Unit {
                    words: [("symbols".into(), "equity:PFE,equity:ZZZ,equity:KO".into())].into(),
                    ..roster()
                }
            )),
            ["KO", "PFE"]
        );
        assert_eq!(
            named(listing_rows(
                &assets,
                &Unit {
                    limit: Some(1),
                    words: [("exchanges".into(), "NYSE".into())].into(),
                    ..roster()
                }
            )),
            ["KO"]
        );
        assert_eq!(
            listing_rows(
                &assets,
                &Unit {
                    words: [("symbols".into(), "equity:INTC".into())].into(),
                    ..roster()
                }
            )[0],
            json!({"symbol": "INTC", "exchange": "NASDAQ", "name": "INTC", "tradable": true,
                "expiry": null, "facts": {}})
        );
    }
}
