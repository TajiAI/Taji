//! Financial Modeling Prep's reads: the bars of stocks, indices, coins and
//! currency pairs off the client the seat files, and their quotes and forming
//! day off FMP's quote row, which states the last regular price and the day's
//! figures and never a book, which its sockets' quotes alone state
//! ([`Source::open_ticks`]). Every other product is read in its own module.

use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::{CostClass, Interval, ProviderCap};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, EquitySession, InstrumentClass, QuoteTick, ReadError, Subject,
};
use taji_plugin::vendor::releases::Role;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start, px};
use taji_plugin::vendor::{
    CHECK_TIMEOUT, Day, Facts, KeyVerdict, Pair, Plan, Pulled, Rows, Seat, Seated, Source, Span,
    TickAsk, TickEvent, TickTx, Unit, VendorError, Words, read, ticks, vendor_error,
};
use tokio::sync::broadcast;

use crate::bars::traded;
use crate::live::{self, FmpStream, Heard};
use crate::{
    Client, FmpError, analysts, calendar, disclosures, economic, lookup, market, provider, spell,
    statements,
};

const EQUITY: InstrumentClass = InstrumentClass::Equity;
const INDEX: InstrumentClass = InstrumentClass::Index;
const CRYPTO: InstrumentClass = InstrumentClass::Crypto;
const FOREX: InstrumentClass = InstrumentClass::Forex;

pub const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (EQUITY, DataProduct::Bars, Span::History),
    (INDEX, DataProduct::Bars, Span::History),
    (CRYPTO, DataProduct::Bars, Span::History),
    (FOREX, DataProduct::Bars, Span::History),
    (EQUITY, DataProduct::Quotes, Span::Now),
    (INDEX, DataProduct::Quotes, Span::Now),
    (CRYPTO, DataProduct::Quotes, Span::Now),
    (FOREX, DataProduct::Quotes, Span::Now),
    (EQUITY, DataProduct::Quotes, Span::Live),
    (CRYPTO, DataProduct::Quotes, Span::Live),
    (FOREX, DataProduct::Quotes, Span::Live),
    (EQUITY, DataProduct::Trades, Span::Live),
    (CRYPTO, DataProduct::Trades, Span::Live),
    (FOREX, DataProduct::Trades, Span::Live),
    (EQUITY, DataProduct::Search, Span::History),
    (EQUITY, DataProduct::Instrument, Span::History),
    (EQUITY, DataProduct::Details, Span::History),
    (EQUITY, DataProduct::Fundamentals, Span::History),
    (EQUITY, DataProduct::Earnings, Span::History),
    (EQUITY, DataProduct::CorporateActions, Span::History),
    (EQUITY, DataProduct::News, Span::History),
    (EQUITY, DataProduct::Screener, Span::History),
    (EQUITY, DataProduct::InsiderTrades, Span::History),
    (EQUITY, DataProduct::PoliticalTrades, Span::History),
    (EQUITY, DataProduct::ExecutiveComp, Span::History),
    (EQUITY, DataProduct::Estimates, Span::History),
    (EQUITY, DataProduct::Ratings, Span::History),
    (EQUITY, DataProduct::Transcripts, Span::History),
    (INDEX, DataProduct::Constituents, Span::Now),
    (EQUITY, DataProduct::Constituents, Span::Now),
];

/// The products it reads without `symbols`, off its calendars, its latest news,
/// the latest disclosures and analysts' latest actions.
const MARKET_WIDE: &[DataProduct] = &[
    DataProduct::Earnings,
    DataProduct::CorporateActions,
    DataProduct::News,
    DataProduct::InsiderTrades,
    DataProduct::PoliticalTrades,
    DataProduct::Ratings,
];

/// What it reads with no class: its IPO and economic calendars.
pub(crate) const UNCLASSED: &[(DataProduct, Span)] = &[
    (DataProduct::Ipos, Span::History),
    (DataProduct::Economic, Span::History),
];

const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Fundamentals, Span::History, "kind"),
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "filter"),
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Screener, Span::History, "market"),
    (DataProduct::Estimates, Span::History, "period"),
    (DataProduct::Transcripts, Span::History, "call"),
];

const DAY_AND_LAST: &[&str] = &["last", "prev_close", "change", "change_pct"];

/// [`DAY_AND_LAST`], and a live quote's book.
const WITH_BOOK: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "last",
    "prev_close",
    "change",
    "change_pct",
];

const WITH_BOOK_AND_VOLUME: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "last",
    "volume",
    "prev_close",
    "change",
    "change_pct",
];

const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (EQUITY, DataProduct::Bars, &[]),
    (INDEX, DataProduct::Bars, &[]),
    (CRYPTO, DataProduct::Bars, &[]),
    (FOREX, DataProduct::Bars, &[]),
    (EQUITY, DataProduct::Quotes, WITH_BOOK_AND_VOLUME),
    (INDEX, DataProduct::Quotes, DAY_AND_LAST),
    (CRYPTO, DataProduct::Quotes, WITH_BOOK_AND_VOLUME),
    (FOREX, DataProduct::Quotes, WITH_BOOK),
    (EQUITY, DataProduct::Trades, &["size"]),
    (CRYPTO, DataProduct::Trades, &["size"]),
    (FOREX, DataProduct::Trades, &["size"]),
    (
        EQUITY,
        DataProduct::Search,
        &["provider", "name", "class", "exchange"],
    ),
    (
        EQUITY,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tradable",
            "listed_date",
        ],
    ),
    (
        EQUITY,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "currency",
            "country",
            "sector",
            "industry",
            "description",
            "ceo",
            "headquarters",
            "employees",
            "homepage",
            "cusip",
            "cik",
            "logo_url",
            "list_date",
            "tradable",
            "market_cap",
            "beta",
            "high_52w",
            "low_52w",
            "dividend_per_share",
        ],
    ),
    (
        EQUITY,
        DataProduct::Fundamentals,
        &["period_end_date", "fiscal_year", "fiscal_quarter", "value"],
    ),
    (
        EQUITY,
        DataProduct::Earnings,
        &[
            "report_date",
            "timing",
            "fiscal_year",
            "fiscal_period",
            "eps_estimate",
            "eps_actual",
            "revenue_estimate",
            "revenue_actual",
            "verified",
        ],
    ),
    (
        EQUITY,
        DataProduct::CorporateActions,
        &[
            "announce_date",
            "ex_date",
            "record_date",
            "pay_date",
            "effective_date",
            "amount",
            "ratio_from",
            "ratio_to",
        ],
    ),
    (
        EQUITY,
        DataProduct::News,
        &["summary", "url", "source", "image_url"],
    ),
    (
        EQUITY,
        DataProduct::Screener,
        &["name", "last", "change", "change_pct", "volume", "list"],
    ),
    (
        EQUITY,
        DataProduct::InsiderTrades,
        &[
            "symbol",
            "filed",
            "insider_cik",
            "insider_role",
            "director",
            "officer",
            "ten_percent",
            "date",
            "kind",
            "security",
            "shares",
            "price",
            "value",
            "owned_after",
            "direct",
            "pct_holdings_change",
            "url",
        ],
    ),
    (
        EQUITY,
        DataProduct::PoliticalTrades,
        &[
            "chamber",
            "symbol",
            "filed",
            "date",
            "kind",
            "asset",
            "amount_min",
            "amount_max",
            "source",
        ],
    ),
    (
        EQUITY,
        DataProduct::ExecutiveComp,
        &[
            "filed",
            "year",
            "title",
            "salary",
            "bonus",
            "stock_awards",
            "option_awards",
            "non_equity",
            "other",
            "total",
        ],
    ),
    (
        EQUITY,
        DataProduct::Estimates,
        &["low", "mean", "high", "analysts"],
    ),
    (
        EQUITY,
        DataProduct::Ratings,
        &[
            "date",
            "analyst",
            "action",
            "grade_from",
            "grade_to",
            "target_to",
            "price_then",
            "url",
        ],
    ),
    (
        EQUITY,
        DataProduct::Transcripts,
        &[
            "fiscal_year",
            "fiscal_quarter",
            "date",
            "turn",
            "speaker",
            "text",
        ],
    ),
    (INDEX, DataProduct::Constituents, &["name"]),
    (EQUITY, DataProduct::Constituents, &["name", "weight"]),
];

static CAP: ProviderCap = ProviderCap {
    classes: &[EQUITY, INDEX, CRYPTO, FOREX],
    intervals: &[
        Interval::OneMinute,
        Interval::FiveMinute,
        Interval::HalfHour,
        Interval::Daily,
    ],
    first: &[],
    // The zone of a coin's and a pair's minutes is unmeasured.
    narrowed: &[(CRYPTO, &[Interval::Daily]), (FOREX, &[Interval::Daily])],
    // Each plan's own reach, unmeasured.
    depth: &[],
    adjustments: &[
        Adjustment::SplitSpinoff,
        Adjustment::Raw,
        Adjustment::SplitDividendSpinoff,
    ],
    volumeless: &[INDEX],
    cost: CostClass::Free,
    rate_per_min: 5,
    native: &[
        (
            EQUITY,
            &[EquitySession::Regular],
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            INDEX,
            &[EquitySession::Regular],
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
    ],
    clip_s: &[],
    basisless: false,
    forms_day: true,
};

/// What FMP declares: daily bars and quotes of stocks, indices, coins and
/// currency pairs, live quotes and trades of all but indices, minutes of
/// stocks and indices, a stock's reference data, the market's calendars, news
/// and screens, insiders' and Congress's disclosures, analysts' estimates and
/// ratings, earnings calls, and three indices' and a fund's members. Its plans
/// gate routes and symbols, not classes, so each is learned off FMP's own
/// refusal.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: Seat::Key { anew: false },
    reads: READS,
    fills: FILLS,
    words: WORDS,
    kinds: statements::KINDS,
    unclassed: UNCLASSED,
    market_wide: MARKET_WIDE,
    hotlists: market::HOTLISTS,
    quote_batch: 100,
    details_from: &[DataProduct::Instrument],
    now_only: &[
        (EQUITY, DataProduct::Search),
        (EQUITY, DataProduct::Instrument),
        (EQUITY, DataProduct::Details),
        (EQUITY, DataProduct::Screener),
        (EQUITY, DataProduct::Estimates),
        // `get/ipos` takes no class and is read as an equity's.
        (EQUITY, DataProduct::Ipos),
    ],
    // A capped answer.
    unranged: &[DataProduct::News],
    rows,
    bars: Some((crate::BARS_FORMAT, bars)),
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    releases: Some(Role::Calendar(economic::HEADLINE)),
    ..Facts::NONE
};

/// One answer's rows, each mapped in its product's module.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Search => Rows::Search(lookup::search_rows(raw, seen)),
        DataProduct::Instrument => Rows::Instrument(lookup::instrument_rows(raw, seen)),
        DataProduct::Details => Rows::Details(lookup::details_rows(raw, seen)),
        DataProduct::Fundamentals => Rows::Fundamentals(statements::rows(raw, seen)),
        DataProduct::Earnings => Rows::Earnings(calendar::earnings_rows(raw, seen)),
        DataProduct::CorporateActions => Rows::CorporateActions(calendar::actions_rows(raw, seen)),
        DataProduct::Ipos => Rows::Ipos(calendar::ipos_rows(raw, seen)),
        DataProduct::News => Rows::News(market::news_rows(raw, seen)),
        DataProduct::Screener => Rows::Screener(market::screener_rows(raw, seen)),
        DataProduct::InsiderTrades => Rows::InsiderTrades(disclosures::insider_rows(raw, seen)),
        DataProduct::PoliticalTrades => {
            Rows::PoliticalTrades(disclosures::political_rows(raw, seen))
        }
        DataProduct::ExecutiveComp => Rows::ExecutiveComp(disclosures::comp_rows(raw, seen)),
        DataProduct::Estimates => Rows::Estimates(analysts::estimates_rows(raw, seen)),
        DataProduct::Ratings => Rows::Ratings(analysts::ratings_rows(raw, seen)),
        DataProduct::Transcripts => Rows::Transcripts(analysts::transcripts_rows(raw, seen)),
        _ => (Facts::NONE.rows)(product, raw, seen),
    }
}

fn bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::parse_bars(format, pages, item, pulled.timeframe, pulled.span)
}

/// Financial Modeling Prep as a [`Source`]: the client over the linked key's
/// login, seated by the hub, which every read goes through.
#[derive(Default)]
pub struct Fmp {
    seated: Mutex<Option<Arc<Client>>>,
    /// The linked login's sockets, one a class it streams, kept across seats
    /// of that login.
    streams: Mutex<Vec<(InstrumentClass, Arc<FmpStream>)>>,
    /// The client a test seats in place of one over the linked key's login.
    held: Option<Arc<Client>>,
    /// The fake vendor a test's source dials; `None` is the vendor.
    at: Option<String>,
}

impl Fmp {
    /// One whose seat is `client`. Tests only.
    #[must_use]
    pub fn over(client: Client) -> Self {
        Self {
            held: Some(Arc::new(client)),
            ..Self::default()
        }
    }

    /// One dialing the fake vendor at `base`. Tests only.
    #[must_use]
    pub fn at(base: &str) -> Self {
        Self {
            at: Some(base.to_string()),
            ..Self::default()
        }
    }

    fn base(&self) -> &str {
        self.at.as_deref().unwrap_or(crate::BASE_URL)
    }

    /// Where `url`, one of [`live::HOSTS`], is dialled.
    fn socket(&self, url: &str) -> String {
        let at = self.at.as_ref();
        at.map_or_else(|| url.into(), |at| at.replacen("http", "ws", 1))
    }

    fn client(&self) -> Result<Arc<Client>, VendorError> {
        (self.seated.lock().unwrap_or_else(PoisonError::into_inner))
            .clone()
            .ok_or(VendorError::NoStoredCredentials)
    }

    /// `login`'s sockets, those held where they are its own; another login's
    /// end.
    fn stream_on(&self, login: Option<Login>) {
        let mut streams = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = |login: &Login| streams.iter().any(|(_, held)| held.same_login(login.id()));
        if login.as_ref().is_some_and(kept) {
            return;
        }
        for (_, old) in streams.drain(..) {
            old.end("fmp: its key was replaced or unlinked");
        }
        if let Some(login) = login {
            streams.extend(live::HOSTS.map(|(class, url)| {
                let stream = FmpStream::new(login.clone(), &self.socket(url));
                (class, Arc::new(stream))
            }));
        }
    }
}

#[taji_plugin::async_trait]
impl Source for Fmp {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// A client over the linked key's login, built anew at each seat, so a
    /// relink's key is the one read and a route the last plan lacked is asked
    /// again.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let login = self.held.is_none().then(|| cx.login(None)).flatten();
        let client = match &self.held {
            Some(held) => Some(held.clone()),
            None => (login.clone()).map(|login| Arc::new(Client::new(login, self.base()))),
        };
        self.stream_on(login);
        (self.seated.lock().unwrap_or_else(PoisonError::into_inner)).clone_from(&client);
        Some(Seated {
            history: Some(client?),
            live: None,
            kept: false,
        })
    }

    /// A key's plan gates routes and symbols, not classes: each is learned off
    /// its 402.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        Some(Plan::new())
    }

    fn error(&self, _item: &Subject, e: BrokerageError) -> VendorError {
        match e {
            BrokerageError::Refused { status: 402, body } => VendorError::PlanRefused(body),
            BrokerageError::Unsupported(words) => VendorError::NoSource(words),
            e => vendor_error(e),
        }
    }

    /// The hosts of the API and the sockets its key is sent to.
    fn hosts(&self) -> Vec<String> {
        let sockets = live::HOSTS.map(|(_, url)| self.socket(url));
        std::iter::once(self.base().to_string())
            .chain(sockets)
            .filter_map(|url| Some(reqwest::Url::parse(&url).ok()?.host_str()?.to_owned()))
            .collect()
    }

    /// AAPL's quote on `login`: `Accepted`, a 429 too, which FMP answers only a
    /// key it knows; `Refused` in FMP's words on a 401; else `Unreachable`.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let client = Client::new(login.clone(), self.base());
        let verdict = match tokio::time::timeout(CHECK_TIMEOUT, client.check()).await {
            Ok(Ok(()) | Err(FmpError::RateLimited { .. })) => KeyVerdict::Accepted,
            Ok(Err(FmpError::Refused(words))) => KeyVerdict::Refused(words),
            _ => KeyVerdict::Unreachable,
        };
        Some((verdict, None))
    }

    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        let client = self.client()?;
        cx.call(quote(&client, item, now)).await
    }

    async fn quotes_now(
        &self,
        cx: &Cx,
        class: InstrumentClass,
        items: &[Subject],
        now: i64,
    ) -> Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError> {
        let client = self.client()?;
        cx.call(quotes(&client, class, items, now)).await
    }

    async fn forming_day(
        &self,
        cx: &Cx,
        item: &Subject,
        open: i64,
    ) -> Result<Option<Day>, VendorError> {
        let client = self.client()?;
        cx.call(forming_day(&client, item, open)).await
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let client = self.client()?;
        cx.call(answer(&client, ask)).await
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::rate_limits()
    }

    /// An item's quotes or trades off its class's socket ([`relay`]).
    fn open_ticks(
        &self,
        cx: &Cx,
        ask: &TickAsk,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        let (class, product, item) = (ask.class, ask.product, ask.asked.key());
        let none = || VendorError::NoSource(format!("fmp streams no {} of {item}", product.wire()));
        if !READS.contains(&(class, product, Span::Live)) {
            return Err(none());
        }
        let symbol = spell(&ask.asked).ok_or_else(none)?;
        let stream = (self
            .streams
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter())
        .find_map(|(of, stream)| (*of == class).then(|| stream.clone()))
        .ok_or(VendorError::NoStoredCredentials)?;
        Ok(cx.spawn(async move {
            let heard = stream.subscribe(&symbol);
            if let Some(end) = relay(heard, (&item, class), product, &tx).await {
                let _ = tx.send(end);
            }
        }))
    }
}

/// `heard` onto `tx` as `symbol`'s `product`, until the socket ends (its end
/// answered) or no consumer is left (`None`).
async fn relay(
    mut heard: broadcast::Receiver<Heard>,
    of: (&str, InstrumentClass),
    product: DataProduct,
    tx: &TickTx,
) -> Option<TickEvent> {
    loop {
        let event = match heard.recv().await {
            Ok(Heard::Tick(frame)) => match tick(of, product, &frame, ticks::now_ns()) {
                Some(event) => event,
                None => continue,
            },
            Ok(Heard::Shut(why)) => TickEvent::Shut(why),
            Ok(Heard::Refused(why)) => return Some(TickEvent::PlanRefused(why)),
            Ok(Heard::Lapsed(why)) => return Some(TickEvent::Lapsed(why)),
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tx.lost(n);
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => {
                return Some(TickEvent::Lapsed("fmp: the socket closed".into()));
            }
        };
        if tx.send(event).is_err() {
            return None;
        }
    }
}

/// One socket frame as `product`'s event, taken at `now` (ns): a trade, which
/// is a quote's last print too, or a quote. FMP does not say whether either is
/// delayed.
fn tick(
    (symbol, class): (&str, InstrumentClass),
    product: DataProduct,
    frame: &Value,
    now: i64,
) -> Option<TickEvent> {
    let (of, at) = ((symbol, class, provider()), (instant(&frame["t"]), now));
    match frame["type"].as_str()? {
        "Q" if product == DataProduct::Quotes => {
            let book = ["bp", "ap", "bs", "as"].map(|key| nonzero(&frame[key]));
            ticks::quote_tick(of, book, at, None).map(TickEvent::Quote)
        }
        "T" => {
            let print = (nonzero(&frame["lp"])?, nonzero(&frame["ls"]));
            ticks::trade_tick(of, print, at, None).map(TickEvent::Trade)
        }
        _ => None,
    }
}

/// A frame's `t` in ns. FMP documents no unit, so its size says it: seconds,
/// ms, µs or ns; any other is no instant.
fn instant(t: &Value) -> Option<i64> {
    let t = t.as_i64()?;
    let unit = match t.checked_ilog10()? {
        9 => 1_000_000_000,
        12 => 1_000_000,
        15 => 1_000,
        18 => 1,
        _ => return None,
    };
    t.checked_mul(unit)
}

/// `ask`'s body, each product read in its module.
///
/// # Errors
/// `NoSource` for a class's product FMP is not asked, unsent; else FMP's
/// refusal.
pub async fn answer(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    match (ask.class, ask.product) {
        (EQUITY, DataProduct::Search) => lookup::search(client, ask).await,
        (EQUITY, DataProduct::Instrument) => lookup::profile(client, ask).await,
        (EQUITY, DataProduct::Fundamentals) => statements::read(client, ask).await,
        (EQUITY, DataProduct::Earnings) => calendar::earnings(client, ask).await,
        (EQUITY, DataProduct::CorporateActions) => calendar::actions(client, ask).await,
        (EQUITY, DataProduct::Ipos) => calendar::ipos(client, ask).await,
        (EQUITY, DataProduct::Economic) => economic::read(client, ask).await,
        (EQUITY, DataProduct::News) => market::news(client, ask).await,
        (EQUITY, DataProduct::Screener) => market::screener(client, ask).await,
        (EQUITY, DataProduct::InsiderTrades) => disclosures::insiders(client, ask).await,
        (EQUITY, DataProduct::PoliticalTrades) => disclosures::political(client, ask).await,
        (EQUITY, DataProduct::ExecutiveComp) => disclosures::comp(client, ask).await,
        (EQUITY, DataProduct::Estimates) => analysts::estimates(client, ask).await,
        (EQUITY, DataProduct::Ratings) => analysts::ratings(client, ask).await,
        (EQUITY, DataProduct::Transcripts) => analysts::transcripts(client, ask).await,
        (INDEX, DataProduct::Constituents) => disclosures::constituents(client, ask).await,
        (EQUITY, DataProduct::Constituents) => disclosures::fund(client, ask).await,
        (_, product) => Err(VendorError::NoSource(format!(
            "fmp reads no {} {}",
            ask.class.wire(),
            product.wire()
        ))),
    }
}

/// `item`'s class and its row off FMP's one-symbol quote; an item it does not
/// spell is `NoSource`, unsent.
async fn quote_row(
    client: &Client,
    item: &Subject,
) -> Result<(InstrumentClass, Option<Value>), VendorError> {
    let (class, symbol) = (item.class().zip(spell(item)))
        .ok_or_else(|| VendorError::NoSource(format!("fmp quotes no {item}")))?;
    Ok((class, client.quote(&symbol).await.map_err(trading)?))
}

async fn quote(client: &Client, item: &Subject, now: i64) -> Result<Pair, VendorError> {
    let (class, row) = quote_row(client, item).await?;
    let row = row.ok_or_else(|| VendorError::NoSource(format!("fmp quotes no {item}")))?;
    Ok(quote_pair((&item.key(), class), &row, now))
}

/// [`day_of`] `item`'s row; `None`, unsent, for a currency pair, whose FMP day
/// is not UTC's.
async fn forming_day(
    client: &Client,
    item: &Subject,
    open: i64,
) -> Result<Option<Day>, VendorError> {
    if item.class() == Some(FOREX) {
        return Ok(None);
    }
    let (class, row) = quote_row(client, item).await?;
    Ok(row.and_then(|row| day_of(class, &row, open)))
}

/// `items`' quotes, each of `class`, off one request: one item on `quote`,
/// which every plan serves, more on `batch-quote`. A plan without the list
/// passes this ask on as `NoSource`: `PlanRefused` would end its one-symbol
/// quotes too, and a request a symbol would spend the free plan's day on a
/// watchlist.
async fn quotes(
    client: &Client,
    class: InstrumentClass,
    items: &[Subject],
    now: i64,
) -> Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError> {
    let spelled: Vec<(String, &Subject)> = (items.iter())
        .filter_map(|item| Some((spell(item)?, item)))
        .collect();
    let symbols: Vec<&str> = spelled.iter().map(|(symbol, _)| symbol.as_str()).collect();
    let rows = match symbols.as_slice() {
        [] => {
            return Err(VendorError::NoSource(format!(
                "fmp quotes none of these {}",
                class.wire()
            )));
        }
        [one] => (client.quote(one).await.map_err(trading)?)
            .into_iter()
            .collect(),
        many => client.quotes(many).await.map_err(one_of)?,
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            let (_, item) = spelled
                .iter()
                .find(|(symbol, _)| row["symbol"] == **symbol)?;
            Some((
                (*item).clone(),
                Ok(quote_pair((&item.key(), class), row, now)),
            ))
        })
        .collect())
}

/// `row` as `symbol`'s last print and the day FMP states beside it. FMP states
/// no book, and not whether it is delayed.
fn quote_pair((symbol, class): (&str, InstrumentClass), row: &Value, now: i64) -> Pair {
    let of = (symbol, class, provider());
    let day = ["previousClose", "change", "changePercentage"].map(|key| px::from_json(&row[key]));
    let quote = QuoteTick::with_day(None, of, day, now, None).map(|quote| QuoteTick {
        volume: px::from_json(&row["volume"]).filter(|_| traded(class)),
        ..quote
    });
    let trade = px::from_json(&row["price"]).and_then(|price| {
        let at = (row["timestamp"].as_i64()).and_then(|s| s.checked_mul(1_000_000_000));
        ticks::trade_tick(of, (price, None), (at, now), None)
    });
    (quote, trade)
}

/// `row`'s day where its `timestamp` falls on the day of the session opening
/// at `open`: before the open its figures are still the day before's.
fn day_of(class: InstrumentClass, row: &Value, open: i64) -> Option<Day> {
    let as_of = row["timestamp"].as_i64()?;
    let time = bar_start(as_of, Timeframe::Daily);
    if time != bar_start(open, Timeframe::Daily) {
        return None;
    }
    let figure = |key: &str| px::from_json(&row[key]);
    Some(Day {
        bar: OHLCV {
            time,
            open: figure("open")?,
            high: figure("dayHigh")?,
            low: figure("dayLow")?,
            close: figure("price")?,
            volume: if traded(class) {
                px::count(crate::ID, figure("volume")?, class == CRYPTO).ok()?
            } else {
                0.into()
            },
            ..OHLCV::default()
        },
        provider: provider(),
        as_of,
    })
}

/// How many of the market's latest an ask naming no `limit` takes.
pub(crate) const LATEST: u32 = 100;

/// The market's latest an ask wants.
pub(crate) fn latest(ask: &Unit) -> u32 {
    (ask.limit.and_then(|limit| u32::try_from(limit).ok())).unwrap_or(LATEST)
}

/// The asked stock as a query names it, `None` for the market.
pub(crate) fn asked(ask: &Unit) -> Result<Option<(&'static str, String)>, VendorError> {
    let Some(item) = &ask.asked else {
        return Ok(None);
    };
    let symbol = spell(item).ok_or_else(|| {
        VendorError::NoSource(format!("fmp: no {} of {item}", ask.product.wire()))
    })?;
    Ok(Some(("symbol", symbol)))
}

/// [`asked`] of a product the market has none of.
pub(crate) fn symbol(ask: &Unit) -> Result<(&'static str, String), VendorError> {
    asked(ask)?.ok_or_else(|| VendorError::Ask(format!("{} needs symbols", ask.product.wire())))
}

/// The New York days of a span, both inclusive: what FMP dates, it states the
/// day of.
pub(crate) struct Days {
    first: Option<NaiveDate>,
    last: Option<NaiveDate>,
}

impl Days {
    pub(crate) fn of(from: Option<i64>, to: Option<i64>) -> Self {
        let day = |at: i64| read::today(at).parse().ok();
        Self {
            first: from.and_then(day),
            last: to.and_then(|to| day(to - 1)),
        }
    }

    pub(crate) fn hold(&self, day: NaiveDate) -> bool {
        self.first.is_none_or(|first| first <= day) && self.last.is_none_or(|last| day <= last)
    }

    /// Whether `rows`, newest first by their `field`, go back past the first
    /// day; with none, any do.
    pub(crate) fn reached(&self, rows: &[Value], field: &str) -> bool {
        self.first.is_none_or(|first| {
            (rows.iter()).any(|row| date(&row[field]).is_some_and(|day| day < first))
        })
    }
}

/// FMP's rows, and the oldest day they state where it may hold older ones.
pub(crate) type Listed = (Vec<Value>, Option<NaiveDate>);

/// `rows`, dated by their `field`, `cut` where FMP may hold older ones.
pub(crate) fn listed((rows, cut): (Vec<Value>, bool), field: &str) -> Listed {
    let oldest = rows.iter().filter_map(|row| date(&row[field])).min();
    (rows, oldest.filter(|_| cut))
}

/// The body of `rows`, those in `days` of pages that go `back` to a day. Pages
/// that stop short of the span's start say so under `error` where the ask states
/// one, and are `NoSource` where they stop short of all of it.
pub(crate) fn listed_body(
    ask: &Unit,
    rows: Vec<Value>,
    back: Option<NaiveDate>,
    days: &Days,
) -> Result<Value, VendorError> {
    let short = back.filter(|back| days.first.is_none_or(|first| first <= *back));
    let short = short.map(|back| format!("fmp: its latest pages go back to {back} alone"));
    let none = rows.is_empty();
    let mut body = json!({ "symbol": ask.symbol(), "rows": rows });
    match short {
        Some(why) if none => return Err(VendorError::NoSource(why)),
        Some(why) if ask.from.is_some() => body["error"] = why.into(),
        _ => {}
    }
    Ok(body)
}

pub(crate) fn now() -> i64 {
    taji_plugin::clock::now().as_second()
}

/// The day a date or a stamp names.
pub(crate) fn date(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.get(..10)?.parse().ok()
}

/// `value` as a figure, FMP's 0 being also its blank.
pub(crate) fn nonzero(value: &Value) -> Option<Decimal> {
    px::from_json(value).filter(|figure| !figure.is_zero())
}

pub(crate) fn body_rows(raw: &Value) -> impl Iterator<Item = &Value> {
    raw["rows"].as_array().into_iter().flatten()
}

/// [`trading`] for one of several routes a product is read off: the plan's
/// refusal of it passes on this ask alone, for `PlanRefused` would end the
/// others' too. The client asks that route no more.
pub(crate) fn one_of(e: FmpError) -> VendorError {
    match e {
        FmpError::PlanRefused(_) => VendorError::NoSource(e.to_string()),
        e => trading(e),
    }
}

/// An FMP refusal as the hub routes it: the plan's and a read FMP holds none
/// of fall through to the next provider, a rate limit holds later calls.
pub(crate) fn trading(e: FmpError) -> VendorError {
    match e {
        FmpError::RateLimited { retry_after_s } => VendorError::RateLimited {
            retry_after_ms: retry_after_s.saturating_mul(1000),
        },
        FmpError::PlanRefused(_) => VendorError::PlanRefused(e.to_string()),
        FmpError::NoSource(_) => VendorError::NoSource(e.to_string()),
        other => VendorError::Vendor(other.to_string()),
    }
}

#[cfg(test)]
mod tests;
