//! Databento's reads: equity bars (`EQUS.MINI`), dated futures and future
//! options bars (`GLBX.MDP3`), index bars (`DBIX.CORE`) and option bars folded
//! from `OPRA.PILLAR` trades through the
//! hub's cache-first history (`fetch` buys them)
//! and its equity bar upstream on a plan key; `trades` and historical
//! `quotes` for equities, futures and options as ticks at each record's
//! `ts_event`, known at its `ts_recv`; `depth`, venue
//! `statistics` and Nasdaq's auction `imbalance`, as record
//! rows, and an option chain off `definition` on the newest complete, licensed
//! session ([`chain_sessions`]), all
//! off `timeseries.get_range`, each dataset checked against the key's
//! [`Catalog`] (free metadata, asked once per boot). Every row is the
//! vendor's record with `ts_utc` its `ts_recv` second, the index the range
//! filters on. An ask the stream refuses as oversize is bought as a batch
//! job. The same schemas, and each venue's `status`, stream through
//! [`open_ticks`] over the seated `DatabentoStream`, a `from` replaying
//! inside the gateway's last day. None is in `READS` live: no live session
//! has been measured, so the hub never routes to it and the cells stay
//! `offered`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::chain::{ChainRow, roots_of};
use taji_plugin::vendor::brokerage::data_request::{
    Access, CostClass, Depth, Interval, ProviderCap,
};
use taji_plugin::vendor::brokerage::egress::{Login, LoginId};
use taji_plugin::vendor::brokerage::facts::{Facts, Ticks};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::read::OptionPrint;
use taji_plugin::vendor::brokerage::reference;
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw};
use taji_plugin::vendor::brokerage::{
    Aggressor, BrokerageError, DataProduct, InstrumentClass, QuoteTick, Subject, TradeTick,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe};
use taji_plugin::vendor::{
    self as plugin, Catalogued, KeyVerdict, Plan, Pulled, Rows, Seated, Source, Span, TickAsk,
    TickEvent, TickTx, Unit, VendorError, chain, read, ticks,
};
use tokio::sync::broadcast;

use crate::live::{DatabentoStream, PROBED, Tick};
use crate::{
    Contract, DatabentoClient, Definition, FutureDefinition, Imbalance, Read, Record,
    SUBMIT_UNCONFIRMED, Statistic, Status, Stype, provider,
};

pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Trades, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::History),
    (InstrumentClass::Equity, DataProduct::Depth, Span::History),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Trades, Span::History),
    (InstrumentClass::Future, DataProduct::Quotes, Span::History),
    (InstrumentClass::Future, DataProduct::Depth, Span::History),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (
        InstrumentClass::FutureOption,
        DataProduct::Bars,
        Span::History,
    ),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Trades, Span::History),
    (InstrumentClass::Option, DataProduct::Quotes, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (
        InstrumentClass::Option,
        DataProduct::OptionFlow,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Option,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Imbalance,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`plugin::assert_fills`]).
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    // An option's bars fold off its prints, each a vwap in 1m (the daily fold drops it); every
    // other class's are `ohlcv` records, which state OHLCV alone.
    (InstrumentClass::Option, DataProduct::Bars, &["vwap"]),
    // A history print is `tbbo` (`EQUS.MINI`) or `tcbbo` (`OPRA.PILLAR`), the quote before it
    // with it; a future's `trades` states its side.
    (
        InstrumentClass::Equity,
        DataProduct::Trades,
        &["size", "bid", "ask"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Trades,
        &["size", "aggressor"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Trades,
        &["size", "bid", "ask"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Depth,
        &["side", "price", "size", "count"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Depth,
        &["side", "price", "size", "count"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "tick_size",
            "multiplier",
            "expiry_date",
        ],
    ),
    // Nasdaq's opening and closing cross; CME's settlement and open interest; OPRA's open
    // interest.
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &["open", "close"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        &["settlement", "open_interest"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Statistics,
        &["open_interest"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Imbalance,
        &[
            "ref_price",
            "indicative_price",
            "auction_price",
            "paired_qty",
            "imbalance_qty",
            "side",
            "auction",
        ],
    ),
    // A multiplier is no fill: OPRA's `definition` states none (README Open).
    (
        InstrumentClass::Option,
        DataProduct::OptionFlow,
        &["size", "bid", "ask"],
    ),
];

/// The words this source honours that not every provider does.
///
/// A live `from` is a replay ([`open_ticks`]); `from` and `to` on
/// `instrument` span a continuous or parent future's contracts ([`instrument`],
/// [`listing`]), on `search` the contracts listed in the range;
/// a record product's `symbology` (off the item, [`read::symbology`]) reads a
/// continuous or parent future (`ES.c.0`, `ES.FUT`).
pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Bars, Span::History, "symbology"),
    (DataProduct::Trades, Span::History, "symbology"),
    (DataProduct::Quotes, Span::History, "symbology"),
    (DataProduct::Depth, Span::History, "symbology"),
    (DataProduct::Statistics, Span::History, "symbology"),
    (DataProduct::Imbalance, Span::History, "symbology"),
    (DataProduct::Trades, Span::Live, "from"),
    (DataProduct::Quotes, Span::Live, "from"),
    (DataProduct::Depth, Span::Live, "from"),
    (DataProduct::Status, Span::Live, "from"),
    (DataProduct::Instrument, Span::History, "from"),
    (DataProduct::Instrument, Span::History, "to"),
    (DataProduct::Search, Span::History, "from"),
    (DataProduct::Search, Span::History, "to"),
];

/// Databento's bars row.
static CAP: ProviderCap = ProviderCap {
    // `EQUS.MINI` is a US-equities composite;
    // dated futures and options on them off `GLBX.MDP3`; indexes off `DBIX.CORE`;
    // options folded from `OPRA.PILLAR` trades.
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Future,
        InstrumentClass::FutureOption,
        InstrumentClass::Index,
        InstrumentClass::Option,
    ],
    intervals: &Interval::ALL,
    first: &[],
    // An option's minutes are folded off its prints; no seconds are.
    narrowed: &[(InstrumentClass::Option, &Interval::FROM_MINUTE)],
    // `metadata.get_dataset_range`, 2026-09-24 (`plugins/databento/README.md` § Entitlement):
    // `EQUS.MINI` from 2023-03-28 and its daily `EQUS.SUMMARY` from 2024-07-01,
    // `GLBX.MDP3` from 2010-06-06, `OPRA.PILLAR` from 2013-04-01; `DBIX.CORE` from
    // 2025-12-07, the vendor's catalog (`plugins/databento/README.md` § Indexes).
    depth: &[
        (
            InstrumentClass::Index,
            Interval::OneMinute,
            Depth::Since(1_765_065_600),
        ),
        (
            InstrumentClass::Equity,
            Interval::OneMinute,
            Depth::Since(1_679_961_600),
        ),
        (
            InstrumentClass::Equity,
            Interval::Daily,
            Depth::Since(1_719_792_000),
        ),
        (
            InstrumentClass::Future,
            Interval::OneMinute,
            Depth::Since(1_275_782_400),
        ),
        (
            InstrumentClass::Future,
            Interval::Daily,
            Depth::Since(1_275_782_400),
        ),
        (
            InstrumentClass::Option,
            Interval::OneMinute,
            Depth::Since(1_364_774_400),
        ),
        (
            InstrumentClass::Option,
            Interval::Daily,
            Depth::Since(1_364_774_400),
        ),
    ],
    adjustments: &[Adjustment::Raw],
    volumeless: &[],
    cost: CostClass::Metered,
    rate_per_min: 0,
    // No 5m or 30m: those fold off 1m. Native 1h on equity extended and on
    // futures' regular and extended; its 4h folds off that 1h
    // (`plugins/databento/README.md`).
    native: &[
        (
            InstrumentClass::Equity,
            &[EquitySession::Extended],
            &[Interval::Hour],
        ),
        (
            InstrumentClass::Future,
            &[EquitySession::Regular, EquitySession::Extended],
            &[Interval::Hour],
        ),
    ],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What Databento declares.
pub static FACTS: plugin::Facts = plugin::Facts {
    id: "databento",
    seat: taji_plugin::vendor::Seat::Key { anew: true },
    reads: READS,
    fills: FILLS,
    words: WORDS,
    sessions: &[(
        InstrumentClass::Equity,
        taji_plugin::vendor::brokerage::EquitySession::Extended,
        &[DataProduct::Bars],
    )],
    // A continuous or parent future, or a point listing; a dated contract it
    // does not resolve.
    symbology: |symbology, _| match symbology {
        "raw_symbol" => Err("resolves no dated contract".into()),
        _ => Ok(()),
    },
    lists: &[InstrumentClass::Future],
    finds_none: &InstrumentClass::ALL,
    formats: &[
        STATISTICS_FORMAT,
        IMBALANCE_FORMAT,
        INSTRUMENT_FORMAT,
        SEARCH_FORMAT,
        CHAINS_FORMAT,
    ],
    permits: 100,
    metered: true,
    // Its probe covers equities and futures: its other classes are historical
    // reads a license does not gate.
    gated: &[InstrumentClass::Equity, InstrumentClass::Future],
    now_only: &[
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Index, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Option, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::FutureOption, DataProduct::Details),
        (InstrumentClass::Forex, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Fundamentals),
        (InstrumentClass::Index, DataProduct::Fundamentals),
        (InstrumentClass::Future, DataProduct::Fundamentals),
        (InstrumentClass::Option, DataProduct::Fundamentals),
        (InstrumentClass::Crypto, DataProduct::Fundamentals),
        (InstrumentClass::FutureOption, DataProduct::Fundamentals),
        (InstrumentClass::Forex, DataProduct::Fundamentals),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Index, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Screener),
        (InstrumentClass::Option, DataProduct::Screener),
        (InstrumentClass::Crypto, DataProduct::Screener),
        (InstrumentClass::FutureOption, DataProduct::Screener),
        (InstrumentClass::Forex, DataProduct::Screener),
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
    replay_s: Some(crate::live::REPLAY_SECS),
    stamps_book: true,
    offer: Some(&crate::offer::OFFER),
    // `mbp-10` is "the top ten price levels" (databento.com/docs/schemas-and-data-formats/mbp-10)
    // of `schema`'s book: `XNAS.ITCH` is Nasdaq's own TotalView-ITCH (/venues-and-datasets/xnas-itch),
    // `GLBX.MDP3` CME Group's "CME, CBOT, NYMEX, and COMEX" (/venues-and-datasets/glbx-mdp3), which
    // name them without MICs; all fetched 2026-12-01.
    book: &[
        (
            InstrumentClass::Equity,
            plugin::BookScope {
                levels: Some(10),
                venues: Some(&["XNAS"]),
            },
        ),
        (
            InstrumentClass::Future,
            plugin::BookScope {
                levels: Some(10),
                venues: Some(&["XCME", "XCBT", "XNYM", "XCEC"]),
            },
        ),
    ],
    // The future joins when its live `mbo` is measured.
    by_order: &[],
    ..plugin::Facts::NONE
};

/// `raw`'s typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Instrument => Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Statistics => Rows::Statistics(statistics_rows(raw, seen)),
        DataProduct::Imbalance => Rows::Imbalance(imbalance_rows(raw, seen)),
        DataProduct::Status => Rows::Status(status_rows(raw, seen)),
        DataProduct::Depth => Rows::Depth(depth_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// `item`'s bars in `pages`, a day not yet served at the pull's instant cut.
fn bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::parse_bars(format, pages, item, pulled.timeframe, pulled.now).map_err(|e| e.to_string())
}

/// The dataset and record schema a product reads for a class, history and
/// live alike, but for a print: history buys `tbbo` (`EQUS.MINI`) or `tcbbo`
/// (`OPRA.PILLAR`), each print with the quote before it, and live streams
/// `trades`. `EQUS.MINI` carries no `mbp-10` (`metadata.list_schemas`,
/// 2026-09-23), so equity depth is Nasdaq's own book; `OPRA.PILLAR` carries no
/// `mbp-*`, so an option's quote is the consolidated `cmbp-1` and it has no
/// depth. An underlying's option flow is its prints as `tcbbo` pairs them with the
/// consolidated quote before each. Statistics and trading status are each
/// venue's own; the auction imbalance is Nasdaq's.
fn schema(class: InstrumentClass, product: DataProduct) -> Option<(&'static str, &'static str)> {
    use DataProduct::{Chains, Depth, Imbalance, OptionFlow, Quotes, Statistics, Status, Trades};
    use InstrumentClass::{Equity, Future, Option};
    match (class, product) {
        (Equity, Trades) => Some((crate::DATASET, "tbbo")),
        (Equity, Quotes) => Some((crate::DATASET, "mbp-1")),
        (Equity, Depth) => Some(("XNAS.ITCH", "mbp-10")),
        (Future, Trades) => Some(("GLBX.MDP3", "trades")),
        (Future, Quotes) => Some(("GLBX.MDP3", "mbp-1")),
        (Future, Depth) => Some(("GLBX.MDP3", "mbp-10")),
        (Option, Trades) => Some(("OPRA.PILLAR", "tcbbo")),
        (Option, Quotes) => Some(("OPRA.PILLAR", "cmbp-1")),
        (Option, Chains) => Some(("OPRA.PILLAR", "definition")),
        (Option, OptionFlow) => Some(("OPRA.PILLAR", "tcbbo")),
        (Equity, Statistics) => Some(("XNAS.ITCH", "statistics")),
        (Future, Statistics) => Some(("GLBX.MDP3", "statistics")),
        (Option, Statistics) => Some(("OPRA.PILLAR", "statistics")),
        (Future, DataProduct::Instrument | DataProduct::Search) => {
            Some(("GLBX.MDP3", "definition"))
        }
        (Equity, Imbalance) => Some(("XNAS.ITCH", "imbalance")),
        (Equity, Status) => Some(("XNAS.ITCH", "status")),
        (Future, Status) => Some(("GLBX.MDP3", "status")),
        (Option, Status) => Some(("OPRA.PILLAR", "status")),
        _ => None,
    }
}

/// What the key reads: its datasets (`metadata.list_datasets`) and the span
/// of each one Taji buys from (`metadata.get_dataset_range`), UTC seconds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Catalog {
    pub(crate) datasets: Vec<String>,
    pub(crate) spans: BTreeMap<String, (i64, i64)>,
}

/// Asked once per boot at first use; a failed ask is not kept.
static CATALOG: OnceLock<Catalog> = OnceLock::new();

/// Each linked login's one history client, held for the process.
static CLIENTS: Mutex<BTreeMap<LoginId, Arc<DatabentoClient>>> = Mutex::new(BTreeMap::new());

/// The one history client for `login`: the bars, the products and the
/// catalog share its connection pool.
pub(crate) fn client(login: Login) -> Arc<DatabentoClient> {
    CLIENTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(login.id().clone())
        .or_insert_with(|| Arc::new(DatabentoClient::new(login)))
        .clone()
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Databento as a [`Source`]: the linked key's history client and live
/// stream as the hub seated them, which every read goes through, and the
/// batch jobs submitted this process.
#[derive(Default)]
pub struct Databento {
    seated: Mutex<Option<(Arc<DatabentoClient>, Arc<DatabentoStream>)>>,
    /// By (dataset, schema, symbol, from, to), so a repeat ask resumes its job.
    batch_jobs: Mutex<BTreeMap<JobKey, String>>,
    /// The client a test seats in place of the vault's key.
    #[cfg(test)]
    held: Option<Arc<DatabentoClient>>,
    /// What a test's probe answers, seated without the network.
    answers: Option<Vec<(InstrumentClass, Access)>>,
    /// The fake vendor a test's seat dials in place of Databento.
    at: Option<String>,
}

impl Databento {
    /// A Databento whose probe answers `answers`. Tests only.
    #[must_use]
    pub fn answering(answers: Vec<(InstrumentClass, Access)>) -> Self {
        Self {
            answers: Some(answers),
            ..Self::default()
        }
    }

    /// A Databento seated off the vault's key against the fake vendor at
    /// `base`, its probe answering `answers`. Tests only.
    #[must_use]
    pub fn at(base: &str, answers: Vec<(InstrumentClass, Access)>) -> Self {
        Self {
            answers: Some(answers),
            at: Some(base.to_string()),
            ..Self::default()
        }
    }

    /// The history client over `login`: the process's one for it, or a
    /// test's on its fake vendor.
    fn client_over(&self, login: Login) -> Arc<DatabentoClient> {
        if self.at.is_some() {
            return Arc::new(self.fresh(login));
        }
        client(login)
    }

    /// A history client of its own over `login`, a test's on its fake vendor.
    fn fresh(&self, login: Login) -> DatabentoClient {
        if let Some(base) = &self.at {
            return DatabentoClient::at(login, base);
        }
        DatabentoClient::new(login)
    }

    /// The batch jobs this process submitted. Tests only.
    #[cfg(test)]
    pub(crate) fn batch_jobs(&self) -> std::sync::MutexGuard<'_, BTreeMap<JobKey, String>> {
        lock(&self.batch_jobs)
    }

    /// The seated history client while the vault reads the key, asked anew
    /// at each product read, so a vault locked in place refuses them as it
    /// does not the bars read through the seat. A read builds none: only
    /// [`Source::seat`] and [`Source::history`] do.
    fn client(&self, cx: &Cx) -> Result<Arc<DatabentoClient>, VendorError> {
        #[cfg(test)]
        if let Some(held) = &self.held {
            return Ok(held.clone());
        }
        cx.stored()?;
        (lock(&self.seated).as_ref())
            .map(|(client, _)| client.clone())
            .ok_or(VendorError::NoStoredCredentials)
    }

    /// The seated live stream: bars and ticks share one session per dataset.
    fn live(&self) -> Result<Arc<DatabentoStream>, VendorError> {
        (lock(&self.seated).as_ref())
            .map(|(_, live)| live.clone())
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for Databento {
    fn facts(&self) -> &'static plugin::Facts {
        &FACTS
    }

    /// The key's one history client and a live stream over it, the hub's bar
    /// stream, built anew at each seat; a new seat's plan is unknown until its
    /// probe lands, so Databento does not stream till then. No key, nothing.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let mut seated = lock(&self.seated);
        let Some(login) = cx.login(None) else {
            *seated = None;
            return None;
        };
        let history = self.client_over(login.clone());
        let live = Arc::new(DatabentoStream::new(login));
        *seated = Some((history.clone(), live.clone()));
        drop(seated);
        cx.forget_grants();
        Some(Seated {
            history: Some(history),
            live: Some(live),
            kept: false,
        })
    }

    /// One live connect per probed dataset, logged once whatever it says.
    ///
    /// The plan is a fact about the KEY, so it is learned rather than typed: a
    /// gateway that authenticates grants its class real-time, a refusal
    /// history, and no answer at all leaves it unknown. Nothing retries — a
    /// wrong `unknown` costs a client the word, never the bars.
    async fn probe(&self, cx: &Cx) -> Option<Plan> {
        if self.answers.is_some() {
            return None;
        }
        let login = cx.login(None)?;
        match crate::live::probe(&login).await {
            Ok(answers) => Some(plan(&answers)),
            Err(why) => {
                log::warn!("hub: databento plan unknown ({why})");
                None
            }
        }
    }

    /// A test's answers, else the grants held.
    fn replan(&self, _cx: &Cx) -> Option<Plan> {
        self.answers.as_deref().map(plan)
    }

    /// Refused while the vault does not read the key, as the product reads
    /// are, though the login's values stay in the table.
    fn history(&self, cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        cx.stored()?;
        Ok(client(
            cx.login(None).ok_or(VendorError::NoStoredCredentials)?,
        ))
    }

    fn error(&self, item: &Subject, e: BrokerageError) -> VendorError {
        unlisted(item, &e).unwrap_or_else(|| plugin::vendor_error(e))
    }

    /// The gateway its range POST reaches; in a test the fake vendor's host.
    fn hosts(&self) -> Vec<String> {
        if let Some(base) = &self.at {
            return (reqwest::Url::parse(base).ok())
                .and_then(|url| url.host_str().map(str::to_owned))
                .into_iter()
                .collect();
        }
        (crate::HOSTS.iter())
            .map(|host| (*host).to_owned())
            .collect()
    }

    /// The key itself: the vendor's clients sign in by CRAM, which no marker
    /// can express.
    fn reveals(&self) -> &'static [&'static str] {
        &[crate::KEY]
    }

    /// One authenticated history call on `login`, no plan: the plan is the
    /// live probe's after the seat.
    ///
    /// The live gateway — the boot probe — cannot answer this: it refuses a
    /// usage-tier key with the same auth error a wrong key gets, and that
    /// refusal is exactly what the hub reads as `tier: "usage"`. The history
    /// gateway serves both tiers. `metadata.get_cost` prices a day of bars;
    /// it buys none.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let client = self.fresh(login.clone());
        let aapl = Subject::Instrument(taji_plugin::vendor::brokerage::Instrument::Equity {
            symbol: "AAPL".into(),
        });
        let priced = tokio::time::timeout(
            plugin::CHECK_TIMEOUT,
            client.fetch_cost(&aapl, Timeframe::Daily, CHECK_DAY, CHECK_DAY + 86_400),
        )
        .await;
        let priced = priced.unwrap_or_else(|_| {
            Err(BrokerageError::Network(format!(
                "databento: no answer in {:?}",
                plugin::CHECK_TIMEOUT
            )))
        });
        Some((verdict(priced), None))
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        read(self, cx, ask).await
    }

    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        raw_read(self, cx, ask).await
    }

    async fn cost(&self, cx: &Cx, ask: &Unit) -> Result<Decimal, VendorError> {
        cost(self, cx, ask).await
    }

    async fn billed(&self, cx: &Cx, ask: &Unit, raw: &Raw) -> Result<Decimal, VendorError> {
        billed(self, cx, ask, raw).await
    }

    /// The dataset `class` bars at `timeframe` are bought from and the key's
    /// `link` word off its grants.
    fn catalogued(&self, cx: &Cx, class: InstrumentClass, timeframe: Timeframe) -> Catalogued {
        Catalogued {
            dataset: (crate::bars_dataset(class, timeframe).ok()).map(str::to_string),
            tier: key_word(|class| cx.access(class, None)).map(str::to_string),
        }
    }

    fn open_ticks(
        &self,
        cx: &Cx,
        ask: &TickAsk,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        open_ticks(self, cx, ask, tx)
    }

    /// The seated live stream's sessions, on the process's one login.
    fn stream_spend(&self) -> Option<(String, Spend)> {
        let live = self.live().ok()?;
        Some(("process".into(), live.spend()))
    }

    /// The gateway's endpoint families, which the vendor counts per team: one
    /// set for the process.
    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        vec![("process".into(), crate::rate_limits())]
    }

    /// The probed classes' words, folded.
    fn link_tier(
        &self,
        access: &dyn Fn(InstrumentClass) -> Option<Access>,
    ) -> Option<&'static str> {
        key_word(access)
    }
}

/// A day inside `EQUS.SUMMARY`'s history, which daily equity bars read
/// (2024-07-01, its first day) — [`Source::check`] needs a range the vendor
/// will quote rather than refuse on its dates.
pub const CHECK_DAY: i64 = 1_719_792_000;

/// Any answer the vendor gave that is not a price refuses the key; only a
/// transport failure or the timeout (both `Network`) leaves it unheard.
pub fn verdict(priced: Result<Decimal, BrokerageError>) -> KeyVerdict {
    match priced {
        Ok(_) => KeyVerdict::Accepted,
        Err(BrokerageError::Network(_)) => KeyVerdict::Unreachable,
        Err(BrokerageError::Auth(words)) => KeyVerdict::Refused(words),
        Err(BrokerageError::Refused { body, .. }) => KeyVerdict::Refused(crate::words(&body)),
        Err(other) => KeyVerdict::Refused(other.to_string()),
    }
}

/// Each probed class's access as a grant.
pub fn plan(answers: &[(InstrumentClass, Access)]) -> Plan {
    answers
        .iter()
        .map(|(class, access)| {
            let grant = plugin::ClassGrant {
                access: Some(*access),
                ..plugin::ClassGrant::default()
            };
            (*class, Some(grant))
        })
        .collect()
}

/// Databento's 422 for a symbol it cannot resolve is `not_listed`, as every
/// other bars vendor answers; `None` for any other refusal.
fn unlisted(item: &Subject, e: &BrokerageError) -> Option<VendorError> {
    crate::unlisted(e).then(|| VendorError::NotListed {
        provider: provider(),
        symbol: item.key(),
    })
}

/// A probed class's access as its `link` word: a plan streams it, a usage key
/// buys its history ad hoc.
fn word(access: Option<Access>) -> Option<&'static str> {
    match access? {
        Access::Realtime => Some("plan"),
        Access::History => Some("usage"),
        _ => None,
    }
}

/// The linked key's `link` word off each probed class's `access`: `plan` when
/// any probed class streams, `usage` when every probed class is history, else
/// `None`.
pub fn key_word(access: impl Fn(InstrumentClass) -> Option<Access>) -> Option<&'static str> {
    let words: Vec<_> = PROBED
        .iter()
        .filter_map(|(_, class)| word(access(*class)))
        .collect();
    if words.contains(&"plan") {
        Some("plan")
    } else {
        words.first().copied()
    }
}

/// Every dataset a read or a bar is bought from.
fn bought_from() -> Vec<&'static str> {
    let mut datasets: Vec<&'static str> = READS
        .iter()
        .flat_map(|(class, product, _)| {
            if *product == DataProduct::Bars {
                [
                    taji_plugin::vendor::types::Timeframe::OneMinute,
                    taji_plugin::vendor::types::Timeframe::Daily,
                ]
                .into_iter()
                .filter_map(|tf| crate::bars_dataset(*class, tf).ok())
                .collect()
            } else {
                schema(*class, *product)
                    .map(|(dataset, _)| dataset)
                    .into_iter()
                    .collect::<Vec<_>>()
            }
        })
        .collect();
    datasets.sort_unstable();
    datasets.dedup();
    datasets
}

async fn catalog(cx: &Cx, client: &DatabentoClient) -> Result<&'static Catalog, VendorError> {
    if let Some(held) = CATALOG.get() {
        return Ok(held);
    }
    let datasets = cx
        .call(async { client.list_datasets().await.map_err(plugin::vendor_error) })
        .await?;
    let mut spans = BTreeMap::new();
    for dataset in bought_from() {
        if datasets.iter().any(|held| held == dataset) {
            let span = cx
                .call(async {
                    client
                        .get_dataset_range(dataset)
                        .await
                        .map_err(plugin::vendor_error)
                })
                .await?;
            spans.insert(dataset.to_string(), span);
        }
    }
    Ok(CATALOG.get_or_init(|| Catalog { datasets, spans }))
}

/// Whether `catalog` lets `dataset` be bought from `from`: not on the key is
/// `NoSource`, before its start the vendor's own date.
fn admit(
    catalog: &Catalog,
    product: DataProduct,
    dataset: &str,
    from: i64,
) -> Result<(), VendorError> {
    if !catalog.datasets.iter().any(|held| held == dataset) {
        return Err(VendorError::NoSource(format!(
            "{} ({dataset} is not on this key)",
            product.wire()
        )));
    }
    match catalog.spans.get(dataset) {
        Some((start, _)) if from < *start => Err(VendorError::Vendor(format!(
            "{dataset} starts {}",
            jiff::Timestamp::from_second(*start)
                .map(|at| at.strftime("%Y-%m-%d").to_string())
                .unwrap_or_default()
        ))),
        _ => Ok(()),
    }
}

fn vendor(e: impl std::fmt::Display) -> VendorError {
    VendorError::Vendor(e.to_string())
}

/// The gate's own refusal, a wait, as the vendor's.
fn gated(e: VendorError) -> BrokerageError {
    match e {
        VendorError::RateLimited { retry_after_ms } => {
            BrokerageError::RateLimited { retry_after_ms }
        }
        e => BrokerageError::Provider(e.to_string()),
    }
}

/// How many sessions a chain steps back past the newest: today's is refused
/// until it ends and a usage key's OPRA license stops about a session later
/// (both measured 2026-09-24), so two are needed and one is spare.
const CHAIN_STEPS: usize = 3;

/// The spans a chain may buy, newest first: the UTC day of each NYSE session
/// on or before the New York date of `ask.to`, else of `now`.
pub(crate) fn chain_sessions(ask: &Unit, now: i64) -> Vec<(i64, i64)> {
    let (day, _) = read::point_span(ask, now);
    let Ok(start) = jiff::Timestamp::from_second(day)
        .map(|ts| ts.to_zoned_datetime(jiff::tz::TimeZone::UTC).date())
    else {
        return Vec::new();
    };
    // Two weeks back holds four sessions around any holiday run.
    (0..14)
        .filter_map(|back| start.checked_sub(jiff::Span::new().days(back)).ok())
        .filter(|date| taji_plugin::vendor::brokerage::calendar::session_open_utc(*date).is_some())
        .filter_map(|date| date.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
        .map(|midnight| midnight.timestamp().as_second())
        .map(|from| (from, from + 86_400))
        .take(1 + CHAIN_STEPS)
        .collect()
}

/// Whether a refusal is the session's rather than the ask's: not yet complete
/// (422 `data_end_after_available_end`) or past this key's license (403
/// `license_not_found_unauthorized`).
fn steps_back(err: &BrokerageError) -> bool {
    matches!(err, BrokerageError::Refused { status: 422, body } if body.contains("data_end_after_available_end"))
        || matches!(err, BrokerageError::Refused { status: 403, body } if body.contains("license_not_found_unauthorized"))
}

/// The newest of `sessions` that `fetch` answers, and that session's start;
/// a refusal [`steps_back`] does not name is the answer.
async fn newest<T, F: Future<Output = Result<T, BrokerageError>>>(
    sessions: &[(i64, i64)],
    fetch: impl Fn(i64, i64) -> F,
) -> Result<(T, i64), BrokerageError> {
    let mut refused = BrokerageError::Provider("no NYSE session to buy".into());
    for &(from, to) in sessions {
        match fetch(from, to).await {
            Ok(answer) => return Ok((answer, from)),
            Err(e) if steps_back(&e) => refused = e,
            Err(e) => return Err(e),
        }
    }
    Err(refused)
}

/// The chain `definitions` list, `warnings` beside it.
fn chain_from(
    ask: &Unit,
    at_utc: i64,
    definitions: &[Definition],
    warnings: Vec<String>,
) -> Result<Value, VendorError> {
    let window = read::chain_window(ask, at_utc)?;
    let (underlying, _) = read::underlying(ask)?;
    let rows = listings(&underlying, definitions);
    Ok(chain::chain_body(
        &underlying,
        provider(),
        None,
        rows,
        &window,
        warnings,
    ))
}

/// The calls and puts `definitions` list under `underlying`, each its name alone.
fn listings(underlying: &str, definitions: &[Definition]) -> Vec<ChainRow> {
    definitions
        .iter()
        .filter(|d| matches!(d.instrument_class.as_str(), "C" | "P"))
        .filter_map(|d| ChainRow::listing(underlying, &d.raw_symbol))
        .collect()
}

/// [`Raw::format`] of a chain: per parent, the gateway's zstd DBN of `definition`
/// on the session that answered, then the trailer [`chains_raw`] writes.
pub(crate) const CHAINS_FORMAT: &str = "databento.chains.v1";

/// A chain ask's every vendor call, in order: each root's parent on the newest
/// session [`chain_sessions`] lists that the gateway sells, then what no answer
/// states, the session and parent each page answered and its byte length, the
/// warnings, and the instant the last call answered. Only the first parent's
/// refusal steps a session back: once a parent is bought, a later failure warns.
async fn chains_raw(db: &Databento, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let now = taji_plugin::clock::now().as_second();
    read::chain_window(ask, now)?;
    let (dataset, schema, stype_in, symbol, from, _) = target(ask, now)?;
    let client = db.client(cx)?;
    admit(catalog(cx, &client).await?, ask.product, dataset, from)?;
    // Unmeasured: whether `SPX.OPT` lists SPXW, so each root is asked.
    let (client, symbol) = (&client, &symbol);
    let (answer, session) = newest(&chain_sessions(ask, now), move |from, to| async move {
        let (mut bought, mut warnings) = (Vec::new(), Vec::new());
        for parent in symbol.split(',') {
            let fetched = cx
                .call(async {
                    Ok(client
                        .get_range_bytes(dataset, schema, stype_in, parent, from, to)
                        .await)
                })
                .await
                .map_err(gated)
                .flatten();
            match fetched {
                Ok(page) => bought.push((parent.to_string(), page)),
                Err(e) if !bought.is_empty() => warnings.push(format!("databento {parent}: {e}")),
                Err(e) => return Err(e),
            }
        }
        Ok((bought, warnings))
    })
    .await
    .map_err(plugin::vendor_error)?;
    let (bought, failed) = answer;
    let mut raw = Raw {
        format: CHAINS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    };
    let mut answered = Vec::new();
    for (parent, (body, call)) in bought {
        answered.push(json!({"session": session, "parent": parent, "len": body.len()}));
        raw.request.push(call);
        raw.pages.push(body);
    }
    let mut warnings = vec![format!(
        "the {} session's OPRA definitions",
        date_of(session * 1_000_000_000)
    )];
    warnings.extend(failed);
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let told = json!({"chain_read": {
        "pages": answered, "warnings": warnings, "answered_us": answered_us,
    }});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// The chain [`chains_raw`]'s `pages` answer, windowed at `at_utc` and stamped
/// when its last call answered, so nothing reads it knowable before it was. The
/// trailer cuts the body into its pages: no session is chosen again.
fn chain_answer(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    const OPEN: &[u8] = br#"{"chain_read":"#;
    let body = pages.concat();
    let (told, mut held) = (0..body.len())
        .rev()
        .filter(|&at| body[at..].starts_with(OPEN))
        .find_map(|at| {
            let told: Value = serde_json::from_slice(&body[at..]).ok()?;
            Some((told["chain_read"].clone(), &body[..at]))
        })
        .ok_or("no chain_read in the answer")?;
    let answered_us = told["answered_us"]
        .as_i64()
        .ok_or("no answered_us in the answer")?;
    let warnings = serde_json::from_value(told["warnings"].clone()).map_err(|e| e.to_string())?;
    let mut definitions = Vec::new();
    for page in told["pages"].as_array().ok_or("no pages in the answer")? {
        let len = page["len"]
            .as_u64()
            .and_then(|len| usize::try_from(len).ok())
            .filter(|len| *len <= held.len())
            .ok_or("a page longer than the body")?;
        let (page, rest) = held.split_at(len);
        held = rest;
        definitions.extend(crate::decode(page, crate::definition_of).map_err(|e| e.to_string())?);
    }
    if !held.is_empty() {
        return Err("bytes in the body no page names".into());
    }
    let mut body = chain_from(ask, at_utc, &definitions, warnings).map_err(|e| e.to_string())?;
    body["ts"] = json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
    Ok(body)
}

/// Seconds before its `to` that a quote tail buys: `get_range` has no
/// newest-first order.
const QUOTE_WINDOW: i64 = 10;

/// The dataset, schema, symbology, symbol and span an ask buys, else why not.
/// A point `quotes` ask is `NoSource`: history has no snapshot. A quote tail
/// (`limit`, no `from`) buys its [`QUOTE_WINDOW`], the newest kept by the
/// hub. A chain is its
/// roots' parents (`AAPL.OPT`; `SPX.OPT,SPXW.OPT` off [`roots_of`], the
/// `root` word's one), comma-joined, each its own `definition` ask, over
/// [`read::point_span`]; an option flow the same parents over `[from, to)`;
/// any other ask its item as [`crate::spell`] spells it.
type Target = (&'static str, &'static str, Stype, String, i64, i64);

fn target(ask: &Unit, now: i64) -> Result<Target, VendorError> {
    let tail = ask.product == DataProduct::Quotes && ask.limit.is_some();
    let from = ask
        .from
        .or_else(|| ask.to.filter(|_| tail).map(|to| to - QUOTE_WINDOW));
    let Some((dataset, schema)) = schema(ask.class, ask.product)
        .filter(|_| ask.product != DataProduct::Quotes || from.is_some())
    else {
        return Err(VendorError::NoSource(ask.product.wire().to_string()));
    };
    if ask.product == DataProduct::Chains {
        let (underlying, _) = read::underlying(ask)?;
        let (from, to) = read::point_span(ask, now);
        let roots = ask
            .words
            .get("root")
            .map_or_else(|| roots_of(&underlying), |r| vec![r.to_uppercase()]);
        let parents: Vec<String> = roots.iter().map(|r| format!("{r}.OPT")).collect();
        return Ok((dataset, schema, Stype::Parent, parents.join(","), from, to));
    }
    if ask.product == DataProduct::OptionFlow {
        let (underlying, _) = read::underlying(ask)?;
        let (Some(from), Some(to)) = (ask.from, ask.to) else {
            return Err(VendorError::Vendor("from and to are required".into()));
        };
        let parents: Vec<String> = roots_of(&underlying)
            .iter()
            .map(|r| format!("{r}.OPT"))
            .collect();
        return Ok((dataset, schema, Stype::Parent, parents.join(","), from, to));
    }
    if let Some(parent) = parent(ask) {
        return match (ask.from, ask.to) {
            (Some(from), Some(to)) => Ok((dataset, schema, Stype::Parent, parent, from, to)),
            _ => Err(VendorError::NoSource(ask.product.wire().to_string())),
        };
    }
    match (ask.asked.as_ref().and_then(crate::spell), from, ask.to) {
        (Some((stype_in, symbol)), Some(from), Some(to)) => {
            Ok((dataset, schema, stype_in, symbol, from, to))
        }
        _ => Err(VendorError::Vendor(
            "a symbol, from and to are required".into(),
        )),
    }
}

/// The parent a contract listing buys (`MNQ.FUT`): a future search's
/// `contracts`, or a ranged `instrument` of a `parent:` item.
fn parent(ask: &Unit) -> Option<String> {
    let root = match (ask.product, &ask.asked) {
        (DataProduct::Search, _) => ask.words.get("contracts")?,
        (DataProduct::Instrument, Some(Subject::Parent { root }))
            if ask.from.is_some() && ask.to.is_some() =>
        {
            root
        }
        _ => return None,
    };
    let root = root.trim().to_ascii_uppercase();
    Some(format!("{}.FUT", root.trim_end_matches(".FUT")))
}

/// A record product's rows over the whole narrowed ask, off the stream. A
/// product [`raw_read`] keeps is none of these.
async fn read(db: &Databento, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let target = target(ask, taji_plugin::clock::now().as_second())?;
    let (dataset, _, _, _, from, _) = target.clone();
    let client = db.client(cx)?;
    admit(catalog(cx, &client).await?, ask.product, dataset, from)?;
    if ask.product == DataProduct::OptionFlow {
        return option_flow(db, cx, &client, ask, &target).await;
    }
    let product @ (DataProduct::Trades
    | DataProduct::Quotes
    | DataProduct::Depth
    | DataProduct::Status) = ask.product
    else {
        return Err(VendorError::NoSource(ask.product.wire().to_string()));
    };
    let records = fetch(db, cx, &client, &target, crate::record_of).await?;
    let symbol = ask.asked.as_ref().map_or_else(String::new, Subject::key);
    let of = (symbol.as_str(), ask.class, provider());
    // A tick at its `ts_event`, known at `ts_recv`.
    let rows: Vec<Value> = match product {
        DataProduct::Trades => {
            let ticks = records
                .iter()
                .map(|r| trade_tick(of, dataset, r, r.ts_recv_ns));
            ticks::span_rows(of, product, ticks)
        }
        DataProduct::Quotes => {
            let ticks = records.iter().map(|r| quote_tick(of, r, r.ts_recv_ns));
            ticks::span_rows(of, product, ticks)
        }
        _ => records.iter().map(|r| row(product, dataset, r)).collect(),
    };
    Ok(json!({ "rows": rows, "symbols": {} }))
}

/// An underlying's option prints over the target's span: each parent's `tcbbo`
/// (a print with the consolidated quote before it), each record named and
/// multiplied off its `instrument_id` in the parent's `definition` from the UTC
/// midnight before the span; a record with no definition is dropped. The side
/// is the kernel's.
async fn option_flow(
    db: &Databento,
    cx: &Cx,
    client: &DatabentoClient,
    ask: &Unit,
    (dataset, schema, stype_in, parents, from, to): &Target,
) -> Result<Value, VendorError> {
    let symbol = ask.asked.as_ref().map_or_else(String::new, Subject::key);
    let since = from - from.rem_euclid(86_400);
    let mut prints = Vec::new();
    for parent in parents.split(',') {
        let at = |schema: &'static str, from, to| {
            (*dataset, schema, *stype_in, parent.to_string(), from, to)
        };
        let records = fetch(db, cx, client, &at(schema, *from, *to), crate::record_of).await?;
        let definitions = fetch(
            db,
            cx,
            client,
            &at("definition", since, *to),
            crate::definition_of,
        )
        .await?;
        let named: BTreeMap<u32, &Definition> =
            definitions.iter().map(|d| (d.instrument_id, d)).collect();
        prints.extend(records.iter().map(|record| {
            let definition = named.get(&record.instrument_id)?;
            let quote = record.levels.first();
            Some(OptionPrint {
                symbol: symbol.clone(),
                contract: definition.raw_symbol.clone(),
                price: record.price?,
                size: Some(record.size.into()),
                bid: quote.and_then(|q| q.bid_px),
                ask: quote.and_then(|q| q.ask_px),
                multiplier: definition.multiplier,
                exchange: None,
                conditions: None,
                ts_event: record.ts_event_ns,
                ts_init: record.ts_recv_ns,
                delayed: None,
            })
        }));
    }
    prints.sort_by_key(|print| print.as_ref().map(|p| p.ts_init));
    let of = (symbol.as_str(), ask.class, provider());
    Ok(json!({ "rows": ticks::span_rows(of, ask.product, prints), "symbols": {} }))
}

/// `parent`'s instrument ids over `[from, to)` UTC seconds, each to its
/// contract's raw symbol, off `symbology.resolve` (unbilled; a DBN header's
/// mappings name only the parent, `stype_in`). A record of a parent request
/// carries an `instrument_id` alone.
async fn contract_names(
    cx: &Cx,
    client: &DatabentoClient,
    dataset: &str,
    parent: &str,
    (from, to): (i64, i64),
) -> Result<BTreeMap<u32, String>, VendorError> {
    let day = |secs: i64| {
        jiff::Timestamp::from_second(secs)
            .map(|at| at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date())
            .map_err(vendor)
    };
    let start = day(from)?;
    let end = day(to - 1)?
        .tomorrow()
        .map_err(vendor)?
        .max(start.tomorrow().map_err(vendor)?);
    let contracts = cx
        .call(async {
            client
                .resolve(dataset, parent, Stype::Parent, start, end)
                .await
                .map_err(plugin::vendor_error)
        })
        .await?;
    Ok(contracts
        .into_iter()
        .filter_map(|c| Some((c.instrument_id.parse().ok()?, c.raw_symbol?)))
        .collect())
}

/// [`Raw::format`] of a `statistics` answer: the stream's DBN, behind a parent's
/// contract names.
pub(crate) const STATISTICS_FORMAT: &str = "databento.statistics.v1";
/// [`Raw::format`] of an `imbalance` answer, as [`STATISTICS_FORMAT`].
pub(crate) const IMBALANCE_FORMAT: &str = "databento.imbalance.v1";
/// [`Raw::format`] of a future's `instrument` answer: a parent's `definition`
/// DBN, else the contracts `symbology.resolve` named, as a JSON array.
pub(crate) const INSTRUMENT_FORMAT: &str = "databento.instrument.v1";
/// [`Raw::format`] of a future's `search` answer: its parent's `definition` DBN.
pub(crate) const SEARCH_FORMAT: &str = "databento.search.v1";

/// [`read`]'s products answered raw where the store keeps them
/// (`products::kept`): the stream's DBN as the gateway sent it, [`parse`] its
/// other half. A parent's statistics and imbalances lead with the contract names
/// `symbology.resolve` gave, and a continuous or parent `instrument` is those
/// contracts alone: two calls joined, so the body holds what they narrowed to.
/// A chain is its parents' definitions on the newest session the gateway sells
/// ([`chains_raw`]).
async fn raw_read(db: &Databento, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    Some(match ask.product {
        DataProduct::Instrument
            if ask.class == InstrumentClass::Future && parent(ask).is_none() =>
        {
            contracts_raw(db, cx, ask).await
        }
        DataProduct::Instrument => records_raw(db, cx, ask, INSTRUMENT_FORMAT).await,
        DataProduct::Statistics => records_raw(db, cx, ask, STATISTICS_FORMAT).await,
        DataProduct::Imbalance => records_raw(db, cx, ask, IMBALANCE_FORMAT).await,
        DataProduct::Search => records_raw(db, cx, ask, SEARCH_FORMAT).await,
        DataProduct::Chains => chains_raw(db, cx, ask).await,
        _ => return None,
    })
}

/// `ask`'s records as the gateway sent them, behind a parent's names.
async fn records_raw(
    db: &Databento,
    cx: &Cx,
    ask: &Unit,
    format: &'static str,
) -> Result<Raw, VendorError> {
    let target = target(ask, taji_plugin::clock::now().as_second())?;
    let (dataset, _, stype_in, symbol, from, to) = target.clone();
    let client = db.client(cx)?;
    admit(catalog(cx, &client).await?, ask.product, dataset, from)?;
    let (mut request, mut pages) = (Vec::new(), Vec::new());
    if matches!(
        ask.product,
        DataProduct::Statistics | DataProduct::Imbalance
    ) && stype_in == Stype::Parent
    {
        let names = contract_names(cx, &client, dataset, &symbol, (from, to)).await?;
        request.push(json!({
            "op": "symbology.resolve", "dataset": dataset, "symbols": symbol,
            "stype_in": stype_in.as_str(), "from": from, "to": to,
        }));
        pages.push(Bytes::from(json!(names).to_string()));
    }
    let (files, call) = fetch_bytes(db, cx, &client, &target).await?;
    request.push(call);
    pages.extend(files);
    Ok(Raw {
        format,
        request,
        pages,
    })
}

/// A continuous or parent future's contract on each interval of `[from, to)`
/// New York dates (`symbology.resolve`, unbilled), `from` a day before `to`
/// when absent and `to` today, no later than the key's `GLBX.MDP3` span. A
/// dated contract (a raw symbol) is TradeStation's. The body is the contracts
/// the two calls named, [`resolved_rows`] their rows.
async fn contracts_raw(db: &Databento, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    const DATASET: &str = "GLBX.MDP3";
    let Some((stype_in, symbol)) = ask.asked.as_ref().and_then(crate::spell) else {
        return Err(VendorError::Vendor("a symbol is required".into()));
    };
    if stype_in == Stype::RawSymbol {
        return Err(VendorError::NoSource(ask.product.wire().into()));
    }
    let client = db.client(cx)?;
    let catalog = catalog(cx, &client).await?;
    let now = taji_plugin::clock::now().as_second();
    admit(catalog, ask.product, DATASET, ask.from.unwrap_or(now))?;
    let date_in = |secs: i64, tz: &str| {
        jiff::Timestamp::from_second(secs)
            .ok()
            .and_then(|at| at.in_tz(tz).ok())
            .map(|zoned| zoned.date())
    };
    let today = date_in(now, "America/New_York")
        .ok_or_else(|| VendorError::Vendor("no date for now".into()))?;
    let mut end = ask
        .to
        .and_then(|to| date_in(to, "America/New_York"))
        .map_or(today, |to| to.min(today));
    // The key reads the dataset to its span's end, hours behind now.
    if let Some(available) = catalog
        .spans
        .get(DATASET)
        .and_then(|(_, end)| date_in(*end, "UTC"))
    {
        end = end.min(available);
    }
    let before = end.yesterday().map_err(vendor)?;
    let start = ask
        .from
        .and_then(|from| date_in(from, "America/New_York"))
        .map_or(before, |from| from.min(before));
    let contracts = cx
        .call(async {
            client
                .resolve(DATASET, &symbol, stype_in, start, end)
                .await
                .map_err(plugin::vendor_error)
        })
        .await?;
    let named: Vec<Value> = contracts
        .iter()
        .map(|c| {
            json!({
                "symbol": c.symbol, "instrument_id": c.instrument_id,
                "raw_symbol": c.raw_symbol, "from": c.from.to_string(), "to": c.to.to_string(),
            })
        })
        .collect();
    Ok(Raw {
        format: INSTRUMENT_FORMAT,
        request: vec![json!({
            "op": "symbology.resolve", "dataset": DATASET, "symbols": symbol,
            "stype_in": stype_in.as_str(), "from": start.to_string(), "to": end.to_string(),
        })],
        pages: vec![Bytes::from(Value::from(named).to_string())],
    })
}

/// [`fetch`]'s ask as the vendor wrote it, with the call that bought it: the
/// gateway's stream, else the one file of the batch job an oversize ask is.
async fn fetch_bytes(
    db: &Databento,
    cx: &Cx,
    client: &DatabentoClient,
    target: &Target,
) -> Result<(Vec<Bytes>, Value), VendorError> {
    let (dataset, schema, stype_in, symbol, from, to) = target;
    let fetched = cx
        .call(async {
            Ok(client
                .get_range_bytes(dataset, schema, *stype_in, symbol, *from, *to)
                .await)
        })
        .await?;
    match fetched {
        Err(e) if crate::oversize(&e) => {
            let id = batch_job(db, cx, client, target).await?;
            let files = cx
                .call(async {
                    client
                        .read_job_bytes(&id)
                        .await
                        .map_err(plugin::vendor_error)
                })
                .await?;
            if files.len() != 1 {
                return Err(VendorError::Vendor(format!(
                    "batch job {id} wrote {} files; one is kept",
                    files.len()
                )));
            }
            Ok((files, json!({ "op": "batch.read_job", "job": id })))
        }
        Ok((body, call)) => Ok((vec![body], call)),
        Err(e) => Err(plugin::vendor_error(e)),
    }
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live read's
/// and a replay's one parse, one arm per product.
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
pub(crate) fn parse(
    format: &str,
    pages: &[Bytes],
    ask: &Unit,
    at_utc: i64,
) -> Result<Value, String> {
    if format == CHAINS_FORMAT {
        return chain_answer(pages, ask, at_utc);
    }
    let body = pages.concat();
    if format == INSTRUMENT_FORMAT && parent(ask).is_none() {
        let contracts: Vec<Value> = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        let date = |v: &Value| v.as_str().and_then(|d| d.parse::<jiff::civil::Date>().ok());
        let contracts = contracts
            .iter()
            .map(|c| {
                Some(Contract {
                    symbol: c["symbol"].as_str()?.to_string(),
                    instrument_id: c["instrument_id"].as_str()?.to_string(),
                    raw_symbol: c["raw_symbol"].as_str().map(str::to_string),
                    from: date(&c["from"])?,
                    to: date(&c["to"])?,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("a contract that is not")?;
        return Ok(json!({ "rows": resolved_rows(contracts) }));
    }
    // A parent's names are one JSON document ahead of the DBN.
    let mut names = Value::Object(serde_json::Map::new());
    let mut dbn = &body[..];
    if body.first() == Some(&b'{') {
        let mut docs = serde_json::Deserializer::from_slice(&body).into_iter::<Value>();
        names = docs.next().ok_or("no names")?.map_err(|e| e.to_string())?;
        dbn = &body[docs.byte_offset()..];
    }
    let (dataset, ..) = target(ask, at_utc).map_err(|e| e.to_string())?;
    let words = |e: taji_plugin::vendor::brokerage::BrokerageError| e.to_string();
    let rows: Vec<Value> = match format {
        STATISTICS_FORMAT => crate::decode(dbn, crate::statistic_of)
            .map_err(words)?
            .iter()
            .map(|stat| stat_row(dataset, stat))
            .collect(),
        IMBALANCE_FORMAT => crate::decode(dbn, crate::imbalance_of)
            .map_err(words)?
            .iter()
            .map(|imbalance| imbalance_row(dataset, imbalance))
            .collect(),
        INSTRUMENT_FORMAT | SEARCH_FORMAT => {
            let definitions = crate::decode(dbn, crate::future_definition_of).map_err(words)?;
            let mut rows = listing(definitions, ask.product == DataProduct::Search);
            let lead = match (ask.product, parent(ask), rows.first()) {
                (DataProduct::Search, Some(root), Some(first)) => {
                    Some(continuous_row(root.trim_end_matches(".FUT"), first))
                }
                _ => None,
            };
            if let Some(lead) = lead {
                rows.insert(0, lead);
            }
            rows
        }
        _ => return Err(format!("no parser for {format}")),
    };
    Ok(json!({ "rows": rows, "symbols": names }))
}

/// A continuous or parent future's contracts as rows, a mapping each: the
/// contract `symbol` was from the interval's first day, which it trades as
/// through `until`, the day before `valid_to`; the last interval, which the
/// ask's end cut rather than a roll, through that end.
fn resolved_rows(mut contracts: Vec<Contract>) -> Vec<Value> {
    contracts.sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.symbol.cmp(&b.symbol)));
    let end = contracts.iter().map(|m| m.to).max();
    contracts
        .iter()
        .map(|m| {
            let until = if Some(m.to) == end {
                Some(m.to)
            } else {
                m.to.yesterday().ok()
            };
            let trades_as = (m.raw_symbol.as_deref())
                .and_then(|raw| Subject::of_row(InstrumentClass::Future, raw).ok())
                .map(|item| item.to_string());
            json!({
                "trades_as": trades_as,
                "until": until.map(|day| day.to_string()),
                "ts_utc": m.from.to_zoned_datetime(jiff::tz::TimeZone::UTC).map_or(0, |at| at.timestamp().as_second()),
                "symbol": m.symbol,
                "resolves_to": m.raw_symbol,
                "instrument_id": m.instrument_id,
                "valid_from": m.from.to_string(),
                "valid_to": m.to.to_string(),
            })
        })
        .collect()
}

/// One batch job's identity: dataset, schema, symbol, from, to.
pub(crate) type JobKey = (String, String, String, i64, i64);

/// What one look at a batch job's state answers.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Done: download its files and answer the rows.
    Rows,
    /// Expired or gone: drop it and submit the ask again.
    Resubmit,
    /// Received, queued, processing or unknown: answer at once, the job keeps
    /// running.
    AskAgain,
}

fn next(state: &str) -> Next {
    // `queued`, `processing`, or any other word (`received` was a state once):
    // the job may still run, and a second submit would bill it twice.
    match state {
        "done" => Next::Rows,
        "expired" | "missing" => Next::Resubmit,
        _ => Next::AskAgain,
    }
}

/// `target`'s records, each through `read`; an ask the stream refuses as
/// oversize is bought as a [`batch`] job.
async fn fetch<T>(
    db: &Databento,
    cx: &Cx,
    client: &DatabentoClient,
    target: &Target,
    read: Read<T>,
) -> Result<Vec<T>, VendorError> {
    let (dataset, schema, stype_in, symbol, from, to) = target;
    let fetched = cx
        .call(async {
            Ok(client
                .get_range(dataset, schema, *stype_in, symbol, *from, *to, read)
                .await)
        })
        .await?;
    match fetched {
        Err(e) if crate::oversize(&e) => batch(db, cx, client, target, read).await,
        rows => rows.map_err(plugin::vendor_error),
    }
}

/// The ask a streaming `get_range` refused as oversize, as a batch job: the
/// job this process holds for it, else the vendor's own job for it (a restart
/// forgets what was held), else a new one; looked at once and never waited on,
/// because `read` runs under the hub's store lock. The job's id once it is done.
async fn batch_job(
    db: &Databento,
    cx: &Cx,
    client: &DatabentoClient,
    target: &Target,
) -> Result<String, VendorError> {
    let (dataset, schema, stype_in, symbol, from, to) = target.clone();
    let key: JobKey = (dataset.into(), schema.into(), symbol.clone(), from, to);
    let jobs = || lock(&db.batch_jobs);
    let unconfirmed = || {
        VendorError::Vendor(format!(
            "{SUBMIT_UNCONFIRMED}: a batch job for {symbol} {schema} may be billed and named no \
             job, so it is not submitted again; check the Databento portal's batch jobs"
        ))
    };
    // The vendor's own job for this ask, from this process or an earlier one,
    // else a new one; a listing that fails refuses the read before any submit.
    let place = async || -> Result<(String, String), VendorError> {
        if let Some(job) = cx
            .call(async {
                client
                    .find_job(dataset, schema, stype_in, &symbol, from, to)
                    .await
                    .map_err(plugin::vendor_error)
            })
            .await?
        {
            log::info!(
                "hub: databento batch job {} adopted for {symbol} {schema}",
                job.id
            );
            jobs().insert(key.clone(), job.id.clone());
            return Ok((job.id, job.state));
        }
        let submitted = cx
            .call(async {
                Ok(client
                    .submit_job(dataset, schema, stype_in, &symbol, from, to)
                    .await)
            })
            .await?;
        let job = match submitted {
            Err(BrokerageError::AckedUnconfirmed(why)) => {
                log::warn!("hub: {why}");
                // Held for the process in place of a job id: never resubmitted.
                jobs().insert(key.clone(), SUBMIT_UNCONFIRMED.into());
                return Err(unconfirmed());
            }
            job => job.map_err(plugin::vendor_error)?,
        };
        log::info!("hub: databento batch job {} for {symbol} {schema}", job.id);
        jobs().insert(key.clone(), job.id.clone());
        Ok((job.id, job.state))
    };
    let state = async |id: &str| -> Result<String, VendorError> {
        Ok(cx
            .call(async { client.list_jobs().await.map_err(plugin::vendor_error) })
            .await?
            .into_iter()
            .find(|job| job.id == id)
            .map_or_else(|| "missing".to_string(), |job| job.state))
    };
    let held = jobs().get(&key).cloned();
    let (mut id, mut now) = match held {
        Some(id) if id == SUBMIT_UNCONFIRMED => return Err(unconfirmed()),
        Some(id) => {
            let now = state(&id).await?;
            (id, now)
        }
        None => place().await?,
    };
    // Only a job an earlier read held is replaced, and only through `place`.
    if next(&now) == Next::Resubmit {
        (id, now) = place().await?;
    }
    if next(&now) != Next::Rows {
        return Err(VendorError::Vendor(format!(
            "batch job {id} {now}; ask again"
        )));
    }
    jobs().remove(&key);
    Ok(id)
}

/// [`batch_job`]'s files, each record through `read`.
async fn batch<T>(
    db: &Databento,
    cx: &Cx,
    client: &DatabentoClient,
    target: &Target,
    read: Read<T>,
) -> Result<Vec<T>, VendorError> {
    let id = batch_job(db, cx, client, target).await?;
    cx.call(async {
        client
            .read_job(&id, read)
            .await
            .map_err(plugin::vendor_error)
    })
    .await
}

/// `metadata.get_cost` of one symbol over `span`.
async fn priced(
    cx: &Cx,
    client: &crate::DatabentoClient,
    dataset: &str,
    schema: &str,
    stype_in: Stype,
    symbol: &str,
    (from, to): (i64, i64),
) -> Result<Decimal, BrokerageError> {
    cx.call(async {
        Ok(client
            .get_cost(dataset, schema, stype_in, symbol, from, to)
            .await)
    })
    .await
    .map_err(gated)?
}

/// What a chain's kept pages cost on the sessions they answered, off the trailer;
/// zero for any other body.
async fn billed(db: &Databento, cx: &Cx, ask: &Unit, raw: &Raw) -> Result<Decimal, VendorError> {
    if raw.format != CHAINS_FORMAT {
        return Ok(Decimal::ZERO);
    }
    let (dataset, schema, stype_in, ..) = target(ask, taji_plugin::clock::now().as_second())?;
    let client = db.client(cx)?;
    let told: Value = raw
        .pages
        .last()
        .and_then(|trailer| serde_json::from_slice(trailer).ok())
        .unwrap_or_default();
    let mut sum = Decimal::ZERO;
    for page in told["chain_read"]["pages"].as_array().into_iter().flatten() {
        let (Some(session), Some(parent)) = (page["session"].as_i64(), page["parent"].as_str())
        else {
            continue;
        };
        let span = (session, session + 86_400);
        sum += priced(cx, &client, dataset, schema, stype_in, parent, span)
            .await
            .map_err(plugin::vendor_error)?;
    }
    Ok(sum)
}

/// `metadata.get_cost` for exactly what [`read`] would buy over the ask.
async fn cost(db: &Databento, cx: &Cx, ask: &Unit) -> Result<Decimal, VendorError> {
    let (dataset, schema, stype_in, symbol, from, to) =
        target(ask, taji_plugin::clock::now().as_second())?;
    let client = db.client(cx)?;
    admit(catalog(cx, &client).await?, ask.product, dataset, from)?;
    let client = &client;
    let quote = move |parent: String, from, to| async move {
        priced(cx, client, dataset, schema, stype_in, &parent, (from, to)).await
    };
    let refused = |e: BrokerageError| {
        if crate::unlisted(&e) {
            return VendorError::NotListed {
                provider: provider(),
                symbol: ask.asked.as_ref().map_or_else(String::new, Subject::key),
            };
        }
        plugin::vendor_error(e)
    };
    if ask.product == DataProduct::Chains {
        let sessions = chain_sessions(ask, taji_plugin::clock::now().as_second());
        let symbol = &symbol;
        let quote = move |from, to| async move {
            let mut sum = Decimal::ZERO;
            for parent in symbol.split(',') {
                sum += quote(parent.to_string(), from, to).await?;
            }
            Ok(sum)
        };
        return newest(&sessions, quote)
            .await
            .map(|(cost, _)| cost)
            .map_err(refused);
    }
    if ask.product == DataProduct::OptionFlow {
        let since = from - from.rem_euclid(86_400);
        let mut sum = Decimal::ZERO;
        for parent in symbol.split(',') {
            sum += quote(parent.to_string(), from, to).await.map_err(refused)?;
            sum += priced(
                cx,
                client,
                dataset,
                "definition",
                stype_in,
                parent,
                (since, to),
            )
            .await
            .map_err(refused)?;
        }
        return Ok(sum);
    }
    quote(symbol, from, to).await.map_err(refused)
}

/// UTC nanoseconds -> `YYYY-MM-DD`.
fn date_of(ns: i64) -> String {
    jiff::Timestamp::from_second(ns.div_euclid(1_000_000_000))
        .map(|ts| ts.strftime("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// A parent's outright `definition` rows as contract facts, each `knowable`
/// when sent: one per session and contract, or for a search each contract's
/// first, its listing day. `symbol` is the vendor's raw symbol (`MNQZ5`),
/// `facts` its tick and multiplier.
fn listing(mut definitions: Vec<FutureDefinition>, first: bool) -> Vec<Value> {
    definitions.sort_by(|a, b| (a.ts_recv_ns, &a.raw_symbol).cmp(&(b.ts_recv_ns, &b.raw_symbol)));
    let mut seen = std::collections::BTreeSet::new();
    definitions
        .iter()
        .filter(|d| !first || seen.insert(d.raw_symbol.clone()))
        .map(|d| {
            let at = d.ts_recv_ns.div_euclid(1_000_000_000);
            let expiry = date_of(d.expiration_ns);
            let facts = Facts {
                multiplier: d.multiplier,
                ticks: Some(Ticks::one(d.tick)),
                ..Facts::default()
            };
            json!({
                "ts_utc": at,
                "knowable": (d.ts_recv_ns + 999_999_999).div_euclid(1_000_000_000),
                "symbol": d.raw_symbol,
                "exchange": d.exchange,
                "name": null,
                "tradable": null,
                "expiry": expiry,
                "facts": facts,
                "instrument_id": d.instrument_id,
            })
        })
        .collect()
}

/// The root's front continuous future in Databento's `continuous` spelling
/// (`MNQ.c.0`), which `definition` never lists: the first dated row's venue,
/// stamps and facts, undated and never orderable.
fn continuous_row(root: &str, first: &Value) -> Value {
    json!({
        "ts_utc": first["ts_utc"],
        "knowable": first["knowable"],
        "symbol": format!("{root}.c.0"),
        "exchange": first["exchange"],
        "name": null,
        "tradable": false,
        "expiry": null,
        "facts": first["facts"],
        "instrument_id": null,
    })
}

/// One statistic in the vendor's own field names, `ts_utc` its `ts_recv` second.
fn stat_row(dataset: &str, stat: &Statistic) -> Value {
    json!({
        "ts_utc": stat.ts_recv_ns.div_euclid(1_000_000_000),
        "ts_recv_ns": stat.ts_recv_ns,
        "ts_event_ns": stat.ts_event_ns,
        "dataset": dataset,
        "publisher_id": stat.publisher_id,
        "instrument_id": stat.instrument_id,
        "ts_ref_ns": stat.ts_ref_ns,
        "price": stat.price,
        "quantity": stat.quantity,
        "sequence": stat.sequence,
        "stat_type": stat.stat_type,
        "channel_id": stat.channel_id,
        "update_action": stat.update_action,
        "stat_flags": stat.stat_flags,
    })
}

/// One imbalance in the vendor's own field names, `ts_utc` its `ts_recv` second.
fn imbalance_row(dataset: &str, imbalance: &Imbalance) -> Value {
    json!({
        "ts_utc": imbalance.ts_recv_ns.div_euclid(1_000_000_000),
        "ts_recv_ns": imbalance.ts_recv_ns,
        "ts_event_ns": imbalance.ts_event_ns,
        "dataset": dataset,
        "publisher_id": imbalance.publisher_id,
        "instrument_id": imbalance.instrument_id,
        "ref_price": imbalance.ref_price,
        "auction_time_ns": imbalance.auction_time_ns,
        "cont_book_clr_price": imbalance.cont_book_clr_price,
        "auct_interest_clr_price": imbalance.auct_interest_clr_price,
        "ssr_filling_price": imbalance.ssr_filling_price,
        "ind_match_price": imbalance.ind_match_price,
        "upper_collar": imbalance.upper_collar,
        "lower_collar": imbalance.lower_collar,
        "paired_qty": imbalance.paired_qty,
        "total_imbalance_qty": imbalance.total_imbalance_qty,
        "market_imbalance_qty": imbalance.market_imbalance_qty,
        "unpaired_qty": imbalance.unpaired_qty,
        "auction_type": imbalance.auction_type,
        "side": imbalance.side,
        "auction_status": imbalance.auction_status,
        "freeze_status": imbalance.freeze_status,
        "num_extensions": imbalance.num_extensions,
        "unpaired_side": imbalance.unpaired_side,
        "significant_imbalance": imbalance.significant_imbalance,
    })
}

/// The schema a live session subscribes for a history `schema`: a print's `tbbo`
/// or `tcbbo` is `trades`, since a live `tbbo` frame is an `mbp-1` one (rtype 1)
/// and its quote is the hub's live one.
fn live_schema(schema: &'static str) -> &'static str {
    match schema {
        "tbbo" | "tcbbo" => "trades",
        other => other,
    }
}

/// `ask`'s schema on the seated live session for its dataset, `from` a replay
/// on its own session; each record a [`tick_event`].
fn open_ticks(
    db: &Databento,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let (dataset, schema) = schema(ask.class, ask.product)
        .filter(|(_, schema)| !matches!(*schema, "definition" | "statistics" | "imbalance"))
        .ok_or_else(|| VendorError::NoSource(ask.product.wire().to_string()))?;
    let by_order = ask.product == DataProduct::Depth && ask.class == InstrumentClass::Future;
    if by_order && ask.from.is_some() {
        let _ = tx.send(TickEvent::Refused {
            status: 400,
            why: "a future's depth streams from the gateway's snapshot: it takes no `from`".into(),
        });
        return Ok(cx.spawn(async {}));
    }
    let schema = live_schema(schema);
    let stream = db.live()?;
    // The live gateway subscribes a raw symbol alone.
    let Some((Stype::RawSymbol, symbol)) = crate::spell(&ask.asked) else {
        return Err(VendorError::NoSource(format!(
            "databento streams no {}",
            ask.asked
        )));
    };
    let (product, from, class, asked) = (ask.product, ask.from, ask.class, ask.asked.key());
    Ok(cx.spawn(async move {
        let why = if by_order {
            Some(stream.orders(dataset, &symbol, &tx).await)
        } else {
            match stream
                .subscribe_records(dataset, schema, &symbol, from)
                .await
            {
                Err(e) => Some(e.to_string()),
                Ok(ticks) => {
                    relay_ticks(ticks, &tx, &asked, class, product, dataset)
                        .await
                        .0
                }
            }
        };
        if let Some(why) = why {
            let _ = tx.send(TickEvent::Lapsed(why));
        }
    }))
}

async fn relay_ticks(
    mut ticks: broadcast::Receiver<Tick>,
    tx: &TickTx,
    asked: &str,
    class: InstrumentClass,
    product: DataProduct,
    dataset: &str,
) -> (Option<String>, u64) {
    let mut lagged = 0u64;
    loop {
        match ticks.recv().await {
            Ok(tick) => {
                let now = ticks::now_ns();
                if let Some(event) = tick_event(asked, class, product, dataset, &tick, now)
                    && tx.send(event).is_err()
                {
                    return (None, lagged);
                }
            }
            Err(broadcast::error::RecvError::Lagged(n)) => {
                lagged = lagged.saturating_add(n);
                log::warn!("databento tick relay lagged by {n} frames for {asked}");
            }
            Err(broadcast::error::RecvError::Closed) => {
                return (
                    Some(format!("the Databento {dataset} session ended")),
                    lagged,
                );
            }
        }
    }
}

/// One streamed record as its event taken at `now`: a print at its
/// `ts_event` (`None` without a price), the top of book as `symbol`'s quote at
/// `ts_event`; a book record or a
/// status message the frame [`depth_rows`] or [`status_rows`] maps off its
/// [`tick_row`]. A message of another product's kind is none.
fn tick_event(
    symbol: &str,
    class: InstrumentClass,
    product: DataProduct,
    dataset: &str,
    tick: &Tick,
    now: i64,
) -> Option<TickEvent> {
    let of = (symbol, class, provider());
    let body = || json!({"symbol": symbol, "stype_in": "raw_symbol", "rows": [tick_row(product, dataset, tick)]});
    match (product, tick) {
        (DataProduct::Trades, Tick::Record(record)) => {
            trade_tick(of, dataset, record, now).map(TickEvent::Trade)
        }
        (DataProduct::Quotes, Tick::Record(record)) => {
            quote_tick(of, record, now).map(TickEvent::Quote)
        }
        (DataProduct::Depth, Tick::Record(_)) => ticks::batched(
            "databento book",
            reference::depth::to_batch(&depth_rows(&body(), 0)),
        ),
        (DataProduct::Status, Tick::Status(_)) => ticks::batched(
            "databento status",
            reference::status::to_batch(&status_rows(&body(), 0)),
        ),
        _ => None,
    }
}

/// A trades record as `of`'s print at its `ts_event`, taken at `ts_init`,
/// with the aggressor a `GLBX.MDP3` `side` states (`B` buy, `A` sell, `N` none,
/// databento.com/docs/schemas-and-data-formats/trades), and the bid and ask of
/// a `tbbo` or `tcbbo` record's one level, "the BBO immediately before the
/// effect of each trade" (/schemas-and-data-formats/tbbo); `None` without a price.
fn trade_tick(
    of: ticks::Of<'_>,
    dataset: &str,
    record: &Record,
    ts_init: i64,
) -> Option<TradeTick> {
    // `last_eligible` stays `None`: every Databento print judges a stop.
    let print = ticks::print(
        &row(DataProduct::Trades, dataset, record),
        of,
        ("price", "size", ""),
        (Some(record.ts_event_ns), ts_init),
    )?;
    let aggressor = match (dataset, record.side.as_str()) {
        ("GLBX.MDP3", "B") => Some(Aggressor::Buy),
        ("GLBX.MDP3", "A") => Some(Aggressor::Sell),
        _ => None,
    };
    let quote = record.levels.first();
    Some(TradeTick {
        aggressor,
        bid: quote.and_then(|q| q.bid_px),
        ask: quote.and_then(|q| q.ask_px),
        ..print
    })
}

/// A book record's top level as `of`'s quote at its `ts_event`, taken at
/// `ts_init`; `None` with no level or no side.
fn quote_tick(of: ticks::Of<'_>, record: &Record, ts_init: i64) -> Option<QuoteTick> {
    let size = |px: Option<rust_decimal::Decimal>, size: u64| px.map(|_| size.into());
    let level = record.levels.first()?;
    let book = [
        level.bid_px,
        level.ask_px,
        size(level.bid_px, level.bid_sz),
        size(level.ask_px, level.ask_sz),
    ];
    ticks::quote_tick(of, book, (Some(record.ts_event_ns), ts_init), None)
}

fn tick_row(product: DataProduct, dataset: &str, tick: &Tick) -> Value {
    match tick {
        Tick::Record(record) => row(product, dataset, record),
        Tick::Status(status) => status_row(dataset, status),
    }
}

/// One trading-state change in the vendor's own field names, `ts_utc` its
/// `ts_recv` second.
fn status_row(dataset: &str, status: &Status) -> Value {
    json!({
        "ts_utc": status.ts_recv_ns.div_euclid(1_000_000_000),
        "ts_recv_ns": status.ts_recv_ns,
        "ts_event_ns": status.ts_event_ns,
        "dataset": dataset,
        "publisher_id": status.publisher_id,
        "instrument_id": status.instrument_id,
        "action": status.action,
        "reason": status.reason,
        "trading_event": status.trading_event,
        "is_trading": status.is_trading,
        "is_quoting": status.is_quoting,
        "is_short_sell_restricted": status.is_short_sell_restricted,
    })
}

/// One record in the vendor's own field names; `levels` on the book schemas
/// alone, and `null` for a field the schema does not carry (`cmbp-1` has no
/// `depth`, `sequence` or counts, `mbp-*` no per-side publisher).
fn row(product: DataProduct, dataset: &str, record: &Record) -> Value {
    let mut row = json!({
        "ts_utc": record.ts_recv_ns.div_euclid(1_000_000_000),
        "ts_recv_ns": record.ts_recv_ns,
        "ts_event_ns": record.ts_event_ns,
        "dataset": dataset,
        "publisher_id": record.publisher_id,
        "action": record.action,
        "side": record.side,
        "depth": record.depth,
        "price": record.price,
        "size": record.size,
        "flags": record.flags,
        "sequence": record.sequence,
    });
    if product != DataProduct::Trades {
        row["levels"] = record
            .levels
            .iter()
            .map(|level| {
                json!({
                    "bid_px": level.bid_px,
                    "ask_px": level.ask_px,
                    "bid_sz": level.bid_sz,
                    "ask_sz": level.ask_sz,
                    "bid_ct": level.bid_ct,
                    "ask_ct": level.ask_ct,
                    "bid_pb": level.bid_pb,
                    "ask_pb": level.ask_pb,
                })
            })
            .collect();
    }
    row
}

/// The body's rows with their symbol: the row's own, else, for a body of one
/// instrument (`stype_in` is `raw_symbol`; absent is not trusted), the body's. A parent or
/// continuous body holds many instruments, each row carrying an
/// `instrument_id` only, named by the body's `symbols` map (id to raw symbol,
/// a parent's by [`contract_names`]). A row left unnamed is dropped.
fn symbol_rows(raw: &Value) -> impl Iterator<Item = (String, &Value)> {
    let single = raw["stype_in"].as_str() == Some("raw_symbol");
    let body = raw["symbol"].as_str().filter(|_| single);
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(move |row| {
            let symbol = row["symbol"]
                .as_str()
                .or(body)
                .or_else(|| raw["symbols"][row["instrument_id"].as_u64()?.to_string()].as_str())?;
            (!symbol.is_empty()).then(|| (symbol.to_string(), row))
        })
}

/// A price or size as the JSON states it (a string, which is how a `Decimal`
/// serializes, or a number), parsed from its text.
fn decimal(v: &Value) -> Option<Decimal> {
    match v {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

/// A stamp in nanoseconds, positive.
fn ns(v: &Value) -> Option<i64> {
    v.as_i64().filter(|ns| *ns > 0)
}

/// A venue's `Y`/`N` state; `~` (unknown) is null.
fn yes_no(v: &Value) -> Option<bool> {
    match v.as_str()? {
        "Y" => Some(true),
        "N" => Some(false),
        _ => None,
    }
}

/// `instrument` rows off a parent's `definition` ([`listing`]), knowable at
/// the record's `ts_recv` rounded up to the second. A continuous mapping row (`resolves_to`) is
/// symbology, not a definition, and is dropped.
pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    symbol_rows(raw)
        .filter(|(_, row)| row.get("resolves_to").is_none())
        .map(|(symbol, row)| {
            let rungs: Vec<reference::TickRung> = row["facts"]["ticks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|rung| {
                    Some(reference::TickRung {
                        from: decimal(&rung["from"])?,
                        increment: decimal(&rung["increment"])?,
                    })
                })
                .collect();
            reference::instrument::Row {
                symbol,
                knowable_utc: reference::knowable(row["knowable"].as_i64(), None, first_seen),
                class: Some(InstrumentClass::Future.wire().into()),
                kind: Some("future".into()),
                exchange: row["exchange"].as_str().map(str::to_string),
                tick_size: rungs.first().map(|rung| rung.increment),
                tick_schedule: if rungs.len() > 1 { rungs } else { Vec::new() },
                multiplier: decimal(&row["facts"]["multiplier"]),
                tradable: row["tradable"].as_bool(),
                expiry_date: row["expiry"].as_str().and_then(|d| d.parse().ok()),
                ..Default::default()
            }
        })
        .collect()
}

/// The `stat` word of a DBN `stat_type`; a type outside this table (best
/// bid and offer, fixing, net change, VWAP, volatility, delta, uncrossing,
/// block and venue volumes) has no word and its row is dropped.
fn stat_of_type(stat_type: u64, dataset: &str) -> Option<reference::Stat> {
    use reference::Stat::{
        ClearedVolume, Close, High, Indicative, Low, LuldLower, LuldUpper, Open, OpenInterest,
        Settlement,
    };
    let equities = dataset.starts_with("XNAS") || dataset.starts_with("EQUS");
    Some(match stat_type {
        1 => Open,
        2 => Indicative,
        3 => Settlement,
        4 => Low,
        5 => High,
        6 => ClearedVolume,
        9 => OpenInterest,
        11 => Close,
        // CME's 17 and 18 are daily price limits, not LULD: no word.
        17 if equities => LuldUpper,
        18 if equities => LuldLower,
        _ => return None,
    })
}

/// `statistics` rows off [`stat_row`]s: `ts_event` the venue's, `ts_init` the
/// `ts_recv` the range filters on, `ts_ref` the reference day.
pub(crate) fn statistics_rows(raw: &Value, _first_seen: i64) -> Vec<reference::statistics::Row> {
    symbol_rows(raw)
        .filter_map(|(symbol, row)| {
            Some(reference::statistics::Row {
                symbol,
                ts_event: ns(&row["ts_event_ns"])?,
                ts_init: ns(&row["ts_recv_ns"])?,
                ts_ref: ns(&row["ts_ref_ns"]),
                stat: Some(stat_of_type(
                    row["stat_type"].as_u64()?,
                    row["dataset"].as_str().unwrap_or_default(),
                )?),
                price: decimal(&row["price"]),
                quantity: decimal(&row["quantity"]),
                update_action: match row["update_action"].as_u64() {
                    Some(1) => Some("new".into()),
                    Some(2) => Some("delete".into()),
                    _ => None,
                },
                computed: Vec::new(),
                provider: None,
                delayed: None,
                delay_s: None,
            })
        })
        .collect()
}

/// `imbalance` rows off [`imbalance_row`]s. `auction_price` is the auction
/// interest clearing price and `indicative_price` the continuous-book (near)
/// clearing price.
pub(crate) fn imbalance_rows(raw: &Value, _first_seen: i64) -> Vec<reference::imbalance::Row> {
    symbol_rows(raw)
        .filter_map(|(symbol, row)| {
            Some(reference::imbalance::Row {
                symbol,
                ts_event: ns(&row["ts_event_ns"])?,
                ts_init: ns(&row["ts_recv_ns"])?,
                ref_price: decimal(&row["ref_price"]),
                // Nasdaq's near price; `ind_match_price` is undefined on XNAS.
                indicative_price: decimal(&row["cont_book_clr_price"]),
                auction_price: decimal(&row["auct_interest_clr_price"]),
                paired_qty: decimal(&row["paired_qty"]),
                imbalance_qty: decimal(&row["total_imbalance_qty"]),
                side: Some(
                    match row["side"].as_str() {
                        Some("B") => "buy",
                        Some("A") => "sell",
                        _ => "none",
                    }
                    .into(),
                ),
                auction: Some(
                    match row["auction_type"].as_str() {
                        Some("O") => "open",
                        Some("C") => "close",
                        Some("H") => "halt",
                        _ => "other",
                    }
                    .into(),
                ),
            })
        })
        .collect()
}

/// `status` rows off [`status_row`]s. `action`, `reason` and `trading_event`
/// are the vendor's numeric codes as text, unpinned.
pub(crate) fn status_rows(raw: &Value, _first_seen: i64) -> Vec<reference::status::Row> {
    let code = |v: &Value| v.as_u64().map(|code| code.to_string());
    symbol_rows(raw)
        .filter_map(|(symbol, row)| {
            Some(reference::status::Row {
                symbol,
                ts_event: ns(&row["ts_event_ns"])?,
                ts_init: ns(&row["ts_recv_ns"])?,
                action: code(&row["action"]),
                reason: code(&row["reason"]),
                trading_event: code(&row["trading_event"]),
                is_trading: yes_no(&row["is_trading"]),
                is_quoting: yes_no(&row["is_quoting"]),
                is_short_restricted: yes_no(&row["is_short_sell_restricted"]),
            })
        })
        .collect()
}

/// `depth` rows off [`row`]s of a book schema: one record is the whole book,
/// a row per populated side of each level, `level` 0 the top (the record's
/// `levels` order). `count` is the vendor's order count.
pub(crate) fn depth_rows(raw: &Value, _first_seen: i64) -> Vec<reference::depth::Row> {
    symbol_rows(raw)
        .flat_map(|(symbol, row)| {
            let (Some(ts_event), Some(ts_init)) = (ns(&row["ts_event_ns"]), ns(&row["ts_recv_ns"]))
            else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for (level, book) in row["levels"].as_array().into_iter().flatten().enumerate() {
                for (side, px, sz, ct) in [
                    ("bid", "bid_px", "bid_sz", "bid_ct"),
                    ("ask", "ask_px", "ask_sz", "ask_ct"),
                ] {
                    let Some(price) = decimal(&book[px]) else {
                        continue;
                    };
                    out.push(reference::depth::Row {
                        symbol: symbol.clone(),
                        ts_event,
                        ts_init,
                        side: Some(side.into()),
                        level: level as i64,
                        price: Some(price),
                        size: decimal(&book[sz]),
                        count: book[ct].as_i64(),
                        ..Default::default()
                    });
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }
    use std::collections::BTreeMap;

    use super::*;
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_trading::hub::fake;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        plugin::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    #[test]
    fn no_class_is_by_order_until_its_live_session_is_measured() {
        assert!(FACTS.by_order.is_empty());
    }

    #[test]
    fn depth_states_its_book_scope() {
        use taji_plugin::vendor::BookScope;
        assert_eq!(
            FACTS.book,
            &[
                (
                    InstrumentClass::Equity,
                    BookScope {
                        levels: Some(10),
                        venues: Some(&["XNAS"])
                    }
                ),
                (
                    InstrumentClass::Future,
                    BookScope {
                        levels: Some(10),
                        venues: Some(&["XCME", "XCBT", "XNYM", "XCEC"])
                    }
                ),
            ]
        );
    }

    /// `key`, a Databento key admitted toward loopback.
    pub(super) fn databento_login(key: &str) -> Login {
        taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
            plugin: crate::ID,
            record: crate::ID,
            identity: &["key"],
            fields: vec![("key", zeroize::Zeroizing::new(key.to_owned()))],
            hosts: &["127.0.0.1"],
            reveal: &["key"],
        })
    }

    /// A hub over a fresh store, Databento among its sources, and the
    /// store's directory.
    fn databento_hub() -> (tempfile::TempDir, Arc<taji_trading::hub::Hub>) {
        let (tmp, store) = fake::store();
        let sources = databento_over(Arc::new(Databento::default()));
        let runtime = tokio::runtime::Handle::current();
        (
            tmp,
            taji_trading::hub::Hub::sourced(Vec::new(), sources, runtime, store),
        )
    }

    /// The built-in sources and `databento`.
    pub(super) fn databento_over(databento: Arc<Databento>) -> Vec<Arc<dyn Source>> {
        let mut all = taji_trading::hub::Vendors::builtin().seat().0;
        all.push(databento);
        all
    }

    /// A realtime plan is `plan`; with no grant the tier is null.
    #[test]
    fn the_link_tier_folds_the_probed_grants() {
        let source = Databento::default();
        assert_eq!(source.link_tier(&|_| Some(Access::Realtime)), Some("plan"));
        assert_eq!(source.link_tier(&|_| None), None);
    }

    #[test]
    fn its_replays_reach_back_one_day() {
        assert_eq!(FACTS.replay_s, Some(86_400));
    }

    fn ask(product: DataProduct, class: InstrumentClass, from: Option<i64>) -> Unit {
        Unit {
            product,
            class,
            asked: "equity:AAPL".parse().ok(),
            from,
            to: from.map(|from| from + 60),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        }
    }

    #[test]
    fn each_product_reads_its_own_dataset_schema_and_spelling() {
        use DataProduct::{Bars, Depth, Quotes, Trades};
        use InstrumentClass::{Equity, Future, Index, Option};
        let at = Some(1_790_087_400);
        let bought = |ask: Unit| target(&ask, 0).map(|(d, s, _, sym, _, _)| (d, s, sym));
        let on = |product, class: InstrumentClass, symbol: &str| Unit {
            asked: Subject::of_row(class, symbol).ok(),
            ..ask(product, class, at)
        };
        assert_eq!(
            bought(ask(Trades, Equity, at)).unwrap(),
            ("EQUS.MINI", "tbbo", "AAPL".into())
        );
        assert_eq!(
            bought(ask(Quotes, Equity, at)).unwrap(),
            ("EQUS.MINI", "mbp-1", "AAPL".into())
        );
        assert_eq!(
            bought(ask(Depth, Equity, at)).unwrap(),
            ("XNAS.ITCH", "mbp-10", "AAPL".into())
        );
        assert_eq!(
            bought(on(Depth, Future, "ESZ26")).unwrap(),
            ("GLBX.MDP3", "mbp-10", "ESZ6".into())
        );
        assert_eq!(
            bought(on(Quotes, Option, "AAPL260925C00340000")).unwrap(),
            ("OPRA.PILLAR", "cmbp-1", "AAPL  260925C00340000".into())
        );
        assert_eq!(
            bought(on(DataProduct::Statistics, Future, "ESZ26")).unwrap(),
            ("GLBX.MDP3", "statistics", "ESZ6".into())
        );
        assert_eq!(
            bought(ask(DataProduct::Statistics, Equity, at)).unwrap(),
            ("XNAS.ITCH", "statistics", "AAPL".into())
        );
        assert_eq!(
            bought(on(DataProduct::Statistics, Option, "AAPL260925C00340000")).unwrap(),
            ("OPRA.PILLAR", "statistics", "AAPL  260925C00340000".into())
        );
        assert_eq!(
            bought(ask(DataProduct::Imbalance, Equity, at)).unwrap(),
            ("XNAS.ITCH", "imbalance", "AAPL".into())
        );
        assert!(matches!(
            bought(ask(Quotes, Equity, None)),
            Err(VendorError::NoSource(_))
        ));
        let flow = Unit {
            asked: "equity:SPY".parse().ok(),
            ..ask(DataProduct::OptionFlow, Option, at)
        };
        let parents = |ask: &Unit| target(ask, 0).map(|(d, s, stype, sym, ..)| (d, s, stype, sym));
        assert_eq!(
            parents(&flow).unwrap(),
            ("OPRA.PILLAR", "tcbbo", Stype::Parent, "SPY.OPT".into())
        );
        let spx = Unit {
            asked: "index:SPX".parse().ok(),
            ..flow.clone()
        };
        assert_eq!(parents(&spx).unwrap().3, "SPX.OPT,SPXW.OPT");
        assert!(parents(&Unit { to: None, ..flow }).is_err());
        for (product, class) in [
            (Depth, Option),
            (Trades, Index),
            (Bars, Future),
            (DataProduct::Imbalance, Future),
        ] {
            assert!(
                matches!(
                    bought(ask(product, class, at)),
                    Err(VendorError::NoSource(_))
                ),
                "{product:?} {class:?}"
            );
        }
    }

    const FLOW_FROM: i64 = 1_795_618_800;
    const NS: i64 = 1_000_000_000;

    /// `SPY.OPT`'s hour of three `tcbbo` prints, read through a mock gateway: the
    /// first contract's `definition` states `first_quantity`, the second's none, the
    /// third has no definition.
    async fn option_flow_hour(first_quantity: Option<f64>) -> Vec<OptionPrint> {
        use databento::dbn::encode::{EncodeRecord as _, dbn::Encoder};
        use databento::dbn::record::str_to_c_chars;
        use databento::dbn::{
            Cmbp1Msg, InstrumentDefMsg, Metadata, RecordHeader, SType, Schema, rtype,
        };
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        const FROM: i64 = FLOW_FROM;
        const MIDNIGHT: i64 = 1_795_564_800;
        let dbn = |schema, write: &dyn Fn(&mut Encoder<&mut Vec<u8>>)| {
            let metadata = Metadata::builder()
                .dataset("OPRA.PILLAR")
                .schema(Some(schema))
                .start(0)
                .stype_in(Some(SType::Parent))
                .stype_out(SType::InstrumentId)
                .build();
            let mut out = Vec::new();
            write(&mut Encoder::new(&mut out, &metadata).unwrap());
            crate::tests::zstd(&out)
        };
        let tcbbo = dbn(Schema::Tcbbo, &|enc| {
            for (id, price, size, bid, ask, at) in [
                (100, 2.5, 3, Some(2.4), Some(2.6), 1),
                (200, 1.0, 2, None, Some(1.1), 2),
                (300, 9.0, 1, Some(8.9), Some(9.1), 3),
            ] {
                let mut msg = Cmbp1Msg::default_for_schema(Schema::Tcbbo);
                msg.hd = RecordHeader::new::<Cmbp1Msg>(
                    rtype::TCBBO,
                    1,
                    id,
                    (FROM * NS + at * NS - 5_000) as u64,
                );
                msg.ts_recv = (FROM * NS + at * NS) as u64;
                msg.price = (price * 1e9) as i64;
                msg.size = size;
                if let Some(bid) = bid {
                    msg.levels[0].bid_px = (bid * 1e9) as i64;
                }
                if let Some(ask) = ask {
                    msg.levels[0].ask_px = (ask * 1e9) as i64;
                }
                enc.encode_record(&msg).unwrap();
            }
        });
        let definition = dbn(Schema::Definition, &|enc| {
            for (id, symbol, strike, qty) in [
                (100, "SPY   261218C00600000", 600.0, first_quantity),
                (200, "SPY   261218P00590000", 590.0, None),
            ] {
                let mut msg = InstrumentDefMsg {
                    hd: RecordHeader::new::<InstrumentDefMsg>(rtype::INSTRUMENT_DEF, 1, id, 0),
                    expiration: 1_797_552_000_000_000_000,
                    strike_price: (strike * 1e9) as i64,
                    ..Default::default()
                };
                msg.raw_symbol = str_to_c_chars(symbol).unwrap();
                if let Some(qty) = qty {
                    msg.unit_of_measure_qty = (qty * 1e9) as i64;
                    msg.min_price_increment = 10_000_000;
                    msg.min_price_increment_amount = (qty * 1e7) as i64;
                    msg.display_factor = 1_000_000_000;
                }
                enc.encode_record(&msg).unwrap();
            }
        });
        let server = MockServer::start().await;
        let range = |schema: &str, start: i64, body: Vec<u8>| {
            Mock::given(matchers::path("/v0/timeseries.get_range"))
                .and(matchers::body_string_contains(format!("schema={schema}")))
                .and(matchers::body_string_contains("dataset=OPRA.PILLAR"))
                .and(matchers::body_string_contains("symbols=SPY.OPT"))
                .and(matchers::body_string_contains("stype_in=parent"))
                .and(matchers::body_string_contains(format!(
                    "start={}",
                    start * NS
                )))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
                .expect(1)
        };
        range("tcbbo", FROM, tcbbo).mount(&server).await;
        range("definition", MIDNIGHT, definition)
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v0/metadata.list_datasets"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"["OPRA.PILLAR"]"#))
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v0/metadata.get_dataset_range"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"start":"2013-04-01T00:00:00.000000000Z","end":"2030-01-01T00:00:00.000000000Z","schema":{}}"#,
            ))
            .mount(&server)
            .await;
        let (_store, hub) = databento_hub();
        let client = DatabentoClient::at(
            databento_login("test-databento-key-option-000000"),
            &server.uri(),
        );
        let databento = Databento {
            held: Some(Arc::new(client)),
            ..Databento::default()
        };
        let flow = Unit {
            asked: "equity:SPY".parse().ok(),
            to: Some(FROM + 3_600),
            ..ask(DataProduct::OptionFlow, InstrumentClass::Option, Some(FROM))
        };
        let cx = fake::cx(&hub, provider());
        let body = read(&databento, &cx, &flow).await.unwrap();
        server.verify().await;
        serde_json::from_value(body["rows"].clone()).unwrap()
    }

    /// An option flow is each parent's `tcbbo`, its records named and multiplied
    /// off the `definition` from the span's UTC midnight; a record with no
    /// definition is dropped, an undefined `unit_of_measure_qty` is no multiplier.
    #[tokio::test]
    async fn an_option_flow_hour_is_its_parents_tcbbo_named_by_its_definitions() {
        const FROM: i64 = FLOW_FROM;
        let prints = option_flow_hour(Some(100.0)).await;
        let print = |contract: &str,
                     price: f64,
                     size: u32,
                     (bid, ask, multiplier): (Option<f64>, Option<f64>, Option<f64>),
                     at: i64| OptionPrint {
            symbol: "SPY".into(),
            contract: contract.into(),
            price: d(price),
            size: Some(size.into()),
            bid: bid.map(d),
            ask: ask.map(d),
            multiplier: multiplier.map(d),
            exchange: None,
            conditions: None,
            ts_event: (FROM + at) * NS - 5_000,
            ts_init: (FROM + at) * NS,
            delayed: None,
        };
        assert_eq!(
            prints,
            [
                print(
                    "SPY   261218C00600000",
                    2.5,
                    3,
                    (Some(2.4), Some(2.6), Some(100.0)),
                    1
                ),
                print("SPY   261218P00590000", 1.0, 2, (None, Some(1.1), None), 2),
            ]
        );
    }

    /// OPRA's `definition` states no multiplier (README Open), so a print fills
    /// its size and quote and no multiplier.
    #[tokio::test]
    async fn an_option_flow_print_fills_what_facts_declares() {
        let prints = option_flow_hour(None).await;
        holds(InstrumentClass::Option, DataProduct::OptionFlow, &prints);
    }

    /// A quote tail buys the [`QUOTE_WINDOW`] seconds before its `to`, with no
    /// `limit` (`get_range`'s keeps the oldest); a span buys its own.
    #[tokio::test]
    async fn a_quote_tail_of_one_buys_the_window_before_its_to() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        const TO: i64 = FLOW_FROM;
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v0/timeseries.get_range"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        // The catalog is the process's: the same answers as `option_flow_hour`'s.
        Mock::given(matchers::path("/v0/metadata.list_datasets"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"["OPRA.PILLAR"]"#))
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v0/metadata.get_dataset_range"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"start":"2013-04-01T00:00:00.000000000Z","end":"2030-01-01T00:00:00.000000000Z","schema":{}}"#,
            ))
            .mount(&server)
            .await;
        let (_store, hub) = databento_hub();
        let client = DatabentoClient::at(
            databento_login("test-databento-key-quotes-000000"),
            &server.uri(),
        );
        let databento = Databento {
            held: Some(Arc::new(client)),
            ..Databento::default()
        };
        let cx = fake::cx(&hub, provider());
        let tail = Unit {
            asked: "option:SPY261218C00600000".parse().ok(),
            to: Some(TO),
            limit: Some(1),
            ..ask(DataProduct::Quotes, InstrumentClass::Option, None)
        };
        let span = Unit {
            from: Some(TO - 60),
            limit: None,
            ..tail.clone()
        };
        for unit in [&tail, &span] {
            read(&databento, &cx, unit).await.unwrap_err();
        }
        let sent: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.url.path() == "/v0/timeseries.get_range")
            .map(|r| String::from_utf8(r.body).unwrap())
            .collect();
        let bought = |from: i64| {
            format!(
                "dataset=OPRA.PILLAR&schema=cmbp-1&encoding=dbn&compression=zstd&stype_in=raw_symbol\
                 &stype_out=instrument_id&symbols=SPY+++261218C00600000&start={}&end={}",
                from * NS,
                TO * NS
            )
        };
        assert_eq!(sent, [bought(TO - 10), bought(TO - 60)]);
    }

    /// An item's kind reaches the client as the vendor's `stype_in`, the
    /// symbol spelled for it; a dated contract is `raw_symbol`. A continuous or
    /// parent item is its own store series, keyed apart from the dated contract.
    #[test]
    fn an_items_kind_is_the_stype_in_it_buys() {
        let on = |item: &str| Unit {
            asked: Some(item.parse().unwrap()),
            ..ask(
                DataProduct::Trades,
                InstrumentClass::Future,
                Some(1_790_087_400),
            )
        };
        let bought = |ask: Unit| target(&ask, 0).map(|(_, _, stype_in, sym, _, _)| (stype_in, sym));
        assert_eq!(
            bought(on("continuous:ES.C.0")).unwrap(),
            (Stype::Continuous, "ES.c.0".into())
        );
        assert_eq!(
            bought(on("parent:ES.FUT")).unwrap(),
            (Stype::Parent, "ES.FUT".into())
        );
        assert_eq!(
            bought(on("future:ESZ26")).unwrap(),
            (Stype::RawSymbol, "ESZ6".into())
        );
        let key = |item| fake::key(&on(item), provider());
        assert_ne!(key("continuous:ES.C.0"), key("future:ESZ26"));
        assert_ne!(key("parent:ES.FUT"), key("future:ESZ26"));
    }

    /// A chain is the root's parent, over the UTC day of the New York date:
    /// 01:00 UTC on the 24th is still the 23rd in New York.
    #[test]
    fn a_chain_buys_the_parent_for_the_new_york_day() {
        let chains = Unit {
            words: BTreeMap::from([("expiry".to_string(), "2026-10-16".to_string())]),
            ..ask(DataProduct::Chains, InstrumentClass::Option, None)
        };
        // 2026-09-24 01:00 UTC.
        let now = 1_790_211_600;
        let (dataset, schema, stype_in, symbol, from, to) = target(&chains, now).unwrap();
        assert_eq!(
            (dataset, schema, stype_in, symbol.as_str()),
            ("OPRA.PILLAR", "definition", Stype::Parent, "AAPL.OPT")
        );
        assert_eq!((from, to), (1_790_121_600, 1_790_208_000), "2026-09-23 UTC");
        let index = Unit {
            asked: Some("index:SPX".parse().unwrap()),
            ..chains.clone()
        };
        assert_eq!(target(&index, now).unwrap().3, "SPX.OPT,SPXW.OPT");
        let weekly = Unit {
            words: BTreeMap::from([("root".to_string(), "spxw".to_string())]),
            ..index
        };
        assert_eq!(target(&weekly, now).unwrap().3, "SPXW.OPT");
        assert_eq!(
            read::point_span(&chains, now + 6 * 3_600),
            (1_790_208_000, 1_790_294_400)
        );
    }

    fn chains() -> Unit {
        ask(DataProduct::Chains, InstrumentClass::Option, None)
    }

    const SEP_24: i64 = 1_790_208_000;
    const DAY: i64 = 86_400;

    fn not_yet() -> BrokerageError {
        BrokerageError::Refused {
            status: 422,
            body: "data_end_after_available_end: the end is after the available end".into(),
        }
    }

    fn unlicensed() -> BrokerageError {
        BrokerageError::Refused {
            status: 403,
            body: "license_not_found_unauthorized: a live data license is required".into(),
        }
    }

    /// Newest first, NYSE sessions alone: a Sunday starts at the Friday.
    #[test]
    fn a_chain_may_step_back_three_sessions() {
        let days = |now: i64| {
            chain_sessions(&chains(), now)
                .iter()
                .map(|(from, to)| {
                    assert_eq!(to - from, DAY);
                    date_of(from * 1_000_000_000)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            days(SEP_24 + 10 * 3_600),
            ["2026-09-24", "2026-09-23", "2026-09-22", "2026-09-21"]
        );
        assert_eq!(
            days(SEP_24 + 3 * DAY + 12 * 3_600),
            ["2026-09-25", "2026-09-24", "2026-09-23", "2026-09-22"]
        );
    }

    /// Today's 422 and yesterday's 403 each step back; any other refusal is
    /// the answer, and so is the last one when every session refuses.
    #[tokio::test]
    async fn a_refused_session_steps_back_and_nothing_else_does() {
        let sessions = chain_sessions(&chains(), SEP_24 + 10 * 3_600);
        let asked = std::cell::RefCell::new(Vec::new());
        let answer = newest(&sessions, async |from, _| {
            asked.borrow_mut().push(from);
            match from {
                f if f == SEP_24 => Err(not_yet()),
                f if f == SEP_24 - DAY => Err(unlicensed()),
                _ => Ok("rows"),
            }
        })
        .await;
        assert_eq!(answer.unwrap(), ("rows", SEP_24 - 2 * DAY));
        assert_eq!(asked.borrow().len(), 3);

        let asked = std::cell::Cell::new(0);
        let refused = newest(&sessions, async |_, _| -> Result<(), _> {
            asked.set(asked.get() + 1);
            Err(BrokerageError::Auth("databento refused the key".into()))
        })
        .await;
        assert!(matches!(refused, Err(BrokerageError::Auth(_))));
        assert_eq!(asked.get(), 1);

        let refused = newest(&sessions, async |_, _| -> Result<(), _> {
            Err(unlicensed())
        })
        .await;
        assert!(matches!(
            refused,
            Err(BrokerageError::Refused { status: 403, .. })
        ));
    }

    fn listed(symbol: &str, expiration_ns: i64, strike_price: f64, class: &str) -> Definition {
        Definition {
            ts_event_ns: 1,
            publisher_id: 30,
            instrument_id: 1,
            raw_symbol: symbol.into(),
            underlying: "AAPL".into(),
            expiration_ns,
            strike_price: d(strike_price),
            instrument_class: class.into(),
            multiplier: None,
        }
    }

    /// The device's budget gate prices what is bought: `get_cost` refuses
    /// today's unfinished session too, so the quote is the session before.
    #[tokio::test]
    async fn a_chain_is_priced_on_the_session_it_buys() {
        let sessions = chain_sessions(&chains(), SEP_24 + 10 * 3_600);
        let quoted = newest(&sessions, async |from, _| {
            if from == SEP_24 {
                Err(not_yet())
            } else {
                Ok(0.006)
            }
        })
        .await;
        assert_eq!(quoted.unwrap(), (0.006, SEP_24 - DAY));
    }

    #[test]
    fn a_chain_is_the_days_calls_and_puts_in_expiry_strike_right_order() {
        let (oct16, nov20) = (1_792_108_800_000_000_000, 1_795_132_800_000_000_000);
        let body = vec![
            listed("AAPL  261016C00345000", oct16, 345.0, "C"),
            listed("AAPL  261016P00340000", oct16, 340.0, "P"),
            listed("AAPL  261016C00340000", oct16, 340.0, "C"),
            listed("AAPL  261120C00300000", nov20, 300.0, "C"),
            listed("AAPL  261016F00000000", oct16, 1.0, "F"),
        ];
        let dated = Unit {
            words: BTreeMap::from([("expiry".to_string(), "2026-10-16".to_string())]),
            ..chains()
        };
        let chain = chain_from(&dated, SEP_24 + 10 * 3_600, &body, Vec::new()).unwrap();
        let rows: Vec<(&str, &str)> = chain["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["strike"].as_str().unwrap(),
                    row["right"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(rows, [("340", "Call"), ("340", "Put"), ("345", "Call")]);
        assert_eq!(chain["rows"][0]["contract"], "AAPL261016C00340000");
        assert_eq!(chain["expiries"][0]["expiry"], "2026-10-16");
        let every = Unit {
            words: BTreeMap::from([("expiry_to".to_string(), "2026-12-31".to_string())]),
            ..chains()
        };
        let chain = chain_from(&every, SEP_24 + 10 * 3_600, &body, Vec::new()).unwrap();
        assert_eq!(chain["rows"].as_array().unwrap().len(), 4);
        fake::round_trips(&serde_json::from_value::<Vec<ChainRow>>(chain["rows"].clone()).unwrap());
        // A listing states the contract's name and nothing else; the table's facts are the kernel's.
        holds(
            InstrumentClass::Option,
            DataProduct::Chains,
            &listings("AAPL", &body),
        );
    }

    #[test]
    fn a_read_before_its_datasets_start_or_off_the_key_is_refused() {
        let catalog = Catalog {
            datasets: vec!["XNAS.ITCH".into(), "EQUS.SUMMARY".into()],
            spans: BTreeMap::from([("XNAS.ITCH".to_string(), (1_525_132_800, 1_790_222_400))]),
        };
        let early = admit(&catalog, DataProduct::Depth, "XNAS.ITCH", 1_525_132_799);
        assert_eq!(
            early.unwrap_err().to_string(),
            VendorError::Vendor("XNAS.ITCH starts 2018-05-01".into()).to_string()
        );
        assert!(admit(&catalog, DataProduct::Depth, "XNAS.ITCH", 1_525_132_800).is_ok());
        assert!(
            admit(&catalog, DataProduct::Depth, "EQUS.SUMMARY", 0).is_ok(),
            "no span held"
        );
        assert!(matches!(
            admit(&catalog, DataProduct::Trades, "EQUS.MINI", 1_790_000_000),
            Err(VendorError::NoSource(_))
        ));
        for dataset in ["EQUS.SUMMARY", "DBIX.CORE", "GLBX.MDP3"] {
            assert!(bought_from().contains(&dataset), "{:?}", bought_from());
        }
    }

    /// Every record product `READS` names has a dataset and schema, so a read of
    /// it is never refused for want of one.
    #[test]
    fn a_batch_job_is_looked_at_once_and_only_a_done_one_is_read() {
        assert_eq!(next("done"), Next::Rows);
        assert_eq!(next("expired"), Next::Resubmit);
        assert_eq!(next("missing"), Next::Resubmit);
        assert_eq!(next("queued"), Next::AskAgain);
        assert_eq!(next("processing"), Next::AskAgain);
        assert_eq!(next("received"), Next::AskAgain);
        assert_eq!(next("paused"), Next::AskAgain);
    }

    /// `asks` reads of one oversize ask through [`batch`] against `mocks`, the
    /// ask's job `held` from an earlier read if given; every mock's `expect`
    /// is verified.
    fn batch_over(
        mocks: Vec<wiremock::Mock>,
        held: Option<&str>,
        asks: usize,
    ) -> Vec<Result<Vec<Record>, VendorError>> {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _in = runtime.enter();
        let server = runtime.block_on(wiremock::MockServer::start());
        for mock in mocks {
            runtime.block_on(mock.mount(&server));
        }
        let (_store, hub) = databento_hub();
        let (databento, cx) = (Databento::default(), fake::cx(&hub, provider()));
        let client = DatabentoClient::at(
            databento_login("test-databento-key-batch-0000000"),
            &server.uri(),
        );
        let target: Target = (
            "EQUS.MINI",
            "ohlcv-1m",
            Stype::RawSymbol,
            "AAPL".into(),
            0,
            60,
        );
        if let Some(id) = held {
            databento.batch_jobs().insert(
                ("EQUS.MINI".into(), "ohlcv-1m".into(), "AAPL".into(), 0, 60),
                id.into(),
            );
        }
        let reads: Vec<_> = (0..asks)
            .map(|_| {
                let read = batch(&databento, &cx, &client, &target, crate::record_of);
                runtime.block_on(read)
            })
            .collect();
        // A refusal of the key's shape would send nothing and pass any `expect(0)`.
        assert!(
            !reads.iter().any(
                |r| matches!(r, Err(VendorError::Vendor(why)) if why.contains("32-characters"))
            ),
            "{reads:?}"
        );
        runtime.block_on(server.verify());
        reads
    }

    fn submit_answers(answer: wiremock::ResponseTemplate, times: u64) -> wiremock::Mock {
        wiremock::Mock::given(wiremock::matchers::path("/v0/batch.submit_job"))
            .respond_with(answer)
            .expect(times)
    }

    /// The vendor lists no job: a submit follows.
    fn no_jobs() -> wiremock::Mock {
        wiremock::Mock::given(wiremock::matchers::path("/v0/batch.list_jobs"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_string("[]"))
    }

    fn unconfirmed(read: &Result<Vec<Record>, VendorError>) -> bool {
        matches!(read, Err(VendorError::Vendor(why)) if why.contains(SUBMIT_UNCONFIRMED))
    }

    /// A 5xx answer to a submit may still have queued and billed the job.
    #[test]
    fn a_submit_answered_5xx_is_never_sent_again() {
        let reads = batch_over(
            vec![
                no_jobs(),
                submit_answers(wiremock::ResponseTemplate::new(500), 1),
            ],
            None,
            2,
        );
        assert!(reads.iter().all(unconfirmed), "{reads:?}");
    }

    /// A vendor 429 reaches the hub as a rate limit, not as the vendor's words.
    #[test]
    fn a_429_from_the_vendor_is_a_rate_limit() {
        let limited = wiremock::Mock::given(wiremock::matchers::path("/v0/batch.list_jobs"))
            .respond_with(wiremock::ResponseTemplate::new(429))
            .expect(1);
        let reads = batch_over(vec![limited], None, 1);
        assert!(
            matches!(reads[0], Err(VendorError::RateLimited { .. })),
            "{reads:?}"
        );
    }

    /// Every ask on one key shares the key's one client.
    #[test]
    fn a_second_ask_reuses_the_keys_client() {
        let login = databento_login("test-databento-key-reuse-0000000");
        assert!(Arc::ptr_eq(&client(login.clone()), &client(login)));
    }

    #[test]
    fn every_record_read_has_a_schema() {
        for (class, product, _) in READS {
            if !matches!(product, DataProduct::Bars | DataProduct::Instrument) {
                assert!(schema(*class, *product).is_some(), "{class:?} {product:?}");
            }
        }
    }

    #[test]
    fn a_row_is_stamped_by_its_receive_second_and_levels_ride_the_book_alone() {
        let record = Record {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_405_100_000_000,
            publisher_id: 95,
            instrument_id: 38,
            action: "T".into(),
            side: "N".into(),
            depth: Some(0),
            price: Some(d(100.25)),
            size: 3,
            flags: 128,
            sequence: Some(0),
            levels: Vec::new(),
        };
        let trade = row(DataProduct::Trades, "EQUS.MINI", &record);
        assert_eq!(trade["ts_utc"], 1_790_087_405);
        assert!(trade.get("levels").is_none(), "{trade}");
        let quote = row(DataProduct::Quotes, "EQUS.MINI", &record);
        assert_eq!(quote["levels"], json!([]));
    }

    /// The eight live cells and each venue's status stream the dataset and
    /// schema history reads them from, but a print's, which streams `trades`;
    /// a status tick is its own row.
    #[test]
    fn each_live_cell_streams_its_history_schema_and_status_is_a_frame() {
        use DataProduct::{Depth, Quotes, Status, Trades};
        use InstrumentClass::{Equity, Future, Option};
        let cells = [
            (Equity, Trades, ("EQUS.MINI", "tbbo")),
            (Equity, Quotes, ("EQUS.MINI", "mbp-1")),
            (Equity, Depth, ("XNAS.ITCH", "mbp-10")),
            (Future, Trades, ("GLBX.MDP3", "trades")),
            (Future, Quotes, ("GLBX.MDP3", "mbp-1")),
            (Future, Depth, ("GLBX.MDP3", "mbp-10")),
            (Option, Trades, ("OPRA.PILLAR", "tcbbo")),
            (Option, Quotes, ("OPRA.PILLAR", "cmbp-1")),
            (Equity, Status, ("XNAS.ITCH", "status")),
            (Future, Status, ("GLBX.MDP3", "status")),
            (Option, Status, ("OPRA.PILLAR", "status")),
        ];
        for (class, product, want) in cells {
            assert_eq!(schema(class, product), Some(want), "{class:?} {product:?}");
            let live = if product == Trades { "trades" } else { want.1 };
            assert_eq!(live_schema(want.1), live, "{class:?} {product:?}");
        }
        let status = crate::Status {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_405_100_000_000,
            publisher_id: 2,
            instrument_id: 38,
            action: 8,
            reason: 1,
            trading_event: 0,
            is_trading: "N".into(),
            is_quoting: "Y".into(),
            is_short_sell_restricted: "~".into(),
        };
        let tick = Tick::Status(status);
        let Some(TickEvent::Batch(halted)) =
            tick_event("AAPL", Equity, Status, "XNAS.ITCH", &tick, 9)
        else {
            panic!("a status frame");
        };
        use arrow::array::AsArray;
        let column = |name| halted.column_by_name(name).expect(name);
        assert_eq!(
            (
                column("symbol").as_string::<i32>().value(0),
                column("ts_init")
                    .as_primitive::<arrow::datatypes::Int64Type>()
                    .value(0),
                column("action").as_string::<i32>().value(0),
                column("is_trading").as_boolean().value(0),
            ),
            ("AAPL", 1_790_087_405_200_000_000, "8", false)
        );
        assert_eq!(
            tick_event("AAPL", Equity, Depth, "XNAS.ITCH", &tick, 9),
            None,
            "a status on a book stream is no frame"
        );
    }

    /// A futures print's `side` is its aggressor (`B` buy, `A` sell, `N`
    /// none, as an implied trade is); an equity print's is not stated by its
    /// dataset, so neither is its aggressor. No print says off-exchange.
    #[test]
    fn a_futures_print_states_its_aggressor_and_an_equity_print_none() {
        let tick = |dataset: &str, side: &str| {
            let record = crate::Record {
                ts_recv_ns: 1_790_087_405_200_000_000,
                ts_event_ns: 1_790_087_404_999_000_000,
                publisher_id: 1,
                instrument_id: 38,
                action: "T".into(),
                side: side.into(),
                depth: Some(0),
                price: Some(d(6052.0)),
                size: 3,
                flags: 130,
                sequence: Some(7),
                levels: Vec::new(),
            };
            let class = if dataset == "GLBX.MDP3" {
                InstrumentClass::Future
            } else {
                InstrumentClass::Equity
            };
            match tick_event(
                "ESZ6",
                class,
                DataProduct::Trades,
                dataset,
                &Tick::Record(record),
                9,
            ) {
                Some(TickEvent::Trade(t)) => (t.aggressor, t.off_exchange),
                other => panic!("{dataset} {side}: {other:?}"),
            }
        };
        assert_eq!(tick("GLBX.MDP3", "B"), (Some(Aggressor::Buy), None));
        assert_eq!(tick("GLBX.MDP3", "A"), (Some(Aggressor::Sell), None));
        assert_eq!(tick("GLBX.MDP3", "N"), (None, None));
        assert_eq!(tick("EQUS.MINI", "B"), (None, None));
    }

    /// A `tbbo` or `tcbbo` record's print carries the bid and ask before it; a
    /// `trades` record's, or one whose quote lacks a side, states none.
    #[test]
    fn a_print_with_its_quote_carries_the_bid_and_ask() {
        let record = |levels| crate::Record {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_404_999_000_000,
            publisher_id: 2,
            instrument_id: 38,
            action: "T".into(),
            side: "N".into(),
            depth: Some(0),
            price: Some(d(213.5)),
            size: 100,
            flags: 130,
            sequence: Some(7),
            levels,
        };
        let level = |bid, ask| crate::Level {
            bid_px: bid,
            ask_px: ask,
            bid_sz: 300,
            ask_sz: 200,
            bid_ct: Some(2),
            ask_ct: Some(1),
            bid_pb: None,
            ask_pb: None,
        };
        let quoted = |levels| {
            let of = ("AAPL", InstrumentClass::Equity, provider());
            let tick = trade_tick(of, "EQUS.MINI", &record(levels), 9).expect("a print");
            (tick.bid, tick.ask)
        };
        assert_eq!(
            quoted(vec![level(Some(d(213.49)), Some(d(213.51)))]),
            (Some(d(213.49)), Some(d(213.51)))
        );
        assert_eq!(
            quoted(vec![level(Some(d(213.49)), None)]),
            (Some(d(213.49)), None)
        );
        assert_eq!(quoted(Vec::new()), (None, None));
    }

    /// A live `trades` record is a print and an `mbp-1` record the quote's
    /// book, each at its `ts_event`, neither stating a delay.
    #[test]
    fn a_print_and_a_top_of_book_are_typed() {
        use DataProduct::{Quotes, Trades};
        use InstrumentClass::Equity;
        let record = |levels| crate::Record {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_404_999_000_000,
            publisher_id: 2,
            instrument_id: 38,
            action: "T".into(),
            side: "B".into(),
            depth: Some(0),
            price: Some(d(213.5)),
            size: 100,
            flags: 130,
            sequence: Some(7),
            levels,
        };
        let event = |product, levels| {
            tick_event(
                "AAPL",
                Equity,
                product,
                "XNAS.ITCH",
                &Tick::Record(record(levels)),
                9,
            )
        };
        let Some(TickEvent::Trade(trade)) = event(Trades, Vec::new()) else {
            panic!("a print");
        };
        assert_eq!(
            (trade.price, trade.size, trade.ts_event, trade.ts_init),
            (
                rust_decimal::Decimal::new(2135, 1),
                Some(100.into()),
                Some(1_790_087_404_999_000_000),
                9
            )
        );
        let level = crate::Level {
            bid_px: Some(d(213.49)),
            ask_px: None,
            bid_sz: 300,
            ask_sz: 0,
            bid_ct: Some(2),
            ask_ct: Some(0),
            bid_pb: None,
            ask_pb: None,
        };
        let Some(TickEvent::Quote(quote)) = event(Quotes, vec![level.clone()]) else {
            panic!("a quote");
        };
        assert_eq!(
            (quote.symbol.as_str(), quote.provider, quote.ts_init),
            ("AAPL", provider(), 9)
        );
        assert_eq!(
            [
                quote.bid_price,
                quote.ask_price,
                quote.bid_size,
                quote.ask_size
            ],
            [
                Some(rust_decimal::Decimal::new(21349, 2)),
                None,
                Some(300.into()),
                None
            ]
        );
        assert_eq!(quote.ts_event, Some(1_790_087_404_999_000_000));
        assert_eq!(
            (trade.delayed, quote.delayed),
            (None, None),
            "Databento states no delay"
        );
        let Some(TickEvent::Batch(book)) = event(DataProduct::Depth, vec![level]) else {
            panic!("a depth frame");
        };
        assert_eq!(book.schema(), reference::depth::schema());
        assert_eq!(book.num_rows(), 1, "the one priced side");
    }

    /// Each class's prints and top of book, as its dataset's records decode.
    #[test]
    fn each_classs_ticks_fill_what_facts_declares() {
        use DataProduct::{Quotes, Trades};
        let (equity, future, option) = (
            InstrumentClass::Equity,
            InstrumentClass::Future,
            InstrumentClass::Option,
        );
        let record = |side: &str, levels| crate::Record {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_404_999_000_000,
            publisher_id: 2,
            instrument_id: 38,
            action: "T".into(),
            side: side.into(),
            depth: Some(0),
            price: Some(d(213.5)),
            size: 100,
            flags: 130,
            sequence: Some(7),
            levels,
        };
        let level = |bid: Option<f64>, ask: Option<f64>| crate::Level {
            bid_px: bid.map(d),
            ask_px: ask.map(d),
            bid_sz: 300,
            ask_sz: 200,
            bid_ct: Some(2),
            ask_ct: Some(1),
            bid_pb: None,
            ask_pb: None,
        };
        let quoted = vec![level(Some(213.49), Some(213.51))];
        let of = |class| ("X", class, provider());
        let print = |class, dataset, side, levels| {
            trade_tick(of(class), dataset, &record(side, levels), 9).expect("a print")
        };
        let quote =
            |class, levels| quote_tick(of(class), &record("N", levels), 9).expect("a quote");

        holds(
            equity,
            Trades,
            &[print(equity, "EQUS.MINI", "N", quoted.clone())],
        );
        holds(
            future,
            Trades,
            &[
                print(future, "GLBX.MDP3", "B", Vec::new()),
                print(future, "GLBX.MDP3", "N", Vec::new()),
            ],
        );
        holds(
            option,
            Trades,
            &[print(option, "OPRA.PILLAR", "N", quoted.clone())],
        );
        for class in [equity, future, option] {
            holds(class, Quotes, &[quote(class, quoted.clone())]);
        }
    }

    /// A future's contract off its `definition`, listed as `instrument` rows.
    #[test]
    fn a_listed_future_fills_what_facts_declares() {
        let definition = FutureDefinition {
            ts_recv_ns: 1_790_087_405_200_000_000,
            instrument_id: 1,
            raw_symbol: "ESZ6".into(),
            exchange: "XCME".into(),
            expiration_ns: 1_797_552_000_000_000_000,
            tick: d(0.25),
            multiplier: Some(d(50.0)),
        };
        let unscaled = FutureDefinition {
            multiplier: None,
            ..definition.clone()
        };
        let row = |of| instrument_rows(&json!({ "rows": listing(vec![of], false) }), 7);
        let rows = row(definition);
        assert_eq!(rows.len(), 1);
        holds(InstrumentClass::Future, DataProduct::Instrument, &rows);
        // Its price's scale unknown, a contract is listed with no multiplier.
        let rows = row(unscaled);
        assert_eq!((rows.len(), rows[0].multiplier), (1, None));
    }

    /// Nasdaq's open and close cross, CME's settlement and open interest
    /// (README: a price with `ts_ref`, open interest a quantity and no
    /// price), OPRA's open interest.
    #[test]
    fn each_venues_statistics_fill_what_facts_declares() {
        let stat = |dataset, stat_type, price: Option<f64>, quantity, ts_ref_ns| {
            let stat = Statistic {
                ts_recv_ns: 1_790_087_405_200_000_000,
                ts_event_ns: 1_790_087_405_100_000_000,
                publisher_id: 1,
                instrument_id: 42,
                ts_ref_ns,
                price: price.map(d),
                quantity,
                sequence: 0,
                stat_type,
                channel_id: 0,
                update_action: 0,
                stat_flags: 0,
            };
            stat_row(dataset, &stat)
        };
        let rows = |stats: Vec<Value>| {
            statistics_rows(
                &json!({ "stype_in": "raw_symbol", "symbol": "X", "rows": stats }),
                7,
            )
        };
        let ref_day = Some(1_790_035_200_000_000_000);
        holds(
            InstrumentClass::Equity,
            DataProduct::Statistics,
            &rows(vec![
                stat("XNAS.ITCH", 1, Some(213.5), Some(1_000), None),
                stat("XNAS.ITCH", 11, Some(214.0), Some(2_000), None),
            ]),
        );
        holds(
            InstrumentClass::Future,
            DataProduct::Statistics,
            &rows(vec![
                stat("GLBX.MDP3", 3, Some(5000.5), None, ref_day),
                stat("GLBX.MDP3", 9, None, Some(1_000_000), ref_day),
            ]),
        );
        holds(
            InstrumentClass::Option,
            DataProduct::Statistics,
            &rows(vec![stat("OPRA.PILLAR", 9, None, Some(1_000), None)]),
        );
    }

    /// Nasdaq's closing-cross imbalance, its near and far prices stated.
    #[test]
    fn an_auction_imbalance_fills_what_facts_declares() {
        let imbalance = Imbalance {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_405_100_000_000,
            publisher_id: 1,
            instrument_id: 42,
            ref_price: Some(d(213.5)),
            auction_time_ns: None,
            cont_book_clr_price: Some(d(213.4)),
            auct_interest_clr_price: Some(d(213.6)),
            ssr_filling_price: None,
            ind_match_price: None,
            upper_collar: None,
            lower_collar: None,
            paired_qty: Some(100),
            total_imbalance_qty: Some(50),
            market_imbalance_qty: None,
            unpaired_qty: None,
            auction_type: "C".into(),
            side: "B".into(),
            auction_status: 0,
            freeze_status: 0,
            num_extensions: 0,
            unpaired_side: "N".into(),
            significant_imbalance: "~".into(),
        };
        let raw = json!({ "stype_in": "raw_symbol", "symbol": "AAPL", "rows": [imbalance_row("XNAS.ITCH", &imbalance)] });
        holds(
            InstrumentClass::Equity,
            DataProduct::Imbalance,
            &imbalance_rows(&raw, 7),
        );
    }

    #[test]
    fn an_instrument_row_keeps_a_ladder_and_drops_what_has_no_symbol() {
        let raw = json!({ "rows": [
            { "symbol": "ZB", "ts_utc": 100, "tradable": false, "expiry": null,
              "facts": { "multiplier": "1000", "ticks": [
                  { "from": "0", "increment": "0.015625" },
                  { "from": "100", "increment": "0.03125" } ] } },
            { "ts_utc": 100, "facts": {} },
            { "symbol": "MNQ.c.0", "ts_utc": 100, "resolves_to": "MNQH6" },
        ] });
        let rows = instrument_rows(&raw, 7);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tick_size, Some("0.015625".parse().unwrap()));
        assert_eq!(rows[0].tick_schedule.len(), 2);
        assert_eq!(rows[0].tradable, Some(false));
        // No vendor instant: first seen.
        let rows = instrument_rows(
            &json!({ "stype_in": "raw_symbol", "symbol": "ES", "rows": [{ "facts": {} }] }),
            7,
        );
        assert_eq!((rows[0].symbol.as_str(), rows[0].knowable_utc), ("ES", 7));
    }

    #[test]
    fn a_status_maps_to_its_row() {
        let status = Status {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_405_100_000_000,
            publisher_id: 1,
            instrument_id: 42,
            action: 8,
            reason: 3,
            trading_event: 0,
            is_trading: "N".into(),
            is_quoting: "Y".into(),
            is_short_sell_restricted: "~".into(),
        };
        let raw = json!({ "stype_in": "raw_symbol", "symbol": "AAPL", "rows": [status_row("XNAS.ITCH", &status)] });
        let rows = status_rows(&raw, 7);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.symbol, "AAPL");
        assert_eq!(
            (row.ts_event, row.ts_init),
            (1_790_087_405_100_000_000, 1_790_087_405_200_000_000)
        );
        assert_eq!(
            (
                row.action.as_deref(),
                row.reason.as_deref(),
                row.trading_event.as_deref()
            ),
            (Some("8"), Some("3"), Some("0"))
        );
        assert_eq!(
            (row.is_trading, row.is_quoting, row.is_short_restricted),
            (Some(false), Some(true), None)
        );
        reference::status::to_batch(&rows).unwrap();
        assert!(status_rows(&json!({ "rows": raw["rows"] }), 7).is_empty());
    }

    #[test]
    fn a_book_record_is_a_row_per_populated_side_of_each_level() {
        let level = |bid: Option<f64>, ask: Option<f64>, ct: u64| crate::Level {
            bid_px: bid.map(d),
            ask_px: ask.map(d),
            bid_sz: 10,
            ask_sz: 20,
            bid_ct: Some(ct),
            ask_ct: Some(ct + 1),
            bid_pb: None,
            ask_pb: None,
        };
        let record = Record {
            ts_recv_ns: 1_790_087_405_200_000_000,
            ts_event_ns: 1_790_087_405_100_000_000,
            publisher_id: 2,
            instrument_id: 38,
            action: "A".into(),
            side: "B".into(),
            depth: Some(0),
            price: Some(d(100.25)),
            size: 3,
            flags: 128,
            sequence: Some(9),
            levels: [
                level(Some(100.0), Some(100.5), 4),
                level(Some(99.5), None, 6),
            ]
            .into_iter()
            .chain((2..10).map(|_| level(None, None, 0)))
            .collect(),
        };
        let raw = json!({ "stype_in": "raw_symbol", "symbol": "AAPL", "rows": [row(DataProduct::Depth, "XNAS.ITCH", &record)] });
        let rows = depth_rows(&raw, 7);
        let seen: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.side.as_deref().unwrap(),
                    r.level,
                    r.price.unwrap(),
                    r.size.unwrap(),
                    r.count,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("bid", 0, d(100.0), "10".parse().unwrap(), Some(4)),
                ("ask", 0, d(100.5), "20".parse().unwrap(), Some(5)),
                ("bid", 1, d(99.5), "10".parse().unwrap(), Some(6)),
            ]
        );
        assert!(rows.iter().all(|r| {
            r.symbol == "AAPL"
                && r.ts_event == 1_790_087_405_100_000_000
                && r.ts_init == 1_790_087_405_200_000_000
        }));
        reference::depth::to_batch(&rows).unwrap();
        assert!(depth_rows(&json!({ "rows": raw["rows"] }), 7).is_empty());
        holds(InstrumentClass::Equity, DataProduct::Depth, &rows);
        let globex = json!({ "stype_in": "raw_symbol", "symbol": "ESZ6", "rows": [row(DataProduct::Depth, "GLBX.MDP3", &record)] });
        holds(
            InstrumentClass::Future,
            DataProduct::Depth,
            &depth_rows(&globex, 7),
        );
    }

    #[test]
    fn price_limits_are_luld_only_on_equities() {
        let stat = |dataset: &str, ty: u64| {
            json!({ "stype_in": "raw_symbol", "symbol": "X", "rows": [{
                "dataset": dataset, "ts_event_ns": 1, "ts_recv_ns": 2, "stat_type": ty, "price": "1.5",
            }] })
        };
        let word = |dataset, ty| {
            statistics_rows(&stat(dataset, ty), 7)
                .first()
                .and_then(|r| r.stat)
        };
        assert_eq!(word("XNAS.ITCH", 17), Some(reference::Stat::LuldUpper));
        assert_eq!(word("XNAS.ITCH", 18), Some(reference::Stat::LuldLower));
        assert_eq!(word("GLBX.MDP3", 17), None);
        assert_eq!(word("GLBX.MDP3", 18), None);
    }

    /// A body that does not say it is one raw symbol may be a parent's: its
    /// symbol names none of its rows.
    #[test]
    fn a_body_without_stype_in_does_not_name_its_rows() {
        let body = json!({ "symbol": "ES.FUT", "rows": [{ "instrument_id": 1 }] });
        assert_eq!(symbol_rows(&body).count(), 0);
    }

    #[tokio::test]
    async fn a_future_depth_replay_is_refused_before_any_event() {
        let (_store, hub) = databento_hub();
        let cx = fake::cx(&hub, provider());
        let ask = TickAsk {
            class: InstrumentClass::Future,
            product: DataProduct::Depth,
            asked: "future:ESZ26".parse().unwrap(),
            from: Some(1_700_000_000),
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: BTreeMap::new(),
            session: EquitySession::Regular,
        };
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(4);
        Databento::default().open_ticks(&cx, &ask, tx).unwrap();
        assert!(matches!(
            rx.recv().await,
            Ok(TickEvent::Refused { status: 400, .. })
        ));
    }

    #[tokio::test]
    async fn tick_relay_logs_lag_and_continues() {
        let (in_tx, in_rx) = broadcast::channel(1);
        let (out_tx, mut out_rx) = taji_plugin::vendor::tick_channel(4);
        let tick = Tick::Status(crate::Status {
            instrument_id: 1,
            publisher_id: 0,
            ts_event_ns: 1,
            ts_recv_ns: 2,
            action: 0,
            reason: 0,
            trading_event: 0,
            is_trading: String::new(),
            is_quoting: String::new(),
            is_short_sell_restricted: String::new(),
        });
        let _ = in_tx.send(tick.clone());
        let _ = in_tx.send(tick);
        drop(in_tx);
        let (why, lagged) = relay_ticks(
            in_rx,
            &out_tx,
            "AAPL",
            InstrumentClass::Equity,
            DataProduct::Status,
            "EQUS.MINI",
        )
        .await;
        assert_eq!(lagged, 1);
        assert!(
            matches!(out_rx.try_recv(), Ok(TickEvent::Batch(_))),
            "relay must keep forwarding ticks after lag"
        );
        assert!(
            matches!(why, Some(ref w) if w.contains("session ended")),
            "relay must not lapse on lag, got {why:?}"
        );
    }
}
