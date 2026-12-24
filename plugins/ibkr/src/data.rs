//! The Gateway's reads besides bars — the point quote, quote and print
//! history, search, the instrument (an equity's, an option's or a future's),
//! the option chain and a dated future's, a root's listed futures, generic
//! ticks (a future's open interest among them), the stat series and the
//! volume histogram, news and Wall Street Horizon events, the scanner, the
//! SMART exchange names, the calendar, the clock and the routes. [`IbkrData`]
//! dials the process's session on the record's Gateway (memoised) before each;
//! the reads themselves take any [`Tws`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ibapi::contracts::tick_types::TickType;
use ibapi::contracts::{
    Contract, ContractDescription, ContractDetails, MarketRule, SecurityType, TagValue,
};
use ibapi::market_data::TradingHours;
use ibapi::market_data::historical::{
    Bar, BarSize, BarTimestamp, Duration as IbDuration, HistogramEntry, TickBidAsk, TickLast,
    WhatToShow,
};
use ibapi::market_data::realtime::TickTypes;
use ibapi::news::{ArticleType, NewsArticleBody, NewsHeadline, NewsProvider};
use ibapi::scanner::{ScannerData, ScannerSubscription};
use ibapi::wsh::{WshEventData, WshMetadata};
use jiff::civil::Date;
use taji_plugin::vendor::brokerage::traits::{VenueClock, VenueRoute};
use taji_plugin::vendor::brokerage::{
    EquitySession, Instrument, InstrumentClass, OptionRight, Subject,
};
use time::OffsetDateTime;

use crate::contract::{
    Magnifier, as_quoted, class_token, contract_of, expiry_field, expiry_of, expiry_text, ib_right,
    ib_symbol, listed_contract, listing, occ_of, occ_symbol, underlying_of,
};
use crate::history::{Pacer, ask_of};
use crate::probe::PROBE_TIMEOUT;
use crate::raw::Secdef;
use crate::{Gateway, Generic, Greeks, IbkrError, Snapshot, Tws};

/// Ticks one historical-ticks request asks for: IB's most.
const PAGE: i32 = 1000;
/// Tick pages one range may take. A range needing more answers these pages
/// `clamped`, which the hub answers and never stores as covering the range.
const MAX_PAGES: usize = 4;

/// Account summary tags.
pub const CONFIG_TAGS: &[&str] = &["AccountType", "DayTradesRemaining", "Leverage", "Cushion"];

/// The instrument whose hours stand for the US equity session.
fn calendar_item() -> Subject {
    Subject::Instrument(Instrument::Equity {
        symbol: "SPY".into(),
    })
}

/// One trading day: `date` `YYYY-MM-DD`, each bound RFC 3339 at the venue's
/// offset. A day off the schedule carries no extended bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarDay {
    pub date: String,
    pub open: String,
    pub close: String,
    pub extended_open: Option<String>,
    pub extended_close: Option<String>,
}

/// The reads above on one Gateway record, as `client_id + offset`.
pub struct IbkrData {
    gateway: Gateway,
    offset: i32,
    /// A test's Gateway: every read goes to it, nothing dials.
    #[cfg(any(test, feature = "fake"))]
    over: Option<Arc<dyn Tws>>,
}

impl IbkrData {
    #[must_use]
    pub fn new(gateway: Gateway, offset: i32) -> Self {
        Self {
            gateway,
            offset,
            #[cfg(any(test, feature = "fake"))]
            over: None,
        }
    }

    /// Reads over `tws` in place of a dialled session.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn over(gateway: Gateway, tws: Arc<dyn Tws>) -> Self {
        Self {
            over: Some(tws),
            ..Self::new(gateway, 0)
        }
    }

    /// The session itself, for the account reads, which take any [`Tws`].
    ///
    /// # Errors
    /// As [`Gateway::session`].
    pub async fn tws(&self) -> Result<Arc<dyn Tws>, IbkrError> {
        #[cfg(any(test, feature = "fake"))]
        if let Some(tws) = &self.over {
            return Ok(tws.clone());
        }
        Ok(self.gateway.session(self.offset).await?)
    }

    /// The snapshot and the names of its exchange letters ([`names_of`]).
    ///
    /// # Errors
    /// As [`quote`].
    pub async fn quote(&self, item: &Subject) -> Result<(Snapshot, Option<Names>), IbkrError> {
        let tws = self.tws().await?;
        let snap = quote(tws.as_ref(), item).await?;
        let names = names_of(tws.as_ref(), &snap).await;
        Ok((snap, names))
    }

    /// # Errors
    /// As [`quotes_between`].
    pub async fn quotes_between(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
    ) -> Result<(Vec<TickBidAsk>, bool), IbkrError> {
        let session = self.gateway.session(self.offset).await?;
        quotes_between(session.as_ref(), &session.pacer(), item, from, to).await
    }

    /// # Errors
    /// As [`quote_tail`].
    pub async fn quote_tail(
        &self,
        item: &Subject,
        to: i64,
        limit: usize,
    ) -> Result<(Vec<TickBidAsk>, bool), IbkrError> {
        let session = self.gateway.session(self.offset).await?;
        quote_tail(session.as_ref(), &session.pacer(), item, to, limit).await
    }

    /// # Errors
    /// As [`trades_between`].
    pub async fn trades_between(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
        session: EquitySession,
    ) -> Result<(Vec<TickLast>, bool), IbkrError> {
        let tws = self.gateway.session(self.offset).await?;
        trades_between(tws.as_ref(), &tws.pacer(), item, from, to, session).await
    }

    /// # Errors
    /// The Gateway's.
    pub async fn search(&self, pattern: &str) -> Result<Vec<ContractDescription>, IbkrError> {
        self.tws()
            .await?
            .matching_symbols(pattern.to_string())
            .await
    }

    /// # Errors
    /// As [`instrument`].
    pub async fn instrument(
        &self,
        item: &Subject,
    ) -> Result<(ContractDetails, Option<MarketRule>, Generic), IbkrError> {
        instrument(self.tws().await?.as_ref(), item).await
    }

    /// `symbol`'s `generic` ticks over [`TICKS_WAIT`], or until each of `done`.
    ///
    /// # Errors
    /// The listing's, or the Gateway's (a refusal IB's notice).
    pub async fn ticks(
        &self,
        item: &Subject,
        generic: &'static [&'static str],
        done: &'static [TickType],
    ) -> Result<Vec<TickTypes>, IbkrError> {
        let tws = self.tws().await?;
        let contract = listed_contract(tws.as_ref(), item).await?;
        tws.market_data_ticks(contract, generic, TICKS_WAIT, done)
            .await
    }

    /// # Errors
    /// As [`stat_bars`].
    pub async fn stat_bars(
        &self,
        item: &Subject,
        what: WhatToShow,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, IbkrError> {
        #[cfg(any(test, feature = "fake"))]
        if let Some(tws) = &self.over {
            return stat_bars(tws.as_ref(), &Pacer::default(), item, what, from, to).await;
        }
        let tws = self.gateway.session(self.offset).await?;
        stat_bars(tws.as_ref(), &tws.pacer(), item, what, from, to).await
    }

    /// # Errors
    /// As [`histogram`].
    pub async fn histogram(
        &self,
        item: &Subject,
        period: BarSize,
    ) -> Result<Vec<HistogramEntry>, IbkrError> {
        histogram(self.tws().await?.as_ref(), item, period).await
    }

    /// # Errors
    /// As [`news`].
    pub async fn news(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
        limit: usize,
    ) -> Result<(Vec<NewsProvider>, Headlines), IbkrError> {
        news(self.tws().await?.as_ref(), item, from, to, limit).await
    }

    /// `symbol`'s open interest, `None` where IB sent none.
    ///
    /// # Errors
    /// The listing's, or the Gateway's.
    pub async fn open_interest(&self, item: &Subject) -> Result<Option<f64>, IbkrError> {
        let tws = self.tws().await?;
        let contract = listed_contract(tws.as_ref(), item).await?;
        open_interest(tws.as_ref(), contract).await
    }

    /// The first `TRADES` IB holds for `symbol`, on extended hours.
    ///
    /// # Errors
    /// The listing's, or the Gateway's.
    pub async fn head_timestamp(&self, item: &Subject) -> Result<OffsetDateTime, IbkrError> {
        let tws = self.tws().await?;
        let contract = listed_contract(tws.as_ref(), item).await?;
        tws.head_timestamp(contract, WhatToShow::Trades, TradingHours::Extended)
            .await
    }
}

/// How long a generic-tick read collects.
pub const TICKS_WAIT: Duration = Duration::from_secs(2);

/// How long the instrument's shortable ticks may take: the whole read lands
/// inside the router's 1.5 s wait on a venue's facts.
const SHORTABLE_WAIT: Duration = Duration::from_secs(1);

/// A future's open interest: generic tick 588, its tick 86; `None` at the
/// timeout or on a refusal.
///
/// # Errors
/// The Gateway's.
pub async fn open_interest(tws: &dyn Tws, contract: Contract) -> Result<Option<f64>, IbkrError> {
    match tws
        .market_data_ticks(
            contract,
            &["588"],
            PROBE_TIMEOUT,
            &[TickType::FuturesOpenInterest],
        )
        .await
    {
        Ok(ticks) => Ok(Generic::of(ticks).get(i32::from(TickType::FuturesOpenInterest))),
        Err(IbkrError::Notice { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

/// `symbol`'s daily `what` bars (`HISTORICAL_VOLATILITY`,
/// `OPTION_IMPLIED_VOLATILITY`, `FEE_RATE`) in `[from, to)`, one request
/// ending at `to`.
///
/// # Errors
/// The listing's, or the Gateway's.
pub async fn stat_bars(
    tws: &dyn Tws,
    pacer: &Pacer,
    item: &Subject,
    what: WhatToShow,
    from: i64,
    to: i64,
) -> Result<Vec<Bar>, IbkrError> {
    let contract = listed_contract(tws, item).await?;
    let days = i32::try_from(((to - from).max(1) + 86_399) / 86_400).unwrap_or(i32::MAX);
    // IB takes at most 365 days as a day count.
    let duration = if days > 365 {
        IbDuration::years((days + 364) / 365)
    } else {
        IbDuration::days(days)
    };
    pacer.pace_ask(
        &contract,
        ask_of(&contract, Some(at(to)?), duration, BarSize::Day, what),
    )?;
    let bars = tws
        .historical_data(
            contract,
            BarSize::Day,
            at(to)?,
            duration,
            what,
            TradingHours::Regular,
        )
        .await?;
    Ok(bars
        .into_iter()
        .filter(|b| (from..to).contains(&bar_utc(b)))
        .collect())
}

/// `symbol`'s volume by price over the `period` (a day, week or month)
/// ending now, regular hours.
///
/// # Errors
/// The listing's, or the Gateway's.
pub async fn histogram(
    tws: &dyn Tws,
    item: &Subject,
    period: BarSize,
) -> Result<Vec<HistogramEntry>, IbkrError> {
    let contract = listed_contract(tws, item).await?;
    tws.histogram(contract, TradingHours::Regular, period).await
}

/// How long one news ask may spend on article bodies, all of them.
pub const BODIES_BUDGET: Duration = Duration::from_secs(10);

/// Events one WSH ask takes.
const WSH_LIMIT: i32 = 100;

/// Headlines, oldest first as IB sent them, each with its body where one
/// landed inside [`BODIES_BUDGET`].
pub type Headlines = Vec<(NewsHeadline, Option<NewsArticleBody>)>;

/// The account's news providers and up to `limit` of `symbol`'s headlines in
/// `[from, to]` from every one of them (IB takes at most 255), then each
/// body in order until [`BODIES_BUDGET`] runs out; a body IB refuses is
/// `None`. No provider is no headline, not an error.
///
/// # Errors
/// The listing's, or the Gateway's.
pub async fn news(
    tws: &dyn Tws,
    item: &Subject,
    from: i64,
    to: i64,
    limit: usize,
) -> Result<(Vec<NewsProvider>, Headlines), IbkrError> {
    let conid = listing(tws, item).await?.contract.contract_id;
    let providers = tws.news_providers().await?;
    if providers.is_empty() || limit == 0 {
        return Ok((providers, Vec::new()));
    }
    let codes = providers.iter().map(|p| p.code.clone()).collect();
    let total = u8::try_from(limit).unwrap_or(u8::MAX);
    let mut articles = tws
        .historical_news(conid, codes, at(from)?, at(to)?, total)
        .await?;
    articles.truncate(limit);
    let mut out: Headlines = articles.into_iter().map(|a| (a, None)).collect();
    let _ = tokio::time::timeout(BODIES_BUDGET, async {
        for (article, body) in &mut out {
            match tws
                .news_article(article.provider_code.clone(), article.article_id.clone())
                .await
            {
                // An article type ibapi does not model was a refused read.
                Ok(read) if matches!(read.article_type, ArticleType::Unknown(_)) => {
                    log::debug!(
                        "ibkr news {}: article type {:?}",
                        article.article_id,
                        read.article_type
                    );
                }
                Ok(read) => *body = Some(read),
                Err(e) => log::debug!("ibkr news {}: {e}", article.article_id),
            }
        }
    })
    .await;
    Ok((providers, out))
}

/// `symbol`'s WSH events by its conid, after the metadata IB requires first.
///
/// # Errors
/// The listing's, or the Gateway's.
pub async fn earnings(
    tws: &dyn Tws,
    item: &Subject,
) -> Result<(WshMetadata, WshEventData), IbkrError> {
    let conid = listing(tws, item).await?.contract.contract_id;
    let metadata = tws.wsh_metadata().await?;
    let events = tws.wsh_events(conid, WSH_LIMIT).await?;
    Ok((metadata, events))
}

/// `scan`, IB's scan code, over `class`'s US listings, `filter` IB's generic
/// filter tags verbatim.
///
/// # Errors
/// `Unsupported` for a class IB is not scanned for here, else the Gateway's
/// (a refused scan is its notice).
pub async fn screener(
    tws: &dyn Tws,
    class: InstrumentClass,
    scan: &str,
    filter: &[(String, String)],
    rows: i32,
) -> Result<Vec<ScannerData>, IbkrError> {
    let (instrument, location) = match class {
        InstrumentClass::Equity => ("STK", "STK.US.MAJOR"),
        InstrumentClass::Index => ("IND", "IND.US"),
        other => {
            return Err(IbkrError::Unsupported(format!(
                "ibkr scans no {}",
                other.wire()
            )));
        }
    };
    // A negative count is IB's own maximum.
    let sub = ScannerSubscription {
        number_of_rows: u16::try_from(rows).ok(),
        location_code: Some(location.into()),
        ..ScannerSubscription::new(instrument, scan)
    };
    let filter = filter
        .iter()
        .map(|(tag, value)| TagValue {
            tag: tag.clone(),
            value: value.clone(),
        })
        .collect();
    tws.scan(sub, filter).await
}

/// Exchange letter → exchange name in one `bbo` alphabet.
pub type Names = BTreeMap<String, String>;

/// Each alphabet's names, asked once per Gateway session: [`forget_names`]
/// empties it when the session is rebuilt.
static NAMES: Mutex<BTreeMap<String, Names>> = Mutex::new(BTreeMap::new());

fn names() -> std::sync::MutexGuard<'static, BTreeMap<String, Names>> {
    NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The names of `bbo`'s letters, off `smart_components` the first time.
///
/// # Errors
/// The Gateway's; a failure is not remembered.
pub async fn exchange_names(tws: &dyn Tws, bbo: &str) -> Result<Names, IbkrError> {
    if let Some(held) = names().get(bbo) {
        return Ok(held.clone());
    }
    let read: Names = tws
        .smart_components(bbo.to_string())
        .await?
        .into_iter()
        .map(|c| (c.exchange_letter, c.exchange))
        .collect();
    names().insert(bbo.to_string(), read.clone());
    Ok(read)
}

/// Empties the names: a rebuilt session may answer another alphabet.
pub fn forget_names() {
    names().clear();
}

/// The names of `snap`'s alphabet, `None` before IB named one; a failed
/// read is an empty map, which keeps every letter as sent.
pub async fn names_of(tws: &dyn Tws, snap: &Snapshot) -> Option<Names> {
    let bbo = snap.bbo.as_deref()?;
    Some(exchange_names(tws, bbo).await.unwrap_or_else(|e| {
        log::debug!("ibkr smart components {bbo}: {e}");
        Names::new()
    }))
}

/// A bar's UTC second: a daily bar's date at midnight.
#[must_use]
pub fn bar_utc(bar: &Bar) -> i64 {
    match bar.date {
        BarTimestamp::Date(d) => d.midnight().assume_utc().unix_timestamp(),
        BarTimestamp::DateTime(t) => t.unix_timestamp(),
    }
}

/// One `reqMktData` snapshot of `symbol`'s one USD listing.
///
/// # Errors
/// The listing's, or the Gateway's.
pub async fn quote(tws: &dyn Tws, item: &Subject) -> Result<Snapshot, IbkrError> {
    let contract = listed_contract(tws, item).await?;
    tws.market_data_snapshot(contract, PROBE_TIMEOUT).await
}

/// Contracts one chain read snapshots at most, counted before the first
/// snapshot: over it the read is refused whole, never cut.
pub const CHAIN_CONTRACTS: usize = 200;

/// The volatility an anchor is priced at where IB's model sent no price.
pub const ANCHOR_VOL: f64 = 0.3;

/// Strikes kept either side of the underlying's last without a strike word.
const NEAR: usize = 10;

/// Snapshots in flight at once, and the gap between batches and between
/// computations: IB takes 50 messages a second.
const BATCH: usize = 10;
const BATCH_GAP: Duration = Duration::from_millis(200);
const COMPUTE_GAP: Duration = Duration::from_millis(20);

/// A `chains` ask's filter words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChainAsk {
    pub expiry: Option<Date>,
    pub expiry_from: Option<Date>,
    pub expiry_to: Option<Date>,
    pub right: Option<OptionRight>,
    pub strike_min: Option<rust_decimal::Decimal>,
    pub strike_max: Option<rust_decimal::Decimal>,
    /// The `n` strikes nearest the underlying's last, in place of the range
    /// and [`NEAR`]; `usize::MAX` keeps every one.
    pub strikes: Option<usize>,
}

impl ChainAsk {
    fn dated(&self) -> bool {
        self.expiry.is_some() || self.expiry_from.is_some() || self.expiry_to.is_some()
    }
}

/// One root's chain on SMART: every listed expiration and strike, and the
/// asked contracts; `refused` each distinct code a contract's snapshot was
/// refused with (354 or 10089 on the first ends the snapshots; a later 101 is
/// the Gateway's lines run out).
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub underlying: String,
    pub conid: i32,
    pub trading_class: String,
    pub multiplier: String,
    pub exchange: String,
    pub expirations: Vec<Date>,
    pub strikes: Vec<f64>,
    pub contracts: Vec<ChainContract>,
    pub underlying_last: Option<f64>,
    pub refused: Vec<i32>,
    /// What the calls behind it answered: the underlying's listing and
    /// snapshot, each option listing asked, and how many of `contracts` were
    /// snapshotted (the first alone where its refusal ends the snapshots).
    pub underlying_contract: Contract,
    pub underlying_snapshot: Option<Snapshot>,
    pub asked: Vec<Contract>,
    pub snapshotted: usize,
}

/// One contract of a chain: its snapshot, its greeks (`model` off the
/// snapshot, else `computed` off its mid), and the price a limit rests
/// against (`mid`, else the `model` price, else `computed` at
/// [`ANCHOR_VOL`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ChainContract {
    pub occ: String,
    pub expiry: Date,
    pub strike: f64,
    pub right: OptionRight,
    pub conid: i32,
    pub contract: Contract,
    pub snapshot: Snapshot,
    pub greeks: Option<Greeks>,
    pub greeks_source: Option<&'static str>,
    pub anchor: Option<f64>,
    pub anchor_source: Option<&'static str>,
    /// The code IB refused this contract's snapshot with, no tick answered.
    pub refused: Option<i32>,
}

/// Both sides quoted: their mid.
#[must_use]
pub fn mid(snap: &Snapshot) -> Option<f64> {
    match (snap.bid, snap.ask) {
        (Some(bid), Some(ask)) if bid > 0.0 && ask > 0.0 => Some(f64::midpoint(bid, ask)),
        _ => None,
    }
}

/// `root`'s chain frame: the SMART row of its class, every listed expiration
/// and strike, and — on an expiry word — the asked contracts, each from one
/// `contract_details` per (expiry, right), unsnapshotted, with the
/// underlying's last from one snapshot.
///
/// # Errors
/// `NotFound` for no SMART row of the class, `Invalid` for an expiry not
/// listed, or the Gateway's.
pub async fn chain_contracts(
    tws: &dyn Tws,
    root: &str,
    ask: &ChainAsk,
) -> Result<Chain, IbkrError> {
    let root = root.trim().to_uppercase();
    let (underlying, kind) = underlying_of(tws, &root).await?;
    let rows = tws
        .option_chain(
            underlying.symbol.as_str().to_string(),
            kind,
            underlying.contract_id,
            String::new(),
        )
        .await?;
    let row = rows
        .iter()
        .find(|r| r.exchange == "SMART" && r.trading_class == root)
        .ok_or_else(|| {
            let mut classes: Vec<&str> = rows.iter().map(|r| r.trading_class.as_str()).collect();
            classes.sort_unstable();
            classes.dedup();
            IbkrError::NotFound(format!(
                "ibkr lists no {root} class on SMART; classes: {}",
                classes.join(", ")
            ))
        })?;
    let mut expirations: Vec<Date> = row
        .expirations
        .iter()
        .filter_map(|d| {
            expiry_of(&Contract {
                last_trade_date_or_contract_month: Some(d.clone()),
                ..Contract::default()
            })
        })
        .collect();
    expirations.sort_unstable();
    let mut strikes = row.strikes.clone();
    strikes.sort_by(f64::total_cmp);
    let mut chain = Chain {
        underlying: root.clone(),
        conid: underlying.contract_id,
        trading_class: row.trading_class.clone(),
        multiplier: row.multiplier.clone(),
        exchange: row.exchange.clone(),
        expirations,
        strikes,
        contracts: Vec::new(),
        underlying_last: None,
        refused: Vec::new(),
        underlying_contract: underlying.clone(),
        underlying_snapshot: None,
        asked: Vec::new(),
        snapshotted: 0,
    };
    if !ask.dated() {
        return Ok(chain);
    }
    let expiries: Vec<Date> = match ask.expiry {
        Some(expiry) if chain.expirations.contains(&expiry) => vec![expiry],
        Some(expiry) => {
            let mut near = chain.expirations.clone();
            near.sort_by_key(|d| (*d - expiry).get_days().abs());
            let near: Vec<String> = near.iter().take(2).map(ToString::to_string).collect();
            return Err(IbkrError::Invalid(format!(
                "expiry {expiry} is not listed for {root}; nearest {}",
                near.join(", ")
            )));
        }
        None => chain
            .expirations
            .iter()
            .copied()
            .filter(|d| ask.expiry_from.is_none_or(|from| *d >= from))
            .filter(|d| ask.expiry_to.is_none_or(|to| *d <= to))
            .collect(),
    };
    let under = tws
        .market_data_snapshot(underlying.clone(), PROBE_TIMEOUT)
        .await?;
    chain.underlying_last = under.last.or_else(|| mid(&under));
    chain.underlying_snapshot = Some(under);
    let rights = ask
        .right
        .map_or_else(|| vec![OptionRight::Call, OptionRight::Put], |r| vec![r]);
    for expiry in expiries {
        for right in &rights {
            let mut asked = Contract {
                symbol: ib_symbol(&root).into(),
                security_type: Some(SecurityType::Option),
                exchange: "SMART".into(),
                currency: "USD".into(),
                last_trade_date_or_contract_month: expiry_field(
                    &expiry.strftime("%Y%m%d").to_string(),
                ),
                right: Some(ib_right(*right)),
                ..Contract::default()
            };
            asked.trading_class.clone_from(&root);
            chain.asked.push(asked.clone());
            let mut listed: Vec<Contract> = tws
                .contract_details(asked)
                .await?
                .into_iter()
                .map(|d| as_quoted(&d))
                .filter(|c| c.trading_class.is_empty() || c.trading_class == root)
                .collect();
            listed.sort_by(|a, b| {
                a.strike
                    .unwrap_or_default()
                    .total_cmp(&b.strike.unwrap_or_default())
            });
            let kept = kept(&listed, ask, chain.underlying_last);
            chain
                .contracts
                .extend(listed[kept].iter().map(|c| ChainContract {
                    occ: occ_of(c).unwrap_or_else(|| {
                        occ_symbol(
                            &root,
                            expiry,
                            rust_decimal::Decimal::try_from(c.strike.unwrap_or_default())
                                .unwrap_or_default(),
                            *right,
                        )
                    }),
                    expiry,
                    strike: c.strike.unwrap_or_default(),
                    right: *right,
                    conid: c.contract_id,
                    contract: c.clone(),
                    snapshot: Snapshot::default(),
                    greeks: None,
                    greeks_source: None,
                    anchor: None,
                    anchor_source: None,
                    refused: None,
                }));
        }
    }
    Ok(chain)
}

/// The strikes an ask keeps of one expiry's sorted listing: its `strikes`
/// nearest `last` (the first without one), else inside `[strike_min,
/// strike_max]`, else the [`NEAR`] either side of `last`, else all.
fn kept(listed: &[Contract], ask: &ChainAsk, last: Option<f64>) -> std::ops::Range<usize> {
    if let Some(n) = ask.strikes {
        let at = last.map_or(0, |last| {
            listed.partition_point(|c| c.strike.unwrap_or_default() < last)
        });
        let to = at
            .saturating_add(n / 2)
            .max(n.min(listed.len()))
            .min(listed.len());
        return to.saturating_sub(n)..to;
    }
    if ask.strike_min.is_some() || ask.strike_max.is_some() {
        let inside = |c: &Contract| {
            // IB states a strike as binary f64.
            let strike = taji_plugin::vendor::types::px::from_f64(c.strike.unwrap_or_default())
                .unwrap_or_default();
            taji_plugin::vendor::strike_inside(strike, ask.strike_min, ask.strike_max)
        };
        let from = listed.iter().position(inside).unwrap_or(listed.len());
        let to = from + listed[from..].iter().take_while(|c| inside(c)).count();
        return from..to;
    }
    let Some(last) = last else {
        return 0..listed.len();
    };
    let at = listed.partition_point(|c| c.strike.unwrap_or_default() < last);
    at.saturating_sub(NEAR)..(at + NEAR).min(listed.len())
}

/// [`chain_contracts`], each contract snapshotted — the first alone, a 354 or
/// 10089 on it ending the snapshots, the rest [`BATCH`] at a time — with its
/// greeks: the snapshot's model, else IB's computation off its mid.
///
/// # Errors
/// As [`chain_contracts`]; `Invalid` for more than [`CHAIN_CONTRACTS`].
pub async fn chain_quotes(tws: &dyn Tws, root: &str, ask: &ChainAsk) -> Result<Chain, IbkrError> {
    let mut chain = chain_contracts(tws, root, ask).await?;
    let count = chain.contracts.len();
    if count > CHAIN_CONTRACTS {
        return Err(IbkrError::Invalid(format!(
            "chain of {count} contracts over the {CHAIN_CONTRACTS} budget; narrow \
             expiry_from/expiry_to, right, strikes"
        )));
    }
    let refused = |snap: &Snapshot| snap.refused.filter(|_| snap.ticks.is_empty());
    let (first, rest) = chain.contracts.split_at_mut(count.min(1));
    let mut stopped = false;
    for c in first.iter_mut() {
        c.snapshot = tws
            .market_data_snapshot(c.contract.clone(), PROBE_TIMEOUT)
            .await?;
        stopped = refused(&c.snapshot).is_some_and(|code| [354, 10089].contains(&code));
    }
    chain.snapshotted = count.min(1);
    if !stopped {
        for batch in rest.chunks_mut(BATCH) {
            tokio::time::sleep(BATCH_GAP).await;
            let snaps = futures_util::future::join_all(
                batch
                    .iter()
                    .map(|c| tws.market_data_snapshot(c.contract.clone(), PROBE_TIMEOUT)),
            )
            .await;
            for (c, snap) in batch.iter_mut().zip(snaps) {
                c.snapshot = snap?;
            }
        }
        chain.snapshotted = count;
    }
    for c in &mut chain.contracts {
        c.refused = refused(&c.snapshot);
    }
    chain.refused = chain.contracts.iter().filter_map(|c| c.refused).collect();
    chain.refused.sort_unstable();
    chain.refused.dedup();
    let last = chain.underlying_last;
    for c in &mut chain.contracts {
        let model = c.snapshot.greeks.filter(Greeks::any);
        (c.greeks, c.greeks_source) = match (model, mid(&c.snapshot), last) {
            (Some(model), ..) => (Some(model), Some("model")),
            (None, Some(mid), Some(last)) => {
                tokio::time::sleep(COMPUTE_GAP).await;
                match tws.implied_volatility(c.contract.clone(), mid, last).await {
                    Ok(computed) => (Some(Greeks::from(&computed)), Some("computed")),
                    Err(e) => {
                        log::debug!("ibkr {}: implied volatility: {e}", c.occ);
                        (None, None)
                    }
                }
            }
            _ => (None, None),
        };
    }
    Ok(chain)
}

/// [`chain_quotes`], each contract also given the price a limit rests against.
///
/// # Errors
/// As [`chain_quotes`].
pub async fn chain(tws: &dyn Tws, root: &str, ask: &ChainAsk) -> Result<Chain, IbkrError> {
    let mut chain = chain_quotes(tws, root, ask).await?;
    let last = chain.underlying_last;
    for c in &mut chain.contracts {
        let mid = mid(&c.snapshot);
        let model = c.snapshot.greeks.filter(Greeks::any);
        let model = model.and_then(|g| g.option_price);
        (c.anchor, c.anchor_source) = match (mid, model, last) {
            (Some(mid), ..) => (Some(mid), Some("mid")),
            (None, Some(model), _) => (Some(model), Some("model")),
            (None, None, Some(last)) => {
                tokio::time::sleep(COMPUTE_GAP).await;
                match tws.option_price(c.contract.clone(), ANCHOR_VOL, last).await {
                    Ok(computed) => (
                        computed.option_price,
                        computed.option_price.map(|_| "computed"),
                    ),
                    Err(e) => {
                        log::debug!("ibkr {}: option price: {e}", c.occ);
                        (None, None)
                    }
                }
            }
            _ => (None, None),
        };
    }
    Ok(chain)
}

/// One listed class of a dated future's options on one expiry, its `multiplier`
/// as IB states it and takes it in an ask.
#[derive(Debug, Clone, PartialEq)]
pub struct FopRow {
    pub trading_class: String,
    pub exchange: String,
    pub expiry: Date,
    pub multiplier: String,
    pub strikes: Vec<f64>,
}

/// A dated future's option chain: one row per (trading class, exchange,
/// expiry), nearest expiry first.
#[derive(Debug, Clone, PartialEq)]
pub struct FopChain {
    pub underlying: String,
    pub conid: i32,
    /// The future's `priceMagnifier`, its options' too; `None` in a frame kept
    /// before it was.
    pub price_magnifier: Option<i32>,
    pub rows: Vec<FopRow>,
}

/// `future`'s listing, then `reqSecDefOptParams` on it with the listing's
/// exchange as IB's `futFopExchange`: the option classes IB lists.
///
/// # Errors
/// `Invalid` for a symbol that is no dated future, the listing's, or the
/// Gateway's.
pub async fn future_option_classes(
    tws: &dyn Tws,
    future: &Subject,
) -> Result<(ContractDetails, Vec<Secdef>), IbkrError> {
    if !matches!(future, Subject::Instrument(Instrument::Future { .. })) {
        return Err(IbkrError::Invalid(format!(
            "a future option chain is asked on a dated future (future:NQZ26), not {future}"
        )));
    }
    let listed = listing(tws, future).await?;
    let contract = &listed.contract;
    let chains = tws
        .option_chain(
            contract.symbol.as_str().to_string(),
            SecurityType::Future,
            contract.contract_id,
            contract.exchange.as_str().to_string(),
        )
        .await?;
    Ok((listed, chains.iter().map(Secdef::from).collect()))
}

/// `future`'s option chain: [`future_option_classes`] as one row per class and
/// expiry.
///
/// # Errors
/// As [`future_option_classes`].
pub async fn future_option_chain(tws: &dyn Tws, future: &Subject) -> Result<FopChain, IbkrError> {
    let (listed, classes) = future_option_classes(tws, future).await?;
    Ok(FopChain {
        underlying: future.key(),
        conid: listed.contract.contract_id,
        price_magnifier: Some(listed.price_magnifier),
        rows: fop_rows(&classes),
    })
}

/// A dated future's option classes `secdef` lists, one row per (trading class,
/// exchange, expiry), nearest expiry first.
#[must_use]
pub fn fop_rows(secdef: &[Secdef]) -> Vec<FopRow> {
    let mut rows: Vec<FopRow> = secdef
        .iter()
        .flat_map(|chain| {
            let mut strikes = chain.strikes.clone();
            strikes.sort_by(f64::total_cmp);
            chain.expirations.iter().filter_map(move |d| {
                Some(FopRow {
                    trading_class: chain.trading_class.clone(),
                    exchange: chain.exchange.clone(),
                    expiry: expiry_of(&Contract {
                        last_trade_date_or_contract_month: Some(d.clone()),
                        ..Contract::default()
                    })?,
                    multiplier: chain.multiplier.clone(),
                    strikes: strikes.clone(),
                })
            })
        })
        .collect();
    rows.sort_by(|a, b| (a.expiry, &a.trading_class).cmp(&(b.expiry, &b.trading_class)));
    rows
}

/// The contracts of a dated future's options a live chain streams: every
/// class listing `ask.expiry` (any within `expiry_from`..`expiry_to` without
/// one), each right asked, the strikes [`kept`] around the future's last. Each
/// is built off the chain's own class, exchange and multiplier, so no contract
/// is looked up one by one; `occ` is its Taji spelling (`NQZ26 C28750`). Beside
/// them, what their multiplier is read by.
///
/// # Errors
/// As [`future_option_chain`]; `Invalid` for an expiry no class lists.
pub async fn future_option_contracts(
    tws: &dyn Tws,
    future: &Subject,
    ask: &ChainAsk,
) -> Result<(Vec<ChainContract>, Magnifier), IbkrError> {
    let chain = future_option_chain(tws, future).await?;
    let details = listing(tws, future).await?;
    let magnifier = Magnifier::of(&details);
    let listed = details.contract;
    let rows: Vec<&FopRow> = chain
        .rows
        .iter()
        .filter(|r| ask.expiry.is_none_or(|e| r.expiry == e))
        .filter(|r| ask.expiry_from.is_none_or(|from| r.expiry >= from))
        .filter(|r| ask.expiry_to.is_none_or(|to| r.expiry <= to))
        .collect();
    if let (Some(expiry), true) = (ask.expiry, rows.is_empty()) {
        let mut near: Vec<Date> = chain.rows.iter().map(|r| r.expiry).collect();
        near.sort_by_key(|d| (*d - expiry).get_days().abs());
        near.dedup();
        let near: Vec<String> = near.iter().take(2).map(ToString::to_string).collect();
        return Err(IbkrError::Invalid(format!(
            "expiry {expiry} is not listed for {}; nearest {}",
            chain.underlying,
            near.join(", ")
        )));
    }
    let bounded = ask.strikes.is_none() && (ask.strike_min.is_some() || ask.strike_max.is_some());
    let last = if bounded || rows.is_empty() {
        None
    } else {
        let snap = tws
            .market_data_snapshot(listed.clone(), PROBE_TIMEOUT)
            .await?;
        snap.last.or_else(|| mid(&snap))
    };
    let rights = ask
        .right
        .map_or_else(|| vec![OptionRight::Call, OptionRight::Put], |r| vec![r]);
    let mut out = Vec::new();
    for row in rows {
        for right in &rights {
            let asked: Vec<Contract> = row
                .strikes
                .iter()
                .map(|strike| Contract {
                    symbol: listed.symbol.clone(),
                    security_type: Some(SecurityType::FuturesOption),
                    last_trade_date_or_contract_month: expiry_field(
                        &row.expiry.strftime("%Y%m%d").to_string(),
                    ),
                    strike: Some(*strike),
                    right: Some(ib_right(*right)),
                    exchange: row.exchange.as_str().into(),
                    currency: listed.currency.clone(),
                    multiplier: row.multiplier.parse().ok(),
                    trading_class: row.trading_class.clone(),
                    ..Contract::default()
                })
                .collect();
            let kept = kept(&asked, ask, last);
            out.extend(asked[kept].iter().map(|c| ChainContract {
                occ: format!(
                    "{} {}{}{}",
                    chain.underlying,
                    if *right == OptionRight::Call {
                        'C'
                    } else {
                        'P'
                    },
                    c.strike.unwrap_or_default(),
                    class_token(c)
                ),
                expiry: row.expiry,
                strike: c.strike.unwrap_or_default(),
                right: *right,
                conid: 0,
                contract: c.clone(),
                snapshot: Snapshot::default(),
                greeks: None,
                greeks_source: None,
                anchor: None,
                anchor_source: None,
                refused: None,
            }));
        }
    }
    Ok((out, magnifier))
}

/// Hours a tick read asks: a future's and its option's are extended (Globex
/// is its one session), and a pair's (PAXOS trades around the clock).
fn tick_hours(item: &Subject, session: EquitySession) -> TradingHours {
    match session {
        _ if matches!(
            item.class(),
            Some(InstrumentClass::Future | InstrumentClass::FutureOption | InstrumentClass::Crypto)
        ) =>
        {
            TradingHours::Extended
        }
        EquitySession::Regular => TradingHours::Regular,
        EquitySession::Extended | EquitySession::H24 | EquitySession::Pre | EquitySession::Post => {
            TradingHours::Extended
        }
    }
}

/// Regular-hours quotes in `[from, to)`, a future's on extended hours.
///
/// # Errors
/// As [`paged`], the listing's, or the Gateway's.
pub async fn quotes_between(
    tws: &dyn Tws,
    pacer: &Pacer,
    item: &Subject,
    from: i64,
    to: i64,
) -> Result<(Vec<TickBidAsk>, bool), IbkrError> {
    let contract = listed_contract(tws, item).await?;
    let hours = tick_hours(item, EquitySession::Regular);
    // IB counts a BID_ASK page as two history requests.
    paged(
        pacer,
        &contract,
        2,
        from,
        to,
        |t: &TickBidAsk| t.time.unix_timestamp(),
        |start| tws.historical_ticks_bid_ask(contract.clone(), start, PAGE, hours),
    )
    .await
}

/// The newest `limit` quotes at or before `to`: one request ending at `to` (IB
/// does not state its end bound inclusive; asking past `to` would let a liquid
/// symbol's quotes after it fill the count), no further pages. IB
/// answers at most [`PAGE`], so a larger `limit` is `clamped`.
///
/// # Errors
/// The listing's, `RateLimited` when the pacing window is full, or the
/// Gateway's.
pub async fn quote_tail(
    tws: &dyn Tws,
    pacer: &Pacer,
    item: &Subject,
    to: i64,
    limit: usize,
) -> Result<(Vec<TickBidAsk>, bool), IbkrError> {
    let contract = listed_contract(tws, item).await?;
    let hours = tick_hours(item, EquitySession::Regular);
    pacer.pace(&contract, 2)?;
    let count = i32::try_from(limit).map_or(PAGE, |n| n.min(PAGE));
    let ticks = tws
        .historical_ticks_bid_ask_ending(contract, at(to)?, count, hours)
        .await?;
    Ok((ticks, limit > PAGE as usize))
}

/// Prints in `[from, to)` in `session`. Off the regular session they are IB's
/// extended hours. A stock's `24h` is SMART's extended tape and the
/// `OVERNIGHT` venue's, in one ascending series. A future's are its listing
/// exchange's. `true` beside the rows when a page limit cut either tape; the
/// series then ends where the first cut one did.
///
/// # Errors
/// As [`paged`], the listing's, or the Gateway's.
pub async fn trades_between(
    tws: &dyn Tws,
    pacer: &Pacer,
    item: &Subject,
    from: i64,
    to: i64,
    session: EquitySession,
) -> Result<(Vec<TickLast>, bool), IbkrError> {
    if session != EquitySession::H24 || item.class() != Some(InstrumentClass::Equity) {
        return trades_on(tws, pacer, item, from, to, session).await;
    }
    let stamp = |t: &TickLast| t.time.unix_timestamp();
    let mut out = Vec::new();
    let mut reach = None::<i64>;
    for tape in [EquitySession::Extended, EquitySession::H24] {
        let (ticks, clamped) = trades_on(tws, pacer, item, from, to, tape).await?;
        if clamped {
            let end = ticks.last().map_or(from, stamp);
            reach = Some(reach.map_or(end, |r| r.min(end)));
        }
        out.extend(ticks);
    }
    out.sort_by_key(stamp);
    if let Some(reach) = reach {
        out.retain(|t| stamp(t) <= reach);
    }
    Ok((out, reach.is_some()))
}

/// [`trades_between`] off the one contract `session` asks ([`contract_of`]).
async fn trades_on(
    tws: &dyn Tws,
    pacer: &Pacer,
    item: &Subject,
    from: i64,
    to: i64,
    session: EquitySession,
) -> Result<(Vec<TickLast>, bool), IbkrError> {
    let mut contract = listed_contract(tws, item).await?;
    let asked = contract_of(item, session)?;
    if item.class() == Some(InstrumentClass::Equity) {
        contract.exchange = asked.exchange;
    }
    let hours = tick_hours(item, session);
    paged(
        pacer,
        &contract,
        1,
        from,
        to,
        |t: &TickLast| t.time.unix_timestamp(),
        |start| tws.historical_ticks_trades(contract.clone(), start, PAGE, hours),
    )
    .await
}

/// Pages of ticks from `from` on, each starting where the last ended and
/// each charged `cost` history requests, until one comes short or reaches `to`. IB
/// stamps a tick by the second, so a full page's last second may continue on
/// the next page: it is dropped and asked again from its start. `true` beside
/// the rows when [`MAX_PAGES`] ended the range before `to`.
///
/// # Errors
/// Unsupported for one second holding a full page (the rest of it cannot be
/// asked); `RateLimited` when the pacing window is full.
async fn paged<T, F: Future<Output = Result<Vec<T>, IbkrError>>>(
    pacer: &Pacer,
    contract: &Contract,
    cost: usize,
    from: i64,
    to: i64,
    stamp: impl Fn(&T) -> i64,
    mut page: impl FnMut(OffsetDateTime) -> F,
) -> Result<(Vec<T>, bool), IbkrError> {
    let mut out = Vec::new();
    let mut start = from;
    for _ in 0..MAX_PAGES {
        pacer.pace(contract, cost)?;
        let mut got = page(at(start)?).await?;
        let full = got.len() >= PAGE as usize;
        let (Some(first), Some(last)) = (got.first().map(&stamp), got.last().map(&stamp)) else {
            return Ok((out, false));
        };
        if full && first == last {
            return Err(IbkrError::Unsupported(format!(
                "more than {PAGE} ticks in the second at {last}; IB pages by the second"
            )));
        }
        let next = if full {
            got.retain(|t| stamp(t) < last);
            last
        } else {
            last + 1
        };
        out.extend(got.into_iter().filter(|t| (from..to).contains(&stamp(t))));
        if !full || next >= to {
            return Ok((out, false));
        }
        start = next;
    }
    Ok((out, true))
}

fn at(unix: i64) -> Result<OffsetDateTime, IbkrError> {
    OffsetDateTime::from_unix_timestamp(unix).map_err(|e| IbkrError::Invalid(e.to_string()))
}

/// `root`'s unexpired USD futures on every exchange IB lists, nearest expiry
/// first. A contract's expiry is `real_expiration_date`, else the date its
/// `last_trade_date_or_contract_month` starts with (IB never decodes
/// `last_trade_date`).
///
/// # Errors
/// `NotFound` when IB lists none in USD, or the Gateway's.
pub async fn future_contracts(
    tws: &dyn Tws,
    root: &str,
) -> Result<Vec<ContractDetails>, IbkrError> {
    let (root, ask) = future_ask(root);
    let listed = tws.contract_details(ask).await?;
    listed_futures(
        listed,
        &root,
        taji_plugin::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .date(),
    )
}

/// `root` as IB lists it (trimmed, upper case) and the ask for every month of
/// it on every exchange.
#[must_use]
pub fn future_ask(root: &str) -> (String, Contract) {
    let root = root.trim().to_uppercase();
    let ask = Contract::futures(root.as_str())
        .any_month()
        .on_exchange("")
        .build();
    (root, ask)
}

/// What [`future_contracts`] keeps of the contracts IB sent for `root`: USD,
/// unexpired on `today`, nearest expiry first.
///
/// # Errors
/// `NotFound` when none is left.
pub fn listed_futures(
    details: Vec<ContractDetails>,
    root: &str,
    today: Date,
) -> Result<Vec<ContractDetails>, IbkrError> {
    let mut listed: Vec<(Date, ContractDetails)> = details
        .into_iter()
        .filter(|d| d.contract.currency.as_str() == "USD")
        .filter_map(|d| Some((future_expiry(&d)?, d)))
        .filter(|(expiry, _)| *expiry >= today)
        .collect();
    if listed.is_empty() {
        return Err(IbkrError::NotFound(format!(
            "ibkr lists no unexpired {root} future in USD"
        )));
    }
    listed.sort_by_key(|(expiry, _)| *expiry);
    Ok(listed.into_iter().map(|(_, d)| d).collect())
}

/// A future's expiry off its details, as [`future_contracts`] reads it.
#[must_use]
pub fn future_expiry(details: &ContractDetails) -> Option<Date> {
    let digits = |s: &str| {
        let d = s.get(..8)?;
        Date::new(
            d[..4].parse().ok()?,
            d[4..6].parse().ok()?,
            d[6..8].parse().ok()?,
        )
        .ok()
    };
    digits(&expiry_text(details.real_expiration_date.as_ref())).or_else(|| {
        digits(&expiry_text(
            details.contract.last_trade_date_or_contract_month.as_ref(),
        ))
    })
}

/// `symbol`'s one USD listing, the price ladder of its first market rule
/// and, on a stock, its shortable ticks (236), asked beside the rule and
/// given [`SHORTABLE_WAIT`]; a refused or silent tick read is no ticks.
///
/// # Errors
/// The listing's, or the Gateway's.
pub async fn instrument(
    tws: &dyn Tws,
    item: &Subject,
) -> Result<(ContractDetails, Option<MarketRule>, Generic), IbkrError> {
    let details = listing(tws, item).await?;
    let rule = async {
        match details.market_rule_ids.first().copied() {
            Some(id) => tws.market_rule(id).await.map(Some),
            None => Ok(None),
        }
    };
    let ticks = async {
        if details.contract.security_type != Some(SecurityType::Stock) {
            return Generic::default();
        }
        let read = tws.market_data_ticks(
            details.contract.clone(),
            &["236"],
            SHORTABLE_WAIT,
            &[TickType::Shortable, TickType::ShortableShares],
        );
        match tokio::time::timeout(SHORTABLE_WAIT, read).await {
            Ok(Ok(ticks)) => Generic::of(ticks),
            _ => Generic::default(),
        }
    };
    let (rule, ticks) = tokio::join!(rule, ticks);
    Ok((details, rule?, ticks))
}

/// The trading days in `[from, to)` (UTC seconds): through today off
/// `reqHistoricalSchedule`, after today off SPY's listed `liquidHours` and
/// `tradingHours`, which IB lists a few weeks ahead. A day neither names is
/// left out.
///
/// # Errors
/// The Gateway's.
pub async fn calendar(
    tws: &dyn Tws,
    from: i64,
    to: i64,
    now: i64,
) -> Result<Vec<CalendarDay>, IbkrError> {
    const DAY: i64 = 86_400;
    let first = from.div_euclid(DAY) * DAY;
    let within = |date: &str| day_utc(date).is_some_and(|d| d >= first && d < to);
    let spy = listing(tws, &calendar_item()).await?;
    // Today is the venue's date: at 21:00 ET UTC has already turned over.
    let today = jiff::Timestamp::from_second(now)
        .and_then(|at| Ok(at.to_zoned_datetime(tz(&spy.time_zone_id)?)))
        .map_err(|e| IbkrError::Invalid(format!("{now} in {}: {e}", spy.time_zone_id)))?
        .date()
        .to_string();
    let tomorrow = day_utc(&today).map_or(now, |d| d + DAY);
    let mut days = Vec::new();
    if first < tomorrow {
        let end = to.min(now);
        let span = (end - first) / DAY + 1;
        // IB states a span past 365 days in years.
        let duration = if span > 365 {
            IbDuration::years(i32::try_from((span + 364) / 365).unwrap_or(i32::MAX))
        } else {
            IbDuration::days(i32::try_from(span).unwrap_or(365))
        };
        let schedule = tws
            .historical_schedules(spy.contract.clone(), duration, at(end)?)
            .await?;
        let zone = schedule.time_zone.as_str();
        for (date, open, close) in grouped(schedule.sessions.iter().map(|s| {
            (
                s.reference.to_string(),
                s.start.unix_timestamp(),
                s.end.unix_timestamp(),
            )
        })) {
            if within(&date) {
                days.push(CalendarDay {
                    open: wall(open, zone)?,
                    close: wall(close, zone)?,
                    date,
                    extended_open: None,
                    extended_close: None,
                });
            }
        }
    }
    if to > tomorrow {
        let zone = spy.time_zone_id.as_str();
        let extended = hours(&spy.trading_hours, zone);
        for (date, open, close) in hours(&spy.liquid_hours, zone) {
            if !within(&date) || day_utc(&date).is_none_or(|d| d < tomorrow) {
                continue;
            }
            let wider = extended.iter().find(|(d, ..)| *d == date);
            days.push(CalendarDay {
                open: wall(open, zone)?,
                close: wall(close, zone)?,
                extended_open: wider.map(|(_, o, _)| wall(*o, zone)).transpose()?,
                extended_close: wider.map(|(_, _, c)| wall(*c, zone)).transpose()?,
                date,
            });
        }
    }
    Ok(days)
}

/// The venue's clock off SPY's `liquidHours` and the Gateway's time: `None`
/// when the hours name no session ahead.
///
/// # Errors
/// The Gateway's.
pub async fn clock(tws: &dyn Tws) -> Result<Option<VenueClock>, IbkrError> {
    let spy = listing(tws, &calendar_item()).await?;
    let now = tws.server_time().await?.unix_timestamp();
    let zone = spy.time_zone_id.as_str();
    let sessions = hours(&spy.liquid_hours, zone);
    let current = sessions
        .iter()
        .find(|(_, open, close)| *open <= now && now < *close);
    let next_open = sessions
        .iter()
        .map(|(_, open, _)| *open)
        .find(|open| *open > now);
    let next_close = match current {
        Some((_, _, close)) => Some(*close),
        None => sessions
            .iter()
            .map(|(_, _, close)| *close)
            .find(|close| *close > now),
    };
    let (Some(next_open), Some(next_close)) = (next_open, next_close) else {
        return Ok(None);
    };
    Ok(Some(VenueClock {
        is_open: current.is_some(),
        next_open: wall(next_open, zone)?,
        next_close: wall(next_close, zone)?,
        asof_utc: now,
    }))
}

/// The exchanges IB lists stock depth for, after `SMART`, its router.
///
/// # Errors
/// The Gateway's.
pub async fn routes(tws: &dyn Tws) -> Result<Vec<VenueRoute>, IbkrError> {
    let mut ids = vec!["SMART".to_string()];
    for row in tws.market_depth_exchanges().await? {
        if row.security_type == Some(SecurityType::Stock) && !ids.contains(&row.exchange) {
            ids.push(row.exchange);
        }
    }
    Ok(ids
        .into_iter()
        .map(|id| VenueRoute {
            name: id.clone(),
            id,
            asset_types: vec!["STK".into()],
        })
        .collect())
}

/// Sessions grouped by date, each date's first open and last close, in date
/// order.
fn grouped(sessions: impl Iterator<Item = (String, i64, i64)>) -> Vec<(String, i64, i64)> {
    let mut out: Vec<(String, i64, i64)> = Vec::new();
    for (date, open, close) in sessions {
        match out.iter_mut().find(|(d, ..)| *d == date) {
            Some((_, o, c)) => {
                *o = (*o).min(open);
                *c = (*c).max(close);
            }
            None => out.push((date, open, close)),
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// IB's hours list — `20260929:0930-20260929:1600`, `20260930:CLOSED`, or the
/// older `20090507:0700-1830,1830-2330` — as `(YYYY-MM-DD, open, close)` per
/// day in `zone`, closed days left out.
fn hours(list: &[String], zone: &str) -> Vec<(String, i64, i64)> {
    let mut sessions = Vec::new();
    for item in list {
        let Some((date, ranges)) = item.trim().split_once(':') else {
            continue;
        };
        for range in ranges.split(',') {
            let Some((open, close)) = range.split_once('-') else {
                continue;
            };
            if let (Some(open), Some(close)) =
                (instant(date, open, zone), instant(date, close, zone))
            {
                sessions.push((dashed(date), open, close));
            }
        }
    }
    grouped(sessions.into_iter())
}

/// IB's zone id as a `TimeZone`. IB sends legacy ids (`US/Eastern`), which
/// Debian 13's `tzdata` no longer ships, so they are mapped to IANA names.
pub(crate) fn tz(zone: &str) -> Result<jiff::tz::TimeZone, jiff::Error> {
    jiff::tz::TimeZone::get(match zone {
        "US/Eastern" | "EST5EDT" => "America/New_York",
        "US/Central" | "CST6CDT" => "America/Chicago",
        "US/Mountain" | "MST7MDT" => "America/Denver",
        "US/Pacific" | "PST8PDT" => "America/Los_Angeles",
        "US/Alaska" => "America/Anchorage",
        "US/Hawaii" => "Pacific/Honolulu",
        other => other,
    })
}

/// `HHMM` on `date`, or `YYYYMMDD:HHMM`, in `zone`, as UTC seconds.
fn instant(date: &str, wall: &str, zone: &str) -> Option<i64> {
    let (date, hhmm) = wall.split_once(':').unwrap_or((date, wall));
    let text = format!("{} {}:{}", dashed(date), hhmm.get(..2)?, hhmm.get(2..4)?);
    let civil: jiff::civil::DateTime = text.parse().ok()?;
    Some(
        civil
            .to_zoned_datetime(tz(zone).ok()?)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// `YYYYMMDD` as `YYYY-MM-DD`.
fn dashed(date: &str) -> String {
    match (date.get(..4), date.get(4..6), date.get(6..8)) {
        (Some(y), Some(m), Some(d)) => format!("{y}-{m}-{d}"),
        _ => date.to_string(),
    }
}

/// `YYYY-MM-DD` as its UTC midnight.
fn day_utc(date: &str) -> Option<i64> {
    let date: jiff::civil::Date = date.parse().ok()?;
    Some(
        date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// UTC seconds as RFC 3339 at `zone`'s offset.
fn wall(unix: i64, zone: &str) -> Result<String, IbkrError> {
    jiff::Timestamp::from_second(unix)
        .and_then(|at| Ok(at.to_zoned_datetime(tz(zone)?)))
        .map(|at| at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
        .map_err(|e| IbkrError::Invalid(format!("{unix} in {zone}: {e}")))
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use ibapi::contracts::Contract;
    use ibapi::market_data::historical::{Schedule, Session, TickAttributeLast};

    use super::*;
    use crate::fake::FakeTws;
    use crate::quarterly::quarterly;

    /// 2026-09-29, a Tuesday, 00:00 UTC.
    const TUE: i64 = 1_790_640_000;
    const DAY: i64 = 86_400;
    const HOUR: i64 = 3_600;

    fn print(t: i64) -> TickLast {
        TickLast {
            time: at(t).unwrap(),
            attributes: TickAttributeLast {
                past_limit: false,
                unreported: false,
            },
            price: 1.0,
            size: 1.0,
            exchange: "NASDAQ".into(),
            special_conditions: String::new(),
        }
    }

    fn future(local: &str, exchange: &str, currency: &str, expiry: &str) -> ContractDetails {
        let mut contract = crate::contract::contract_of(
            &crate::contract::untyped(local).unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        contract.local_symbol = local.into();
        contract.exchange = exchange.into();
        contract.currency = currency.into();
        contract.last_trade_date_or_contract_month = crate::contract::expiry_field(expiry);
        ContractDetails {
            contract,
            real_expiration_date: crate::contract::expiry_field(expiry),
            ..ContractDetails::default()
        }
    }

    /// A root's futures: every exchange asked, USD and unexpired kept,
    /// nearest first; the date field stands in for a missing expiry.
    #[tokio::test]
    async fn a_roots_futures_are_the_unexpired_usd_ones_nearest_first() {
        let fake = FakeTws::default();
        let (next, after) = (quarterly(0), quarterly(1));
        let mut undated = future(&after.id("ES"), "CME", "USD", &after.expiry8());
        undated.real_expiration_date = None;
        fake.details(vec![
            future(&next.id("ES"), "CME", "USD", &next.expiry8()),
            undated,
            future(
                &quarterly(-1).id("ES"),
                "CME",
                "USD",
                &quarterly(-1).expiry8(),
            ),
            future(&next.id("ES"), "EUREX", "EUR", &next.expiry8()),
        ]);
        let rows = future_contracts(&fake, "es").await.unwrap();
        let locals: Vec<&str> = rows
            .iter()
            .map(|d| d.contract.local_symbol.as_str())
            .collect();
        assert_eq!(locals, [next.id("ES"), after.id("ES")]);
        let asked = fake.details_asked.lock().unwrap()[0].clone();
        assert_eq!(
            (
                asked.symbol.as_str(),
                asked.security_type,
                asked.exchange.as_str(),
                crate::contract::expiry_text(asked.last_trade_date_or_contract_month.as_ref())
                    .as_str()
            ),
            ("ES", Some(ibapi::contracts::SecurityType::Future), "", "")
        );
        fake.details(vec![future(
            &quarterly(-1).id("ES"),
            "CME",
            "USD",
            &quarterly(-1).expiry8(),
        )]);
        assert!(matches!(
            future_contracts(&fake, "ES").await,
            Err(IbkrError::NotFound(_))
        ));
    }

    /// A future's ticks are asked on its listing's exchange on extended
    /// hours, in any session.
    #[tokio::test(start_paused = true)]
    async fn a_futures_ticks_ask_its_exchange_on_extended_hours() {
        let fake = FakeTws::default();
        fake.details(vec![future("MNQZ26", "CME", "USD", "20261218")]);
        let pacer = Pacer::default();
        trades_between(
            &fake,
            &pacer,
            &it("future:MNQZ26"),
            TUE,
            TUE + 60,
            EquitySession::Regular,
        )
        .await
        .unwrap();
        quotes_between(&fake, &pacer, &it("future:MNQZ26"), TUE, TUE + 60)
            .await
            .unwrap();
        assert_eq!(
            *fake.tick_asked.lock().unwrap(),
            [
                ("CME".to_string(), TradingHours::Extended),
                ("CME".to_string(), TradingHours::Extended)
            ]
        );
    }

    /// A dated future's chain asks IB on its conid and exchange, one row per
    /// class and expiry, nearest first, strikes ascending; a root alone is
    /// refused before IB is asked.
    #[tokio::test]
    async fn a_future_option_chain_is_asked_on_the_futures_listing() {
        let fake = FakeTws::default();
        let mut nq = future("NQZ26", "CME", "USD", "20261218");
        nq.contract.contract_id = 77;
        fake.details(vec![nq]);
        *fake.chains.lock().unwrap() = vec![
            crate::fake::ChainRow {
                trading_class: "NQ".into(),
                multiplier: "20".into(),
                exchange: "CME".into(),
                expirations: vec!["20261218".into(), "20260918".into()],
                strikes: vec![30_750.0, 30_000.0],
            },
            crate::fake::ChainRow {
                trading_class: "Q1A".into(),
                multiplier: "20".into(),
                exchange: "CME".into(),
                expirations: vec!["20261207".into()],
                strikes: vec![30_500.0],
            },
        ];
        let chain = future_option_chain(&fake, &it("future:nqz26"))
            .await
            .unwrap();
        assert_eq!((chain.underlying.as_str(), chain.conid), ("NQZ26", 77));
        let rows: Vec<(&str, String, &[f64])> = chain
            .rows
            .iter()
            .map(|r| {
                (
                    r.trading_class.as_str(),
                    r.expiry.to_string(),
                    &r.strikes[..],
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("NQ", "2026-09-18".into(), &[30_000.0, 30_750.0][..]),
                ("Q1A", "2026-12-07".into(), &[30_500.0][..]),
                ("NQ", "2026-12-18".into(), &[30_000.0, 30_750.0][..]),
            ]
        );
        assert_eq!(chain.rows[0].multiplier, "20");
        assert_eq!(
            *fake.chains_asked.lock().unwrap(),
            [(
                "NQ".to_string(),
                ibapi::contracts::SecurityType::Future,
                77,
                "CME".to_string()
            )]
        );
        assert!(matches!(
            future_option_chain(&fake, &it("equity:NQ")).await,
            Err(IbkrError::Invalid(_))
        ));
        assert_eq!(fake.chains_asked.lock().unwrap().len(), 1);
    }

    /// A live future-option chain is the class and expiry asked, one built
    /// contract per right and strike inside the filter, spelled as Taji
    /// spells it; an unlisted expiry is refused naming the nearest.
    #[tokio::test]
    async fn a_future_option_chains_contracts_are_built_off_its_rows() {
        let fake = FakeTws::default();
        fake.details(vec![future("NQZ26", "CME", "USD", "20261218")]);
        *fake.chains.lock().unwrap() = vec![
            crate::fake::ChainRow {
                trading_class: "NQ".into(),
                multiplier: "20".into(),
                exchange: "CME".into(),
                expirations: vec!["20261218".into()],
                strikes: vec![28_500.0, 28_750.0, 29_000.0],
            },
            crate::fake::ChainRow {
                trading_class: "Q1A".into(),
                multiplier: "20".into(),
                exchange: "CME".into(),
                expirations: vec!["20261207".into()],
                strikes: vec![28_750.0],
            },
        ];
        let ask = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 18)),
            right: Some(OptionRight::Call),
            strike_min: Some(rust_decimal::Decimal::from(28_750)),
            ..ChainAsk::default()
        };
        let (contracts, _) = future_option_contracts(&fake, &it("future:NQZ26"), &ask)
            .await
            .unwrap();
        let seen: Vec<_> = contracts
            .iter()
            .map(|c| {
                (
                    c.occ.as_str(),
                    c.contract.security_type.clone(),
                    crate::contract::expiry_text(
                        c.contract.last_trade_date_or_contract_month.as_ref(),
                    ),
                    c.contract.exchange.as_str(),
                    crate::contract::multiplier_text(&c.contract),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "NQZ26 C28750",
                    Some(SecurityType::FuturesOption),
                    "20261218".to_string(),
                    "CME",
                    "20".to_string()
                ),
                (
                    "NQZ26 C29000",
                    Some(SecurityType::FuturesOption),
                    "20261218".to_string(),
                    "CME",
                    "20".to_string()
                ),
            ]
        );
        let weekly = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 7)),
            ..ChainAsk::default()
        };
        let (both, _) = future_option_contracts(&fake, &it("future:NQZ26"), &weekly)
            .await
            .unwrap();
        let spelled: Vec<&str> = both.iter().map(|c| c.occ.as_str()).collect();
        assert_eq!(spelled, ["NQZ26 C28750 Q1A", "NQZ26 P28750 Q1A"]);
        let unlisted = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 11)),
            ..ChainAsk::default()
        };
        let Err(IbkrError::Invalid(why)) =
            future_option_contracts(&fake, &it("future:NQZ26"), &unlisted).await
        else {
            panic!("an unlisted expiry is refused")
        };
        assert!(
            why.contains("2026-12-11 is not listed") && why.contains("2026-12-07, 2026-12-18"),
            "{why}"
        );
    }

    /// A future option's quote ticks are asked on extended hours.
    #[tokio::test(start_paused = true)]
    async fn a_future_options_ticks_ask_extended_hours() {
        let fake = FakeTws::default();
        let mut fop = ContractDetails {
            contract: contract_of(&it("future_option:NQZ26 C30750"), EquitySession::Regular)
                .unwrap(),
            ..ContractDetails::default()
        };
        fop.contract.exchange = "CME".into();
        fake.details(vec![fop]);
        quotes_between(
            &fake,
            &Pacer::default(),
            &it("future_option:NQZ26 C30750"),
            TUE,
            TUE + 60,
        )
        .await
        .unwrap();
        assert_eq!(
            *fake.tick_asked.lock().unwrap(),
            [("CME".to_string(), TradingHours::Extended)]
        );
    }

    fn quote_at(t: i64) -> TickBidAsk {
        TickBidAsk {
            time: at(t).unwrap(),
            attributes: ibapi::market_data::historical::TickAttributeBidAsk {
                bid_past_low: false,
                ask_past_high: false,
            },
            price_bid: 200.0,
            price_ask: 200.1,
            size_bid: 0.0,
            size_ask: 0.0,
        }
    }

    /// A tail of one is one request ending the second after `to` for one
    /// tick, and nothing later than `to` is kept; a span's request is still
    /// its start, paged.
    #[tokio::test(start_paused = true)]
    async fn a_quote_tail_is_one_request_ending_at_to_and_a_span_is_unchanged() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        fake.quotes
            .lock()
            .unwrap()
            .extend([vec![quote_at(TUE + 9)], vec![]]);
        let pacer = Pacer::default();
        let (rows, clamped) = quote_tail(&fake, &pacer, &it("equity:SPY"), TUE + 9, 1)
            .await
            .unwrap();
        assert_eq!(
            rows.iter()
                .map(|t| t.time.unix_timestamp())
                .collect::<Vec<_>>(),
            [TUE + 9]
        );
        assert!(!clamped);
        assert_eq!(
            fake.tick_ends
                .lock()
                .unwrap()
                .iter()
                .map(|(e, n)| (e.unix_timestamp(), *n))
                .collect::<Vec<_>>(),
            [(TUE + 9, 1)]
        );
        assert!(starts(&fake).is_empty());
        let (_, clamped) = quote_tail(&fake, &pacer, &it("equity:SPY"), TUE + 9, 5000)
            .await
            .unwrap();
        assert!(clamped);
        assert_eq!(fake.tick_ends.lock().unwrap()[1].1, PAGE);

        quotes_between(&fake, &Pacer::default(), &it("equity:SPY"), TUE, TUE + 60)
            .await
            .unwrap();
        assert_eq!(starts(&fake), [TUE]);
        assert_eq!(fake.tick_ends.lock().unwrap().len(), 2);
    }

    /// `per` prints in each of `seconds` seconds from `from`.
    fn prints(from: i64, seconds: i64, per: usize) -> Vec<TickLast> {
        (from..from + seconds)
            .flat_map(|t| std::iter::repeat_n(t, per).map(print))
            .collect()
    }

    fn spy(liquid: &[&str], trading: &[&str]) -> ContractDetails {
        ContractDetails {
            contract: Contract::stock("SPY").build(),
            time_zone_id: "US/Eastern".into(),
            liquid_hours: liquid.iter().map(|s| (*s).to_string()).collect(),
            trading_hours: trading.iter().map(|s| (*s).to_string()).collect(),
            ..ContractDetails::default()
        }
    }

    const LIQUID: [&str; 5] = [
        "20260928:0930-20260928:1600",
        "20260929:0930-20260929:1600",
        "20260930:CLOSED",
        "20261001:0930-20261001:1300",
        "20261002:0930-20261002:1600",
    ];

    fn starts(fake: &FakeTws) -> Vec<i64> {
        fake.tick_starts
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.unix_timestamp())
            .collect()
    }

    /// A full page's last second is asked again from its start, at once;
    /// nothing at or past `to` is kept, and a page reaching `to` is the last.
    #[tokio::test(start_paused = true)]
    async fn tick_pages_resume_on_the_last_second_and_stop_at_to() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        let t0 = TUE + 13 * HOUR + 30 * 60;
        fake.prints
            .lock()
            .unwrap()
            .extend([prints(t0, 10, 100), prints(t0 + 9, 10, 100)]);
        let began = tokio::time::Instant::now();
        let pacer = Pacer::default();
        let (got, clamped) = trades_between(
            &fake,
            &pacer,
            &it("equity:SPY"),
            t0,
            t0 + 15,
            EquitySession::Regular,
        )
        .await
        .unwrap();
        assert!(!clamped);
        assert_eq!(got.len(), 900 + 600);
        assert!(got.iter().all(|t| t.time.unix_timestamp() < t0 + 15));
        assert_eq!(starts(&fake), [t0, t0 + 9]);
        assert_eq!(began.elapsed(), std::time::Duration::ZERO);
        assert_eq!(pacer.room(), 58, "each page is one history request");
    }

    /// A stock's `24h` prints are SMART's on extended hours and the
    /// `OVERNIGHT` venue's, one ascending series.
    #[tokio::test(start_paused = true)]
    async fn a_24h_tick_read_merges_smart_and_the_overnight_venue() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        let t0 = TUE + 13 * HOUR + 30 * 60;
        fake.prints
            .lock()
            .unwrap()
            .extend([prints(t0, 3, 1), prints(t0 - 10, 2, 1)]);
        let (got, clamped) = trades_between(
            &fake,
            &Pacer::default(),
            &it("equity:SPY"),
            t0 - 100,
            t0 + 100,
            EquitySession::H24,
        )
        .await
        .unwrap();
        assert!(!clamped);
        let times: Vec<i64> = got.iter().map(|t| t.time.unix_timestamp()).collect();
        assert_eq!(times, [t0 - 10, t0 - 9, t0, t0 + 1, t0 + 2]);
        assert_eq!(
            *fake.tick_asked.lock().unwrap(),
            [
                ("SMART".to_string(), TradingHours::Extended),
                ("OVERNIGHT".to_string(), TradingHours::Extended)
            ]
        );
    }

    /// A range past four pages answers the ticks of the four, cut at the
    /// last whole second, and says it was cut: paper's 11:00 ET minute holds
    /// more than 4000 of AAPL's quotes (2026-09-30).
    #[tokio::test(start_paused = true)]
    async fn a_range_past_four_pages_answers_the_four_clamped() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        let t0 = TUE + 13 * HOUR + 30 * 60;
        fake.prints
            .lock()
            .unwrap()
            .extend((0..5).map(|n| prints(t0 + 9 * n, 10, 100)));
        let (got, clamped) = trades_between(
            &fake,
            &Pacer::default(),
            &it("equity:SPY"),
            t0,
            t0 + HOUR,
            EquitySession::Regular,
        )
        .await
        .unwrap();
        assert!(clamped);
        assert_eq!(got.len(), 4 * 900);
        assert!(got.iter().all(|t| t.time.unix_timestamp() < t0 + 36));
        assert_eq!(starts(&fake), [t0, t0 + 9, t0 + 18, t0 + 27]);
    }

    /// One second holding a full page cannot be asked for the rest: refused,
    /// naming the second, never silently short.
    #[tokio::test(start_paused = true)]
    async fn a_second_that_fills_a_page_is_refused() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        let t0 = TUE + 13 * HOUR + 30 * 60;
        fake.prints.lock().unwrap().push_back(prints(t0, 1, 1000));
        let refused = trades_between(
            &fake,
            &Pacer::default(),
            &it("equity:SPY"),
            t0,
            t0 + 60,
            EquitySession::Regular,
        )
        .await
        .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains(&format!("in the second at {t0}")),
            "{refused}"
        );
    }

    #[tokio::test]
    async fn the_clock_reads_the_listed_hours_skipping_a_closed_day() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&LIQUID, &[])]);
        // 10:00 ET Tuesday: open until 16:00, the next open Thursday.
        *fake.now.lock().unwrap() = Some(at(TUE + 14 * HOUR).unwrap());
        let open = clock(&fake).await.unwrap().unwrap();
        assert!(open.is_open);
        assert_eq!(open.next_close, "2026-09-29T16:00:00-04:00");
        assert_eq!(open.next_open, "2026-10-01T09:30:00-04:00");
        assert_eq!(open.asof_utc, TUE + 14 * HOUR);

        // 17:00 ET Tuesday: shut, Thursday's half day next.
        *fake.now.lock().unwrap() = Some(at(TUE + 21 * HOUR).unwrap());
        let shut = clock(&fake).await.unwrap().unwrap();
        assert!(!shut.is_open);
        assert_eq!(shut.next_open, "2026-10-01T09:30:00-04:00");
        assert_eq!(shut.next_close, "2026-10-01T13:00:00-04:00");

        fake.details(vec![spy(&[], &[])]);
        assert_eq!(clock(&fake).await.unwrap(), None);
    }

    /// Through today off the schedule, after it off the listed hours; a closed
    /// day is left out.
    #[tokio::test]
    async fn the_calendar_joins_the_schedule_and_the_listed_hours() {
        let fake = FakeTws::default();
        fake.details(vec![spy(
            &LIQUID,
            &["20260929:0400-20260929:2000", "20261001:0400-20261001:1700"],
        )]);
        let session = |day: i64| Session {
            reference: at(day).unwrap().date(),
            start: at(day + 13 * HOUR + 30 * 60).unwrap(),
            end: at(day + 20 * HOUR).unwrap(),
        };
        *fake.schedule.lock().unwrap() = Some(Schedule {
            start: at(TUE - DAY).unwrap(),
            end: at(TUE + DAY).unwrap(),
            time_zone: "US/Eastern".into(),
            sessions: vec![session(TUE - DAY), session(TUE)],
        });
        let days = calendar(&fake, TUE - DAY + 5, TUE + 4 * DAY, TUE + 14 * HOUR)
            .await
            .unwrap();
        let dates: Vec<&str> = days.iter().map(|d| d.date.as_str()).collect();
        assert_eq!(
            dates,
            ["2026-09-28", "2026-09-29", "2026-10-01", "2026-10-02"]
        );
        assert_eq!(days[1].open, "2026-09-29T09:30:00-04:00");
        assert_eq!(days[1].close, "2026-09-29T16:00:00-04:00");
        assert_eq!(days[1].extended_open, None, "the schedule is regular hours");
        let half = &days[2];
        assert_eq!(half.close, "2026-10-01T13:00:00-04:00");
        assert_eq!(
            half.extended_open.as_deref(),
            Some("2026-10-01T04:00:00-04:00")
        );
        assert_eq!(
            half.extended_close.as_deref(),
            Some("2026-10-01T17:00:00-04:00")
        );
        assert_eq!(days[3].extended_open, None, "no extended hours listed");
    }

    /// At 21:00 ET UTC is already tomorrow; the venue's next session still
    /// lists. A span past a year is asked in years.
    #[tokio::test]
    async fn the_calendar_counts_today_in_the_venues_zone() {
        let fake = FakeTws::default();
        fake.details(vec![spy(
            &["20260929:0930-20260929:1600", "20260930:0930-20260930:1600"],
            &[],
        )]);
        *fake.schedule.lock().unwrap() = Some(Schedule {
            start: at(TUE).unwrap(),
            end: at(TUE + DAY).unwrap(),
            time_zone: "US/Eastern".into(),
            sessions: vec![Session {
                reference: at(TUE).unwrap().date(),
                start: at(TUE + 13 * HOUR + 30 * 60).unwrap(),
                end: at(TUE + 20 * HOUR).unwrap(),
            }],
        });
        let nine_pm = TUE + 25 * HOUR;
        let days = calendar(&fake, TUE, TUE + 3 * DAY, nine_pm).await.unwrap();
        let dates: Vec<&str> = days.iter().map(|d| d.date.as_str()).collect();
        assert_eq!(dates, ["2026-09-29", "2026-09-30"]);

        calendar(&fake, TUE - 400 * DAY, TUE + DAY, TUE + 14 * HOUR)
            .await
            .unwrap();
        let asked = fake.schedule_asked.lock().unwrap().clone();
        assert_eq!(asked, ["2 D", "2 Y"]);
    }

    #[test]
    fn a_legacy_zone_id_reads_as_its_iana_zone() {
        let at = jiff::Timestamp::from_second(0).unwrap();
        for (legacy, iana) in [
            ("US/Eastern", "America/New_York"),
            ("CST6CDT", "America/Chicago"),
        ] {
            assert_eq!(
                at.to_zoned_datetime(tz(legacy).unwrap()).offset(),
                at.in_tz(iana).unwrap().offset()
            );
        }
    }

    #[test]
    fn the_older_hours_format_reads_too() {
        let days = hours(&["20090507:0700-1830,1830-2330".into()], "US/Eastern");
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].0, "2009-05-07");
        assert_eq!(days[0].2 - days[0].1, 16 * HOUR + 30 * 60);
    }

    #[tokio::test]
    async fn routes_are_smart_then_the_stock_depth_exchanges() {
        let fake = FakeTws::default();
        *fake.depth.lock().unwrap() = [
            ("NYSE", "STK"),
            ("ARCA", "STK"),
            ("CME", "FUT"),
            ("NYSE", "STK"),
        ]
        .map(|(e, k)| (e.to_string(), k.to_string()))
        .to_vec();
        let ids: Vec<String> = routes(&fake)
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, ["SMART", "NYSE", "ARCA"]);
    }

    const AAPL: i32 = 100_001;

    /// AAPL on NASDAQ with its SMART rows (AAPL, the adjusted AAPL7) and
    /// one on CBOE; the underlying's last is 200.
    fn aapl_chain(expirations: &[&str], strikes: &[f64]) -> FakeTws {
        let fake = FakeTws::default();
        let mut stock = spy(&[], &[]);
        stock.contract = Contract::stock("AAPL").build();
        stock.contract.contract_id = AAPL;
        fake.details(vec![stock]);
        let row = |class: &str, exchange: &str| crate::fake::ChainRow {
            trading_class: class.into(),
            multiplier: "100".into(),
            exchange: exchange.into(),
            expirations: expirations.iter().map(|d| (*d).to_string()).collect(),
            strikes: strikes.to_vec(),
        };
        *fake.chains.lock().unwrap() = vec![
            row("AAPL", "CBOE"),
            row("AAPL7", "SMART"),
            row("AAPL", "SMART"),
        ];
        fake.snapshots.lock().unwrap().push((
            AAPL,
            Snapshot {
                ticks: vec![68],
                last: Some(200.0),
                ..Snapshot::default()
            },
        ));
        fake
    }

    /// `(conid, strike)` rows of one expiry and right, with IB's local
    /// symbol.
    fn listed(
        fake: &FakeTws,
        symbol: &str,
        class: &str,
        day: &str,
        right: &str,
        rows: &[(i32, f64)],
    ) {
        let details = rows
            .iter()
            .map(|&(conid, strike)| {
                let right = if right == "C" {
                    ibapi::contracts::OptionRight::Call
                } else {
                    ibapi::contracts::OptionRight::Put
                };
                let mut contract = Contract::option(symbol, day.parse().unwrap(), strike, right);
                contract.contract_id = conid;
                contract.trading_class = class.into();
                contract.local_symbol = format!(
                    "{class:<6}{}{}{:08}",
                    &day[2..],
                    right.as_str(),
                    (strike * 1000.0) as u64
                );
                ContractDetails {
                    contract,
                    ..ContractDetails::default()
                }
            })
            .collect();
        fake.option_details
            .lock()
            .unwrap()
            .push((format!("{symbol} {day} {right}"), details));
    }

    fn quoted(bid: f64, ask: f64, greeks: Option<Greeks>) -> Snapshot {
        Snapshot {
            ticks: vec![66, 67],
            bid: Some(bid),
            ask: Some(ask),
            greeks,
            ..Snapshot::default()
        }
    }

    fn model(delta: f64, price: Option<f64>) -> Greeks {
        Greeks {
            iv: Some(0.25),
            delta: Some(delta),
            gamma: Some(0.01),
            vega: Some(0.2),
            theta: Some(-0.05),
            option_price: price,
            underlying_price: Some(200.0),
        }
    }

    /// No expiry word: the SMART row of the asked class, its expirations and
    /// strikes, no contract and no snapshot. SPXW and SPX both list on SMART
    /// under the SPX index; the asked class picks its row; a class not listed
    /// is refused naming those that are.
    #[tokio::test]
    async fn the_asked_class_on_smart_is_the_chain() {
        let fake = aapl_chain(&["20261218", "20261016"], &[210.0, 190.0]);
        let got = chain(&fake, "aapl", &ChainAsk::default()).await.unwrap();
        assert_eq!(got.trading_class, "AAPL");
        assert_eq!(got.exchange, "SMART");
        assert_eq!(got.conid, AAPL);
        assert_eq!(
            got.expirations,
            [
                jiff::civil::date(2026, 10, 16),
                jiff::civil::date(2026, 12, 18)
            ]
        );
        assert_eq!(got.strikes, [190.0, 210.0]);
        assert!(got.contracts.is_empty());
        assert!(fake.snapshot_asked.lock().unwrap().is_empty());

        let fake = FakeTws::default();
        let mut spx = ContractDetails::default();
        spx.contract.contract_id = 100_002;
        fake.details(vec![spx]);
        let row = |class: &str, strikes: Vec<f64>| crate::fake::ChainRow {
            trading_class: class.into(),
            multiplier: "100".into(),
            exchange: "SMART".into(),
            expirations: vec!["20261218".into()],
            strikes,
        };
        *fake.chains.lock().unwrap() = vec![row("SPX", vec![5000.0]), row("SPXW", vec![5005.0])];
        let weekly = chain(&fake, "SPXW", &ChainAsk::default()).await.unwrap();
        assert_eq!(
            (weekly.trading_class.as_str(), weekly.strikes[0]),
            ("SPXW", 5005.0)
        );
        let monthly = chain(&fake, "SPX", &ChainAsk::default()).await.unwrap();
        assert_eq!(monthly.strikes, [5000.0]);
        let refused = chain(&fake, "XSP", &ChainAsk::default()).await.unwrap_err();
        assert_eq!(
            refused.to_string(),
            "ibkr lists no XSP class on SMART; classes: SPX, SPXW"
        );
    }

    /// Greeks off the model, else computed off the mid, else none; the anchor
    /// the mid, else the model price, else computed at 0.3 vol; a dead strike
    /// is an empty snapshot, never the chain's error.
    #[tokio::test(start_paused = true)]
    async fn each_contract_carries_its_greeks_and_anchor_by_source() {
        let fake = aapl_chain(&["20261218"], &[195.0, 200.0, 205.0, 210.0]);
        listed(
            &fake,
            "AAPL",
            "AAPL",
            "20261218",
            "C",
            &[(11, 195.0), (12, 200.0), (13, 205.0), (14, 210.0)],
        );
        fake.snapshots.lock().unwrap().extend([
            (11, quoted(6.0, 6.5, Some(model(0.6, Some(6.1))))),
            (12, quoted(3.0, 3.5, None)),
            (
                13,
                Snapshot {
                    ticks: vec![83],
                    greeks: Some(model(0.3, Some(1.5))),
                    ..Snapshot::default()
                },
            ),
        ]);
        *fake.computed.lock().unwrap() = Some(model(0.45, Some(0.9)));
        let ask = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 18)),
            right: Some(OptionRight::Call),
            ..ChainAsk::default()
        };
        let got = chain(&fake, "AAPL", &ask).await.unwrap();
        assert_eq!(got.underlying_last, Some(200.0));
        let seen: Vec<_> = got
            .contracts
            .iter()
            .map(|c| {
                (
                    c.occ.as_str(),
                    c.greeks_source,
                    c.greeks.and_then(|g| g.delta),
                    c.anchor_source,
                    c.anchor,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "AAPL261218C00195000",
                    Some("model"),
                    Some(0.6),
                    Some("mid"),
                    Some(6.25)
                ),
                (
                    "AAPL261218C00200000",
                    Some("computed"),
                    Some(0.45),
                    Some("mid"),
                    Some(3.25)
                ),
                (
                    "AAPL261218C00205000",
                    Some("model"),
                    Some(0.3),
                    Some("model"),
                    Some(1.5)
                ),
                (
                    "AAPL261218C00210000",
                    None,
                    None,
                    Some("computed"),
                    Some(0.9)
                ),
            ]
        );
        assert!(got.contracts[3].snapshot.ticks.is_empty(), "a dead strike");
        assert_eq!(
            *fake.computed_asked.lock().unwrap(),
            ["iv 12 3.25 200", "price 14 0.3 200"]
        );
        assert_eq!(*fake.snapshot_asked.lock().unwrap(), [AAPL, 11, 12, 13, 14]);
        let asked = fake.details_asked.lock().unwrap().clone();
        let opt = asked.last().unwrap();
        assert_eq!(
            (
                opt.strike,
                opt.trading_class.as_str(),
                crate::contract::expiry_text(opt.last_trade_date_or_contract_month.as_ref())
                    .as_str()
            ),
            (None, "AAPL", "20261218"),
            "one details ask per expiry and right, the strike unset"
        );
    }

    /// Without a strike word, the 10 strikes either side of the last; with
    /// one, the strikes inside it.
    #[tokio::test(start_paused = true)]
    async fn the_strikes_kept_are_near_the_last_or_inside_the_words() {
        let strikes: Vec<(i32, f64)> = (0..41)
            .map(|n| (100 + n, 100.0 + 5.0 * f64::from(n)))
            .collect();
        let fake = aapl_chain(&["20261218"], &[]);
        listed(&fake, "AAPL", "AAPL", "20261218", "P", &strikes);
        *fake.snapshot.lock().unwrap() = Some(quoted(1.0, 1.1, None));
        let ask = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 18)),
            right: Some(OptionRight::Put),
            ..ChainAsk::default()
        };
        let near = chain(&fake, "AAPL", &ask).await.unwrap();
        let kept: Vec<f64> = near.contracts.iter().map(|c| c.strike).collect();
        assert_eq!(kept.len(), 20);
        assert_eq!((kept[0], kept[19]), (150.0, 245.0));
        let inside = chain(
            &fake,
            "AAPL",
            &ChainAsk {
                strike_min: Some(rust_decimal::Decimal::from(290)),
                strike_max: Some(rust_decimal::Decimal::from(1000)),
                ..ask
            },
        )
        .await
        .unwrap();
        let kept: Vec<f64> = inside.contracts.iter().map(|c| c.strike).collect();
        assert_eq!(kept, [290.0, 295.0, 300.0]);
    }

    /// A range asks one details request per listed expiry inside it and per
    /// right; an expiry not listed is refused naming the two nearest.
    #[tokio::test(start_paused = true)]
    async fn an_expiry_range_asks_each_listed_expiry_inside_it() {
        let fake = aapl_chain(&["20261016", "20261120", "20261218"], &[]);
        for day in ["20261016", "20261120", "20261218"] {
            for right in ["C", "P"] {
                listed(&fake, "AAPL", "AAPL", day, right, &[(1, 200.0)]);
            }
        }
        *fake.snapshot.lock().unwrap() = Some(quoted(1.0, 1.1, Some(model(0.5, None))));
        let ask = ChainAsk {
            expiry_from: Some(jiff::civil::date(2026, 11, 1)),
            expiry_to: Some(jiff::civil::date(2026, 12, 31)),
            ..ChainAsk::default()
        };
        let range = chain(&fake, "AAPL", &ask).await.unwrap();
        let occs: Vec<&str> = range.contracts.iter().map(|c| c.occ.as_str()).collect();
        assert_eq!(
            occs,
            [
                "AAPL261120C00200000",
                "AAPL261120P00200000",
                "AAPL261218C00200000",
                "AAPL261218P00200000"
            ]
        );
        let refused = chain(
            &fake,
            "AAPL",
            &ChainAsk {
                expiry: Some(jiff::civil::date(2026, 11, 13)),
                ..ChainAsk::default()
            },
        )
        .await
        .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "expiry 2026-11-13 is not listed for AAPL; nearest 2026-11-20, 2026-10-16"
        );
    }

    /// Over the budget is refused whole by name before any contract's
    /// snapshot; a 354 on the first contract ends the snapshots.
    #[tokio::test(start_paused = true)]
    async fn the_budget_and_a_refused_first_contract_stop_the_snapshots() {
        let fake = aapl_chain(&["20261218"], &[]);
        let many: Vec<(i32, f64)> = (0..201).map(|n| (n, 1.0 + f64::from(n))).collect();
        listed(&fake, "AAPL", "AAPL", "20261218", "C", &many);
        let ask = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 18)),
            right: Some(OptionRight::Call),
            strike_min: Some(rust_decimal::Decimal::ONE),
            ..ChainAsk::default()
        };
        let over = chain(&fake, "AAPL", &ask).await.unwrap_err();
        assert_eq!(
            over.to_string(),
            "chain of 201 contracts over the 200 budget; narrow expiry_from/expiry_to, right, \
             strikes"
        );
        assert_eq!(
            *fake.snapshot_asked.lock().unwrap(),
            [AAPL],
            "the underlying alone"
        );

        let fake = aapl_chain(&["20261218"], &[]);
        listed(&fake, "AAPL", "AAPL", "20261218", "C", &many[..30]);
        *fake.snapshot.lock().unwrap() = Some(Snapshot {
            refused: Some(354),
            ..Snapshot::default()
        });
        let refused = chain(&fake, "AAPL", &ask).await.unwrap();
        assert_eq!(refused.refused, [354]);
        assert_eq!(refused.contracts.len(), 30);
        assert_eq!(*fake.snapshot_asked.lock().unwrap(), [AAPL, 0]);
    }

    /// A model computation with no value in it is no model: the greeks are
    /// computed off the mid.
    #[tokio::test(start_paused = true)]
    async fn an_empty_model_falls_back_to_computed() {
        let fake = aapl_chain(&["20261218"], &[]);
        listed(&fake, "AAPL", "AAPL", "20261218", "C", &[(1, 200.0)]);
        let empty = Greeks {
            iv: None,
            delta: None,
            gamma: None,
            vega: None,
            theta: None,
            option_price: None,
            underlying_price: None,
        };
        fake.snapshots
            .lock()
            .unwrap()
            .push((1, quoted(3.0, 3.5, Some(empty))));
        *fake.computed.lock().unwrap() = Some(model(0.45, Some(0.9)));
        let ask = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 18)),
            right: Some(OptionRight::Call),
            ..ChainAsk::default()
        };
        let got = chain(&fake, "AAPL", &ask).await.unwrap();
        let c = &got.contracts[0];
        assert_eq!(
            (c.greeks_source, c.greeks.and_then(|g| g.delta)),
            (Some("computed"), Some(0.45))
        );
    }

    /// A contract refused after the first (101: the Gateway's lines run out)
    /// carries its code, and the chain lists each distinct one.
    #[tokio::test(start_paused = true)]
    async fn a_later_refusal_is_on_its_contract_and_the_chain() {
        let fake = aapl_chain(&["20261218"], &[]);
        listed(
            &fake,
            "AAPL",
            "AAPL",
            "20261218",
            "C",
            &[(1, 190.0), (2, 200.0), (3, 210.0)],
        );
        let lines_out = Snapshot {
            refused: Some(101),
            ..Snapshot::default()
        };
        fake.snapshots.lock().unwrap().extend([
            (1, quoted(1.0, 1.1, None)),
            (2, lines_out.clone()),
            (3, lines_out),
        ]);
        let ask = ChainAsk {
            expiry: Some(jiff::civil::date(2026, 12, 18)),
            right: Some(OptionRight::Call),
            ..ChainAsk::default()
        };
        let got = chain(&fake, "AAPL", &ask).await.unwrap();
        assert_eq!(got.refused, [101]);
        let each: Vec<_> = got.contracts.iter().map(|c| c.refused).collect();
        assert_eq!(each, [None, Some(101), Some(101)]);
    }

    /// Option tick history asks the OPT contract, paced as an equity's.
    #[tokio::test(start_paused = true)]
    async fn option_prints_page_on_the_opt_contract() {
        let fake = FakeTws::default();
        let row = ContractDetails {
            contract: contract_of(&it("option:AAPL261218C00330000"), EquitySession::Regular)
                .unwrap(),
            ..ContractDetails::default()
        };
        fake.details(vec![row]);
        let t0 = TUE + 15 * HOUR;
        fake.prints.lock().unwrap().push_back(prints(t0, 3, 1));
        let (got, _) = trades_between(
            &fake,
            &Pacer::default(),
            &it("option:AAPL 261218C330"),
            t0,
            t0 + 60,
            EquitySession::Regular,
        )
        .await
        .unwrap();
        assert_eq!(got.len(), 3);
        let asked = fake.details_asked.lock().unwrap().clone();
        assert_eq!(
            asked[0].security_type,
            Some(ibapi::contracts::SecurityType::Option)
        );
    }

    #[tokio::test]
    async fn an_instrument_carries_its_first_rules_ladder() {
        let fake = FakeTws::default();
        let mut details = spy(&[], &[]);
        details.market_rule_ids = vec![26, 239];
        fake.details(vec![details]);
        *fake.rule.lock().unwrap() = vec![(0.0, 0.01)];
        *fake.generic.lock().unwrap() = vec![TickTypes::Generic(
            ibapi::market_data::realtime::TickGeneric {
                tick_type: TickType::Shortable,
                value: 3.0,
            },
        )];
        let (_, rule, ticks) = instrument(&fake, &it("equity:SPY")).await.unwrap();
        let rule = rule.unwrap();
        assert_eq!(rule.market_rule_id, 26);
        assert_eq!(rule.price_increments[0].increment, 0.01);
        assert_eq!(ticks.get(46), Some(3.0));
        assert_eq!(*fake.streams.lock().unwrap(), ["market_data_ticks SPY 236"]);
    }

    #[tokio::test]
    async fn open_interest_is_tick_86_of_generic_588() {
        let fake = FakeTws::default();
        *fake.generic.lock().unwrap() =
            vec![TickTypes::Size(ibapi::market_data::realtime::TickSize {
                tick_type: TickType::FuturesOpenInterest,
                size: 2_150_000.0,
            })];
        let es = Contract::futures("ES").any_month().build();
        assert_eq!(
            open_interest(&fake, es.clone()).await.unwrap(),
            Some(2_150_000.0)
        );
        assert_eq!(open_interest(&fake, es).await.unwrap(), None, "none sent");
        assert_eq!(fake.streams.lock().unwrap()[0], "market_data_ticks ES 588");
    }

    #[tokio::test]
    async fn a_histogram_asks_its_period_on_the_listing() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        *fake.histogram.lock().unwrap() = vec![HistogramEntry {
            price: 660.5,
            size: Some(1200.0),
        }];
        let rows = histogram(&fake, &it("equity:SPY"), BarSize::Week)
            .await
            .unwrap();
        assert_eq!(rows[0].size, Some(1200.0));
        assert_eq!(*fake.histogram_asked.lock().unwrap(), ["SPY Week"]);
    }

    /// The stat series is one daily request ending at `to`, cut to the range.
    #[tokio::test]
    async fn stat_bars_ask_one_daily_window_and_keep_the_range() {
        let fake = FakeTws::default();
        fake.details(vec![spy(&[], &[])]);
        let day = |t: i64| Bar {
            date: BarTimestamp::Date(OffsetDateTime::from_unix_timestamp(t).unwrap().date()),
            open: 0.2,
            high: 0.3,
            low: 0.1,
            close: 0.25,
            volume: Some(0.0),
            wap: Some(0.0),
            count: Some(0),
        };
        fake.pages
            .lock()
            .unwrap()
            .push_back(Ok(vec![day(TUE - DAY), day(TUE), day(TUE + DAY)]));
        let bars = stat_bars(
            &fake,
            &Pacer::default(),
            &it("equity:SPY"),
            WhatToShow::FeeRate,
            TUE,
            TUE + DAY,
        )
        .await
        .unwrap();
        assert_eq!(bars.iter().map(bar_utc).collect::<Vec<_>>(), [TUE]);
        let asked = fake.asked.lock().unwrap()[0].clone();
        assert_eq!(asked.what, WhatToShow::FeeRate);
        assert_eq!(asked.size, BarSize::Day);
        assert_eq!(asked.duration.to_string(), "1 D");
        assert_eq!(
            asked.end,
            Some(OffsetDateTime::from_unix_timestamp(TUE + DAY).unwrap())
        );
    }

    fn aapl() -> ContractDetails {
        let mut contract = Contract::stock("AAPL").build();
        contract.contract_id = 100_001;
        ContractDetails {
            contract,
            ..ContractDetails::default()
        }
    }

    fn headline(code: &str, id: &str, t: i64) -> NewsHeadline {
        NewsHeadline {
            time: Some(at(t).unwrap()),
            provider_code: code.into(),
            article_id: id.into(),
            headline: format!("headline {id}"),
            extra_data: None,
        }
    }

    fn body(kind: ibapi::news::ArticleType, text: &str) -> NewsArticleBody {
        NewsArticleBody {
            article_type: kind,
            article_text: text.into(),
        }
    }

    /// Every provider's code is asked on the listing's conid, `total` capped
    /// at IB's 255 and the answer cut to `limit`; each body is read in order.
    #[tokio::test]
    async fn news_asks_every_provider_and_reads_each_body() {
        use ibapi::news::ArticleType;
        let fake = FakeTws::default();
        fake.details(vec![aapl()]);
        *fake.providers.lock().unwrap() = vec![
            NewsProvider {
                code: "BRFG".into(),
                name: "Briefing.com".into(),
            },
            NewsProvider {
                code: "DJNL".into(),
                name: "Dow Jones".into(),
            },
        ];
        *fake.articles.lock().unwrap() = vec![
            headline("BRFG", "a", TUE),
            headline("DJNL", "b", TUE + 60),
            headline("BRFG", "c", TUE + 120),
        ];
        *fake.bodies.lock().unwrap() = BTreeMap::from([
            (
                ("BRFG".into(), "a".into()),
                body(ArticleType::Text, "<p>text</p>"),
            ),
            (
                ("DJNL".into(), "b".into()),
                body(ArticleType::Binary, "JVBE"),
            ),
            (("BRFG".into(), "c".into()), body(ArticleType::Text, "more")),
        ]);
        let (providers, rows) = news(&fake, &it("equity:AAPL"), TUE, TUE + DAY, 300)
            .await
            .unwrap();
        assert_eq!(providers.len(), 2);
        assert_eq!(
            *fake.news_asked.lock().unwrap(),
            [(100_001, vec!["BRFG".to_string(), "DJNL".to_string()], 255)]
        );
        let bodies: Vec<Option<&str>> = rows
            .iter()
            .map(|(_, b)| b.as_ref().map(|b| b.article_text.as_str()))
            .collect();
        assert_eq!(bodies, [Some("<p>text</p>"), Some("JVBE"), Some("more")]);
        let (_, rows) = news(&fake, &it("equity:AAPL"), TUE, TUE + DAY, 2)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2, "cut to limit");
        assert_eq!(fake.news_asked.lock().unwrap()[1].2, 2);
    }

    /// One 10 s budget for every body: a Gateway that never answers one
    /// leaves it and every later row without a body.
    #[tokio::test(start_paused = true)]
    async fn news_bodies_share_one_budget() {
        use ibapi::news::ArticleType;
        let fake = FakeTws::default();
        fake.details(vec![aapl()]);
        *fake.providers.lock().unwrap() = vec![NewsProvider {
            code: "BRFG".into(),
            name: "Briefing.com".into(),
        }];
        *fake.articles.lock().unwrap() = vec![
            headline("BRFG", "a", TUE),
            headline("BRFG", "slow", TUE + 60),
            headline("BRFG", "c", TUE + 120),
        ];
        *fake.bodies.lock().unwrap() = BTreeMap::from([
            (("BRFG".into(), "a".into()), body(ArticleType::Text, "a")),
            (("BRFG".into(), "c".into()), body(ArticleType::Text, "c")),
        ]);
        let start = tokio::time::Instant::now();
        let (_, rows) = news(&fake, &it("equity:AAPL"), TUE, TUE + DAY, 10)
            .await
            .unwrap();
        assert_eq!(start.elapsed(), BODIES_BUDGET);
        let landed: Vec<bool> = rows.iter().map(|(_, b)| b.is_some()).collect();
        assert_eq!(landed, [true, false, false]);
    }

    /// An account with no news subscription lists no provider: no headline
    /// is asked and none answers.
    #[tokio::test]
    async fn no_provider_is_no_news() {
        let fake = FakeTws::default();
        fake.details(vec![aapl()]);
        let (providers, rows) = news(&fake, &it("equity:AAPL"), TUE, TUE + DAY, 10)
            .await
            .unwrap();
        assert!(providers.is_empty() && rows.is_empty());
        assert!(fake.news_asked.lock().unwrap().is_empty());
    }

    /// WSH events by the listing's conid, the metadata asked first.
    #[tokio::test]
    async fn earnings_ask_the_metadata_first() {
        let fake = FakeTws::default();
        fake.details(vec![aapl()]);
        *fake.wsh.lock().unwrap() = Some(("{\"meta\":1}".into(), "[{\"e\":1}]".into()));
        let (metadata, events) = earnings(&fake, &it("equity:AAPL")).await.unwrap();
        assert_eq!(
            (metadata.data_json.as_str(), events.data_json.as_str()),
            ("{\"meta\":1}", "[{\"e\":1}]")
        );
        assert_eq!(
            *fake.wsh_asked.lock().unwrap(),
            ["metadata", "contract 100001 100"]
        );
    }

    /// Each class scans its own instrument and location; the filter goes as
    /// IB's tags, in order; a class IB is not scanned for is refused unasked.
    #[tokio::test]
    async fn a_scan_asks_the_class_location_and_the_filter_verbatim() {
        let fake = FakeTws::default();
        *fake.scans.lock().unwrap() = vec![ScannerData {
            rank: 0,
            ..ScannerData::default()
        }];
        let filter = [("abovePrice".to_string(), "10".to_string())];
        let rows = screener(&fake, InstrumentClass::Equity, "MOST_ACTIVE", &filter, 10)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        screener(&fake, InstrumentClass::Index, "TOP_PERC_GAIN", &[], 5)
            .await
            .unwrap();
        let asked: Vec<_> = fake
            .scanned
            .lock()
            .unwrap()
            .iter()
            .map(|(sub, tags)| {
                (
                    sub.instrument.clone(),
                    sub.location_code.clone().unwrap(),
                    sub.scan_code.clone(),
                    sub.number_of_rows,
                    tags.iter()
                        .map(|t| format!("{}={}", t.tag, t.value))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            asked,
            [
                (
                    "STK".into(),
                    "STK.US.MAJOR".into(),
                    "MOST_ACTIVE".into(),
                    Some(10),
                    vec!["abovePrice=10".to_string()]
                ),
                (
                    "IND".into(),
                    "IND.US".into(),
                    "TOP_PERC_GAIN".into(),
                    Some(5),
                    vec![]
                )
            ]
        );
        assert!(matches!(
            screener(&fake, InstrumentClass::Future, "MOST_ACTIVE", &[], 10).await,
            Err(IbkrError::Unsupported(_))
        ));
        assert_eq!(fake.scanned.lock().unwrap().len(), 2);
    }

    /// An alphabet's names are asked once until the session is rebuilt; a
    /// snapshot before IB named its alphabet has none.
    #[tokio::test]
    async fn exchange_names_are_remembered_until_forgotten() {
        use ibapi::contracts::SmartComponent;
        let component = |letter: &str, exchange: &str| SmartComponent {
            bit_number: 0,
            exchange: exchange.into(),
            exchange_letter: letter.into(),
        };
        let fake = FakeTws::default();
        *fake.smart.lock().unwrap() = vec![component("Q", "NASDAQ")];
        let bbo = "data-test-a6";
        assert_eq!(
            exchange_names(&fake, bbo).await.unwrap(),
            BTreeMap::from([("Q".to_string(), "NASDAQ".to_string())])
        );
        *fake.smart.lock().unwrap() = vec![component("Q", "ISLAND")];
        assert_eq!(exchange_names(&fake, bbo).await.unwrap()["Q"], "NASDAQ");
        forget_names();
        assert_eq!(exchange_names(&fake, bbo).await.unwrap()["Q"], "ISLAND");

        assert_eq!(names_of(&fake, &Snapshot::default()).await, None);
        let named = Snapshot {
            bbo: Some(bbo.into()),
            ..Snapshot::default()
        };
        assert_eq!(names_of(&fake, &named).await.unwrap()["Q"], "ISLAND");
    }

    /// IB counts a BID_ASK tick page as two history requests.
    #[tokio::test(start_paused = true)]
    async fn a_bid_ask_page_costs_two() {
        let fake = FakeTws::default();
        fake.details(vec![future("MNQZ26", "CME", "USD", "20261218")]);
        let pacer = Pacer::default();
        quotes_between(&fake, &pacer, &it("future:MNQZ26"), TUE, TUE + 60)
            .await
            .unwrap();
        assert_eq!(pacer.room(), 58);
    }
}
