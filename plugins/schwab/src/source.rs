//! Schwab's reads on the user's own app (`taji_schwab`): equity, index, future
//! and option bars through the hub's cache-first history (`SchwabBars`,
//! `pricehistory`, measured 2026-11-02); point quotes,
//! the option chain, movers, instrument search, details and listing, and
//! the market hours off REST, in the keys `plugins/alpaca/src/source.rs` renders; live 1m bars
//! (`CHART_*`, one of the hub's stream clients), level-one quotes (an index's
//! `LEVELONE_EQUITIES`, which carries no book) and the books ([`open_ticks`])
//! off the process's one streamer. Only the lines
//! `plugins/schwab/README.md` marks M are measured with a key; an index quote
//! rides `/quotes` on `$SPX` as the OpenAPI's example does, measured
//! 2026-10-29.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::SchwabClient;
use crate::market::{self, Projection};
use crate::stream::{SchwabStream, Service};
use bytes::Bytes;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::chain::{ChainRow, Expiry};
use taji_plugin::vendor::brokerage::data_request::{
    Access, CostClass, Depth, Interval, ProviderCap,
};
use taji_plugin::vendor::brokerage::facts::{self, ExpiryType, Settlement};
use taji_plugin::vendor::brokerage::intent::Instrument;
use taji_plugin::vendor::brokerage::reference::details;
use taji_plugin::vendor::brokerage::traits::{HistoricalData, LiveStream, Raw};
use taji_plugin::vendor::brokerage::{
    DataProduct, InstrumentClass, OptionRight, QuoteTick, Subject,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start, px};
use taji_plugin::vendor::{
    ClassGrant, Day, Env, Facts, Hotlist, Pair, Plan, Pulled, Rows, SOCKETS, Seat, Seated, Source,
    Span, TickAsk, TickEvent, TickTx, Unit, VendorError, Words, chain, read, ticks,
};
use tokio::sync::broadcast;

pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Now),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::Now,
    ),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::Live,
    ),
    (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
    (InstrumentClass::Option, DataProduct::Depth, Span::Live),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
];

/// A quote's optional columns: the book, the halt, the last print and the day.
const QUOTE: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "delayed",
    "halted",
    "last",
    "prev_close",
    "change",
    "change_pct",
];

/// [`QUOTE`] less the percent ([`quotes_row`]).
const FUTURE_QUOTE: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "delayed",
    "halted",
    "last",
    "prev_close",
    "change",
];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]). Bars fill
/// none: a candle states no vwap or count.
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (InstrumentClass::Equity, DataProduct::Quotes, QUOTE),
    (InstrumentClass::Option, DataProduct::Quotes, QUOTE),
    (InstrumentClass::Future, DataProduct::Quotes, FUTURE_QUOTE),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        FUTURE_QUOTE,
    ),
    // An index has no book, so no halt either: its status rides the book.
    (
        InstrumentClass::Index,
        DataProduct::Quotes,
        &["delayed", "last", "prev_close", "change", "change_pct"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Depth,
        &["side", "price", "size"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Depth,
        &["side", "price", "size"],
    ),
    // `/chains` states greeks, volatility and open interest; `volatility` is in percent.
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "multiplier",
            "settlement",
            "expiry_type",
            "bid",
            "ask",
            "last",
            "volume",
            "open_interest",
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
        DataProduct::Screener,
        &["name", "last", "change_pct", "volume", "list"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "exchange"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &["class", "kind", "exchange", "shortable", "easy_to_borrow"],
    ),
    // A quote entry's `reference` states the exchange and the expiry, but not at the top
    // level the listing is read at.
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &["class", "kind"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "cusip",
            "pe",
            "pb",
            "eps_ttm",
            "beta",
            "high_52w",
            "low_52w",
            "avg_volume_10d",
            "avg_volume_3m",
            "dividend_yield",
            "dividend_per_share",
            "ex_dividend_date",
        ],
    ),
];

/// Its details are its own call ([`details`]): the `fundamental` projection's
/// listing states the identity and the figures alike, and fits no
/// `fundamentals` kind.
pub(crate) const DETAILS_FROM: &[DataProduct] = &[DataProduct::Details];

/// The words this source honours that not every provider does.
pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "sort"),
    (DataProduct::Screener, Span::History, "frequency"),
    (DataProduct::Search, Span::History, "projection"),
    (DataProduct::Instrument, Span::History, "cusip"),
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Screener, Span::History, "market"),
];

/// Where Schwab is asked a hotlist it ranks: after Massive, its movers carry
/// last and change.
const HOTLIST_RANK: u8 = 2;

/// The hotlists Schwab ranks: `/movers/{index}`, the index EQUITY_ALL, NASDAQ
/// or NYSE (plugins/schwab/README.md), `sort` PERCENT_CHANGE_UP or _DOWN for the
/// percent-change lists and VOLUME or TRADES for the share-volume and
/// trade-count leaders, off schwab-py's `Movers.SortOrder`
/// (schwab/client/base.py). Schwab's own Trader
/// API reference is behind its sign-in (403 on 2026-10-15), so the sort values
/// are unmeasured against it. Its OTCBB index is left out until a walk shows
/// it holds OTC Markets' listings.
pub(crate) const HOTLISTS: &[Hotlist] = &[
    Hotlist {
        list: "percent_change_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "EQUITY_ALL"), ("sort", "PERCENT_CHANGE_UP")],
    },
    Hotlist {
        list: "percent_change_gainers",
        market: "NASDAQ",
        rank: HOTLIST_RANK,
        words: &[("scan", "NASDAQ"), ("sort", "PERCENT_CHANGE_UP")],
    },
    Hotlist {
        list: "percent_change_gainers",
        market: "NYSE",
        rank: HOTLIST_RANK,
        words: &[("scan", "NYSE"), ("sort", "PERCENT_CHANGE_UP")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "EQUITY_ALL"), ("sort", "PERCENT_CHANGE_DOWN")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: "NASDAQ",
        rank: HOTLIST_RANK,
        words: &[("scan", "NASDAQ"), ("sort", "PERCENT_CHANGE_DOWN")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: "NYSE",
        rank: HOTLIST_RANK,
        words: &[("scan", "NYSE"), ("sort", "PERCENT_CHANGE_DOWN")],
    },
    Hotlist {
        list: "share_volume_leaders",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "EQUITY_ALL"), ("sort", "VOLUME")],
    },
    Hotlist {
        list: "share_volume_leaders",
        market: "NASDAQ",
        rank: HOTLIST_RANK,
        words: &[("scan", "NASDAQ"), ("sort", "VOLUME")],
    },
    Hotlist {
        list: "share_volume_leaders",
        market: "NYSE",
        rank: HOTLIST_RANK,
        words: &[("scan", "NYSE"), ("sort", "VOLUME")],
    },
    Hotlist {
        list: "trade_count_leaders",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "EQUITY_ALL"), ("sort", "TRADES")],
    },
    Hotlist {
        list: "trade_count_leaders",
        market: "NASDAQ",
        rank: HOTLIST_RANK,
        words: &[("scan", "NASDAQ"), ("sort", "TRADES")],
    },
    Hotlist {
        list: "trade_count_leaders",
        market: "NYSE",
        rank: HOTLIST_RANK,
        words: &[("scan", "NYSE"), ("sort", "TRADES")],
    },
];

/// The raw formats [`parse`] reads.
const FORMATS: [&str; 5] = [
    market::SCREENER_FORMAT,
    market::SEARCH_FORMAT,
    market::CONTRACTS_FORMAT,
    market::INSTRUMENT_FORMAT,
    market::CHAINS_FORMAT,
];

/// Schwab's bars row.
static CAP: ProviderCap = ProviderCap {
    // `pricehistory` on the user's own app (`plugins/schwab/README.md`):
    // equity, index (`$SPX`), future (`/ESZ26`, `/ES`) and option (padded
    // OCC) candles, every interval, measured 2026-11-02.
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Index,
        InstrumentClass::Future,
        InstrumentClass::Option,
    ],
    intervals: &Interval::FROM_MINUTE,
    first: &[],
    narrowed: &[],
    // Measured 2026-11-02. 1m: equity, index and option reach 48 days; a
    // future keeps its last 40,000 candles, 41 days on `/ES` (a thinner
    // contract reaches further). Daily: an equity from 1984-11-01 (BA, C,
    // F, MMM); an index and a future from their first day, which the epoch
    // bounds, since a `startDate` before 1970 is a 400 (`$SPX` 1950, `/SI`
    // 1970-02-25), so 1970-01-02, 01-01 being a holiday; an option from
    // its listing, SPX Dec 2026's 2021-11-08 the earliest (an expired
    // contract answers empty).
    depth: &[
        (
            InstrumentClass::Equity,
            Interval::OneMinute,
            Depth::Rolling(48),
        ),
        (
            InstrumentClass::Equity,
            Interval::Daily,
            Depth::Since(468_115_200),
        ),
        (
            InstrumentClass::Index,
            Interval::OneMinute,
            Depth::Rolling(48),
        ),
        (
            InstrumentClass::Index,
            Interval::Daily,
            Depth::Since(86_400),
        ),
        (
            InstrumentClass::Future,
            Interval::OneMinute,
            Depth::Rolling(40),
        ),
        (
            InstrumentClass::Future,
            Interval::Daily,
            Depth::Since(86_400),
        ),
        (
            InstrumentClass::Option,
            Interval::OneMinute,
            Depth::Rolling(48),
        ),
        (
            InstrumentClass::Option,
            Interval::Daily,
            Depth::Since(1_636_329_600),
        ),
    ],
    // Schwab states no basis; the table assumes split-spinoff, as
    // TradeStation's row does.
    adjustments: &[Adjustment::SplitSpinoff],
    volumeless: &[],
    cost: CostClass::Free,
    // Unstated beside the orders' 120 a minute; GETs back off on 429.
    rate_per_min: 120,
    // 5m and 30m for the classes its adapter serves at 1m, its bars taken as
    // given where a probe disagreed with the 1m fold; no hour tier native.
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
    ],
    clip_s: &[],
    basisless: false,
    forms_day: true,
};

/// What Schwab declares.
pub static FACTS: Facts = Facts {
    id: "schwab",
    seat: Seat::Venue,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    hotlists: HOTLISTS,
    details_from: DETAILS_FROM,
    own_details: &[InstrumentClass::Equity],
    sessions: &[(
        InstrumentClass::Equity,
        taji_plugin::vendor::brokerage::EquitySession::Extended,
        &[DataProduct::Bars],
    )],
    lists: &[InstrumentClass::Future],
    finds_none: &[InstrumentClass::Future],
    inputs,
    formats: &FORMATS,
    permits: 2 * SOCKETS,
    // Each quote entry carries its own real-time flag.
    gated: &InstrumentClass::ALL,
    now_only: &[
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Equity, DataProduct::CorporateActions),
        (InstrumentClass::Index, DataProduct::CorporateActions),
        (InstrumentClass::Future, DataProduct::CorporateActions),
        (InstrumentClass::Option, DataProduct::CorporateActions),
        (InstrumentClass::Crypto, DataProduct::CorporateActions),
        (InstrumentClass::FutureOption, DataProduct::CorporateActions),
        (InstrumentClass::Forex, DataProduct::CorporateActions),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    // Its ticks, not its bars: each row carries its own `delayed`
    // ([`open_ticks`]).
    unknown_streams: &[
        DataProduct::Trades,
        DataProduct::Quotes,
        DataProduct::Depth,
        DataProduct::Chains,
        DataProduct::CorporateActions,
        DataProduct::News,
        DataProduct::Screener,
        DataProduct::Fundamentals,
        DataProduct::Earnings,
        DataProduct::Filings,
        DataProduct::FilingSections,
        DataProduct::InsiderTrades,
        DataProduct::Holdings,
        DataProduct::OwnershipStakes,
        DataProduct::ExecutiveComp,
        DataProduct::Search,
        DataProduct::Statistics,
        DataProduct::Imbalance,
        DataProduct::Status,
        DataProduct::Instrument,
        DataProduct::Details,
        DataProduct::Series,
        DataProduct::Economic,
        DataProduct::Ipos,
    ],
    parse,
    rows: typed_rows,
    bars: Some((crate::BARS_FORMAT, bars)),
    bars_cap: Some(&CAP),
    stamps_book: true,
    offer: Some(&crate::offer::OFFER),
    // The streamer's `NYSE_BOOK` and `NASDAQ_BOOK` (an equity) and `OPTIONS_BOOK` state no level
    // count. developer.schwab.com answers a fetch 403, so the venues are the services' own names as
    // schwab-py's docs read them (schwab-py.readthedocs.io/en/latest/streaming.html, fetched
    // 2026-12-01), which say of the options book it is "not entirely clear what exchange it aggregates".
    book: &[
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::BookScope {
                levels: None,
                venues: Some(&["XNYS", "XNAS"]),
            },
        ),
        (
            InstrumentClass::Option,
            taji_plugin::vendor::BookScope {
                levels: None,
                venues: None,
            },
        ),
    ],
    ..Facts::NONE
};

/// What its mapper reads of a `product` body: a screener's rows as one
/// `screeners` frame, else every row's `raw` as one `instruments` frame.
fn inputs(product: DataProduct, body: &Value) -> Vec<Value> {
    if product == DataProduct::Screener {
        return vec![json!({ "screeners": body["rows"], "list": body["list"] })];
    }
    let raws: Vec<Value> = (body["rows"].as_array().into_iter().flatten())
        .map(|row| row["raw"].clone())
        .collect();
    vec![json!({ "instruments": raws })]
}

/// `raw`'s typed rows of `product`.
fn typed_rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Instrument => Rows::Instrument(rows::instrument_rows(raw, seen)),
        DataProduct::Search => Rows::Search(rows::search_rows(raw, seen)),
        DataProduct::Details => Rows::Details(rows::details_rows(raw, seen)),
        DataProduct::Screener => Rows::Screener(rows::screener_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// `pages`' candles at the timeframe `pulled` asked.
fn bars(
    format: &str,
    pages: &[Bytes],
    _item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::parse_bars(format, pages, pulled.timeframe).map_err(|e| e.to_string())
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The stream the hub holds as the seat, and the client and streamer taken
/// with it.
type Held = (Weak<dyn LiveStream>, SchwabClient, SchwabStream);

/// Schwab as a [`Source`]: a client and the streamer on the hub's login of
/// the stored sign-in, which the arm's rows share, so the source and the arm
/// share one token state, budget set and streamer (`crate::auth`).
pub struct Schwab {
    /// The host its client and streamer are taken at.
    base: String,
    /// The stream the hub holds as the seat, and the client and streamer
    /// taken with it: a relink or an unlink that drops the seat ends reads.
    seated: Mutex<Option<Held>>,
    /// The client and streamer a test seats, which every read goes through.
    #[cfg(any(test, feature = "test-support"))]
    held: Option<(SchwabClient, SchwabStream)>,
}

impl Default for Schwab {
    fn default() -> Self {
        Self {
            base: crate::API_BASE.to_string(),
            seated: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            held: None,
        }
    }
}

impl Schwab {
    /// A Schwab seated off the vault's sign-in as any is, at the fake vendor
    /// on `base`. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn at(base: &str) -> Self {
        Self {
            base: base.to_string(),
            ..Self::default()
        }
    }

    /// A Schwab whose every read goes through `client` and `stream`. Tests
    /// only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn over(client: SchwabClient, stream: SchwabStream) -> Self {
        Self {
            held: Some((client, stream)),
            ..Self::default()
        }
    }

    /// The sign-in's client and its login's one streamer, at `base`.
    fn build(&self, cx: &Cx) -> Result<(SchwabClient, SchwabStream), VendorError> {
        let client = self.client(cx)?;
        Ok((client.clone(), SchwabStream::of(client)))
    }

    /// A client on the hub's login while the vault reads the stored sign-in:
    /// a vault locked in place refuses here though the table still holds the
    /// login its seat holds. `stored` reads Schwab's vault record, which is
    /// its sign-in.
    fn client(&self, cx: &Cx) -> Result<SchwabClient, VendorError> {
        cx.stored()?;
        let login = cx
            .login(Some(Env::Live))
            .ok_or(VendorError::NoStoredCredentials)?;
        let tokens = crate::TokenStore::new(login, &self.base);
        Ok(SchwabClient::new(&self.base, tokens))
    }

    /// The client and streamer the seat took while the vault reads the
    /// sign-in, asked anew at each read, so a vault locked in place refuses
    /// them as it does not the bars read through the seat. A read builds
    /// none: only [`Source::seat`] and [`Source::history`] take one.
    pub fn seated(&self, cx: &Cx) -> Result<(SchwabClient, SchwabStream), VendorError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(held) = &self.held {
            return Ok(held.clone());
        }
        cx.stored()?;
        (lock(&self.seated).as_ref())
            .filter(|(live, _, _)| live.strong_count() > 0)
            .map(|(_, client, stream)| (client.clone(), stream.clone()))
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for Schwab {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// The API host and the streamer's, and a test's fake vendor beside them.
    fn hosts(&self) -> Vec<String> {
        let at = reqwest::Url::parse(&self.base)
            .ok()
            .and_then(|base| Some(base.host_str()?.to_owned()));
        let mut hosts: Vec<String> = crate::HOSTS.iter().map(|&h| h.to_owned()).collect();
        hosts.extend(at.filter(|host| !hosts.contains(host)));
        hosts
    }

    fn expired(&self) -> bool {
        crate::auth::relink()
    }

    fn rotated(&self) -> bool {
        crate::auth::rotated()
    }

    /// Every sign-in's budgets and its streamer's `stream` row this process
    /// drew on: the arm's and the hub's clients share each.
    fn rate_limits(&self) -> Vec<(String, Vec<taji_plugin::vendor::brokerage::queue::Spend>)> {
        crate::auth::rate_limits()
    }

    /// The sign-in's streamer, the hub's live client, and the client beside
    /// it, its host kept warm while the stream lives; taken anew at each seat
    /// so a relink's sign-in is the one read. No sign-in, nothing.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let mut seated = lock(&self.seated);
        match self.build(cx) {
            Ok((client, stream)) => {
                let live: Arc<dyn LiveStream> = Arc::new(stream.clone());
                let warm = client.clone();
                cx.keep_warm(&live, crate::http::WARM_EVERY, move |_| {
                    let warm = warm.clone();
                    async move { warm.warm().await }
                });
                *seated = Some((Arc::downgrade(&live), client, stream));
                Some(Seated {
                    history: None,
                    live: Some(live),
                    kept: false,
                })
            }
            Err(why) => {
                log::warn!("hub: schwab streams nothing ({why})");
                *seated = None;
                None
            }
        }
    }

    /// No plan: the arm's bind probes the tier ([`probe_tier`]).
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    /// The bars client on the hub's login.
    fn history(&self, cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Ok(Arc::new(crate::SchwabBars::new(self.client(cx)?)))
    }

    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        quote(self, cx, item, now).await
    }

    async fn quote_legs(
        &self,
        cx: &Cx,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        quote_legs(self, cx, rows).await.map(|()| None)
    }

    async fn forming_day(
        &self,
        cx: &Cx,
        item: &Subject,
        open: i64,
    ) -> Result<Option<Day>, VendorError> {
        forming_day(self, cx, item, open).await
    }

    /// What [`raw_read`] keeps no answer of: none.
    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "schwab reads no {} {}",
            ask.class.wire(),
            ask.product.wire()
        )))
    }

    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        raw_read(self, cx, ask).await
    }

    async fn details(
        &self,
        cx: &Cx,
        item: &Subject,
        now: i64,
    ) -> Result<Vec<details::Row>, String> {
        details(self, cx, item, now).await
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

/// The probe's symbols, one per class Schwab quotes without a contract to
/// pick: an equity, an index, the front future.
const PROBED: [&str; 3] = ["AAPL", "$SPX", "/ES"];

/// Ask `/quotes` for [`PROBED`] and seat each class's `realtime` flag as its
/// grant: Schwab marks every entry real-time or delayed by the login's
/// entitlement (`mktDataPermission` names the subscriber, `NP`, not this). A
/// failed probe seats nothing.
///
/// # Errors
/// The quote's.
pub async fn probe_tier(cx: &Cx, client: &SchwabClient) -> Result<(), crate::SchwabError> {
    let symbols = PROBED.map(String::from);
    let body = market::quotes_with(client, &symbols, &["quote"]).await?;
    cx.seat_grants(grants_of(&body));
    Ok(())
}

/// Seconds behind the market a delayed `class` streams: the exchanges'
/// delayed-feed rule, 10 minutes for CME and 15 for the rest.
const fn late_s(class: InstrumentClass) -> i64 {
    match class {
        InstrumentClass::Future => 600,
        _ => 900,
    }
}

fn grants_of(body: &Value) -> BTreeMap<InstrumentClass, Option<ClassGrant>> {
    body.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, entry)| {
            let class = match entry["assetMainType"].as_str()? {
                "EQUITY" => InstrumentClass::Equity,
                "INDEX" => InstrumentClass::Index,
                "FUTURE" => InstrumentClass::Future,
                "OPTION" => InstrumentClass::Option,
                _ => return None,
            };
            let access = if entry["realtime"].as_bool()? {
                Access::Realtime
            } else {
                Access::Delayed {
                    late_s: late_s(class),
                }
            };
            let grant = ClassGrant {
                access: Some(access),
                ..ClassGrant::default()
            };
            Some((class, Some(grant)))
        })
        .collect()
}

fn vendor(e: crate::SchwabError) -> VendorError {
    match e {
        crate::SchwabError::Unsupported(why) => VendorError::NoSource(why),
        crate::SchwabError::RateLimited(held) => VendorError::RateLimited {
            retry_after_ms: held.retry_after_ms(),
        },
        e => VendorError::Vendor(format!("schwab: {e}")),
    }
}

async fn get<T>(
    schwab: &Schwab,
    cx: &Cx,
    call: impl AsyncFnOnce(&SchwabClient) -> Result<T, crate::SchwabError>,
) -> Result<T, VendorError> {
    let (client, _) = schwab.seated(cx)?;
    cx.call(async { call(&client).await.map_err(vendor) }).await
}

/// `item` as Schwab's market data names it; `None` for an item Schwab names
/// no way.
fn spell(item: &Subject) -> Option<String> {
    crate::symbol::spell(item)
}

/// The point quote for `item` as its pair: its `/quotes` entry, every field.
async fn quote(schwab: &Schwab, cx: &Cx, item: &Subject, now: i64) -> Result<Pair, VendorError> {
    let (Some(spelled), Some(class)) = (spell(item), item.class()) else {
        return Err(VendorError::NoSource(format!("schwab has no {item}")));
    };
    let symbol = &item.key();
    let body = get(schwab, cx, async |client| {
        market::quotes(client, std::slice::from_ref(&spelled)).await
    })
    .await?;
    let Some(one) = entry_of(&body, &spelled) else {
        return Err(VendorError::NoSource(format!("schwab lists no {symbol}")));
    };
    Ok(quotes_row(symbol, class, one, now))
}

/// The equity `item`'s forming day off one `/quotes` read (`fields=quote`),
/// for the session opening at `open`.
async fn forming_day(
    schwab: &Schwab,
    cx: &Cx,
    item: &Subject,
    open: i64,
) -> Result<Option<Day>, VendorError> {
    let Some(spelled) = spell(item) else {
        return Err(VendorError::NoSource(format!("schwab has no {item}")));
    };
    let body = get(schwab, cx, async |client| {
        market::quotes_with(client, std::slice::from_ref(&spelled), &["quote"]).await
    })
    .await?;
    Ok(day_of(&body[spelled.as_str()], open))
}

/// `spelled`'s `/quotes` entry; a future's root (`/NQ`) is answered under its
/// front's name (`/NQZ26`), as the stream's is ([`crate::symbol::front`]).
fn entry_of<'a>(body: &'a Value, spelled: &str) -> Option<&'a Value> {
    keyed(body, spelled).map(|(_, one)| one)
}

/// [`entry_of`] with the key it answered under: a root's, the contract it
/// trades as.
fn keyed<'a>(body: &'a Value, spelled: &str) -> Option<(&'a str, &'a Value)> {
    let quotes = body.as_object()?;
    quotes
        .get_key_value(spelled)
        .filter(|(_, one)| !one.is_null())
        .or_else(|| {
            quotes
                .iter()
                .find(|(key, _)| crate::symbol::front(key).as_deref() == Some(spelled))
        })
        .map(|(key, one)| (key.as_str(), one))
}

/// A `/quotes` entry's day figures (`openPrice`, `highPrice`, `lowPrice`,
/// `lastPrice`, `totalVolume`, as sent) where its last trade is on the ET date
/// of `open` and not before it (pre-market the figures may still be
/// yesterday's); `as_of` the trade's second.
fn day_of(entry: &Value, open: i64) -> Option<Day> {
    let q = &entry["quote"];
    let traded = q["tradeTime"].as_i64()?.div_euclid(1000);
    let date = |second| {
        jiff::Timestamp::from_second(second)
            .ok()?
            .in_tz("America/New_York")
            .ok()
            .map(|zoned| zoned.date())
    };
    if traded < open || date(traded)? != date(open)? {
        return None;
    }
    let figure = |key| px::from_json(&q[key]);
    Some(Day {
        bar: OHLCV {
            time: bar_start(open, Timeframe::Daily),
            open: figure("openPrice")?,
            high: figure("highPrice")?,
            low: figure("lowPrice")?,
            close: figure("lastPrice")?,
            volume: figure("totalVolume")?,
            ..OHLCV::default()
        },
        provider: crate::provider(),
        as_of: traded,
    })
}

/// The legs off one `GET /marketdata/v1/quotes?symbols=` (OCC-padded): each
/// entry's `quote` book stamped `quoteTime`, its `reference.multiplier`; a
/// side of `0` or Schwab's `-999` is no side. A contract Schwab answers no
/// entry for stays a listing.
async fn quote_legs(schwab: &Schwab, cx: &Cx, rows: &mut [ChainRow]) -> Result<(), VendorError> {
    let spelled: Vec<String> = rows
        .iter()
        .map(|row| {
            Subject::of_row(InstrumentClass::Option, &row.contract)
                .ok()
                .as_ref()
                .and_then(crate::symbol::spell)
                .ok_or_else(|| VendorError::NoSource(format!("schwab has no {}", row.contract)))
        })
        .collect::<Result<_, _>>()?;
    let body = get(schwab, cx, async |client| {
        market::quotes(client, &spelled).await
    })
    .await?;
    let figure = |v: &Value| px::from_json(v).filter(|d| *d != Decimal::from(-999));
    for (row, symbol) in rows.iter_mut().zip(&spelled) {
        let entry = &body[symbol.as_str()];
        let q = &entry["quote"];
        row.ts = q["quoteTime"]
            .as_i64()
            .filter(|ms| *ms > 0)
            .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok());
        row.bid = figure(&q["bidPrice"]).filter(|p| *p > Decimal::ZERO);
        row.ask = figure(&q["askPrice"]).filter(|p| *p > Decimal::ZERO);
        row.last = figure(&q["lastPrice"]);
        row.facts.multiplier = figure(&entry["reference"]["multiplier"]);
    }
    Ok(())
}

/// One `/quotes` entry as `symbol`'s pair taken at `now`: the last trade at
/// `tradeTime`, the book at `quoteTime` (each ms) when it has a bid or an ask,
/// a price of `0` or Schwab's `-999` none, `delayed` off `realtime`, `halted`
/// off `securityStatus` ([`halted`]), its day [`day_stated`]'s.
fn quotes_row(symbol: &str, class: InstrumentClass, entry: &Value, now: i64) -> Pair {
    let q = &entry["quote"];
    let num = |key: &str| px::from_json(&q[key]);
    let side = |key: &str| num(key).filter(|p| *p != Decimal::ZERO && *p != Decimal::from(-999));
    let ns = |key: &str| {
        q[key]
            .as_i64()
            .filter(|ms| *ms > 0)
            .map(|ms| ms * 1_000_000)
    };
    let (of, delayed) = (
        (symbol, class, crate::provider()),
        entry["realtime"] == false,
    );
    let book = [
        side("bidPrice"),
        side("askPrice"),
        num("bidSize"),
        num("askSize"),
    ];
    let quote = ticks::quote_tick(of, book, (ns("quoteTime"), now), Some(delayed))
        .filter(|q| q.bid_price.is_some() || q.ask_price.is_some())
        .map(|quote| QuoteTick {
            halted: halted(&q["securityStatus"]),
            ..quote
        });
    let trade = side("lastPrice").and_then(|price| {
        let times = (ns("tradeTime"), now);
        ticks::trade_tick(of, (price, num("lastSize")), times, Some(delayed))
    });
    let regular = &entry["regular"];
    // A future's percent is a fraction (`futurePercentChange`), and the
    // specification leaves a future option's unit unsaid.
    let net_pct = match class {
        InstrumentClass::Future | InstrumentClass::FutureOption => &Value::Null,
        _ => &q["netPercentChange"],
    };
    let day = day_stated(
        class,
        &q["closePrice"],
        [
            &regular["regularMarketNetChange"],
            &regular["regularMarketPercentChange"],
        ],
        [&q["netChange"], net_pct],
        trade.is_some(),
    );
    (
        QuoteTick::with_day(quote, of, day, now, Some(delayed)),
        trade,
    )
}

/// The `[prev_close, change, change_pct]` Schwab states of the regular session
/// ([`QuoteTick::with_day`]): `close` the previous day's; an equity's change
/// `regular`'s, `net` following its extended-hours last; every other class's
/// `net`, a `0` that states nothing where it has not `traded`.
fn day_stated(
    class: InstrumentClass,
    close: &Value,
    regular: [&Value; 2],
    net: [&Value; 2],
    traded: bool,
) -> [Option<Decimal>; 3] {
    let stated = |v: &Value| px::from_json(v).filter(|d| *d != Decimal::from(-999));
    let [change, change_pct] = match class {
        InstrumentClass::Equity => regular.map(stated),
        _ => net.map(|v| stated(v).filter(|_| traded)),
    };
    [
        stated(close).filter(|p| *p != Decimal::ZERO),
        change,
        change_pct,
    ]
}

/// `ask`'s item as Schwab spells it.
fn asked_symbol(ask: &Unit) -> Result<String, VendorError> {
    (ask.asked.as_ref())
        .and_then(spell)
        .ok_or_else(|| VendorError::Vendor("a symbol is required".into()))
}

/// [`Source::read`]'s products answered raw where the store keeps them
/// (`products::kept`): one arm per product, [`parse`] its other half.
async fn raw_read(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    if (ask.product, ask.class) == (DataProduct::Chains, InstrumentClass::Option) {
        return Some(chains_raw(schwab, cx, ask).await);
    }
    if (ask.product, ask.class) == (DataProduct::Search, InstrumentClass::Future) {
        return Some(contracts_raw(schwab, cx, ask).await);
    }
    if (ask.product, ask.class) == (DataProduct::Instrument, InstrumentClass::Future) {
        return Some(future_raw(schwab, cx, ask).await);
    }
    if ask.class != InstrumentClass::Equity {
        return None;
    }
    Some(match ask.product {
        DataProduct::Screener => screener_raw(schwab, cx, ask).await,
        DataProduct::Search => search_raw(schwab, cx, ask).await,
        DataProduct::Instrument => instrument_raw(schwab, cx, ask).await,
        _ => return None,
    })
}

/// How far ahead a root's months are tried: `/NQZ30` answers no quote, `/NQZ27`
/// does (M, 2026-11-04).
const CONTRACT_MONTHS_AHEAD: u32 = 24;

/// A root's listing, which Schwab has no read of: `/quotes` of each month the
/// exchange lists it in (`listings`' `months`), over the next two years, those
/// answering being its contracts.
async fn contracts_raw(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let root = ask.words.get("contracts").map_or("", |r| r.trim());
    let root = root.to_uppercase();
    let row = (cx.listed(InstrumentClass::Future, &root, 5).into_iter())
        .find(|row| row["symbol"] == root.as_str());
    let months = row
        .as_ref()
        .and_then(|row| row["months"].as_str().map(str::to_string))
        .ok_or_else(|| VendorError::NoSource(format!("schwab: no months listed of {root}")))?;
    let today = taji_plugin::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    let symbols = contract_symbols(&root, &months, today);
    get(schwab, cx, async |client| {
        market::contracts_raw(client, &symbols).await
    })
    .await
}

/// A future's `instrument`: its `/quotes` `reference` read (a root's answered
/// under the contract it trades as, measured 2026-10-29); one Schwab quotes
/// no entry for is another provider's.
async fn future_raw(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let spelled = asked_symbol(ask)?;
    let raw = get(schwab, cx, async |client| {
        market::contracts_raw(client, std::slice::from_ref(&spelled)).await
    })
    .await?;
    let quoted = market::documents(&raw.pages)
        .ok()
        .and_then(|bodies| bodies.first().map(|body| keyed(body, &spelled).is_some()));
    if quoted != Some(true) {
        return Err(VendorError::NoSource(format!("schwab quotes no {spelled}")));
    }
    Ok(raw)
}

/// A future's `instrument` row off its `/quotes` `reference` entry: the item
/// asked, trading as the contract the entry is keyed by through its
/// `futureExpirationDate`. Schwab takes no futures orders: an order on that
/// contract routes to another venue.
fn future_rows(ask: &Unit, body: &Value, now: i64) -> Vec<Value> {
    let Some(item) = ask.asked.as_ref() else {
        return Vec::new();
    };
    let Some((key, entry)) = spell(item).and_then(|spelled| keyed(body, &spelled)) else {
        return Vec::new();
    };
    let until = expiry_day(&entry["reference"]["futureExpirationDate"]);
    let trades_as = Subject::of_row(InstrumentClass::Future, &crate::symbol::from_schwab(key))
        .ok()
        .map(|contract| contract.to_string());
    let dated = matches!(item, Subject::Instrument(_));
    vec![json!({
        "ts_utc": now,
        "symbol": item.key(),
        "exchange": entry["reference"]["exchange"],
        "name": entry["reference"]["description"],
        "expiry": if dated { until.clone() } else { None },
        "facts": {},
        "tradable": null,
        "halted": null,
        "trades_as": trades_as,
        "until": until,
        "raw": entry,
    })]
}

/// A `futureExpirationDate` (epoch ms) as its New York date.
fn expiry_day(ms: &Value) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(ms.as_i64()?).ok()?;
    let zone = jiff::tz::TimeZone::get("America/New_York").ok()?;
    Some(at.to_zoned_datetime(zone).date().to_string())
}

/// `root`'s Schwab spelling in each of `months` (`HMUZ`) from `today`'s month on.
fn contract_symbols(root: &str, months: &str, today: jiff::civil::Date) -> Vec<String> {
    const CODES: &[u8; 12] = b"FGHJKMNQUVXZ";
    let start = i32::from(today.year()) * 12 + i32::from(today.month()) - 1;
    (0..=i32::try_from(CONTRACT_MONTHS_AHEAD).unwrap_or(24))
        .map(|ahead| start + ahead)
        .filter_map(|at| {
            let code = CODES[usize::try_from(at % 12).ok()?] as char;
            months
                .contains(code)
                .then(|| format!("/{root}{code}{:02}", (at / 12) % 100))
        })
        .collect()
}

/// A root's continuous row, then each contract `/quotes` answered, dated by its
/// `futureExpirationDate`, midnight in New York.
fn contract_rows(root: &str, body: &Value) -> Vec<Value> {
    let mut dated: Vec<(String, String)> = (body.as_object().into_iter().flatten())
        .filter_map(|(key, entry)| {
            let symbol = key.strip_prefix('/')?;
            let date = expiry_day(&entry["reference"]["futureExpirationDate"])?;
            Some((date, symbol.to_string()))
        })
        .collect();
    dated.sort();
    let row = |symbol: &str, expiry: Option<&str>| json!({"symbol": symbol, "name": null, "exchange": null, "tradable": false, "expiry": expiry});
    let mut rows = vec![row(&format!("@{root}"), None)];
    rows.extend(
        dated
            .iter()
            .map(|(expiry, symbol)| row(symbol, Some(expiry))),
    );
    rows
}

/// `item`'s details row off its `/instruments?projection=fundamental`
/// listing, known at `now`.
async fn details(
    schwab: &Schwab,
    cx: &Cx,
    item: &Subject,
    now: i64,
) -> Result<Vec<details::Row>, String> {
    let symbol = spell(item).ok_or("a symbol is required")?;
    let raw = get(schwab, cx, async |client| {
        market::instruments_raw(
            client,
            market::FUNDAMENTALS_FORMAT,
            &[(&symbol, Projection::Fundamental)],
        )
        .await
    })
    .await
    .map_err(|e| e.to_string())?;
    let bodies = market::documents(&raw.pages).map_err(|e| e.to_string())?;
    Ok(bodies
        .first()
        .map(|listing| rows::details_rows(listing, now))
        .unwrap_or_default())
}

async fn screener_raw(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let index = ask.words.get("scan").map_or("EQUITY_ALL", String::as_str);
    let sort = ask.words.get("sort").map(|s| s.to_uppercase());
    let frequency = match ask.words.get("frequency") {
        None => None,
        Some(f) => Some(
            f.parse::<u8>()
                .map_err(|_| VendorError::Ask(format!("frequency: minutes, not {f}")))?,
        ),
    };
    get(schwab, cx, async |client| {
        market::movers_raw(client, index, sort.as_deref(), frequency).await
    })
    .await
}

async fn search_raw(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let search = ask.words.get("search").map_or("", |s| s.trim());
    if search.is_empty() {
        return Ok(Raw {
            format: market::SEARCH_FORMAT,
            request: Vec::new(),
            pages: Vec::new(),
        });
    }
    if let Some(word) = ask.words.get("projection") {
        let projection = projection(word)?;
        let asked = if matches!(projection, Projection::SymbolSearch) {
            search.to_uppercase()
        } else {
            search.to_string()
        };
        return get(schwab, cx, async |client| {
            market::instruments_raw(client, market::SEARCH_FORMAT, &[(&asked, projection)]).await
        })
        .await;
    }
    let by_symbol = search.to_uppercase();
    get(schwab, cx, async |client| {
        market::instruments_raw(
            client,
            market::SEARCH_FORMAT,
            &[
                (&by_symbol, Projection::SymbolSearch),
                (search, Projection::DescSearch),
            ],
        )
        .await
    })
    .await
}

async fn instrument_raw(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let symbol = asked_symbol(ask)?;
    let mut raw = match ask.words.get("cusip") {
        Some(cusip) => {
            get(schwab, cx, async |client| {
                market::instrument_raw(client, cusip).await
            })
            .await?
        }
        None => {
            get(schwab, cx, async |client| {
                market::instruments_raw(
                    client,
                    market::INSTRUMENT_FORMAT,
                    &[(&symbol, Projection::SymbolSearch)],
                )
                .await
            })
            .await?
        }
    };
    // A refusal leaves the flags unknown: the order path reads this row.
    get(schwab, cx, async |client| {
        market::reference_raw(client, &mut raw, &symbol).await
    })
    .await
    .ok();
    Ok(raw)
}

/// The [`HOTLISTS`] id `ask`'s movers are: its index and `sort`, where both are
/// a declared pair.
fn hotlist_of(ask: &Unit) -> Option<&'static str> {
    let scan = ask.words.get("scan").map_or("EQUITY_ALL", String::as_str);
    let sort = ask.words.get("sort")?.to_uppercase();
    HOTLISTS
        .iter()
        .find(|h| h.words == [("scan", scan), ("sort", sort.as_str())])
        .map(|h| h.list)
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live read's
/// and a replay's one parse, one arm per product.
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let mut bodies = market::documents(pages).map_err(|e| e.to_string())?;
    let first = || bodies.first().ok_or("no answer");
    Ok(match format {
        market::SCREENER_FORMAT => {
            json!({ "rows": first()?["screeners"], "list": hotlist_of(ask) })
        }
        market::SEARCH_FORMAT => json!({ "rows": found(&bodies, ask.limit.unwrap_or(25)) }),
        market::CONTRACTS_FORMAT if ask.product == DataProduct::Instrument => {
            json!({ "rows": future_rows(ask, first()?, at_utc) })
        }
        market::CONTRACTS_FORMAT => {
            let root = ask.words.get("contracts").map_or("", |r| r.trim());
            json!({ "rows": contract_rows(&root.to_uppercase(), first()?) })
        }
        market::INSTRUMENT_FORMAT => {
            first()?;
            let symbol = asked_symbol(ask).map_err(|e| e.to_string())?;
            let quotes = bodies
                .get(1)
                .map(|quotes| quotes[symbol.as_str()]["reference"].clone());
            let mut listing = bodies.swap_remove(0);
            if let Some(reference) = quotes {
                for listed in listing["instruments"].as_array_mut().into_iter().flatten() {
                    listed["reference"] = reference.clone();
                }
            }
            json!({ "rows": instrument_rows(&listing, at_utc) })
        }
        market::CHAINS_FORMAT => chain_answer(&bodies, ask, at_utc)?,
        _ => return Err(format!("no parser for {format}")),
    })
}

/// A `projection` word: Schwab's own, `_` for its `-`.
fn projection(word: &str) -> Result<Projection, VendorError> {
    Ok(match word {
        "symbol_search" => Projection::SymbolSearch,
        "symbol_regex" => Projection::SymbolRegex,
        "desc_search" => Projection::DescSearch,
        "desc_regex" => Projection::DescRegex,
        "search" => Projection::Search,
        "fundamental" => Projection::Fundamental,
        other => {
            return Err(VendorError::Ask(format!(
                "projection: symbol_search, symbol_regex, desc_search, desc_regex, search or \
                 fundamental, not {other}"
            )));
        }
    })
}

/// A chain ask's one vendor call, then what no answer states, the instant it
/// answered: the expirations on `strikes=0`, else the contracts of the asked
/// expiry or range only (`fromDate`/`toDate`), since an unfiltered chain on a
/// large underlying overflows (`TooBigBody`).
async fn chains_raw(schwab: &Schwab, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let (underlying, class) = read::underlying(ask)?;
    let window = read::chain_window(ask, taji_plugin::clock::now().as_second())?;
    let mut params = vec![("fromDate", window.from.to_string())];
    if window.to != jiff::civil::Date::MAX {
        params.push(("toDate", window.to.to_string()));
    }
    if let Some(right) = window.right {
        params.push((
            "contractType",
            match right {
                OptionRight::Call => "CALL",
                OptionRight::Put => "PUT",
            }
            .to_string(),
        ));
    }
    if let Some(n) = window.strikes {
        params.push(("strikeCount", n.to_string()));
    }
    // An index is asked as Schwab spells it.
    let asked = if class == InstrumentClass::Index {
        format!("${underlying}")
    } else {
        underlying
    };
    let mut raw = if window.strikes == Some(0) {
        get(schwab, cx, async |client| {
            market::expirations_raw(client, &asked).await
        })
        .await?
    } else {
        get(schwab, cx, async |client| {
            market::chains_raw(client, &asked, &params).await
        })
        .await?
    };
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let told = json!({"chain_read": {"answered_us": answered_us}});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// The chain [`chains_raw`]'s `bodies` answer, stamped when its call answered, so
/// nothing reads it knowable before it was.
fn chain_answer(bodies: &[Value], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let [vendor, told] = bodies else {
        return Err("a chain is the vendor's body then chain_read".into());
    };
    let answered_us = told["chain_read"]["answered_us"]
        .as_i64()
        .ok_or("no chain_read.answered_us in the answer")?;
    let (underlying, _) = read::underlying(ask).map_err(|e| e.to_string())?;
    let window = read::chain_window(ask, at_utc).map_err(|e| e.to_string())?;
    let provider = crate::provider();
    let mut body = if window.strikes == Some(0) {
        let listed = listed_expiries(&underlying, vendor, window.today);
        chain::listing_body(&underlying, provider, None, listed, &window, Vec::new())
    } else {
        let (spot, rows) = chain_rows(&underlying, vendor);
        chain::chain_body(&underlying, provider, spot, rows, &window, Vec::new())
    };
    body["ts"] = json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
    Ok(body)
}

/// `/chains`' contracts as rows and its `underlyingPrice`. Schwab states a
/// missing figure as `-999` and `volatility` in percent; its `mark` has no
/// place, a row's `mid` being Taji's off both sides.
fn chain_rows(underlying: &str, chain: &Value) -> (Option<Decimal>, Vec<ChainRow>) {
    let figure = |v: &Value| px::from_json(v).filter(|d| *d != Decimal::from(-999));
    let mut rows = Vec::new();
    for map in ["callExpDateMap", "putExpDateMap"] {
        for strikes in chain[map].as_object().into_iter().flatten().map(|(_, s)| s) {
            for c in strikes
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(|(_, listed)| listed.as_array().into_iter().flatten())
            {
                let (Some(mut row), Ok(volume), Ok(open_interest)) = (
                    c["symbol"]
                        .as_str()
                        .and_then(|symbol| ChainRow::listing(underlying, symbol)),
                    read::count(&c["totalVolume"]),
                    read::count(&c["openInterest"]),
                ) else {
                    continue;
                };
                row.facts.multiplier = figure(&c["multiplier"]);
                row.facts.settlement = settlement(c);
                row.facts.expiry_type = expiry_type(c);
                row.ts = c["quoteTimeInLong"]
                    .as_i64()
                    .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok());
                // A contract spells `bid`/`ask`/`last`, unlike the OpenAPI
                // and `/quotes`' `bidPrice`/`askPrice`/`lastPrice` (measured
                // 2026-10-20); the spec's spelling is read should it come.
                let either = |sent: &str, spec: &str| figure(&c[sent]).or_else(|| figure(&c[spec]));
                row.bid = either("bid", "bidPrice");
                row.ask = either("ask", "askPrice");
                row.last = either("last", "lastPrice");
                row.volume = volume;
                row.open_interest = open_interest;
                row.iv = figure(&c["volatility"]).map(|v| v / Decimal::ONE_HUNDRED);
                row.delta = figure(&c["delta"]);
                row.gamma = figure(&c["gamma"]);
                row.theta = figure(&c["theta"]);
                row.vega = figure(&c["vega"]);
                row.rho = figure(&c["rho"]);
                rows.push(row);
            }
        }
    }
    (figure(&chain["underlyingPrice"]), rows)
}

fn settlement(c: &Value) -> Option<Settlement> {
    match c["settlementType"].as_str() {
        Some("A") => Some(Settlement::Am),
        Some("P") => Some(Settlement::Pm),
        _ => None,
    }
}

fn expiry_type(c: &Value) -> Option<ExpiryType> {
    match c["expirationType"].as_str() {
        Some("S") => Some(ExpiryType::Regular),
        Some("W") => Some(ExpiryType::Weekly),
        Some("Q") => Some(ExpiryType::Quarterly),
        _ => None,
    }
}

/// `/expirationchain`'s `expirationList` as the listing: one per date and
/// each of its `optionRoots` (comma-separated), the underlying where it
/// names none.
fn listed_expiries(underlying: &str, body: &Value, today: jiff::civil::Date) -> Vec<Expiry> {
    body["expirationList"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let date = e["expirationDate"].as_str()?.get(..10)?.parse().ok()?;
            let roots = (e["optionRoots"].as_str())
                .filter(|r| !r.is_empty())
                .unwrap_or(underlying);
            Some(roots.split(',').map(move |root| Expiry {
                settlement: settlement(e),
                expiry_type: expiry_type(e),
                ..Expiry::listed(date, root.trim().to_uppercase(), today)
            }))
        })
        .flatten()
        .collect()
}

/// Each listing once, the symbol matches first.
pub fn found(bodies: &[Value], limit: usize) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for listed in bodies
        .iter()
        .flat_map(|body| body["instruments"].as_array().into_iter().flatten())
    {
        // A broad text search answers a huge list, and this runs on a runtime worker:
        // past `limit` rows are never read, or comparing each to all is minutes of CPU.
        if rows.len() >= limit {
            break;
        }
        if rows.iter().any(|row| row["symbol"] == listed["symbol"]) {
            continue;
        }
        rows.push(json!({
            "symbol": listed["symbol"],
            "name": listed["description"],
            "exchange": listed["exchange"],
            "cusip": listed["cusip"],
            "asset_type": listed["assetType"],
            "class": "equity",
            "raw": listed,
        }));
    }
    rows
}

/// The listing in the instrument keys: Schwab states no tick or step, so a
/// US stock's or ETF's `facts` carry SEC Rule 612's ladder (Taji's table),
/// which the route checks before an order is sent, and any other's are
/// empty; `shortable` and `easy_to_borrow` come off the listing's
/// `reference` block, `null` without it.
fn instrument_rows(body: &Value, now: i64) -> Vec<Value> {
    body["instruments"]
        .as_array()
        .into_iter()
        .flatten()
        .take(1)
        .map(|listed| {
            let ticks = matches!(listed["assetType"].as_str(), Some("EQUITY" | "ETF"))
                .then(|| {
                    facts::Facts::table(&Instrument::Equity {
                        symbol: String::new(),
                    })
                    .ticks
                })
                .flatten();
            json!({
                "ts_utc": now,
                "symbol": listed["symbol"],
                "facts": facts::Facts { ticks, ..facts::Facts::default() },
                "max_qty": null,
                "min_notional": null,
                "tradable": null,
                "halted": null,
                "shortable": listed["reference"]["isShortable"],
                "easy_to_borrow": listed["reference"]["isHardToBorrow"]
                    .as_bool()
                    .map(|hard| !hard),
                "fractionable": null,
                "exchange": listed["exchange"],
                "cusip": listed["cusip"],
                "raw": listed,
            })
        })
        .collect()
}

/// One live product off the process's streamer: `quotes` the class's
/// level-one service, each a [`level_one_row`]; `depth` an equity's NYSE and
/// NASDAQ books (whichever lists it answers) or an option's book, each frame
/// its [`rows::depth_rows`].
fn open_ticks(
    schwab: &Schwab,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let services: Vec<Service> = match (ask.product, ask.class) {
        (DataProduct::Quotes, class) => Service::quotes(class).into_iter().collect(),
        (DataProduct::Depth, InstrumentClass::Equity) => {
            vec![Service::NyseBook, Service::NasdaqBook]
        }
        (DataProduct::Depth, InstrumentClass::Option) => vec![Service::OptionsBook],
        _ => Vec::new(),
    };
    if services.is_empty() {
        return Err(VendorError::NoSource(format!(
            "schwab streams no {} {}",
            ask.class.wire(),
            ask.product.wire()
        )));
    }
    let (symbol, class, quotes) = (
        ask.asked.key(),
        ask.class,
        ask.product == DataProduct::Quotes,
    );
    let (_, stream) = schwab.seated(cx)?;
    // The stream spells a Taji symbol itself (`crate::stream`).
    let receivers = services
        .into_iter()
        .map(|service| stream.subscribe(service, &ask.asked))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| VendorError::NoSource(e.to_string()))?;
    Ok(cx.spawn(async move {
        let mut sent = None;
        let (rows, mut heard) = tokio::sync::mpsc::unbounded_channel();
        for mut rx in receivers {
            let rows = rows.clone();
            tokio::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(row) => {
                            if rows.send(row).is_err() {
                                return;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
            });
        }
        drop(rows);
        let why = loop {
            match heard.recv().await {
                Some(row) if row["status"] == "lapsed" => {
                    break row["message"].as_str().unwrap_or_default().to_string();
                }
                Some(row) => {
                    let now = ticks::now_ns();
                    let events: Vec<TickEvent> = if quotes {
                        level_one_events(&symbol, class, &row, now, &mut sent)
                    } else {
                        book_event(&row, now).into_iter().collect()
                    };
                    for event in events {
                        if tx.send(event).is_err() {
                            return;
                        }
                    }
                }
                None => break "the Schwab streamer closed".to_string(),
            }
        };
        let _ = tx.send(TickEvent::Lapsed(why));
    }))
}

/// A level-one row's events, its trade sent only when it is not `sent`'s.
fn level_one_events(
    symbol: &str,
    class: InstrumentClass,
    row: &Value,
    now: i64,
    sent: &mut ticks::Sent,
) -> Vec<TickEvent> {
    ticks::events(ticks::fresh(level_one_row(symbol, class, row, now), sent)).collect()
}

/// A level-one row (the whole quote so far, its fields named) as `symbol`'s
/// pair taken at `now`: the last trade at `TRADE_TIME_MILLIS`, the book at
/// `QUOTE_TIME_MILLIS`, `halted` off `SECURITY_STATUS` ([`halted`]), its day
/// [`day_stated`]'s less the percent, whose unit the streamer page leaves unsaid.
pub fn level_one_row(symbol: &str, class: InstrumentClass, row: &Value, now: i64) -> Pair {
    let num = |key: &str| px::from_json(&row[key]);
    let ns = |key: &str| {
        row[key]
            .as_i64()
            .filter(|ms| *ms > 0)
            .map(|ms| ms * 1_000_000)
    };
    let (of, delayed) = ((symbol, class, crate::provider()), row["delayed"] == true);
    // An index has no book: its level-one bid and ask are a 100-point band of
    // zero size and NUL ids (`$SPX`, measured 2026-11-02).
    let book = if class == InstrumentClass::Index {
        [None; 4]
    } else {
        [
            num("BID_PRICE"),
            num("ASK_PRICE"),
            num("BID_SIZE"),
            num("ASK_SIZE"),
        ]
    };
    let quote =
        ticks::quote_tick(of, book, (ns("QUOTE_TIME_MILLIS"), now), Some(delayed)).map(|quote| {
            QuoteTick {
                halted: halted(&row["SECURITY_STATUS"]),
                ..quote
            }
        });
    let trade = num("LAST_PRICE").and_then(|price| {
        let times = (ns("TRADE_TIME_MILLIS"), now);
        ticks::trade_tick(of, (price, num("LAST_SIZE")), times, Some(delayed))
    });
    let day = day_stated(
        class,
        &row["CLOSE_PRICE"],
        [&row["REGULAR_MARKET_NET_CHANGE"], &Value::Null],
        [&row["NET_CHANGE"], &Value::Null],
        trade.as_ref().is_some_and(|t| !t.price.is_zero()),
    );
    (
        QuoteTick::with_day(quote, of, day, now, Some(delayed)),
        trade,
    )
}

/// Schwab's security status as a halt: `Halted` is one, `Normal` none; any
/// other word (`Closed`) says nothing of a halt.
fn halted(status: &Value) -> Option<bool> {
    match status.as_str()? {
        s if s.eq_ignore_ascii_case("halted") => Some(true),
        s if s.eq_ignore_ascii_case("normal") => Some(false),
        _ => None,
    }
}

/// One book frame taken at `ts_init` (ns) as its depth frame.
fn book_event(row: &Value, ts_init: i64) -> Option<TickEvent> {
    ticks::batched(
        "schwab book",
        taji_plugin::vendor::brokerage::reference::depth::to_batch(&rows::depth_rows(row, ts_init)),
    )
}

/// Schwab's raw JSON as `reference` rows. Every row's `knowable_utc` is
/// `first_seen`: no endpoint states a publication instant or a dated figure.
pub mod rows {
    use rust_decimal::Decimal;
    use serde_json::Value;
    use taji_plugin::vendor::brokerage::reference::{
        depth, details, instrument, knowable, screener, search,
    };
    use taji_plugin::vendor::types::px;

    fn text(v: &Value) -> Option<String> {
        v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
    }

    fn dec(v: &Value) -> Option<Decimal> {
        px::from_json(v)
    }

    fn listed(raw: &Value) -> impl Iterator<Item = &Value> {
        raw["instruments"].as_array().into_iter().flatten()
    }

    /// A listing's `(class, kind)` words off its `assetType`; a bond is a
    /// kind with no class.
    fn class_kind(listing: &Value) -> (Option<String>, Option<String>) {
        let asset = listing["assetType"].as_str();
        let (class, kind) = match asset.or_else(|| listing["assetMainType"].as_str()) {
            Some("EQUITY") => (Some("equity"), "stock"),
            Some("ETF") => (Some("equity"), "etf"),
            Some("MUTUAL_FUND") => (Some("equity"), "fund"),
            Some("BOND") => (None, "bond"),
            Some("INDEX") => (Some("index"), "index"),
            Some("FUTURE") => (Some("future"), "future"),
            Some("FUTURE_OPTION") => (Some("future_option"), "future_option"),
            Some("OPTION") => (Some("option"), "option"),
            Some("FOREX") => (Some("forex"), "forex"),
            _ => return (None, None),
        };
        (class.map(Into::into), Some(kind.into()))
    }

    /// Each `/instruments` listing as an `instrument` row: Schwab states no
    /// tick or step, so those are null; `shortable` and `easy_to_borrow` come
    /// off the listing's `reference` block.
    pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<instrument::Row> {
        listed(raw)
            .filter_map(|l| {
                let (class, kind) = class_kind(l);
                Some(instrument::Row {
                    symbol: text(&l["symbol"]).map(|s| crate::symbol::from_schwab(&s))?,
                    knowable_utc: knowable(None, None, first_seen),
                    class,
                    kind,
                    exchange: text(&l["exchange"]),
                    shortable: l["reference"]["isShortable"].as_bool(),
                    easy_to_borrow: l["reference"]["isHardToBorrow"].as_bool().map(|hard| !hard),
                    ..instrument::Row::default()
                })
            })
            .collect()
    }

    /// Each `/instruments` listing as a `search` row; Schwab states no
    /// active flag.
    pub(crate) fn search_rows(raw: &Value, first_seen: i64) -> Vec<search::Row> {
        listed(raw)
            .filter_map(|l| {
                let (class, kind) = class_kind(l);
                Some(search::Row {
                    symbol: text(&l["symbol"])?,
                    knowable_utc: knowable(None, None, first_seen),
                    provider: Some("schwab".into()),
                    name: text(&l["description"]),
                    class,
                    kind,
                    exchange: text(&l["exchange"]),
                    ..search::Row::default()
                })
            })
            .collect()
    }

    fn date(v: &Value) -> Option<chrono::NaiveDate> {
        v.as_str()?.get(..10)?.parse().ok()
    }

    /// Each `/instruments?projection=fundamental` listing as one `details`
    /// row: its identity and the `fundamental` block's ratios, range,
    /// volume and dividend. `marketCap` and `sharesOutstanding` are left
    /// null: their unit is unmeasured.
    pub fn details_rows(raw: &Value, first_seen: i64) -> Vec<details::Row> {
        listed(raw)
            .filter_map(|l| {
                let f = &l["fundamental"];
                let kind = class_kind(l).1;
                Some(details::Row {
                    symbol: text(&l["symbol"])?,
                    knowable_utc: knowable(None, None, first_seen),
                    name: text(&l["description"]),
                    kind,
                    exchange: text(&l["exchange"]),
                    cusip: text(&l["cusip"]),
                    pe: dec(&f["peRatio"]),
                    pb: dec(&f["pbRatio"]),
                    eps_ttm: dec(&f["epsTTM"]),
                    beta: dec(&f["beta"]),
                    high_52w: dec(&f["high52"]),
                    low_52w: dec(&f["low52"]),
                    avg_volume_10d: dec(&f["avg10DaysVolume"]),
                    avg_volume_3m: dec(&f["avg3MonthVolume"]),
                    dividend_yield: dec(&f["dividendYield"]),
                    dividend_per_share: dec(&f["dividendAmount"]),
                    ex_dividend_date: date(&f["dividendDate"]),
                    ..details::Row::default()
                })
            })
            .collect()
    }

    /// `/movers`' rows ranked as sent, each in the frame's `list`. `change` is
    /// the percent by default, so it fills `change_pct` and `change` stays null.
    pub(crate) fn screener_rows(raw: &Value, first_seen: i64) -> Vec<screener::Row> {
        raw["screeners"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(rank, m)| {
                Some(screener::Row {
                    rank: i64::try_from(rank).ok()?,
                    symbol: text(&m["symbol"])?,
                    knowable_utc: knowable(None, None, first_seen),
                    name: text(&m["description"]),
                    last: dec(&m["last"]),
                    change_pct: dec(&m["change"]),
                    volume: dec(&m["totalVolume"]),
                    list: text(&raw["list"]),
                    ..screener::Row::default()
                })
            })
            .collect()
    }

    /// A book frame (`label`led: `SYMBOL`, `BOOK_TIME` ms, `BIDS`/`ASKS`
    /// levels) as one row per level, level 0 the best. `count` is null: a
    /// level's `NUM_*` counts its exchange entries, not orders. `ts_init` is
    /// Taji's receive instant in ns.
    pub(crate) fn depth_rows(raw: &Value, ts_init: i64) -> Vec<depth::Row> {
        let Some(symbol) = text(&raw["SYMBOL"]).or_else(|| text(&raw["key"])) else {
            return Vec::new();
        };
        let ts_event = raw["BOOK_TIME"]
            .as_i64()
            .filter(|ms| *ms > 0)
            .map_or(ts_init, |ms| ms * 1_000_000);
        let mut rows = Vec::new();
        for (side, key, word) in [("bid", "BIDS", "BID"), ("ask", "ASKS", "ASK")] {
            let priced = raw[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| Some((l, dec(&l[format!("{word}_PRICE")])?)))
                .enumerate();
            for (level, (l, price)) in priced {
                let Ok(level) = i64::try_from(level) else {
                    continue;
                };
                rows.push(depth::Row {
                    symbol: symbol.clone(),
                    ts_event,
                    ts_init,
                    side: Some(side.into()),
                    level,
                    price: Some(price),
                    size: dec(&l["TOTAL_VOLUME"]),
                    ..depth::Row::default()
                });
            }
        }
        rows
    }

    #[cfg(test)]
    mod tests {
        use serde_json::json;
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};

        use super::*;
        use crate::source::tests::holds;

        const SEEN: i64 = 1_790_000_000;

        fn listing() -> Value {
            json!({"instruments": [
                {"symbol": "SPY", "description": "SPDR S&P 500", "cusip": "000000AA1",
                 "exchange": "NYSE Arca", "assetType": "ETF",
                 "fundamental": {"symbol": "SPY", "peRatio": 25.0, "pbRatio": 4.0, "high52": 600.0,
                    "low52": 480.0, "avg10DaysVolume": 50000000, "avg3MonthVolume": 60000000,
                    "dividendYield": 1.25, "dividendAmount": 7.0, "epsTTM": 20.0, "beta": 1.0,
                    "dividendDate": "2026-09-19 00:00:00.0", "marketCap": 1.0}},
                {"description": "no symbol", "assetType": "EQUITY"}
            ]})
        }

        #[test]
        fn a_listing_is_an_instrument_row() {
            let rows = instrument_rows(&listing(), SEEN);
            assert_eq!(rows.len(), 1);
            let r = &rows[0];
            assert_eq!(r.symbol, "SPY");
            assert_eq!(r.knowable_utc, SEEN);
            assert_eq!(r.class.as_deref(), Some("equity"));
            assert_eq!(r.kind.as_deref(), Some("etf"));
            assert_eq!(r.exchange.as_deref(), Some("NYSE Arca"));
            assert_eq!(
                (r.tick_size, r.tradable, r.currency.as_ref()),
                (None, None, None)
            );
            instrument::to_batch(&rows).unwrap();
        }

        #[test]
        fn a_schwab_reference_states_shortable_and_borrow() {
            let mut raw = listing();
            raw["instruments"][0]["reference"] =
                json!({"isShortable": true, "isHardToBorrow": true});
            let [row] = instrument_rows(&raw, SEEN).try_into().unwrap();
            assert_eq!(
                (row.shortable, row.easy_to_borrow),
                (Some(true), Some(false))
            );
            let bare = instrument_rows(&listing(), SEEN);
            assert_eq!((bare[0].shortable, bare[0].easy_to_borrow), (None, None));
            holds(InstrumentClass::Equity, DataProduct::Instrument, &[row]);
        }

        #[test]
        fn a_bond_has_a_kind_and_no_class() {
            let raw = json!({"instruments": [{"symbol": "912828", "assetType": "BOND"}]});
            let (i, s) = (instrument_rows(&raw, SEEN), search_rows(&raw, SEEN));
            assert_eq!(
                (i[0].class.as_deref(), i[0].kind.as_deref()),
                (None, Some("bond"))
            );
            assert_eq!(
                (s[0].class.as_deref(), s[0].kind.as_deref()),
                (None, Some("bond"))
            );
        }

        #[test]
        fn a_listing_is_a_search_row() {
            let rows = search_rows(&listing(), SEEN);
            assert_eq!(rows.len(), 1);
            let r = &rows[0];
            assert_eq!(r.symbol, "SPY");
            assert_eq!(r.knowable_utc, SEEN);
            assert_eq!(r.provider.as_deref(), Some("schwab"));
            assert_eq!(r.name.as_deref(), Some("SPDR S&P 500"));
            assert_eq!(r.class.as_deref(), Some("equity"));
            assert_eq!(r.kind.as_deref(), Some("etf"));
            assert_eq!(r.exchange.as_deref(), Some("NYSE Arca"));
            assert_eq!((r.active, r.underlying.as_ref()), (None, None));
            search::to_batch(&rows).unwrap();
            holds(InstrumentClass::Equity, DataProduct::Search, &rows);
        }

        fn d(s: &str) -> Option<Decimal> {
            Some(s.parse().unwrap())
        }

        #[test]
        fn a_listing_with_its_fundamental_is_a_details_row() {
            let rows = details_rows(&listing(), SEEN);
            assert_eq!(rows.len(), 1);
            let r = &rows[0];
            assert_eq!((r.symbol.as_str(), r.knowable_utc), ("SPY", SEEN));
            assert_eq!(r.name.as_deref(), Some("SPDR S&P 500"));
            assert_eq!(r.kind.as_deref(), Some("etf"));
            assert_eq!(r.exchange.as_deref(), Some("NYSE Arca"));
            assert_eq!(r.cusip.as_deref(), Some("000000AA1"));
            assert_eq!(
                (r.pe, r.pb, r.eps_ttm, r.beta),
                (d("25"), d("4"), d("20"), d("1"))
            );
            assert_eq!((r.high_52w, r.low_52w), (d("600"), d("480")));
            assert_eq!(
                (r.avg_volume_10d, r.avg_volume_3m),
                (d("50000000"), d("60000000"))
            );
            assert_eq!(
                (r.dividend_yield, r.dividend_per_share),
                (d("1.25"), d("7"))
            );
            assert_eq!(
                r.ex_dividend_date,
                chrono::NaiveDate::from_ymd_opt(2026, 9, 19)
            );
            assert_eq!((r.market_cap, r.shares_outstanding), (None, None));
            details::to_batch(&rows).unwrap();
            holds(InstrumentClass::Equity, DataProduct::Details, &rows);
        }

        #[test]
        fn movers_are_ranked_screener_rows() {
            let raw = json!({"screeners": [
                {"symbol": "AAPL", "description": "Apple", "last": 190.5, "change": 1.2,
                 "direction": "up", "totalVolume": 1000},
                {"description": "no symbol"},
                {"symbol": "MSFT", "description": "Microsoft", "last": 410.25, "change": -0.5,
                 "direction": "down", "totalVolume": 2000},
            ]});
            let rows = screener_rows(&raw, SEEN);
            assert_eq!(rows.len(), 2);
            let a = &rows[0];
            assert_eq!(
                (a.rank, a.symbol.as_str(), a.knowable_utc),
                (0, "AAPL", SEEN)
            );
            assert_eq!(a.name.as_deref(), Some("Apple"));
            assert_eq!(
                (a.last, a.change_pct, a.volume),
                (d("190.5"), d("1.2"), d("1000"))
            );
            assert_eq!(a.change, None);
            assert_eq!((rows[1].rank, rows[1].change_pct), (2, d("-0.5")));
            assert!(
                rows.iter()
                    .all(|r| r.list.is_none() && r.trade_count.is_none())
            );
            let listed = json!({"screeners": raw["screeners"], "list": "trade_count_leaders"});
            assert_eq!(
                screener_rows(&listed, SEEN)[0].list.as_deref(),
                Some("trade_count_leaders")
            );
            screener::to_batch(&rows).unwrap();
            let all = [rows, screener_rows(&listed, SEEN)].concat();
            holds(InstrumentClass::Equity, DataProduct::Screener, &all);
        }

        #[test]
        fn depth_levels_number_only_the_priced_ones() {
            let book = json!({"SYMBOL": "AAPL", "BOOK_TIME": 1,
                "BIDS": [{"TOTAL_VOLUME": 5}, {"BID_PRICE": 10.5, "TOTAL_VOLUME": 7}]});
            let rows = depth_rows(&book, 9);
            assert_eq!((rows.len(), rows[0].level), (1, 0));
        }

        #[test]
        fn a_book_frame_is_one_row_per_level() {
            let book = json!({"key": "AAPL", "SYMBOL": "AAPL", "BOOK_TIME": 1_790_000_001_500_i64,
                "BIDS": [
                    {"BID_PRICE": 213.49, "TOTAL_VOLUME": 700, "NUM_BIDS": 2,
                     "BIDS": [{"EXCHANGE": "NSDQ", "BID_VOLUME": 400, "SEQUENCE": 1},
                              {"EXCHANGE": "ARCA", "BID_VOLUME": 300, "SEQUENCE": 2}]},
                    {"BID_PRICE": 213.48, "TOTAL_VOLUME": 100, "NUM_BIDS": 1}],
                "ASKS": [{"ASK_PRICE": 213.51, "TOTAL_VOLUME": 200, "NUM_ASKS": 1}]});
            let ts_init = 1_790_000_002_000_000_000;
            let rows = depth_rows(&book, ts_init);
            assert_eq!(rows.len(), 3);
            let got: Vec<_> = rows
                .iter()
                .map(|r| (r.side.as_deref().unwrap(), r.level, r.price, r.size))
                .collect();
            assert_eq!(
                got,
                [
                    ("bid", 0, d("213.49"), d("700")),
                    ("bid", 1, d("213.48"), d("100")),
                    ("ask", 0, d("213.51"), d("200")),
                ]
            );
            for r in &rows {
                assert_eq!(r.symbol, "AAPL");
                assert_eq!(r.ts_event, 1_790_000_001_500_000_000);
                assert_eq!(r.ts_init, ts_init);
                assert_eq!(r.count, None);
            }
            depth::to_batch(&rows).unwrap();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use taji_plugin::vendor::brokerage::read::Filled;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    #[test]
    fn depth_states_its_book_scope() {
        use taji_plugin::vendor::BookScope;
        use taji_plugin::vendor::brokerage::InstrumentClass::{Equity, Option};
        assert_eq!(
            super::FACTS.book,
            &[
                (
                    Equity,
                    BookScope {
                        levels: None,
                        venues: Some(&["XNYS", "XNAS"])
                    }
                ),
                (
                    Option,
                    BookScope {
                        levels: None,
                        venues: None
                    }
                ),
            ]
        );
    }

    /// Its `fundamental` projection fits no `fundamentals` kind (no
    /// statement, its ratios the kernel's to compute, its float and short
    /// figures of unmeasured unit or no share count), so no client read of
    /// `fundamentals` reaches it: a `kind` ask was refused 501 for every kind.
    #[test]
    fn it_reads_no_fundamentals_while_it_serves_no_kind() {
        use taji_plugin::vendor::brokerage::DataProduct;
        assert!(super::FACTS.kinds.is_empty());
        assert!(
            !(super::READS.iter()).any(|&(_, product, _)| product == DataProduct::Fundamentals)
        );
    }

    /// A broad text search's huge answer costs the rows asked for, in order and
    /// without duplicates: comparing all of them held a runtime worker for minutes,
    /// and a quit behind it.
    #[test]
    fn a_huge_search_answer_reads_only_its_limit() {
        let instruments: Vec<serde_json::Value> = (0..200_000)
            .map(|i| serde_json::json!({"symbol": format!("S{i}"), "description": "x"}))
            .collect();
        let mut first = instruments[..2].to_vec();
        first.push(instruments[0].clone());
        let bodies = [
            serde_json::json!({"instruments": first}),
            serde_json::json!({"instruments": instruments}),
        ];
        let rows = super::found(&bodies, 25);
        let symbols: Vec<&str> = rows
            .iter()
            .map(|r| r["symbol"].as_str().expect("a symbol"))
            .collect();
        assert_eq!(symbols.len(), 25);
        assert_eq!(symbols[..3], ["S0", "S1", "S2"]);
    }

    /// A root's listing tries each month it trades in from this month on, two
    /// years out, and a contract Schwab answered is dated by its expiry's New York
    /// date: `/NQZ26`'s 05:00 UTC, `/NQH27`'s 04:00 UTC are midnights there.
    #[test]
    fn a_roots_contracts_are_its_months_schwab_answers() {
        let today: jiff::civil::Date = "2026-11-04".parse().expect("a date");
        let tried = super::contract_symbols("NQ", "HMUZ", today);
        assert_eq!(tried[..3], ["/NQZ26", "/NQH27", "/NQM27"]);
        assert_eq!(tried.last().map(String::as_str), Some("/NQU28"));
        assert_eq!(tried.len(), 8);
        let body = serde_json::json!({
            "/NQH27": {"reference": {"futureExpirationDate": 1_805_428_800_000_i64}},
            "/NQZ26": {"reference": {"futureExpirationDate": 1_797_570_000_000_i64}},
            "errors": {"invalidSymbols": ["/NQU28"]},
        });
        let rows = super::contract_rows("NQ", &body);
        let shown: Vec<(&str, Option<&str>)> = rows
            .iter()
            .map(|row| {
                (
                    row["symbol"].as_str().expect("a symbol"),
                    row["expiry"].as_str(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("@NQ", None),
                ("NQZ26", Some("2026-12-18")),
                ("NQH27", Some("2027-03-19"))
            ]
        );
    }

    /// A future's root answers under its front's name.
    #[test]
    fn a_roots_quote_is_its_fronts() {
        let body = serde_json::json!({"/NQZ26": {"quote": {"closePrice": 20000.75}}});
        assert!(super::entry_of(&body, "/NQ").is_some());
        assert!(super::entry_of(&body, "/ES").is_none());
        assert!(super::entry_of(&body, "/NQZ26").is_some());
    }

    /// `@NQ`'s `instrument` is its `/NQ` quote, keyed by the contract it
    /// trades as through that contract's expiry; a dated contract's is its own.
    #[test]
    fn a_roots_instrument_trades_as_its_quoted_contract() {
        let body = json!({"/NQZ26": {"assetMainType": "FUTURE", "symbol": "/NQZ26",
            "reference": {"futureExpirationDate": 1_797_627_600_000_i64}}});
        let ask = |item: &str| Unit {
            product: DataProduct::Instrument,
            class: InstrumentClass::Future,
            asked: Some(item.parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let roll = &future_rows(&ask("continuous:@NQ"), &body, NOW)[0];
        assert_eq!(
            (
                &roll["symbol"],
                &roll["trades_as"],
                &roll["until"],
                &roll["expiry"]
            ),
            (
                &json!("@NQ"),
                &json!("future:NQZ26"),
                &json!("2026-12-18"),
                &Value::Null
            )
        );
        let dated = &future_rows(&ask("future:NQZ26"), &body, NOW)[0];
        assert_eq!(
            (&dated["trades_as"], &dated["expiry"]),
            (&json!("future:NQZ26"), &json!("2026-12-18"))
        );
        assert!(future_rows(&ask("continuous:@ES"), &body, NOW).is_empty());
    }

    use super::*;

    const NOW: i64 = 1_790_000_000;

    /// A row that moves only the bid sends the quote alone: the merged row's
    /// last trade went with the row that brought it.
    #[test]
    fn a_bid_change_sends_no_trade_again() {
        let row = json!({"key": "AAPL", "delayed": false, "BID_PRICE": 213.49, "ASK_PRICE": 213.51,
            "LAST_PRICE": 213.5, "LAST_SIZE": 100, "TRADE_TIME_MILLIS": 1_790_087_404_999_i64});
        let mut moved = row.clone();
        moved["BID_PRICE"] = json!(213.48);
        let mut sent = None;
        let events = [&row, &moved]
            .iter()
            .flat_map(|row| level_one_events("AAPL", InstrumentClass::Equity, row, NOW, &mut sent))
            .collect::<Vec<_>>();
        let trades = events
            .iter()
            .filter(|e| matches!(e, TickEvent::Trade(_)))
            .count();
        assert_eq!((trades, events.len()), (1, 3), "{events:?}");
    }

    /// A merged level-one equity row: the trade and the book each at their
    /// own millisecond, the session's range gone, the rest the quote's.
    #[test]
    fn a_level_one_row_is_a_pair() {
        let row = json!({"key": "AAPL", "delayed": false, "assetMainType": "EQUITY",
            "BID_PRICE": 213.49, "ASK_PRICE": 213.51, "BID_SIZE": 3, "ASK_SIZE": 2,
            "LAST_PRICE": 213.5, "LAST_SIZE": 100, "TOTAL_VOLUME": 1200,
            "OPEN_PRICE": 210.0, "HIGH_PRICE": 214.0, "LOW_PRICE": 209.5, "CLOSE_PRICE": 208.75,
            "REGULAR_MARKET_LAST_PRICE": 213.25, "MARK": 213.5,
            "QUOTE_TIME_MILLIS": 1_790_087_405_301_i64, "TRADE_TIME_MILLIS": 1_790_087_404_999_i64,
            "timestamp": 1_790_087_405_400_i64});
        let (quote, trade) = level_one_row("AAPL", InstrumentClass::Equity, &row, NOW);
        let d = |text: &str| text.parse::<Decimal>().expect("a decimal");
        let (quote, trade) = (quote.expect("a quote"), trade.expect("a trade"));
        assert_eq!(
            (trade.price, trade.size, trade.ts_event, trade.ts_init),
            (
                d("213.5"),
                Some(d("100")),
                Some(1_790_087_404_999_000_000),
                NOW
            )
        );
        assert_eq!(
            [
                quote.bid_price,
                quote.ask_price,
                quote.bid_size,
                quote.ask_size
            ],
            [
                Some(d("213.49")),
                Some(d("213.51")),
                Some(d("3")),
                Some(d("2"))
            ]
        );
        assert_eq!(
            (quote.ts_event, quote.delayed),
            (Some(1_790_087_405_301_000_000), Some(false))
        );
        assert_eq!((quote.halted, quote.session), (None, None), "unstated");
        let day = quote.day.expect("its day");
        assert_eq!((day.prev_close, day.change), (Some(d("208.75")), None));
        let mut halt = row.clone();
        halt["SECURITY_STATUS"] = "Halted".into();
        let halted = level_one_row("AAPL", InstrumentClass::Equity, &halt, NOW).0;
        assert_eq!(halted.and_then(|q| q.halted), Some(true));
    }

    /// Each security status as a halt, alike on a `/quotes` entry and a
    /// level-one row: `Halted` in any case is one, `Normal` none, any other
    /// word or none says nothing.
    #[test]
    fn each_security_status_maps_to_its_halt() {
        for (status, halt) in [
            (json!("Halted"), Some(true)),
            (json!("HALTED"), Some(true)),
            (json!("Normal"), Some(false)),
            (json!("normal"), Some(false)),
            (json!("Closed"), None),
            (Value::Null, None),
        ] {
            let entry = json!({"realtime": true, "quote": {"bidPrice": 213.49,
                "askPrice": 213.51, "securityStatus": status}});
            let quoted = quotes_row("AAPL", InstrumentClass::Equity, &entry, NOW).0;
            assert_eq!(quoted.expect("a quote").halted, halt, "quotes {status}");
            let row = json!({"key": "AAPL", "delayed": false, "BID_PRICE": 213.49,
                "ASK_PRICE": 213.51, "SECURITY_STATUS": status});
            let ticked = level_one_row("AAPL", InstrumentClass::Equity, &row, NOW).0;
            assert_eq!(ticked.expect("a quote").halted, halt, "ticks {status}");
        }
    }

    /// `$SPX` on `LEVELONE_EQUITIES`, shaped as Schwab's with made-up figures (the
    /// session closed): a last print at the trade's millisecond, its day and no book, its bid
    /// and ask a 100-point band of zero size.
    #[test]
    fn an_index_level_one_row_is_a_trade_and_no_book() {
        let row = json!({"ASK_ID": "\u{0}", "ASK_PRICE": 6050.0, "ASK_SIZE": 0,
            "BID_ID": "\u{0}", "BID_PRICE": 5950.0, "BID_SIZE": 0, "CLOSE_PRICE": 6000.0,
            "DESCRIPTION": "S & P 500 INDEX", "EXCHANGE_NAME": "Index", "HIGH_PRICE": 6010.0,
            "LAST_PRICE": 6000.0, "LAST_SIZE": 0, "LOW_PRICE": 5990.0, "MARK": 6000.0,
            "OPEN_PRICE": 6005.0, "QUOTE_TIME_MILLIS": 1_793_393_263_152_i64,
            "REGULAR_MARKET_LAST_PRICE": 6000.0, "SECURITY_STATUS": "Normal",
            "TOTAL_VOLUME": 1_000_000_000_i64, "TRADE_TIME_MILLIS": 1_793_393_263_152_i64,
            "assetMainType": "INDEX", "cusip": "000000AA0", "delayed": false, "key": "$SPX",
            "timestamp": 1_793_594_575_227_i64});
        let (quote, trade) = level_one_row("$SPX", InstrumentClass::Index, &row, NOW);
        let quote = quote.expect("its day");
        assert_eq!(
            [
                quote.bid_price,
                quote.ask_price,
                quote.bid_size,
                quote.ask_size
            ],
            [None; 4]
        );
        assert_eq!(
            quote.day.and_then(|day| day.prev_close),
            Some(Decimal::from(6000))
        );
        let trade = trade.expect("the last print");
        assert_eq!(
            (trade.price, trade.ts_event, trade.delayed),
            (
                "6000".parse::<Decimal>().unwrap(),
                Some(1_793_393_263_152_000_000),
                Some(false)
            )
        );
    }

    /// An AAPL quote entry on 2024-05-17 with made-up figures (last trade
    /// 19:59:55 ET): the day of the 05-17 session only, never of the
    /// next one's open or of a pre-market before its first trade.
    #[test]
    fn a_quotes_entry_is_the_forming_day_only_on_its_session() {
        let d = |text: &str| text.parse::<Decimal>().expect("a decimal");
        let entry = json!({"quote": {
            "openPrice": 100.5, "highPrice": 102.5, "lowPrice": 99.5, "lastPrice": 101.5,
            "totalVolume": 1_000_000, "tradeTime": 1_715_990_395_834_i64,
        }});
        let open_0517 = 1_715_952_600; // 09:30 ET
        let day = day_of(&entry, open_0517).expect("the 05-17 day");
        let bar = day.bar;
        assert_eq!(
            (bar.time, bar.open, bar.high, bar.low, bar.close, bar.volume),
            (
                1_715_904_000,
                d("100.5"),
                d("102.5"),
                d("99.5"),
                d("101.5"),
                d("1000000")
            )
        );
        assert_eq!(
            (day.provider, day.as_of),
            (crate::provider(), 1_715_990_395)
        );
        assert_eq!(
            day_of(&entry, open_0517 + 86_400),
            None,
            "yesterday's frame"
        );
        assert_eq!(
            day_of(&entry, 1_715_990_400),
            None,
            "traded before the open"
        );
        let mut missing = entry.clone();
        missing["quote"]["totalVolume"] = Value::Null;
        assert_eq!(day_of(&missing, open_0517), None);
    }

    /// A `/quotes` entry: the trade and the book each at their own
    /// millisecond, a `-999` or `0` side no side, the rest the quote's as sent.
    #[test]
    fn a_quotes_entry_is_a_pair() {
        let d = |text: &str| text.parse::<Decimal>().expect("a decimal");
        let (quote, trade) = quotes_row(
            "AAPL",
            InstrumentClass::Equity,
            &json!({"assetMainType": "EQUITY", "realtime": true, "quote": {
                "lastPrice": 190.5, "lastSize": 100, "tradeTime": 1_790_000_000_123_i64,
                "bidPrice": -999.0, "bidSize": 3, "askPrice": 190.6, "askSize": 4,
                "quoteTime": 1_790_000_001_000_i64, "openPrice": 189.0, "closePrice": 188.0,
                "securityStatus": "Normal",
            }}),
            NOW,
        );
        let (quote, trade) = (quote.expect("a quote"), trade.expect("a trade"));
        assert_eq!(quote.halted, Some(false), "Normal is no halt");
        assert_eq!(
            (trade.price, trade.size, trade.ts_event, trade.delayed),
            (
                d("190.5"),
                Some(d("100")),
                Some(1_790_000_000_123_000_000),
                Some(false)
            )
        );
        assert_eq!(
            [
                quote.bid_price,
                quote.ask_price,
                quote.bid_size,
                quote.ask_size
            ],
            [None, Some(d("190.6")), Some(d("3")), Some(d("4"))]
        );
        assert_eq!(quote.ts_event, Some(1_790_000_001_000_000_000));
        let (quote, trade) = quotes_row(
            "AAPL251219C00200000",
            InstrumentClass::Option,
            &json!({"assetMainType": "OPTION", "realtime": false,
                    "quote": {"lastPrice": 0.0, "bidPrice": 0.0, "bidSize": 5, "askSize": 2,
                        "delta": 0.5, "volatility": 0.0094}}),
            NOW,
        );
        assert_eq!(
            (quote, trade),
            (None, None),
            "a 0 last is no trade, sizes alone no book"
        );
        let (_, trade) = quotes_row(
            "AAPL251219C00200000",
            InstrumentClass::Option,
            &json!({"realtime": false, "quote": {"lastPrice": 1.5, "delta": 0.5, "volatility": 0.0094}}),
            NOW,
        );
        let trade = trade.expect("a trade");
        assert_eq!(trade.delayed, Some(true));
    }

    /// AAPL after hours: its day's change is the regular session's on both
    /// decoders, never `netChange`, which has moved with the extended last; the
    /// percent only off `/quotes`, where its unit is known. The other classes'
    /// one session is `netChange`'s: an index states it with no book, a future's
    /// percent (a fraction) is left out, and an option that has not traded
    /// states no change, its `0` none.
    #[test]
    fn a_quotes_day_is_its_regular_sessions_else_its_net_change() {
        use InstrumentClass::{Equity, Future, Index, Option as Opt};
        let quote = |quote: Value| json!({"realtime": true, "quote": quote});
        for (case, class, row, streamed, want) in [
            (
                "an equity's entry",
                Equity,
                json!({"realtime": true,
                    "regular": {"regularMarketLastPrice": 102.0, "regularMarketNetChange": 2.0,
                        "regularMarketPercentChange": 2.0},
                    "quote": {"lastPrice": 105.0, "closePrice": 100.0, "netChange": 5.0,
                        "netPercentChange": 5.0, "bidPrice": 104.9, "askPrice": 105.1}}),
                false,
                [Some("100"), Some("2"), Some("2")],
            ),
            (
                "an equity's stream",
                Equity,
                json!({"key": "AAPL", "delayed": false, "BID_PRICE": 104.9,
                    "ASK_PRICE": 105.1, "LAST_PRICE": 105.0, "CLOSE_PRICE": 100.0, "NET_CHANGE": 5.0,
                    "NET_CHANGE_PERCENT": 5.0, "REGULAR_MARKET_NET_CHANGE": 2.0,
                    "REGULAR_MARKET_CHANGE_PERCENT": 2.0}),
                true,
                [Some("100"), Some("2"), None],
            ),
            (
                "an index's entry",
                Index,
                quote(
                    json!({"lastPrice": 5050.0, "closePrice": 5000.0, "netChange": 50.0,
                    "netPercentChange": 1.0}),
                ),
                false,
                [Some("5000"), Some("50"), Some("1")],
            ),
            (
                "a future's entry",
                Future,
                quote(
                    json!({"lastPrice": 5050.0, "closePrice": 5000.0, "netChange": 50.0,
                    "futurePercentChange": 0.01}),
                ),
                false,
                [Some("5000"), Some("50"), None],
            ),
            (
                "an untraded option's entry",
                Opt,
                quote(json!({"lastPrice": 0, "closePrice": 2.5, "netChange": 0,
                    "netPercentChange": 0, "bidPrice": 1.0, "askPrice": 1.2})),
                false,
                [Some("2.5"), None, None],
            ),
            (
                "an untraded option's stream",
                Opt,
                json!({"CLOSE_PRICE": 2.5, "LAST_PRICE": 0, "NET_CHANGE": 0,
                    "BID_PRICE": 1.0, "ASK_PRICE": 1.2}),
                true,
                [Some("2.5"), None, None],
            ),
        ] {
            let read = if streamed { level_one_row } else { quotes_row };
            let day = read("X", class, &row, NOW).0.and_then(|q| q.day);
            let day = day.unwrap_or_else(|| panic!("{case}: its day"));
            let want = want.map(|n| n.map(|n| n.parse::<Decimal>().expect("a decimal")));
            assert_eq!([day.prev_close, day.change, day.change_pct], want, "{case}");
        }
    }

    #[test]
    fn a_chain_is_each_contract_as_its_row() {
        // Schwab's chains send `bid`/`ask`/`last`/`mark`, not the OpenAPI's
        // `bidPrice`/`askPrice`/`lastPrice` (z-Wind's recorded
        // `OptionChain_real.json`; the 2026-10-20 kernel read, where the
        // spec's names answered null on 32 of 32 contracts).
        let chain = json!({"underlyingPrice": 190.5, "isDelayed": false,
            "callExpDateMap": {"2026-12-18:78": {
                "180.0": [{"putCall": "CALL", "symbol": "AAPL  261218C00180000",
                    "bid": 12.0, "ask": 12.4, "last": 12.1, "mark": 12.2,
                    "bidSize": 10, "askSize": 12, "lastSize": 1,
                    "totalVolume": 31, "openInterest": 1200,
                    "delta": 0.7, "gamma": 0.02, "theta": -0.05, "vega": 0.3, "rho": 0.1,
                    "volatility": 25.0, "multiplier": 100.0, "settlementType": "P",
                    "expirationType": "S", "quoteTimeInLong": 1_790_000_000_000_i64}],
                "200.0": [{"putCall": "CALL", "symbol": "AAPL  261218C00200000",
                    "bid": -999.0, "ask": 0.5, "last": -999.0}],
            }},
            "putExpDateMap": {"2026-12-18:78": {
                "200.0": [{"putCall": "PUT", "symbol": "AAPL  261218P00200000",
                    "bidPrice": 11.0, "askPrice": 11.3, "lastPrice": 11.1}],
            }},
        });
        let (spot, rows) = chain_rows("AAPL", &chain);
        assert_eq!(spot, Some(Decimal::new(1905, 1)));
        assert_eq!(rows.len(), 3);
        let first = &rows[0];
        assert_eq!(first.contract, "AAPL261218C00180000");
        assert_eq!(first.iv, Some(Decimal::new(25, 2)));
        assert_eq!(first.facts.settlement, Some(Settlement::Pm));
        assert_eq!(first.facts.expiry_type, Some(ExpiryType::Regular));
        assert!(first.ts.is_some());
        assert_eq!(
            (first.bid, first.ask, first.last),
            (
                Some(Decimal::new(120, 1)),
                Some(Decimal::new(124, 1)),
                Some(Decimal::new(121, 1))
            )
        );
        assert_eq!(rows[1].bid, None, "-999 is no bid");
        assert_eq!(rows[1].last, None, "-999 is no last");
        assert_eq!(rows[1].ask, Some(Decimal::new(5, 1)));
        assert_eq!(rows[2].right, OptionRight::Put);
        assert_eq!(
            (rows[2].bid, rows[2].ask, rows[2].last),
            (
                Some(Decimal::new(110, 1)),
                Some(Decimal::new(113, 1)),
                Some(Decimal::new(111, 1))
            ),
            "the spec's spelling, should it ever be sent"
        );
        taji_trading::hub::fake::round_trips(&rows);
        holds(InstrumentClass::Option, DataProduct::Chains, &rows);
    }

    /// A level-one row and a `/quotes` entry each fill what the class declares: an option's
    /// greeks and open interest go unread, and an index has no book.
    #[test]
    fn each_classs_quotes_fill_what_facts_declares() {
        let streamed = |class, row: Value| level_one_row("X", class, &row, NOW);
        let quoted = |class, entry: Value| quotes_row("X", class, &entry, NOW);
        let book = json!({"BID_PRICE": 1.0, "ASK_PRICE": 1.1, "BID_SIZE": 3, "ASK_SIZE": 2,
            "CLOSE_PRICE": 1.0, "NET_CHANGE": 0.05, "NET_CHANGE_PERCENT": 5.0,
            "NET_PERCENT_CHANGE": 5.0, "FUTURE_CHANGE_PERCENT": 0.05,
            "REGULAR_MARKET_NET_CHANGE": 0.05,
            "LAST_PRICE": 1.05, "LAST_SIZE": 1, "SECURITY_STATUS": "Normal",
            "QUOTE_TIME_MILLIS": 1_790_087_405_301_i64, "TRADE_TIME_MILLIS": 1_790_087_404_999_i64,
            "delayed": false});
        let entry = json!({"realtime": true,
            "regular": {"regularMarketNetChange": 0.05, "regularMarketPercentChange": 5.0},
            "quote": {"bidPrice": 1.0, "askPrice": 1.1, "closePrice": 1.0, "netChange": 0.05,
            "netPercentChange": 5.0, "futurePercentChange": 0.05,
            "bidSize": 3, "askSize": 2, "lastPrice": 1.05, "lastSize": 1,
            "securityStatus": "Normal", "quoteTime": 1_790_087_405_301_i64,
            "tradeTime": 1_790_087_404_999_i64}});
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Future,
            InstrumentClass::FutureOption,
        ] {
            let mut live = book.clone();
            let mut now = entry.clone();
            if class == InstrumentClass::Option {
                live["OPEN_INTEREST"] = json!(10);
                live["DELTA"] = json!(0.5);
                now["quote"]["openInterest"] = json!(10);
                now["quote"]["delta"] = json!(0.5);
                now["quote"]["volatility"] = json!(25.0);
            }
            let pairs = [streamed(class, live), quoted(class, now)];
            holds(class, DataProduct::Quotes, &pairs);
        }
        // `$SPX`'s level-one row, shaped as Schwab's: a 100-point band of zero size reads as no book.
        let index = json!({"BID_PRICE": 5950.0, "BID_SIZE": 0, "ASK_PRICE": 6050.0,
            "ASK_SIZE": 0, "LAST_PRICE": 6000.0, "LAST_SIZE": 0, "SECURITY_STATUS": "Normal",
            "CLOSE_PRICE": 5900.0, "NET_CHANGE": 100.0,
            "TRADE_TIME_MILLIS": 1_793_393_263_152_i64, "delayed": false});
        let entry = json!({"realtime": true, "quote": {"lastPrice": 6000.0,
            "closePrice": 5900.0, "netChange": 100.0, "netPercentChange": 1.6949,
            "securityStatus": "Normal", "tradeTime": 1_793_393_263_152_i64}});
        let pairs = [
            streamed(InstrumentClass::Index, index),
            quoted(InstrumentClass::Index, entry),
        ];
        holds(InstrumentClass::Index, DataProduct::Quotes, &pairs);
    }

    /// A future's listing is its `/quotes` entry, read at the top level where `reference`
    /// states the exchange; a root's contracts carry no listing at all.
    #[test]
    fn a_futures_listing_fills_its_class_and_kind() {
        let entry = json!({"assetMainType": "FUTURE", "symbol": "/NQZ26",
            "reference": {"exchange": "XCME", "description": "E-mini Nasdaq 100",
                "futureExpirationDate": 1_797_627_600_000_i64}});
        let body = json!({"/NQZ26": entry});
        let ask = Unit {
            product: DataProduct::Instrument,
            class: InstrumentClass::Future,
            asked: Some("future:NQZ26".parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let one = json!({"rows": future_rows(&ask, &body, NOW)});
        let Rows::Instrument(rows) = typed_rows(
            DataProduct::Instrument,
            &inputs(DataProduct::Instrument, &one)[0],
            NOW,
        ) else {
            panic!("instrument rows");
        };
        assert_eq!(rows.len(), 1);
        holds(InstrumentClass::Future, DataProduct::Instrument, &rows);
        let contracts = json!({"rows": contract_rows("NQ", &body)});
        let Rows::Search(found) = typed_rows(
            DataProduct::Search,
            &inputs(DataProduct::Search, &contracts)[0],
            NOW,
        ) else {
            panic!("search rows");
        };
        assert!(found.is_empty());
        holds(InstrumentClass::Future, DataProduct::Search, &found);
    }

    #[test]
    fn search_and_listing_read_in_their_keys() {
        let listing = json!({"instruments": [{"symbol": "AAPL", "description": "Apple Inc", "cusip": "037833100",
                "exchange": "NASDAQ", "assetType": "EQUITY",
                "fundamental": {"peRatio": 30.1, "symbol": "AAPL"}}]});
        let by_name = json!({"instruments": [
            {"symbol": "AAPL", "description": "Apple Inc"},
            {"symbol": "APLE", "description": "Apple Hospitality"},
        ]});
        let rows = found(&[listing.clone(), by_name], 25);
        assert_eq!(
            rows.iter().map(|r| r["symbol"].clone()).collect::<Vec<_>>(),
            [json!("AAPL"), json!("APLE")]
        );
        let listed = instrument_rows(&listing, NOW);
        assert_eq!(listed[0]["cusip"], "037833100");
    }

    /// A US stock's or ETF's row states Rule 612's ladder, so the route
    /// refuses an off-tick price before Schwab answers it 400; a fund's
    /// states none.
    #[test]
    fn a_stock_listing_states_its_tick_ladder() {
        let asset = |kind: &str| {
            let listing = json!({"instruments": [{"symbol": "AAPL", "assetType": kind}]});
            taji_trading::route::AssetFacts::of(&instrument_rows(&listing, NOW)[0])
        };
        for kind in ["EQUITY", "ETF"] {
            let facts = asset(kind);
            assert!(!facts.on_tick(Decimal::new(120_005, 3)), "{kind}");
            assert!(facts.on_tick(Decimal::new(12_001, 2)), "{kind}");
            assert!(facts.on_tick(Decimal::new(5_001, 4)), "{kind}");
        }
        assert_eq!(asset("MUTUAL_FUND").facts.ticks, None);
    }

    #[test]
    fn a_reference_block_is_the_instrument_rows_flags() {
        let mut listing = json!({"instruments": [{"symbol": "AAPL"}]});
        listing["instruments"][0]["reference"] =
            json!({"isShortable": true, "isHardToBorrow": true});
        let [row] = instrument_rows(&listing, NOW).try_into().unwrap();
        assert_eq!(
            (&row["shortable"], &row["easy_to_borrow"]),
            (&json!(true), &json!(false))
        );
        let [bare] = instrument_rows(&json!({"instruments": [{"symbol": "AAPL"}]}), NOW)
            .try_into()
            .unwrap();
        assert_eq!(
            (&bare["shortable"], &bare["easy_to_borrow"]),
            (&Value::Null, &Value::Null)
        );
    }

    #[test]
    fn the_flags_seat_each_classs_access() {
        let grants = grants_of(&json!({
            "AAPL": {"assetMainType": "EQUITY", "realtime": true},
            "$SPX": {"assetMainType": "INDEX", "realtime": false},
            "/ESZ26": {"assetMainType": "FUTURE", "realtime": false},
            "AAAIX": {"assetMainType": "MUTUAL_FUND", "realtime": true},
        }));
        let access = |class| grants[&class].as_ref().and_then(|g| g.access);
        assert_eq!(grants.len(), 3);
        assert_eq!(access(InstrumentClass::Equity), Some(Access::Realtime));
        assert_eq!(
            access(InstrumentClass::Index),
            Some(Access::Delayed { late_s: 900 })
        );
        assert_eq!(
            access(InstrumentClass::Future),
            Some(Access::Delayed { late_s: 600 })
        );
    }

    /// A NASDAQ book frame, as the streamer test sends it, labeled as the
    /// streamer labels it: one depth frame, a row per priced level.
    #[test]
    fn a_book_frame_is_one_depth_frame() {
        use arrow::array::AsArray;
        let row = crate::stream::label(
            Service::NasdaqBook,
            &json!({"key": "AAPL", "1": 1_715_908_546_000_i64,
                    "2": [{"0": 190.0, "1": 300, "2": 2, "3": [{"0": "NSDQ", "1": 200, "2": 7}]}],
                    "3": [{"0": 190.1, "1": 100, "2": 1, "3": []}]}),
        );
        let ts_init = 1_715_908_546_500_000_000;
        let Some(TickEvent::Batch(batch)) = book_event(&row, ts_init) else {
            panic!("a depth frame");
        };
        assert_eq!(
            batch.schema(),
            taji_plugin::vendor::brokerage::reference::depth::schema()
        );
        let sides: Vec<_> = batch
            .column_by_name("side")
            .unwrap()
            .as_string::<i32>()
            .iter()
            .flatten()
            .collect();
        assert_eq!(sides, ["bid", "ask"]);
        let symbols = batch.column_by_name("symbol").unwrap().as_string::<i32>();
        assert_eq!(symbols.value(0), "AAPL");
        assert_eq!(
            book_event(&json!({"key": "AAPL"}), ts_init),
            None,
            "no level, no frame"
        );
        for class in [InstrumentClass::Equity, InstrumentClass::Option] {
            holds(class, DataProduct::Depth, &rows::depth_rows(&row, ts_init));
        }
    }
}
