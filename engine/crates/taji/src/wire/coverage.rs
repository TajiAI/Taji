//! `GET /read/data/coverage`: where an agent gets X, and where it can trade Y —
//! one read, linked or not, so it can also say which link is missing.
//!
//! Two halves over one vocabulary, [`InstrumentClass`]. The DATA half is
//! every source's bars row (`taji_trading::hub::capped`), the table `fetch`
//! ranks, opened out per class. The EXECUTION half is `taji_trading::config::venue_declaration` —
//! the same `capabilities()`/`protection()` an account's `capability` node
//! reads, folded over every adapter a venue has so an UNLINKED venue answers
//! too.
//!
//! # `plugins/<venue>/README.md` is the only source of facts here
//!
//! What the adapters declare is code and reads itself: `trade`, `multi_leg`,
//! protection, and the order cells (`order_kinds`, `tif`, `sessions`, `short`,
//! `notional`, `constraints`, `fractional`) off `AssetCapability.orders`. Everything else on
//! this node — live 1m bars, quotes — is a measurement, and a cell with no measured line in that doc is `null` with the
//! row's `measured` reading `not measured`. Never a plausible value: this node
//! exists to say what is NOT established as loudly as what is.
//!
//! `offered`/`offered_multi_leg` are what the VENUE trades per its doc's
//! `## Trades`; the router reads `trade`/`multi_leg`/`short` alone, so a class
//! the venue offers but no adapter here sends never wins a route.
//! `offered_orders`/`offered_data` are what the vendor's own spec offers, off
//! the specs each `offer.rs` names; `reads` is what Taji reads today, each
//! source's `READS` (`taji_trading::hub::products::reads`), a now ask its
//! `realtime`. A provider's data cells live in `coverage/<provider>.rs`, or
//! in its plugin's `offer.rs` (`Facts::offer`, `VenueFacts::offer`).
//! `render` turns the node into `docs/reference/coverage/README.md`, `render_provider` into
//! `docs/reference/coverage/<provider>.md`; `render_panels` writes
//! `docs/reference/coverage/panels.md`, each window panel's reads off the hub's routing;
//! `render_ranks` writes `docs/reference/coverage/ranks.md`, the order of every read.
//!
//! `economic` is the one read with no class, the calendar
//! source's rows valued by the values source: whether that source is linked,
//! the headline releases `get/economic` answers, and its offered
//! (`Offer::classless`) and read cells, which both pages
//! render under `## Class-less data`; and every source of either (`serves`).
//!
//! A third half, `no_adapter`, is each vendor the build audits and has no
//! adapter for ([`no_adapter`]): what its docs, specs and SDKs offer. Its
//! words are no `Venue` or `ProviderId`, so neither the router nor the
//! bridge's tools see them; an adapter's landing moves its cells into its
//! plugin's offer and deletes its row.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::data_request::{ADJUSTMENTS, Access, Depth, TIMEFRAMES, adjustment_word};
use taji_brokerage::residency::{TierRendering, holds_a_pair, tier};
use taji_brokerage::{
    AssetCapability, ConstraintWord, CostClass, DataProduct, EquitySession, Holder,
    InstrumentClass, Interval, Need, OrderCoverage, ProtectionMatrix, ProviderId, SessionSet, Tri,
};
#[cfg(test)]
use taji_brokerage::{OrderWord, TifWord};
use taji_plugin::vendor::offer::VenueOffer;
pub use taji_plugin::vendor::offer::{Arrival, DataOffered, Fresh, Offered, Reach};
use taji_trading::Env;
use taji_trading::accounts::Account;
use taji_trading::config::{venue_declaration, venue_fee};
use taji_trading::hub::grants::{ClassGrant, Grants};
use taji_trading::hub::products::{self, Span};
use taji_trading::hub::sources::economic;
use taji_trading::hub::ties::no_adapter;
use taji_trading::hub::{self, capped, streamed};
use taji_trading::route::Capable;
use taji_types::{Adjustment, Venue};

use super::Reply;
use crate::entitlements::link::Access as PlanAccess;
use crate::entitlements::link::venues;

pub(super) mod panels;
#[cfg(test)]
mod ranks;

pub use panels::first_paint;
#[cfg(test)]
pub use panels::render_panels;
#[cfg(test)]
pub use ranks::render_ranks;

const NOT_MEASURED: &str = "not measured";

/// Where each source serves and where each venue trades, linked or not.
#[derive(Serialize, JsonSchema)]
pub struct Coverage {
    /// Every instrument class, in order: `equity`, `index`, `future`, `option`, `crypto`, `future_option`, `forex`.
    pub classes: Vec<&'static str>,
    /// One row per provider and class.
    pub data: Vec<SourceCoverage>,
    /// The one read with no class, `null` where no source holds the role.
    pub economic: Option<EconomicCoverage>,
    /// One row per venue and class.
    pub execution: Vec<VenueCoverage>,
    /// Classes `classes` has no word for (`cfd`), per vendor.
    pub unclassed: Vec<UnwordedClass>,
    /// Vendors the build audits and Taji has no integration for.
    pub no_adapter: UnadaptedCoverage,
}

/// What one provider serves of one class, on the linked key's plan, rendered as `docs/reference/coverage/<provider>.md`.
#[derive(Serialize, JsonSchema)]
pub struct SourceCoverage {
    /// The provider's word, as a read's `provider` takes it.
    pub provider: &'static str,
    /// One of `classes`.
    pub class: &'static str,
    /// Whether Taji reads any product of the class off the source (its `reads`), bars or not.
    pub serves: bool,
    /// Whether the provider is linked on this device.
    pub linked: bool,
    /// Why a source whose data is on did not seat (`<provider> is not running: <why>`, the words a read of it is refused 501 in); `null` where it seated or was never asked.
    pub unseated: Option<String>,
    /// What the linked key's plan grants the class; `null` unlinked or where Taji models no plan for the provider and class.
    pub grant: Option<Grant>,
    /// The bars intervals it serves for the class, empty where it serves no bars.
    pub intervals: Vec<&'static str>,
    /// The bars adjustments it takes, least to most adjusted.
    pub adjustments: Vec<&'static str>,
    /// How far back its bars reach per served interval (`1m`, `D`), the one declaration routing reads too, narrowed by the linked key's plan; `null` where unmeasured. `{}` where it serves the class no bars.
    pub depth: BTreeMap<&'static str, Option<BarsDepth>>,
    /// Whether its stream closed a 1m bar for the class, as its vendor doc's dated line measured it; `null` unmeasured.
    pub live_1m: Option<bool>,
    /// Whether it serves quotes for the class, as its vendor doc measured; `null` unmeasured.
    pub quotes: Option<bool>,
    /// Whether its live `depth` for the class arrives order by order, the book built by the kernel.
    pub by_order: bool,
    pub cost: Cost,
    /// Requests a minute its bars row allows.
    pub rate_per_min: u32,
    /// The `plugins/<provider>/README.md` its measured facts come from, or `not measured`.
    pub measured: &'static str,
    /// The `fundamentals` kinds it serves for the class, whether linked or not; empty where it reads none.
    pub kinds: Vec<&'static str>,
    /// What the vendor's own spec offers; `null` where unaudited.
    pub offered_data: Option<OfferedData>,
    /// The data products Taji reads today.
    pub reads: Reads,
    /// Per product it reads of the class, the optional columns of its rows the provider fills (a chain's `iv` and greeks, a print's `aggressor`), as its code declares and its tests hold; `[]` fills none, and a product absent is not declared yet.
    pub fills: BTreeMap<&'static str, Vec<&'static str>>,
    /// The live products of the class it serves as a conflated sample of the tape, never scaled to it, by product word: routed after every whole tape; empty where it samples none.
    pub sampled: Vec<&'static str>,
    /// Per product only an option serves for the class, by product word, `with <option label> on`; empty where none.
    pub with_option: BTreeMap<&'static str, String>,
}

/// What a key's plan grants one class.
#[derive(Serialize, JsonSchema)]
pub struct Grant {
    /// The class's access; `null` unknown.
    pub access: Option<PlanAccess>,
    /// A delayed plan's lag in seconds, else `null`.
    pub late_s: Option<i64>,
    /// The plan's own depth, in `depth`'s words.
    pub depth: Option<BarsDepth>,
    /// Each product granted otherwise than the class, by product word; a refusal learned this run is `refused`.
    pub products: BTreeMap<&'static str, ProductAccess>,
}

/// A product's access: the class's words, or `{"delayed": late_s}` where it is late.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum ProductAccess {
    Word(PlanAccess),
    Late {
        /// The lag in seconds.
        delayed: i64,
    },
}

/// How far back a provider's bars reach.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum BarsDepth {
    /// From a fixed first day.
    Since {
        /// The first second.
        since_utc: i64,
    },
    /// Over a trailing window.
    Rolling {
        /// Days back.
        rolling_days: u32,
    },
}

/// What a provider charges to be asked: `free` nothing, `plan` a paid subscription and then nothing a read,
/// `metered` each read.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    Free,
    Plan,
    Metered,
}

/// What the vendor's own spec offers for a provider and class.
#[derive(Serialize, JsonSchema)]
pub struct OfferedData {
    /// Products asked for a span.
    pub history: Vec<&'static str>,
    /// Products streamed.
    pub live: Vec<&'static str>,
    /// Products answered live on request, not streamed.
    pub realtime: Vec<&'static str>,
    /// History asks beyond the product rows, as the word that would ask them (an order constraint or `bars session=24h`).
    pub more: Vec<&'static str>,
    /// The vendor spec that says so.
    pub source: &'static str,
    /// The day it was read.
    pub as_of: &'static str,
    /// Why the vendor's other data is not offered.
    pub note: Option<&'static str>,
}

/// The data products Taji reads today, off each source's `READS`.
#[derive(Serialize, JsonSchema)]
pub struct Reads {
    /// Products Taji asks of it for a span.
    pub history: Vec<&'static str>,
    /// Products Taji streams from it.
    pub live: Vec<&'static str>,
    /// A now ask, answered on request.
    pub realtime: Vec<&'static str>,
    /// The `more` words it sends.
    pub more: Vec<&'static str>,
}

/// The calendar source's economic rows, valued by the values source.
#[derive(Serialize, JsonSchema)]
pub struct EconomicCoverage {
    /// The source an unpinned `get/economic` takes values from.
    pub provider: &'static str,
    /// Whether that source is linked on this device.
    pub linked: bool,
    /// The headline releases `get/economic` answers.
    pub releases: Vec<&'static str>,
    /// The vendor spec that says what it offers.
    pub source: &'static str,
    /// The day it was read.
    pub as_of: &'static str,
    pub offered_data: EconomicOffered,
    pub reads: EconomicReads,
    /// Each source of the calendar or of its values, in the order an unpinned `get/economic` tries them, the calendar's first.
    pub serves: Vec<EconomicSource>,
}

/// One source of `get/economic`; pinned, it answers with what it holds alone.
#[derive(Serialize, JsonSchema)]
pub struct EconomicSource {
    /// The provider's word, as a read's `provider` takes it.
    pub provider: &'static str,
    /// Whether the provider is linked on this device.
    pub linked: bool,
    /// Whether it lists the calendar.
    pub calendar: bool,
    /// Whether it states the headline releases' values.
    pub values: bool,
}

/// What the values source's spec offers: history alone.
#[derive(Serialize, JsonSchema)]
pub struct EconomicOffered {
    /// The products asked for a span: `economic` alone.
    pub history: Vec<&'static str>,
    /// Products streamed; always empty.
    pub live: Vec<&'static str>,
    /// Products answered live on request; always empty.
    pub realtime: Vec<&'static str>,
    /// Why the vendor's other data is not offered.
    pub note: &'static str,
}

/// The class-less products Taji reads of the values source.
#[derive(Serialize, JsonSchema)]
pub struct EconomicReads {
    /// The class-less products Taji asks of it for a span.
    pub history: Vec<&'static str>,
    /// The class-less products Taji streams from it.
    pub live: Vec<&'static str>,
    /// The class-less products it answers live on request.
    pub realtime: Vec<&'static str>,
}

/// How far back each read reaches for one class, one row per product and granularity some provider serves: a product none holds a past of is `today`.
#[derive(Serialize, JsonSchema)]
pub struct ClassCoverage {
    /// One of `classes` on `data/coverage`.
    pub class: &'static str,
    /// The session an intraday chart of the class is born on and an alert naming none reads: the last chosen on a chart of the class (`chart.session.<class>`), else a future's `extended` and any other class's `regular`.
    pub default_session: EquitySession,
    pub rows: Vec<HistoryRow>,
}

/// One product's history at one granularity.
#[derive(Serialize, JsonSchema)]
pub struct HistoryRow {
    /// The data product, as the bridge's `data_<product>` tools name it.
    pub product: &'static str,
    /// `D` or `1m` for `bars`, `null` for every other product.
    pub granularity: Option<Granularity>,
    /// The earliest day (`YYYY-MM-DD`) any linked source reaches; `null` not measured.
    pub from: Option<String>,
    /// The linked providers.
    pub sources: Vec<HistorySource>,
    /// The unlinked providers, what linking them would add.
    pub extend: Vec<HistoryExtend>,
}

/// A bars granularity.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub enum Granularity {
    #[serde(rename = "D")]
    Daily,
    #[serde(rename = "1m")]
    OneMinute,
}

/// A linked provider's history of a product.
#[derive(Serialize, JsonSchema)]
pub struct HistorySource {
    /// The linked provider's word.
    pub source: &'static str,
    /// The first day (`YYYY-MM-DD`), off the provider's `depth` for bars and its `plugins/<provider>/src/offer.rs` `REACH` for the rest; `null` not measured or, with `rolling_days`, a trailing window.
    pub from: Option<String>,
    /// The most-adjusted basis a bars ask takes; `null` off bars.
    pub adjustment: Option<&'static str>,
    /// Whether dividends are adjusted.
    pub total_return: bool,
    /// The equity sessions it serves.
    pub sessions: Vec<EquitySession>,
    /// `range` (any span), `today` (the vendor's now alone) or `sessions` (one past session per buy).
    pub history: &'static str,
    /// Days in the trailing window, `null` where it keeps none.
    pub rolling_days: Option<u32>,
    /// The `fundamentals` kinds it serves; absent off `fundamentals`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<&'static str>>,
}

/// An unlinked provider's history of a product.
#[derive(Serialize, JsonSchema)]
pub struct HistoryExtend {
    /// The provider's word, what to link.
    pub link: &'static str,
    /// The first day (`YYYY-MM-DD`) linking it would reach, as `HistorySource.from` states it; `null` not measured.
    pub from: Option<String>,
    pub cost: Cost,
    /// As `HistorySource.history`.
    pub history: &'static str,
    /// The `fundamentals` kinds it serves; absent off `fundamentals`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<&'static str>>,
}

/// What one venue trades of one class, off what Taji's integrations of it declare.
#[derive(Serialize, JsonSchema)]
pub struct VenueCoverage {
    /// The venue's word.
    pub venue: &'static str,
    /// One of `classes`.
    pub class: &'static str,
    /// Whether the venue is linked on this device.
    pub linked: bool,
    /// Whether this build holds a paper credential record.
    pub paper: bool,
    /// Whether this build holds a live credential record.
    pub live: bool,
    /// The handles of the venue's `link.accounts` rows reading `approved: true`.
    pub approved: Vec<String>,
    /// Whether Taji sends orders in the class; `null` on the `index` row, which routes no order, as is every cell that reads the declaration.
    pub trade: Option<bool>,
    /// Whether Taji sends orders in the class and nobody has placed one live yet.
    pub unplaced: bool,
    /// Whether Taji reads the venue's data.
    pub data: Option<bool>,
    /// Whether Taji sends the venue multi-leg options.
    pub multi_leg: Option<bool>,
    /// Whether the venue itself trades the class, per its doc's `## Trades`; `null` unaudited.
    pub offered: Option<bool>,
    /// Whether the venue itself takes multi-leg options, per the same.
    pub offered_multi_leg: Option<bool>,
    /// Whether the credential may open a short; `null` where unverified.
    pub short: Option<bool>,
    /// Whether it takes dollar-sized orders.
    pub notional: Option<bool>,
    /// The order constraint words Taji sends the venue.
    pub constraints: Option<Vec<&'static str>>,
    /// Whether it takes fractional share quantities.
    pub fractional: Option<bool>,
    /// `not measured` where no doc states them.
    pub fees: Fees,
    /// Whether options on an index underlying are sent.
    pub index_underlyings: Option<bool>,
    /// Off the declaration `trading/<acct>/capability` reads.
    pub protection: Option<Protection>,
    /// The words `orders/<class>/place` sends: `market`, `limit`, `stop`, `stop_limit`, `trailing_stop`, `moc`, `moo`, `loo`, `loc`, `bracket`, `oto`, `oco`, `multi_leg`.
    pub order_kinds: Option<Vec<&'static str>>,
    /// `day`, `gtc`, `gtd`, `ioc`, `fok`.
    pub tif: Option<Vec<&'static str>>,
    /// `regular`, `extended`, `24h`.
    pub sessions: Option<Vec<&'static str>>,
    /// The `plugins/<venue>/README.md` its measured facts come from, or `not measured`.
    pub measured: &'static str,
    /// What the vendor's own spec offers; `null` where unaudited.
    pub offered_orders: Option<OfferedOrders>,
}

/// A venue's commission for a class (`## Fees`), or `not measured`.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Fees {
    Measured(Fee),
    Unmeasured(Unmeasured),
}

/// The word a cell reads where no doc measures it.
#[derive(Serialize, JsonSchema)]
pub enum Unmeasured {
    #[serde(rename = "not measured")]
    NotMeasured,
}

/// A commission off the venue doc's `## Fees`, every figure a decimal string.
#[derive(Serialize, JsonSchema)]
pub struct Fee {
    /// Charged once on each order.
    pub per_order: String,
    /// Charged on each share.
    pub per_share: String,
    /// Charged on each contract.
    pub per_contract: String,
    /// A micro future's `per_contract`, `—` where it is the same.
    pub per_micro: String,
    /// The vendor page the figures are read off.
    pub source: &'static str,
    /// The day the page was read.
    pub as_of: &'static str,
}

/// How an unfilled bracket's second leg rests, in the words a surface may say: `unverified` is nobody asked, `supervised` a measured refusal.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Protection {
    NativePair,
    RestingOnly,
    Supervised,
    Unverified,
}

/// What the vendor's own spec offers a venue to order in a class.
#[derive(Serialize, JsonSchema)]
pub struct OfferedOrders {
    /// The order words it offers, as `VenueCoverage.order_kinds` says them.
    pub kinds: Vec<&'static str>,
    /// The time-in-force words it offers, as `VenueCoverage.tif` says them.
    pub tifs: Vec<&'static str>,
    /// The sessions it offers, as `VenueCoverage.sessions` says them.
    pub sessions: Vec<&'static str>,
    /// Whether it offers dollar-sized orders.
    pub notional: bool,
    /// The order constraint words it offers.
    pub constraints: Vec<&'static str>,
    /// Whether it offers fractional share quantities.
    pub fractional: bool,
    /// `null` where unverified.
    pub short: Option<bool>,
    /// The vendor spec that says so.
    pub source: &'static str,
    /// The day it was read.
    pub as_of: &'static str,
}

/// A class `classes` has no word for, per vendor: whether it trades or serves it.
#[derive(Serialize, JsonSchema)]
pub struct UnwordedClass {
    /// The vendor's own word for the class (`cfd`).
    pub class: &'static str,
    /// The vendor's word, a venue's or a data provider's.
    pub venue: &'static str,
    /// Whether the vendor trades or serves it.
    pub offered: bool,
    /// What it offers short of trading (`outside the US; metals too`), else `null`.
    pub note: Option<&'static str>,
    /// The vendor spec that says so.
    pub source: &'static str,
    /// The day it was read.
    pub as_of: &'static str,
}

/// What each vendor Taji has no integration for offers, in the built rows' `offered_*` shapes; every row reads `not measured`.
#[derive(Serialize, JsonSchema)]
pub struct UnadaptedCoverage {
    pub data: Vec<UnadaptedSource>,
    pub execution: Vec<UnadaptedVenue>,
}

/// One data vendor Taji has no integration for, for one class.
#[derive(Serialize, JsonSchema)]
pub struct UnadaptedSource {
    /// The vendor's word, which is no `ProviderId`.
    pub provider: &'static str,
    /// One of `classes`.
    pub class: &'static str,
    /// Always `not measured`: no doc of ours measures a vendor Taji has no integration for.
    pub measured: &'static str,
    pub offered_data: Option<OfferedData>,
}

/// One venue Taji has no integration for, for one class.
#[derive(Serialize, JsonSchema)]
pub struct UnadaptedVenue {
    /// The vendor's word, which is no `Venue`.
    pub venue: &'static str,
    /// One of `classes`.
    pub class: &'static str,
    /// Always `not measured`: no doc of ours measures a vendor Taji has no integration for.
    pub measured: &'static str,
    /// Whether the vendor takes multi-leg options, per its spec; `null` unaudited.
    pub offered_multi_leg: Option<bool>,
    pub offered_orders: Option<OfferedOrders>,
}

/// `GET /read/data/coverage`. What this device holds is passed in because only
/// the caller knows it: the bars providers, the venues, the account rows,
/// what the linked keys' plans grant and the hub's unseated sources.
#[must_use]
pub fn read(
    providers: &[ProviderId],
    venues: &[Venue],
    accounts: &[Account],
    grants: &Grants,
    unseated: &[(ProviderId, String)],
) -> Reply {
    // Each source's classes `InstrumentClass` has no word for, then each
    // vendor's with no adapter.
    let unclassed = (capped().into_iter())
        .filter_map(|(provider, _)| hub::offer(provider))
        .flat_map(|offer| offer.unclassed)
        .chain(no_adapter().iter().flat_map(|row| row.unclassed));
    Reply::of(
        200,
        &Coverage {
            classes: InstrumentClass::ALL.map(InstrumentClass::wire).to_vec(),
            data: data_rows(providers, grants, unseated),
            economic: economic(providers),
            execution: execution_rows(venues, accounts),
            unclassed: unclassed
                .map(
                    |&(class, venue, offered, note, source, as_of)| UnwordedClass {
                        class,
                        venue,
                        offered,
                        note,
                        source,
                        as_of,
                    },
                )
                .collect(),
            no_adapter: no_adapter_rows(),
        },
    )
}

/// The `economic` cell: the source an unpinned `get/economic` takes values
/// from, and the class-less row its offer declares; history alone, its rows
/// the calendar source's. `reads` is what Taji reads, off
/// `products::unclassed`. `null` where no source holds the role.
fn economic(linked: &[ProviderId]) -> Option<EconomicCoverage> {
    let (provider, offered) = economic::values_source().and_then(|p| {
        let row =
            (hub::offer(p)?.classless.iter()).find(|row| row.product == DataProduct::Economic)?;
        Some((p, row))
    })?;
    let reads = |span: Span| -> Vec<&'static str> {
        products::unclassed(provider)
            .iter()
            .filter(|(_, s)| *s == span)
            .map(|(product, _)| product.wire())
            .collect()
    };
    Some(EconomicCoverage {
        provider: provider.wire(),
        linked: linked.contains(&provider),
        releases: economic::keys(),
        source: offered.source,
        as_of: offered.as_of,
        offered_data: EconomicOffered {
            history: vec![offered.product.wire()],
            live: Vec::new(),
            realtime: Vec::new(),
            note: offered.note,
        },
        reads: EconomicReads {
            history: reads(Span::History),
            live: reads(Span::Live),
            realtime: reads(Span::Now),
        },
        serves: economic_sources(linked),
    })
}

/// `economic.serves`.
fn economic_sources(linked: &[ProviderId]) -> Vec<EconomicSource> {
    let [calendar, values] = economic::by_role();
    let source = |p: &ProviderId, calendar| EconomicSource {
        provider: p.wire(),
        linked: linked.contains(p),
        calendar,
        values: !calendar,
    };
    (calendar.iter().map(|p| source(p, true)))
        .chain(values.iter().map(|p| source(p, false)))
        .collect()
}

/// `no_adapter`'s two halves, one row per vendor × class in the built rows'
/// `offered_*` shapes; every row reads `not measured`.
fn no_adapter_rows() -> UnadaptedCoverage {
    let mut data = Vec::new();
    let mut execution = Vec::new();
    for row in no_adapter() {
        let word = row.word;
        for class in InstrumentClass::ALL {
            data.push(UnadaptedSource {
                provider: word,
                class: class.wire(),
                measured: NOT_MEASURED,
                offered_data: (row.data)(class).map(|offered| OfferedData::of(&offered)),
            });
            let Some(orders) = row.orders else { continue };
            execution.push(UnadaptedVenue {
                venue: word,
                class: class.wire(),
                measured: NOT_MEASURED,
                offered_multi_leg: row.multi_leg.and_then(|multi_leg| multi_leg(class)),
                offered_orders: orders(class).map(|offered| OfferedOrders::of(&offered)),
            });
        }
    }
    UnadaptedCoverage { data, execution }
}

impl OfferedData {
    fn of(offered: &DataOffered) -> Self {
        Self {
            history: words(&offered.history),
            live: words(&offered.live),
            realtime: words(&offered.realtime),
            more: offered.more.to_vec(),
            source: offered.source,
            as_of: offered.as_of,
            note: offered.note,
        }
    }
}

impl OfferedOrders {
    fn of(offered: &Offered) -> Self {
        let orders = Orders::of(&offered.orders);
        Self {
            kinds: orders.kinds,
            tifs: orders.tifs,
            sessions: orders.sessions,
            notional: orders.notional,
            constraints: orders.constraints,
            fractional: orders.fractional,
            short: orders.short,
            source: offered.source,
            as_of: offered.as_of,
        }
    }
}

impl Grant {
    fn of(grant: ClassGrant) -> Self {
        Self {
            access: grant.access.map(PlanAccess::from),
            late_s: match grant.access {
                Some(Access::Delayed { late_s }) => Some(late_s),
                _ => None,
            },
            depth: grant.depth.map(BarsDepth::of),
            products: (grant.products.iter())
                .map(|(product, access)| {
                    let access = match access {
                        Access::Delayed { late_s } => ProductAccess::Late { delayed: *late_s },
                        access => ProductAccess::Word(PlanAccess::from(*access)),
                    };
                    (product.wire(), access)
                })
                .collect(),
        }
    }
}

impl BarsDepth {
    fn of(depth: Depth) -> Self {
        match depth {
            Depth::Since(since_utc) => Self::Since { since_utc },
            Depth::Rolling(rolling_days) => Self::Rolling { rolling_days },
        }
    }
}

impl Cost {
    fn of(cost: CostClass) -> Self {
        match cost {
            CostClass::Free => Self::Free,
            CostClass::Plan => Self::Plan,
            CostClass::Metered => Self::Metered,
        }
    }
}

/// The `fundamentals` kinds `provider` serves for `class`: none where the
/// class reads no fundamentals.
fn kinds(provider: ProviderId, class: InstrumentClass) -> Vec<&'static str> {
    if products::reads(provider).contains(&(class, DataProduct::Fundamentals, Span::History)) {
        products::kinds(provider)
            .iter()
            .map(|kind| kind.word())
            .collect()
    } else {
        Vec::new()
    }
}

/// One row per provider × class: what history it serves on the linked key's
/// plan, what the plan grants, whether it streams, and what it costs.
fn data_rows(
    linked: &[ProviderId],
    grants: &Grants,
    unseated: &[(ProviderId, String)],
) -> Vec<SourceCoverage> {
    let now = taji_types::clock::now().as_second();
    let mut rows = Vec::new();
    for (provider, cap) in capped() {
        for class in InstrumentClass::ALL {
            let bars = cap.classes.contains(&class);
            let depths: &[Interval] = if bars { cap.intervals_of(class) } else { &[] };
            let reads = reads(provider, class);
            let serves = bars || !(reads.0.is_empty() && reads.1.is_empty() && reads.2.is_empty());
            let offered = offered_data(provider, class);
            let more: Vec<&'static str> = offered.as_ref().map_or_else(Vec::new, |offered| {
                offered
                    .more
                    .iter()
                    .copied()
                    .filter(|word| sends(provider, class, word))
                    .collect()
            });
            rows.push(SourceCoverage {
                provider: provider.wire(),
                class: class.wire(),
                serves,
                linked: linked.contains(&provider),
                unseated: unseated
                    .iter()
                    .find(|(p, _)| *p == provider)
                    .map(|(_, why)| why.clone()),
                grant: if linked.contains(&provider) {
                    grants.grant(provider, class).map(Grant::of)
                } else {
                    None
                },
                intervals: depths.iter().map(|i| i.wire()).collect(),
                adjustments: cap
                    .adjustments
                    .iter()
                    .map(|a| adjustment_word(*a))
                    .collect(),
                depth: depths
                    .iter()
                    .map(|interval| {
                        let depth = grants.depth(provider, class, *interval, now);
                        (interval.wire(), depth.map(BarsDepth::of))
                    })
                    .collect(),
                live_1m: offered.as_ref().and_then(|offered| offered.live_1m),
                quotes: offered.as_ref().and_then(|offered| offered.quotes),
                by_order: products::by_order(provider).contains(&class),
                cost: Cost::of(cap.cost),
                rate_per_min: cap.rate_per_min,
                measured: offered
                    .as_ref()
                    .and_then(|offered| offered.measured)
                    .unwrap_or(NOT_MEASURED),
                kinds: kinds(provider, class),
                offered_data: offered.as_ref().map(OfferedData::of),
                reads: Reads {
                    history: words(&reads.0),
                    live: words(&reads.1),
                    realtime: words(&reads.2),
                    more,
                },
                fills: products::fills(provider)
                    .iter()
                    .filter(|(c, _, _)| *c == class)
                    .map(|(_, product, columns)| (product.wire(), columns.to_vec()))
                    .collect(),
                sampled: products::reads(provider)
                    .iter()
                    .filter(|(c, product, span)| {
                        *c == class
                            && *span == Span::Live
                            && hub::sampled(provider, class, *product)
                    })
                    .map(|(_, product, _)| product.wire())
                    .collect(),
                with_option: hub::options(provider)
                    .iter()
                    .flat_map(|option| {
                        option
                            .products
                            .iter()
                            .filter(|(c, _)| *c == class)
                            .map(|(_, product)| {
                                (product.wire(), format!("with {} on", option.label))
                            })
                    })
                    .collect(),
            });
        }
    }
    rows
}

/// One row per venue × class, off what the venue's adapters declare.
fn execution_rows(linked: &[Venue], accounts: &[Account]) -> Vec<VenueCoverage> {
    let mut rows = Vec::new();
    for venue in venues() {
        let declared = venue_declaration(venue);
        let approved: Vec<String> = accounts
            .iter()
            .filter(|row| row.approved && row.brokerage.venue() == Some(venue))
            .map(|row| row.id.clone())
            .collect();
        for class in InstrumentClass::ALL {
            // An index routes no order — options on it are the `option` row —
            // so it has no capability cell to read.
            let cell = class.orderable().then(|| declared.capabilities.get(class));
            let orders = cell.map(|cell| Orders::of(&cell.orders));
            rows.push(VenueCoverage {
                venue: venue.wire(),
                class: class.wire(),
                linked: linked.contains(&venue),
                paper: taji_trading::config::key_record(Env::Paper, venue).is_some(),
                live: taji_trading::config::key_record(Env::Live, venue).is_some(),
                approved: approved.clone(),
                trade: cell.map(|cell| cell.trade),
                unplaced: cell.is_some_and(|cell| cell.trade)
                    && taji_trading::venues::facts(venue).unwalked.contains(&class),
                data: cell.map(|cell| cell.data),
                multi_leg: cell.map(|cell| cell.multi_leg),
                offered: offered(venue, class),
                offered_multi_leg: offered_multi_leg(venue, class),
                short: orders.as_ref().and_then(|orders| orders.short),
                notional: orders.as_ref().map(|orders| orders.notional),
                constraints: orders.as_ref().map(|orders| orders.constraints.clone()),
                fractional: orders.as_ref().map(|orders| orders.fractional),
                fees: fees(venue, class),
                index_underlyings: cell.map(|cell| cell.index_underlyings),
                protection: protection(&declared.protection, class),
                order_kinds: orders.as_ref().map(|orders| orders.kinds.clone()),
                tif: orders.as_ref().map(|orders| orders.tifs.clone()),
                sessions: orders.as_ref().map(|orders| orders.sessions.clone()),
                measured: execution_measured(venue, class).unwrap_or(NOT_MEASURED),
                offered_orders: offered_orders(venue, class)
                    .map(|offered| OfferedOrders::of(&offered)),
            });
        }
    }
    rows
}

/// The venue's commission for the class off `config::venue_fee` (`## Fees`),
/// as decimal strings.
fn fees(venue: Venue, class: InstrumentClass) -> Fees {
    venue_fee(venue, class).map_or(Fees::Unmeasured(Unmeasured::NotMeasured), |fee| {
        Fees::Measured(Fee {
            per_order: fee.per_order.normalize().to_string(),
            per_share: fee.per_share.normalize().to_string(),
            per_contract: fee.per_contract.normalize().to_string(),
            per_micro: (fee.per_micro).map_or("—".to_string(), |fee| fee.normalize().to_string()),
            source: fee.source,
            as_of: fee.as_of,
        })
    })
}

/// Whether the venue itself trades the class, per each doc's `## Trades`.
fn offered(venue: Venue, class: InstrumentClass) -> Option<bool> {
    venue_offer(venue).and_then(|o| (o.trades)(class))
}

/// What `venue`'s plugin declares it offers.
fn venue_offer(venue: Venue) -> Option<&'static VenueOffer> {
    taji_trading::venues::facts(venue).offer
}

/// Whether the venue itself takes multi-leg options, per each doc's `## Trades`.
pub fn offered_multi_leg(venue: Venue, class: InstrumentClass) -> Option<bool> {
    venue_offer(venue).and_then(|o| (o.multi_leg)(class))
}

/// The order words, TIFs, sessions and sizing each vendor offers per class, off
/// the vendor's own spec. A word the spec does not offer is absent; one it
/// states for no class in particular is offered for each class the request
/// takes. An unaudited pair is `None`. Multi-leg is `offered_multi_leg`, not a
/// kind here. A futures order names no session, so a venue that takes one trades all three.
#[must_use]
pub fn offered_orders(venue: Venue, class: InstrumentClass) -> Option<Offered> {
    let mut offered = vendor_orders(venue, class)?;
    if matches!(
        class,
        InstrumentClass::Future | InstrumentClass::FutureOption
    ) && !offered.orders.kinds.is_empty()
    {
        offered.orders.sessions = SessionSet::all();
    }
    Some(offered)
}

fn vendor_orders(venue: Venue, class: InstrumentClass) -> Option<Offered> {
    venue_offer(venue).and_then(|o| (o.orders)(class))
}

fn reach(provider: ProviderId) -> &'static [Reach] {
    hub::offer(provider).map_or(&[], |o| o.reach)
}

/// `None` for a provider whose live path is not measured yet: it lists no freshness.
fn fresh(provider: ProviderId) -> Option<&'static Fresh> {
    hub::offer(provider)?.fresh
}

pub(super) fn date(secs: i64) -> Option<String> {
    (secs != 0)
        .then(|| jiff::Timestamp::from_second(secs).ok())
        .flatten()
        .map(|at| at.strftime("%Y-%m-%d").to_string())
}

/// `<product>` or `<product>/<granularity>`, the key a describe clause names.
fn row_key(product: &str, granularity: Option<Granularity>) -> String {
    match granularity {
        Some(Granularity::Daily) => format!("{product}/D"),
        Some(Granularity::OneMinute) => format!("{product}/1m"),
        None => product.to_string(),
    }
}

/// `GET /read/data/coverage/<class>`: one row per (product, granularity) some
/// provider's history serves for the class, bars at `D` and `1m` off its
/// bars row and every other product off its `READS`, where a product with no
/// history anywhere lists who answers it as it stands. `sources` are the
/// linked providers, `extend` the unlinked; the row's `from` is the earliest
/// any linked one reaches, on its key's plan. Nothing is chosen.
/// `default_session` reads `settings`, the class's default with none.
#[must_use]
pub fn class_coverage(
    class: InstrumentClass,
    linked: &[ProviderId],
    grants: &Grants,
    settings: Option<&super::settings::Settings>,
) -> ClassCoverage {
    let now = taji_types::clock::now().as_second();
    let mut rows = Vec::new();
    for product in DataProduct::ALL {
        let reads = |provider, span| products::reads(provider).contains(&(class, product, span));
        let past = capped()
            .into_iter()
            .any(|(provider, _)| reads(provider, Span::History));
        let span = if past { Span::History } else { Span::Now };
        let granularities: &[Option<(Granularity, Interval)>] = if product == DataProduct::Bars {
            &[
                Some((Granularity::Daily, Interval::Daily)),
                Some((Granularity::OneMinute, Interval::OneMinute)),
            ]
        } else {
            &[None]
        };
        for &granularity in granularities {
            let interval = granularity.map(|(_, interval)| interval);
            let mut sources = Vec::new();
            let mut extend = Vec::new();
            for (provider, cap) in capped() {
                let serves = reads(provider, span)
                    && interval.is_none_or(|interval| {
                        cap.classes.contains(&class) && cap.intervals_of(class).contains(&interval)
                    });
                if !serves {
                    continue;
                }
                let reached = reach(provider)
                    .iter()
                    .find(|(c, p, _, _)| (*c, *p) == (class, product));
                let depth =
                    interval.and_then(|interval| grants.depth(provider, class, interval, now));
                let rolling_days = match depth {
                    Some(Depth::Rolling(days)) => Some(days),
                    _ => None,
                };
                let (from, history) = match (interval, reached) {
                    (Some(_), _) => (
                        match depth {
                            Some(Depth::Since(first)) => date(first),
                            _ => None,
                        },
                        "range",
                    ),
                    (None, Some((_, _, from, history))) => (from.map(str::to_string), *history),
                    (None, None)
                        if past
                            && matches!(
                                product,
                                DataProduct::Bars
                                    | DataProduct::Trades
                                    | DataProduct::Depth
                                    | DataProduct::CorporateActions
                                    | DataProduct::News
                                    | DataProduct::Statistics
                                    | DataProduct::Imbalance
                                    | DataProduct::Status
                                    | DataProduct::Series
                                    | DataProduct::Quotes
                            ) =>
                    {
                        (None, "range")
                    }
                    (None, None) => (None, "today"),
                };
                let kinds = (product == DataProduct::Fundamentals).then(|| kinds(provider, class));
                if !linked.contains(&provider) {
                    extend.push(HistoryExtend {
                        link: provider.wire(),
                        from,
                        cost: Cost::of(cap.cost),
                        history,
                        kinds,
                    });
                    continue;
                }
                let bars = interval.is_some();
                let sessions = [
                    EquitySession::Regular,
                    EquitySession::Extended,
                    EquitySession::H24,
                ]
                .into_iter()
                .filter(|session| products::serves(provider, class, product, interval, *session))
                .collect();
                sources.push(HistorySource {
                    source: provider.wire(),
                    from,
                    // Listed least to most adjusted, so the last is the most a
                    // bars ask can take.
                    adjustment: bars
                        .then(|| cap.adjustments.last().copied())
                        .flatten()
                        .map(adjustment_word),
                    total_return: bars
                        && cap.adjustments.contains(&Adjustment::SplitDividendSpinoff),
                    sessions,
                    history,
                    rolling_days,
                    kinds,
                });
            }
            if sources.is_empty() && extend.is_empty() {
                continue;
            }
            let from = (sources.iter())
                .filter_map(|source| source.from.as_deref())
                .min()
                .map(str::to_string);
            rows.push(HistoryRow {
                product: product.wire(),
                granularity: granularity.map(|(granularity, _)| granularity),
                from,
                sources,
                extend,
            });
        }
    }
    ClassCoverage {
        class: class.wire(),
        default_session: crate::data::class_default_session(class, settings),
        rows,
    }
}

/// `data/coverage` in one clause per class: each history row a linked source
/// reaches back on, its first year and how many sources reach it.
#[must_use]
pub fn class_line(linked: &[ProviderId], grants: &Grants) -> String {
    InstrumentClass::ALL
        .into_iter()
        .map(|class| {
            let node = class_coverage(class, linked, grants, None);
            let clauses: Vec<String> = node
                .rows
                .iter()
                .filter(|row| row.sources.iter().any(|source| source.history != "today"))
                .map(|row| {
                    let from = row
                        .from
                        .as_deref()
                        .map_or(NOT_MEASURED.to_string(), |from| format!("{}→", &from[..4]));
                    let n = row.sources.len();
                    format!("{} {from} ×{n}", row_key(row.product, row.granularity))
                })
                .collect();
            if clauses.is_empty() {
                format!("{} · none linked", class.wire())
            } else {
                format!("{} · {}", class.wire(), clauses.join(" · "))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What each linked source's live path can give, per class and product; nothing linked is `rows: []`.
#[derive(Serialize, JsonSchema)]
pub struct Freshness {
    pub rows: Vec<FreshnessRow>,
    /// Per source, each class whose least lag over its products is 60 s or
    /// more, in `rows`' class order; a source within the minute on every class is absent.
    pub delays: BTreeMap<&'static str, Vec<ClassDelay>>,
}

/// A class a source serves a minute or more late.
#[derive(Serialize, JsonSchema)]
pub struct ClassDelay {
    /// One of `classes` on `data/coverage`.
    pub class: &'static str,
    /// The source's least `lag_s` over the class's products.
    pub lag_s: i64,
}

/// One class and product's live paths.
#[derive(Serialize, JsonSchema)]
pub struct FreshnessRow {
    /// One of `classes` on `data/coverage`.
    pub class: &'static str,
    /// The data product, as the bridge's `data_<product>` tools name it.
    pub product: &'static str,
    /// `1m` for `bars`, `null` for every other product.
    pub granularity: Option<Granularity>,
    /// The source with the lowest lag.
    pub freshest: Freshest,
    pub sources: Vec<FreshSource>,
}

/// The source a row's lowest lag belongs to.
#[derive(Serialize, JsonSchema)]
pub struct Freshest {
    /// The word of the source with the lowest lag.
    pub source: &'static str,
    /// That source's `lag_s`.
    pub lag_s: i64,
}

/// One linked source's live path, off its `READS` `Live` side and its offer's `FRESH`.
#[derive(Serialize, JsonSchema)]
pub struct FreshSource {
    /// The linked provider's word.
    pub source: &'static str,
    /// How many seconds behind it arrives: a delayed grant's own (a basic equity or options plan can be 15 minutes late per its audit doc), 0 for a crypto socket; a plan-only source streams on a `plan` key alone; a polled source is a twice-a-second poll.
    pub lag_s: i64,
    pub how: Arrival,
    /// Seconds between asks of a polled source, `null` for a stream.
    pub every_s: Option<f64>,
    /// How many symbols one upstream holds of the product.
    pub symbols_at_once: AtOnce,
    /// The class's hours where a vendor line states them, else `null`.
    pub hours: Option<&'static str>,
    /// Why a lag above 0 is the plan's, `null` at 0.
    pub why: Option<&'static str>,
}

/// Symbols one upstream holds: a count, or `any`.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum AtOnce {
    Any(Any),
    Count(usize),
}

/// No bound on symbols at once.
#[derive(Serialize, JsonSchema)]
pub enum Any {
    #[serde(rename = "any")]
    Any,
}

/// `GET /read/data/freshness[/<class>]`: per (class, product) every linked
/// source's live path, off its `READS` `Live` side and its module's `FRESH`.
/// `lag_s` is how far behind it arrives: a delayed grant's own (a basic
/// equity/options plan can be 15 minutes late per its audit doc), a crypto socket is not;
/// a plan-only source streams on a `plan` key alone; a polled source is a
/// twice-a-second poll. `freshest` is the lowest lag; nothing here picks one.
#[must_use]
pub fn freshness(
    class: Option<InstrumentClass>,
    linked: &[ProviderId],
    grants: &Grants,
    planned: &[ProviderId],
) -> Freshness {
    let mut rows = Vec::new();
    for at in InstrumentClass::ALL
        .into_iter()
        .filter(|at| class.is_none_or(|class| class == *at))
    {
        for product in DataProduct::ALL {
            let sources: Vec<FreshSource> = (capped().into_iter())
                .map(|(p, _)| p)
                .filter(|provider| linked.contains(provider))
                .filter(|provider| products::reads(*provider).contains(&(at, product, Span::Live)))
                .filter_map(|provider| Some((provider, fresh(provider)?)))
                .filter(|(provider, fresh)| !fresh.plan_only || planned.contains(provider))
                .map(|(provider, fresh)| {
                    let lag_s = taji_trading::hub::delay_s(provider, at, Some(product), grants)
                        .unwrap_or(0);
                    FreshSource {
                        source: provider.wire(),
                        lag_s,
                        how: fresh.how,
                        every_s: fresh.every_s,
                        symbols_at_once: (fresh.at_once.iter())
                            .find(|(p, _)| *p == product)
                            .map_or(AtOnce::Any(Any::Any), |(_, n)| AtOnce::Count(*n)),
                        hours: (fresh.hours.iter())
                            .find(|(c, _)| *c == at)
                            .map(|(_, hours)| *hours),
                        why: fresh.delayed_why.filter(|_| lag_s > 0),
                    }
                })
                .collect();
            let Some(freshest) = (sources.iter())
                .min_by_key(|source| source.lag_s)
                .map(|source| Freshest {
                    source: source.source,
                    lag_s: source.lag_s,
                })
            else {
                continue;
            };
            rows.push(FreshnessRow {
                class: at.wire(),
                product: product.wire(),
                granularity: (product == DataProduct::Bars).then_some(Granularity::OneMinute),
                freshest,
                sources,
            });
        }
    }
    Freshness {
        delays: delays(&rows),
        rows,
    }
}

/// `Freshness::delays` off its rows.
#[must_use]
pub fn delays(rows: &[FreshnessRow]) -> BTreeMap<&'static str, Vec<ClassDelay>> {
    let mut least: Vec<(&'static str, &'static str, i64)> = Vec::new();
    for row in rows {
        for source in &row.sources {
            match (least.iter_mut()).find(|(s, c, _)| *s == source.source && *c == row.class) {
                Some(at) => at.2 = at.2.min(source.lag_s),
                None => least.push((source.source, row.class, source.lag_s)),
            }
        }
    }
    let mut delays: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (source, class, lag_s) in least.into_iter().filter(|(_, _, lag_s)| *lag_s >= 60) {
        delays
            .entry(source)
            .or_default()
            .push(ClassDelay { class, lag_s });
    }
    delays
}

/// `data/freshness` in one clause per class: each row's freshest lag and how
/// many linked sources stream it.
#[must_use]
pub fn freshness_line(node: &Freshness) -> String {
    InstrumentClass::ALL
        .into_iter()
        .map(|class| {
            let clauses: Vec<String> = node
                .rows
                .iter()
                .filter(|row| row.class == class.wire())
                .map(|row| {
                    let lag = row.freshest.lag_s;
                    let fresh = match lag {
                        0 => "live".to_string(),
                        1..=2 => "1s".to_string(),
                        _ => format!("{}m", lag / 60),
                    };
                    let n = row.sources.len();
                    format!("{} {fresh} ×{n}", row_key(row.product, row.granularity))
                })
                .collect();
            if clauses.is_empty() {
                format!("{} · nothing linked streams it", class.wire())
            } else {
                format!("{} · {}", class.wire(), clauses.join(" · "))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Each provider's data products per class, off the audit's data half. A
/// product the audit names for no class in particular (e.g. generic websockets) is
/// absent; an unaudited pair is `None`.
#[must_use]
pub fn offered_data(provider: ProviderId, class: InstrumentClass) -> Option<DataOffered> {
    (hub::offer(provider)?.data)(class)
}

/// What Taji reads today, `(history, live, realtime)`: the source's `READS`
/// for the class, never what it measured.
#[must_use]
pub fn reads(
    provider: ProviderId,
    class: InstrumentClass,
) -> (Vec<DataProduct>, Vec<DataProduct>, Vec<DataProduct>) {
    let side = |span: Span| {
        products::reads(provider)
            .iter()
            .filter(|(at, _, on)| *at == class && *on == span)
            .map(|(_, product, _)| *product)
            .collect()
    };
    (side(Span::History), side(Span::Live), side(Span::Now))
}

/// The words a data read takes, each one Rust list: the bridge builds its
/// `enum`s off `data-words.json`.
#[must_use]
pub fn data_words() -> Value {
    let fetch_timeframe = Interval::ALL.map(Interval::wire);
    let calendar_class: Vec<&str> = InstrumentClass::ALL
        .into_iter()
        .filter(|class| SessionCalendar::of(*class).is_some())
        .map(InstrumentClass::wire)
        .collect();
    json!({
        "class": InstrumentClass::ALL.map(InstrumentClass::wire),
        "provider": capped().into_iter().map(|(p, _)| p.wire()).collect::<Vec<_>>(),
        "session": products::SESSION_WORDS,
        "adjustment": ADJUSTMENTS.map(adjustment_word),
        "timeframe": TIMEFRAMES.map(|timeframe| timeframe.to_string()),
        "fetch_timeframe": fetch_timeframe,
        "calendar_class": calendar_class,
    })
}

/// One row per product in `DataProduct::ALL` order: the words it takes, the
/// ones it requires (a word, or a list of which one is needed) and
/// every class some provider reads or offers it for — the bridge's
/// `data_<product>` tools, off `data-products.json`.
#[must_use]
pub fn data_products() -> Value {
    let rows: Vec<Value> = DataProduct::ALL
        .iter()
        .map(|product| {
            let classes: Vec<&str> = InstrumentClass::ALL
                .into_iter()
                .filter(|class| {
                    capped().into_iter().any(|(p, _)| {
                        let (history, live, realtime) = reads(p, *class);
                        let offered = offered_data(p, *class).is_some_and(|offered| {
                            offered.history.contains(product) || offered.live.contains(product)
                        });
                        offered
                            || history.contains(product)
                            || live.contains(product)
                            || realtime.contains(product)
                    })
                })
                .map(InstrumentClass::wire)
                .collect();
            let takes = takes(*product);
            let requires: Vec<Value> = product
                .requires()
                .iter()
                .map(|need| match need {
                    Need::Word(word) => json!(word),
                    Need::OneOf(words) => json!(words),
                })
                .collect();
            json!({
                "product": product.wire(),
                "takes": takes,
                "requires": requires,
                "classes": classes,
            })
        })
        .collect();
    Value::Array(rows)
}

/// The words `get/<product>` takes beyond `class`, `provider`, `refresh`,
/// `wait` and `cursor`.
fn takes(product: DataProduct) -> Vec<&'static str> {
    let mut takes = product.takes().to_vec();
    if streamed(product) {
        takes.push("hold");
        // A live quotes read keeps an equity's ticks in a session; a trades read takes it already.
        if product == DataProduct::Quotes {
            takes.push("session");
        }
        if product == DataProduct::Depth {
            takes.extend(["by_order", "composite"]);
        }
    }
    takes
}

/// A data read's query word as an OpenAPI parameter schema with its
/// sentence, each word said once; `None` for a word no core read takes.
#[must_use]
pub fn data_word(word: &str) -> Option<Value> {
    let instant = |said: &str| json!({ "type": ["integer", "string"], "description": said });
    let switch = |said: &str| json!({ "type": "string", "enum": ["0", "1"], "description": said });
    let count = |min: usize, max: Option<usize>, said: &str| {
        let mut schema = json!({ "type": "integer", "minimum": min, "description": said });
        if let Some(max) = max {
            schema["maximum"] = json!(max);
        }
        schema
    };
    let text = |said: &str| json!({ "type": "string", "description": said });
    let listed = |key: &str, said: &str| {
        let mut words: Vec<Value> = (data_words()[key].as_array().cloned()).unwrap_or_default();
        words.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        json!({ "type": "string", "enum": words, "description": said })
    };
    Some(match word {
        "symbols" => text(
            "A comma list of items, each `kind:text`: `equity:AAPL`, `index:$SPX`, `future:ESZ26`, `continuous:ES.c.0`, `parent:ES.FUT`, `option:<OCC>`, `spread:` and its legs, `series:<table>`.",
        ),
        "class" => listed(
            "class",
            "The class read where no item names one; beside `symbols` 400.",
        ),
        "provider" => text(
            "One source alone: a provider word (`x-taji.words.provider`) or an account handle off `link.accounts`.",
        ),
        "refresh" => switch("`1` asks the vendor for the window whatever the store holds."),
        "wait" => {
            switch("`1`: a joined read answers once every candidate is read, never `pending`.")
        }
        "cursor" => {
            text("A page's `cursor` metadata, alone: the next page of the read that minted it.")
        }
        "hold" => count(
            100,
            Some(60_000),
            "Milliseconds a live read gathers ticks before it answers.",
        ),
        "timeframe" => text(&format!("A bar interval: {}.", products::TIMEFRAME_WORDS)),
        "from" => instant(
            "The start, inclusive: epoch seconds, a `YYYY-MM-DD` New York date, or RFC 3339.",
        ),
        "to" => instant("The end, exclusive, as `from`; a date runs through its end."),
        "at" => instant("Answer as of this instant: only what was knowable then."),
        "limit" => count(
            1,
            Some(taji_trading::hub::MAX_LIMIT),
            "Rows per page (per symbol on a span, default 5,000); on a point product a top-N.",
        ),
        "session" => listed("session", "The session whose ticks or bars are kept."),
        "adjustment" => listed("adjustment", "The basis an equity's bars are on."),
        "store_only" => switch("`1` reads the store alone, fetching nothing."),
        "quotes" => switch(
            "`1`: a trades span also reads the same span's quotes, never bought, and sides each print by the quote standing at it.",
        ),
        "fields" => text("Which parts of each quote the source sends, a comma list; none is all."),
        "tape" => json!({
            "type": "string",
            "description": "A span of the recorder's tape off the store alone, never a vendor: `quotes` `1s`, a row a recorded second, a second unrecorded absent; `trades` `1s` the same, or `ticks`, each recorded print; `depth` a frame width from `100ms` to `1d` in whole 100 ms (`500ms`, `15s`, `5m`, `1h`).",
        }),
        "indicative" => {
            text("Whether an option quote may come off an indicative feed, delayed and sampled.")
        }
        "kind" => text(
            "Which table: `fundamentals`' `income`, `balance`, `cash_flow`, `ratios`, `analyst`, `short_interest`, `short_volume`, `float`; `statistics`' `stats`, `hv`, `iv`, `fee_rate`, `histogram`.",
        ),
        "period" => text(
            "A named span: `chains`' expiries (`this_week`, `this_month`, `next_30_days`, …), a `statistics` or `filings` period, or `estimates`' `annual` or `quarterly` (both without it).",
        ),
        "after" => text(
            "`statistics`: a `YYYY-MM-DD` date; adds each symbol's `implied_move`, the at-the-money straddle on the first expiry after it over the spot.",
        ),
        "expiry" => text("One expiry, `YYYY-MM-DD`."),
        "expiry_from" => text("The first expiry kept, `YYYY-MM-DD`."),
        "expiry_to" => text("The last expiry kept, `YYYY-MM-DD`."),
        "dte" => count(
            0,
            None,
            "One expiry, in whole days from today in New York; `0` today's.",
        ),
        "dte_from" => count(
            0,
            None,
            "The first expiry kept, in whole days from today in New York.",
        ),
        "dte_to" => count(
            0,
            None,
            "The last expiry kept, in whole days from today in New York.",
        ),
        "root" => text("One option root of the underlying (`SPXW`)."),
        "strikes" => {
            text("How many strikes nearest `spot` (default 20), `0` the listing alone, or `all`.")
        }
        "strike_min" => text("The lowest strike kept, a price."),
        "strike_max" => text("The highest strike kept, a price."),
        "strike_pct" => {
            text("Strikes within this percent of `spot`, or `<below>:<above>` percents.")
        }
        "strike_sd" => text(
            "Strikes within this many at-the-money standard deviations of `spot`, a positive number.",
        ),
        "spread_pct" => text(
            "`<lo>:<hi>`, the spread as a percent of the mid, inclusive, either end empty; `!` first keeps the outside.",
        ),
        "right" => {
            json!({ "type": "string", "enum": ["call", "put"], "description": "Calls or puts alone." })
        }
        "scan" => text("One movers list: `gainers`, `losers`, `most_actives`; absent, all three."),
        "filter" => text("A screener filter, its provider's own."),
        "sort" => text("How `most_actives` ranks: `VOLUME` or `TRADES`."),
        "frequency" => text("A movers window in minutes: 0, 1, 5, 10, 30 or 60."),
        "list" => text("A named list (`share_volume_leaders`, `trade_count_leaders`)."),
        "market" => text("The market a list ranks."),
        "where" => text(
            "Kept rows, the kernel's own test: `<figure>.gt.<n>` or `<figure>.lt.<n>`, comma-joined, a figure one of `last`, `change`, `change_pct`, `volume`, `trade_count` on `get/screener`, a number column on a plugin product.",
        ),
        "sort_by" => {
            text("A figure, or `symbol` on `get/screener`, then `.asc` (the default) or `.desc`.")
        }
        "forms" => text("SEC form types, a comma list."),
        "items" => text("An 8-K's items, a comma list (`2.02,9.01`)."),
        "text" => text("Words the filing's text holds: a full-text search."),
        "accession" => text("One filing, by its SEC accession number."),
        "section" => text("One section of the filing."),
        "insider" => text("One insider, by CIK."),
        "kinds" => text("Transaction kinds kept, a comma list."),
        "roles" => text("Insider roles kept, a comma list."),
        "min_value" => text("The smallest transaction value kept, by magnitude."),
        "politician" => text("One member of Congress, by name."),
        "call" => text(
            "One earnings call by its fiscal quarter (`2025Q3`), a row per speaker's turn; without it, the list of calls.",
        ),
        "filer" => text("One 13F filer, by CIK."),
        "quarter" => text("One calendar quarter of holdings."),
        "quarters" => count(1, None, "How many quarters of holdings."),
        "cusip" => text("One instrument, by CUSIP."),
        "search" => text("Text to find symbols and names by."),
        "ticks" => count(
            1,
            Some(usize::from(super::data::MAX_FOLD)),
            "A depth book summed by price onto rows of this many ticks.",
        ),
        "levels" => count(
            1,
            Some(usize::from(super::data::MAX_FOLD)),
            "The best rows a side a depth book keeps.",
        ),
        "by_order" => switch(
            "`1` with `hold`: the book built order by order, off the first provider that builds one; with none, refused naming each provider's reason.",
        ),
        "composite" => switch(
            "`1` with `hold`, on a crypto item: every routed provider's live book summed, each row naming its `venues` and `missing`.",
        ),
        "exact" => switch("`1` keeps only the rows whose symbol is the text, no vendor asked."),
        "first" => switch("`1` answers off the first provider to answer, adding no other's rows."),
        "criteria" => text("A provider's own search criteria (`N=…&C=…`, escaped)."),
        "projection" => text("How a provider matches the text, its own word."),
        "exchanges" => text("Whole exchanges' listings, a comma list."),
        "contracts" => text("A future root: its dated contracts."),
        "members" => text("A symbol list's id: its members."),
        "lists" => text("The symbol lists whose name holds this text."),
        "releases" => text(
            "Release keys (`data/coverage`'s `economic.releases`), a comma list: those US headline rows alone.",
        ),
        "countries" => {
            text("Two-letter country codes, a comma list, any case; every one where absent.")
        }
        "calc" => text(
            "Sums the kernel works out, `name = formula` joined by `;`, each a column the answer gains (`off_high = quotes.last / high_52w - 1`).",
        ),
        "chart" => text("The chart, `desk/<id>/chart[/<pane>]`."),
        "binding" => text("The indicator binding's object id."),
        _ => return None,
    })
}

/// A core data route's words as a JSON Schema object: `get/<product>`'s
/// `class`, `provider`, `refresh`, `wait`, `cursor`, `calc` and its `takes`, each
/// word its `requires` names alone required; `None` off a data route.
#[must_use]
pub fn data_route_words(route: &str) -> Option<Value> {
    let read = route.strip_prefix("/get/")?;
    let (words, required): (Vec<&str>, Vec<&str>) = match DataProduct::of_wire(read) {
        Some(product) if DataProduct::ALL.contains(&product) => {
            let words = ["class", "provider", "refresh", "wait", "cursor", "calc"]
                .into_iter()
                .chain(takes(product))
                .collect();
            let required = (product.requires().iter())
                .filter_map(|need| match need {
                    Need::Word(word) => Some(*word),
                    Need::OneOf(_) => None,
                })
                .collect();
            (words, required)
        }
        _ => match read {
            "economic" => (
                DataProduct::Economic
                    .takes()
                    .iter()
                    .copied()
                    .chain(["provider", "calc"])
                    .collect(),
                vec!["from", "to"],
            ),
            "ipos" => (
                (DataProduct::Ipos.takes().iter().copied())
                    .chain(["calc"])
                    .collect(),
                vec!["from", "to"],
            ),
            "series" => (
                vec!["symbols", "from", "to", "limit", "calc"],
                vec!["symbols"],
            ),
            "calc" => (vec!["calc", "at"], vec!["calc"]),
            "indicators" => (
                vec!["chart", "binding", "from", "to"],
                vec!["chart", "binding"],
            ),
            _ => return None,
        },
    };
    let properties: serde_json::Map<String, Value> = (words.iter())
        .map(|w| {
            let schema =
                data_word(w).unwrap_or_else(|| panic!("get/{read}'s word {w} has no sentence"));
            ((*w).to_string(), schema)
        })
        .collect();
    Some(json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
        "required": required,
    }))
}

fn words(products: &[DataProduct]) -> Vec<&'static str> {
    products.iter().map(|product| product.wire()).collect()
}

#[cfg(test)]
const GENERATED: &str = "Generated by `cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored`; do not edit.";

/// What a venue row whose `unplaced` is true reads in the pages.
#[cfg(test)]
const UNPLACED: &str = "sent, not yet placed live";

/// Every provider and venue word on the node, first seen first.
#[must_use]
#[cfg(test)]
pub fn providers(node: &Value) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for (list, key) in [
        (&node["execution"], "venue"),
        (&node["data"], "provider"),
        (&node["no_adapter"]["execution"], "venue"),
        (&node["no_adapter"]["data"], "provider"),
        (&node["unclassed"], "venue"),
    ] {
        for row in list.as_array().into_iter().flatten() {
            if let Some(word) = row[key].as_str()
                && !words.iter().any(|held| held == word)
            {
                words.push(word.to_string());
            }
        }
    }
    words
}

/// `docs/reference/coverage/README.md`, off `read(&[], &[], &[])`'s body: one row per
/// provider, one cell per class.
#[must_use]
#[cfg(test)]
pub fn render(node: &Value) -> String {
    let mut out = format!(
        "# Coverage\n\n{GENERATED}\n\n`sent` = Taji sends or reads it, \
         `{UNPLACED}` = Taji sends orders in the class and nobody has placed one live yet, \
         `offered` = the vendor offers it and Taji does not send or read it, `—` = the vendor does not offer it, \
         `not measured` = nobody read the vendor's spec for this cell. A cell here is a class rollup; \
         every word per class is `docs/reference/coverage/<provider>.md`, where a data cell is `<history> / <live> / <realtime>`, \
         `realtime` answered live on request, not streamed, and a row below the products is a history ask alone; \
         measured facts, access and open items `plugins/<provider>/README.md`.\n\n\
         Every provider against every class and data product in one grid: `docs/reference/coverage/data.md`. Which providers hydrate each window panel, by default and linked: `docs/reference/coverage/panels.md`.\n",
    );
    let (execution, data) = (rows(node, "execution"), rows(node, "data"));
    let classes: Vec<&str> = node["classes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let listing: Vec<(String, Vec<String>)> = providers(node)
        .into_iter()
        .map(|word| {
            let venue: Vec<&&Value> = execution
                .iter()
                .filter(|row| row["venue"] == word.as_str())
                .collect();
            let held = |key: &str| {
                if venue.is_empty() || adapter(node, &word) == "none" {
                    "—"
                } else if venue.iter().any(|row| row[key] == true) {
                    "yes"
                } else {
                    "no"
                }
                .to_string()
            };
            let cells = vec![
                adapter(node, &word).to_string(),
                held("paper"),
                held("live"),
                format!("`docs/reference/coverage/{word}.md`"),
                format!("`plugins/{word}/README.md`"),
            ];
            (word, cells)
        })
        .collect();
    push_table(
        &mut out,
        "Providers",
        "Provider",
        &["Adapter", "Paper", "Live", "Detail", "Vendor doc"],
        &listing,
    );
    let rollup =
        |half: &[&Value], key: &str, heads: &[&str], at: &dyn Fn(&Value) -> &'static str| {
            distinct(half, key)
                .into_iter()
                .map(|word| {
                    let cells = heads
                        .iter()
                        .map(|class| {
                            half.iter()
                                .find(|row| row[key] == word && row["class"] == *class)
                                .map_or(NOT_MEASURED, |row| at(row))
                                .to_string()
                        })
                        .collect();
                    (word.to_string(), cells)
                })
                .collect::<Vec<(String, Vec<String>)>>()
        };
    let order_heads = order_classes(node, &execution);
    let orders = rollup(&execution, "venue", &order_heads, &|row| {
        let offered = &row["offered_orders"];
        if row["order_kinds"]
            .as_array()
            .is_some_and(|kinds| !kinds.is_empty())
        {
            if row["unplaced"] == true {
                UNPLACED
            } else {
                "sent"
            }
        } else if row["offered"] == true
            || offered["kinds"]
                .as_array()
                .is_some_and(|kinds| !kinds.is_empty())
        {
            "offered"
        } else if row["offered"] == false || !offered.is_null() {
            "—"
        } else {
            NOT_MEASURED
        }
    });
    push_table(&mut out, "Orders", "Provider", &order_heads, &orders);
    let sides = ["history", "live", "realtime"];
    let served = rollup(&data, "provider", &classes, &|row| {
        let offered = &row["offered_data"];
        let any = |list: &Value| {
            sides
                .iter()
                .any(|side| list[side].as_array().is_some_and(|list| !list.is_empty()))
        };
        if any(&row["reads"]) {
            "sent"
        } else if !offered.is_null() && any(offered) {
            "offered"
        } else if !offered.is_null() {
            "—"
        } else {
            NOT_MEASURED
        }
    });
    let served: Vec<(String, Vec<String>)> = served
        .into_iter()
        .filter(|(word, _)| classless(node, word).is_empty())
        .collect();
    push_table(&mut out, "Data", "Provider", &classes, &served);
    let economic = &node["economic"];
    if let Some(provider) = text(&economic["provider"]) {
        let sent = |list: &Value| {
            ["history", "live", "realtime"]
                .iter()
                .any(|side| has(&list[side], "economic"))
        };
        let said = cell(sent(&economic["reads"]), sent(&economic["offered_data"]));
        push_table(
            &mut out,
            "Class-less data",
            "Provider",
            &["economic"],
            &[(provider, vec![said.to_string()])],
        );
    }
    let held: Vec<Value> = node["unclassed"].as_array().cloned().unwrap_or_default();
    let mut venues: Vec<&str> = venues().into_iter().map(Venue::wire).collect();
    for venue in held.iter().filter_map(|row| row["venue"].as_str()) {
        if !venues.contains(&venue) {
            venues.push(venue);
        }
    }
    let mut classes: Vec<&str> = Vec::new();
    for class in held.iter().filter_map(|row| row["class"].as_str()) {
        if !classes.contains(&class) {
            classes.push(class);
        }
    }
    let unclassed: Vec<(String, Vec<String>)> = classes
        .iter()
        .map(|class| {
            let cells = venues
                .iter()
                .map(|venue| {
                    held.iter()
                        .find(|row| row["class"] == *class && row["venue"] == *venue)
                        .map_or_else(
                            || NOT_MEASURED.to_string(),
                            |row| {
                                let said = cell(false, row["offered"] == true);
                                row["note"].as_str().map_or_else(
                                    || said.to_string(),
                                    |note| format!("{said} ({note})"),
                                )
                            },
                        )
                })
                .collect();
            ((*class).to_string(), cells)
        })
        .collect();
    push_table(
        &mut out,
        "Classes Taji has no word for",
        "Class",
        &venues,
        &unclassed,
    );
    out.push_str("\nFees: `plugins/<venue>/README.md` `## Fees`.\n");
    out
}

/// `docs/reference/coverage/<word>.md`: every cell of one provider, one column per
/// class, and where each class's facts come from.
#[must_use]
#[cfg(test)]
pub fn render_provider(node: &Value, word: &str) -> String {
    let all_execution = rows(node, "execution");
    let all_data = rows(node, "data");
    let execution: Vec<&Value> = all_execution
        .iter()
        .copied()
        .filter(|row| row["venue"] == word)
        .collect();
    let data: Vec<&Value> = all_data
        .iter()
        .copied()
        .filter(|row| row["provider"] == word)
        .collect();
    let mut out = format!(
        "# {word} — coverage\n\n{GENERATED}\n\nMeasured facts, access and open items: `plugins/{word}/README.md`; what the vendor offers that Taji does not read: `plugins/{word}/ARCHITECTURE.md` § Offered, not read.\n\nAdapter: {}",
        adapter(node, word),
    );
    if !execution.is_empty() && adapter(node, word) == "built" {
        let held = |key: &str| {
            if execution.iter().any(|row| row[key] == true) {
                "yes"
            } else {
                "no"
            }
        };
        out.push_str(&format!(
            " · paper credential record: {} · live: {}",
            held("paper"),
            held("live")
        ));
    }
    out.push('\n');
    if execution
        .iter()
        .any(|row| !row["offered_orders"].is_null() || !row["order_kinds"].is_null())
    {
        let columns = columns(&execution, &order_classes(node, &all_execution));
        push_table(
            &mut out,
            "Orders",
            "Order",
            &named(&columns),
            &order_lines(&columns),
        );
        out.push('\n');
        for row in &columns {
            let offered = &row["offered_orders"];
            let fees = &row["fees"];
            let facts = [
                (row["unplaced"] == true).then(|| UNPLACED.to_string()),
                (!offered.is_null()).then(|| {
                    format!(
                        "offered off `{}` as of {}",
                        text(&offered["source"]).unwrap_or_default(),
                        text(&offered["as_of"]).unwrap_or_default()
                    )
                }),
                text(&row["protection"]).map(|protection| format!("protection {protection}")),
                if fees.is_object() {
                    Some(format!(
                        "fees {}/{}/{}/{} ({}, {})",
                        text(&fees["per_order"]).unwrap_or_default(),
                        text(&fees["per_share"]).unwrap_or_default(),
                        text(&fees["per_contract"]).unwrap_or_default(),
                        text(&fees["per_micro"]).unwrap_or_default(),
                        text(&fees["source"]).unwrap_or_default(),
                        text(&fees["as_of"]).unwrap_or_default()
                    ))
                } else {
                    text(fees).map(|fees| format!("fees {fees}"))
                },
            ];
            push_facts(&mut out, row, &facts);
        }
    }
    let classless = classless(node, word);
    if !classless.is_empty() {
        out.push_str(&format!(
            "\nServes no instrument class; it reads {}.\n",
            classless
                .iter()
                .map(|product| format!("`{product}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    } else if !data.is_empty() {
        let columns = columns(&data, &data_classes(node, &all_data));
        let more = more(all_data.iter().map(|row| &row["offered_data"]));
        push_table(
            &mut out,
            "Data",
            "Data",
            &named(&columns),
            &data_lines(&columns, &more),
        );
        out.push('\n');
        for row in &columns {
            let offered = &row["offered_data"];
            let intervals: Vec<&str> = row["intervals"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let facts = [
                (!offered.is_null()).then(|| {
                    format!(
                        "offered off `{}` as of {}",
                        text(&offered["source"]).unwrap_or_default(),
                        text(&offered["as_of"]).unwrap_or_default()
                    )
                }),
                text(&offered["note"]),
                Some(
                    row["with_option"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter_map(|(product, mark)| Some(format!("{product} {}", mark.as_str()?)))
                        .collect::<Vec<_>>(),
                )
                .filter(|marks| !marks.is_empty())
                .map(|marks| marks.join(", ")),
                text(&row["cost"]).map(|cost| format!("cost {cost}")),
                text(&row["rate_per_min"]).map(|rate| format!("rate_per_min {rate}")),
                depth_fact(&row["depth"]),
                (row["by_order"] == true).then(|| "depth by order".to_string()),
                (!intervals.is_empty()).then(|| format!("intervals {}", intervals.join(", "))),
                text(&row["live_1m"]).map(|live| format!("live_1m {live}")),
                text(&row["quotes"]).map(|quotes| format!("quotes {quotes}")),
                Some(words_of(&row["sampled"]))
                    .filter(|sampled| !sampled.is_empty())
                    .map(|sampled| {
                        format!(
                            "live {} sampled, after every whole tape",
                            sampled.join(", ")
                        )
                    }),
            ];
            push_facts(&mut out, row, &facts);
        }
        let fields: Vec<String> = columns
            .iter()
            .flat_map(|row| {
                let class = row["class"].as_str().unwrap_or_default();
                (row["fills"].as_object().into_iter().flatten()).map(move |(product, filled)| {
                    let filled = words_of(filled);
                    let filled = if filled.is_empty() {
                        "none".to_string()
                    } else {
                        filled.join(", ")
                    };
                    format!("- {class} {product}: {filled}\n")
                })
            })
            .collect();
        if !fields.is_empty() {
            out.push_str(
                "\n## Fields\n\nThe optional columns of a product's rows it fills, where it has declared them; any other it leaves null. A product not listed has not been declared yet.\n\n",
            );
            out.push_str(&fields.concat());
        }
    }
    let economic = &node["economic"];
    if economic["provider"] == word {
        let (reads, offered) = (&economic["reads"], &economic["offered_data"]);
        let side = |side: &str| {
            cell(
                has(&reads[side], "economic"),
                has(&offered[side], "economic"),
            )
        };
        push_table(
            &mut out,
            "Class-less data",
            "Data",
            &["—"],
            &[(
                "economic".into(),
                vec![format!(
                    "{} / {} / {}",
                    side("history"),
                    side("live"),
                    side("realtime")
                )],
            )],
        );
        out.push_str(&format!(
            "\n- offered off `{}` as of {} · {} · releases {}\n",
            text(&economic["source"]).unwrap_or_default(),
            text(&economic["as_of"]).unwrap_or_default(),
            text(&offered["note"]).unwrap_or_default(),
            economic["releases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let unclassed: Vec<(String, Vec<String>)> = node["unclassed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["venue"] == word)
        .map(|row| {
            (
                text(&row["class"]).unwrap_or_default(),
                vec![
                    cell(false, row["offered"] == true).to_string(),
                    text(&row["note"]).unwrap_or_else(|| "—".to_string()),
                    text(&row["source"]).unwrap_or_default(),
                    text(&row["as_of"]).unwrap_or_default(),
                ],
            )
        })
        .collect();
    if !unclassed.is_empty() {
        push_table(
            &mut out,
            "Classes Taji has no word for",
            "Class",
            &["Offered", "Note", "Source", "As of"],
            &unclassed,
        );
    }
    out
}

/// Market-data columns of `docs/reference/coverage/data.md`; a futures-only source joins a class it serves.
#[cfg(test)]
const GRID_PROVIDERS: [&str; 9] = [
    "alpaca",
    "tradestation",
    "databento",
    "robinhood-agentic",
    "massive",
    "ibkr",
    "schwab",
    "yahoo",
    "tradovate",
];

/// `docs/reference/coverage/data.md`: per class, each data product against the
/// providers, the cells of [`data_lines`].
#[must_use]
#[cfg(test)]
pub fn render_data_grid(node: &Value) -> String {
    let mut out = format!(
        "# Data coverage\n\n{GENERATED}\n\n\
         A cell is `<history> / <live> / <realtime>`, each `sent` (Taji reads it), `offered` (the vendor offers it and Taji does not send or read it) or `—` (the vendor does not offer it); \
         `nm` alone is not measured. Only the providers with a column here are in the grid; `cboe-daily` and `fred` are in `docs/reference/coverage/<provider>.md`. \
         Forex is left out and the SEC rows are `docs/reference/coverage/edgar.md`. \
         Under each class, a `<class> <product> fields` grid marks each optional column of the product's rows a provider fills (`filled`) or leaves null (`—`), as its code declares and its tests hold; a provider absent from a grid has not declared its fields yet.\n"
    );
    let data = rows(node, "data");
    for class in InstrumentClass::ALL
        .into_iter()
        .filter(|c| *c != InstrumentClass::Forex)
    {
        let columns: Vec<&Value> = GRID_PROVIDERS
            .iter()
            .filter_map(|word| {
                data.iter()
                    .copied()
                    .find(|row| row["provider"] == *word && row["class"] == class.wire())
            })
            .filter(|row| row["provider"] != "tradovate" || row["serves"] == true)
            .collect();
        let heads: Vec<&str> = columns
            .iter()
            .map(|row| row["provider"].as_str().unwrap_or_default())
            .collect();
        let lines: Vec<(String, Vec<String>)> = data_lines(&columns, &[])
            .into_iter()
            .filter(|(_, cells)| cells.iter().any(|cell| cell != "— / — / —"))
            .map(|(label, cells)| {
                let cells = cells
                    .into_iter()
                    .map(|cell| {
                        if cell == NOT_MEASURED {
                            "nm".into()
                        } else {
                            cell
                        }
                    })
                    .collect();
                (label, cells)
            })
            .collect();
        push_table(&mut out, class.wire(), "Data", &heads, &lines);
        for product in DataProduct::ALL {
            let declared: Vec<&Value> = (columns.iter().copied())
                .filter(|row| row["fills"].get(product.wire()).is_some())
                .collect();
            let filled =
                |row: &Value, field: &str| words_of(&row["fills"][product.wire()]).contains(&field);
            let lines: Vec<(String, Vec<String>)> = taji_brokerage::read::fills_of(product)
                .iter()
                .filter(|field| declared.iter().any(|row| filled(row, field)))
                .map(|field| {
                    let cells = declared
                        .iter()
                        .map(|row| if filled(row, field) { "filled" } else { "—" }.into())
                        .collect();
                    ((*field).to_string(), cells)
                })
                .collect();
            if !lines.is_empty() {
                let title = format!("{} {} fields", class.wire(), product.wire());
                push_table(&mut out, &title, "Field", &named_by(&declared), &lines);
            }
        }
    }
    out
}

/// Each row's provider word.
#[cfg(test)]
fn named_by<'a>(rows: &[&'a Value]) -> Vec<&'a str> {
    (rows.iter())
        .map(|row| row["provider"].as_str().unwrap_or_default())
        .collect()
}

/// A list of words as `&str`s; none where `list` is no array.
#[cfg(test)]
fn words_of(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The class-less products `word` reads or offers when none of its data rows serves a class: FRED's `economic`. Empty otherwise.
#[cfg(test)]
fn classless<'a>(node: &'a Value, word: &str) -> Vec<&'a str> {
    let economic = &node["economic"];
    let serves_class = rows(node, "data").iter().any(|row| {
        row["provider"] == word
            && (!row["offered_data"].is_null()
                || ["history", "live", "realtime"].iter().any(|side| {
                    row["reads"][side]
                        .as_array()
                        .is_some_and(|list| !list.is_empty())
                }))
    });
    if serves_class || economic["provider"] != word {
        return Vec::new();
    }
    let mut products: Vec<&str> = Vec::new();
    for list in [&economic["reads"], &economic["offered_data"]] {
        for side in ["history", "live", "realtime"] {
            for product in list[side].as_array().into_iter().flatten() {
                if let Some(product) = product.as_str()
                    && !products.contains(&product)
                {
                    products.push(product);
                }
            }
        }
    }
    products
}

/// One of `own` per class in `heads`, in `heads` order.
#[cfg(test)]
fn columns<'a>(own: &[&'a Value], heads: &[&str]) -> Vec<&'a Value> {
    heads
        .iter()
        .filter_map(|class| own.iter().copied().find(|row| row["class"] == *class))
        .collect()
}

#[cfg(test)]
fn named<'a>(columns: &[&'a Value]) -> Vec<&'a str> {
    columns
        .iter()
        .map(|row| row["class"].as_str().unwrap_or_default())
        .collect()
}

/// Every row of `half`, the built ones then the no-adapter ones.
#[cfg(test)]
fn rows<'a>(node: &'a Value, half: &str) -> Vec<&'a Value> {
    [&node[half], &node["no_adapter"][half]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .collect()
}

/// Each `key` word across `rows`, first seen first.
#[cfg(test)]
fn distinct<'a>(rows: &[&'a Value], key: &str) -> Vec<&'a str> {
    let mut words: Vec<&str> = Vec::new();
    for word in rows.iter().filter_map(|row| row[key].as_str()) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// `built` when the word has an execution or data row of its own, else `none`.
#[cfg(test)]
fn adapter(node: &Value, word: &str) -> &'static str {
    let built = [("execution", "venue"), ("data", "provider")]
        .iter()
        .any(|(half, key)| {
            node[half]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row[key] == word))
        });
    if built { "built" } else { "none" }
}

/// The classes some execution row states orders for.
#[cfg(test)]
fn order_classes<'a>(node: &'a Value, execution: &[&Value]) -> Vec<&'a str> {
    node["classes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|class| {
            execution.iter().any(|row| {
                &row["class"] == *class
                    && (!row["offered_orders"].is_null() || !row["order_kinds"].is_null())
            })
        })
        .filter_map(Value::as_str)
        .collect()
}

/// The classes some data row reads or states an offer for.
#[cfg(test)]
fn data_classes<'a>(node: &'a Value, data: &[&Value]) -> Vec<&'a str> {
    node["classes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|class| {
            data.iter().any(|row| {
                &row["class"] == *class
                    && (!row["offered_data"].is_null()
                        || ["history", "live", "realtime"].iter().any(|side| {
                            row["reads"][side]
                                .as_array()
                                .is_some_and(|list| !list.is_empty())
                        }))
            })
        })
        .filter_map(Value::as_str)
        .collect()
}

/// The order table's rows, one cell per execution row in `columns`.
#[cfg(test)]
fn order_lines(columns: &[&Value]) -> Vec<(String, Vec<String>)> {
    let line = |label: &str, at: &dyn Fn(&Value, &Value) -> &'static str| {
        let cells = columns
            .iter()
            .map(|row| {
                let offered = &row["offered_orders"];
                if offered.is_null() {
                    NOT_MEASURED
                } else {
                    at(row, offered)
                }
                .to_string()
            })
            .collect();
        (label.to_string(), cells)
    };
    let mut table = Vec::new();
    for word in OrderWord::ALL.map(OrderWord::wire) {
        // A spread stop is Taji's, held on the net, never a venue's.
        if word == OrderWord::MultiLeg.wire() || word == OrderWord::SpreadStop.wire() {
            continue;
        }
        table.push(line(word, &|row, offered| {
            cell(has(&row["order_kinds"], word), has(&offered["kinds"], word))
        }));
    }
    for word in TifWord::ALL.map(TifWord::wire) {
        table.push(line(word, &|row, offered| {
            cell(has(&row["tif"], word), has(&offered["tifs"], word))
        }));
    }
    for word in ["regular", "extended", "24h", "pre", "post"] {
        table.push(line(word, &|row, offered| {
            cell(has(&row["sessions"], word), has(&offered["sessions"], word))
        }));
    }
    for word in ["notional", "fractional"] {
        table.push(line(word, &|row, offered| {
            cell(row[word] == true, offered[word] == true)
        }));
    }
    for word in ConstraintWord::ALL.map(ConstraintWord::wire) {
        table.push(line(word, &|row, offered| {
            cell(
                has(&row["constraints"], word),
                has(&offered["constraints"], word),
            )
        }));
    }
    table.push(line("short", &|row, offered| {
        if row["short"] == true {
            "sent"
        } else if offered["short"].is_null() {
            NOT_MEASURED
        } else {
            cell(false, offered["short"] == true)
        }
    }));
    table.push(line(OrderWord::MultiLeg.wire(), &|row, _| {
        cell(row["multi_leg"] == true, row["offered_multi_leg"] == true)
    }));
    table
}

/// The data table's rows, one cell per data row in `columns`: a product as
/// `<history> / <live> / <realtime>`, then each `more` history ask.
#[cfg(test)]
fn data_lines(columns: &[&Value], more: &[String]) -> Vec<(String, Vec<String>)> {
    let mut table: Vec<(String, Vec<String>)> = DataProduct::ALL
        .map(DataProduct::wire)
        .iter()
        .map(|word| {
            let cells = columns
                .iter()
                .map(|row| {
                    let offered = &row["offered_data"];
                    let side = |side: &str| {
                        span_cell(
                            has(&row["reads"][side], word),
                            (!offered.is_null()).then(|| has(&offered[side], word)),
                        )
                    };
                    let cells = [side("history"), side("live"), side("realtime")];
                    if cells.iter().all(|cell| *cell == NOT_MEASURED) {
                        return NOT_MEASURED.to_string();
                    }
                    cells.join(" / ")
                })
                .collect();
            ((*word).to_string(), cells)
        })
        .collect();
    for word in more {
        let cells = columns
            .iter()
            .map(|row| {
                let offered = &row["offered_data"];
                span_cell(
                    has(&row["reads"]["more"], word),
                    (!offered.is_null()).then(|| has(&offered["more"], word)),
                )
                .to_string()
            })
            .collect();
        table.push((word.clone(), cells));
    }
    table
}

/// One bullet for a column's class: where it was measured, then its facts,
/// each `None` skipped.
#[cfg(test)]
fn push_facts(out: &mut String, row: &Value, facts: &[Option<String>]) {
    let measured = match row["measured"].as_str() {
        Some(NOT_MEASURED) | None => NOT_MEASURED.to_string(),
        Some(doc) => format!("measured {doc}"),
    };
    let facts: Vec<&str> = std::iter::once(measured.as_str())
        .chain(facts.iter().flatten().map(String::as_str))
        .collect();
    out.push_str(&format!(
        "- {}: {}\n",
        row["class"].as_str().unwrap_or_default(),
        facts.join(" · ")
    ));
}

/// A scalar as the page prints it; `null` is `None`.
/// A row's `depth` as `depth 1m since 2016-01-04, D rolling 41 days`: none
/// where no interval's is measured, never a date off today.
#[cfg(test)]
fn depth_fact(depth: &Value) -> Option<String> {
    let words: Vec<String> = depth
        .as_object()?
        .iter()
        .map(|(interval, word)| {
            let said = match (word["since_utc"].as_i64(), word["rolling_days"].as_u64()) {
                (Some(first), _) => format!("since {}", date(first).unwrap_or_default()),
                (_, Some(days)) => format!("rolling {days} days"),
                _ => NOT_MEASURED.to_string(),
            };
            format!("{interval} {said}")
        })
        .collect();
    (!depth.as_object()?.values().all(Value::is_null))
        .then(|| format!("depth {}", words.join(", ")))
}

#[cfg(test)]
fn text(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
fn has(list: &Value, word: &str) -> bool {
    list.as_array()
        .is_some_and(|list| list.iter().any(|item| item == word))
}

/// One span of a data cell: what Taji reads wins, then what the offer declares;
/// `None` is no offer declared.
#[cfg(test)]
fn span_cell(sent: bool, offered: Option<bool>) -> &'static str {
    match offered {
        Some(offered) => cell(sent, offered),
        None if sent => "sent",
        None => NOT_MEASURED,
    }
}

#[cfg(test)]
fn cell(sent: bool, offered: bool) -> &'static str {
    if sent {
        "sent"
    } else if offered {
        "offered"
    } else {
        "—"
    }
}

/// Whether `provider` serves a `more` word off the hub's own rules:
/// `<product> session=<session>`, or a word it declares, `<product> <word>`
/// (history) or `<product> live <word>`, on a product it reads for `class`.
fn sends(provider: ProviderId, class: InstrumentClass, word: &str) -> bool {
    if let Some((product, session)) = word.split_once(" session=") {
        return match (
            DataProduct::of_wire(product),
            EquitySession::of_wire(session),
        ) {
            (Some(product), Some(session)) => {
                products::serves(provider, class, product, None, session)
            }
            _ => false,
        };
    }
    let (product, span, word) = match word.split(' ').collect::<Vec<_>>()[..] {
        [product, "live", word] => (product, Span::Live, word),
        // A kind read by symbology (`continuous:`, `parent:`) is the
        // provider's `symbology` word.
        [product, kind] if kind.ends_with(':') => (product, Span::History, "symbology"),
        [product, word] => (product, Span::History, word),
        _ => return false,
    };
    DataProduct::of_wire(product).is_some_and(|product| {
        products::words(provider).contains(&(product, span, word))
            && products::reads(provider).contains(&(class, product, span))
    })
}

/// Each `more` word across `offered`, first seen first.
#[cfg(test)]
fn more<'a>(offered: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in offered
        .filter_map(|offered| offered["more"].as_array())
        .flatten()
    {
        if let Some(word) = word.as_str()
            && !words.iter().any(|held| held == word)
        {
            words.push(word.to_string());
        }
    }
    words
}

#[cfg(test)]
fn push_table(
    out: &mut String,
    title: &str,
    first: &str,
    heads: &[&str],
    rows: &[(String, Vec<String>)],
) {
    out.push_str(&format!(
        "\n## {title}\n\n| {first} | {} |\n",
        heads.join(" | ")
    ));
    out.push_str(&format!("|---|{}\n", "---|".repeat(heads.len())));
    for (label, cells) in rows {
        out.push_str(&format!("| {label} | {} |\n", cells.join(" | ")));
    }
}

/// The venue's protection tier for the class, in the words a surface may say
/// (`TierRendering`): `unverified` is nobody asked, `supervised` is a measured
/// refusal, and the two never read alike.
fn protection(declared: &ProtectionMatrix, class: InstrumentClass) -> Option<Protection> {
    let cap = class.orderable().then(|| declared.get(class))?;
    Some(match tier(cap).rendering() {
        TierRendering::NativePair => Protection::NativePair,
        TierRendering::RestingOnly => Protection::RestingOnly,
        TierRendering::Supervised => Protection::Supervised,
        TierRendering::Unverified => Protection::Unverified,
    })
}

/// The execution row a ROUTE reads, in the router's own shape: the same cells
/// `execution_rows` renders, for one venue and one class — the sim's own
/// declaration for the sim row, `venue` `None`. `None` is a cell no
/// declaration answers, which passes the filter.
#[must_use]
pub fn capable(venue: Option<Venue>, class: InstrumentClass) -> Capable {
    let declared = venue.map_or_else(taji_trading::config::sim_declaration, venue_declaration);
    let cell = class.orderable().then(|| declared.capabilities.get(class));
    let orders = cell.map(|cell| Orders::of(&cell.orders));
    let words = |list: fn(&Orders) -> &Vec<&'static str>| {
        orders.as_ref().map(|orders| {
            list(orders)
                .iter()
                .map(|word| (*word).to_string())
                .collect()
        })
    };
    Capable {
        trade: cell.map(|cell| cell.trade),
        multi_leg: cell.map(|cell| cell.multi_leg),
        native_pair: protection(&declared.protection, class)
            .map(|tier| tier == Protection::NativePair),
        pair: class
            .orderable()
            .then(|| holds_a_pair(declared.protection.get(class).native_bracket)),
        short: orders.as_ref().and_then(|orders| orders.short),
        notional: orders.as_ref().map(|orders| orders.notional),
        fractional: orders.as_ref().map(|orders| orders.fractional),
        // A class Taji holds an activation on holds `activate` for the route;
        // the place answers a rule shape Taji does not hold.
        constraints: words(|orders| &orders.constraints).map(|mut held: Vec<String>| {
            if cell.and_then(AssetCapability::activation) == Some(Holder::Taji) {
                held.push(ConstraintWord::Activate.wire().to_string());
            }
            held
        }),
        order_kinds: words(|orders| &orders.kinds),
        tifs: words(|orders| &orders.tifs),
        sessions: words(|orders| &orders.sessions),
    }
}

/// A declaration's `OrderCoverage` in the words the row and the router share;
/// `short` `Unverified` is `None`.
struct Orders {
    kinds: Vec<&'static str>,
    tifs: Vec<&'static str>,
    sessions: Vec<&'static str>,
    notional: bool,
    fractional: bool,
    constraints: Vec<&'static str>,
    short: Option<bool>,
}

impl Orders {
    fn of(orders: &OrderCoverage) -> Self {
        let on = orders.sessions;
        Self {
            kinds: orders.kinds.iter().map(|word| word.wire()).collect(),
            tifs: orders.tifs.iter().map(|word| word.wire()).collect(),
            sessions: [
                (on.regular, "regular"),
                (on.extended, "extended"),
                (on.h24, "24h"),
                (on.pre, "pre"),
                (on.post, "post"),
            ]
            .into_iter()
            .filter_map(|(on, word)| on.then_some(word))
            .collect(),
            notional: orders.notional,
            fractional: orders.fractional,
            constraints: orders.constraints.iter().map(|word| word.wire()).collect(),
            short: match orders.short {
                Tri::Yes => Some(true),
                Tri::No => Some(false),
                Tri::Unverified => None,
            },
        }
    }
}

fn execution_measured(venue: Venue, class: InstrumentClass) -> Option<&'static str> {
    venue_offer(venue).and_then(|o| (o.measured)(class))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::wire::to_wire;

    /// `default_session` is the session an intraday chart of the class is born
    /// on: the class's own until a chart of it picks one, then that pick.
    #[test]
    fn a_class_default_session_is_its_own_until_a_chart_picks_one() {
        let state = tempfile::tempdir().unwrap();
        let settings = super::super::settings::Settings::load(state.path());
        let default_session = |class| {
            to_wire(class_coverage(
                class,
                &[],
                &Grants::default(),
                Some(&settings),
            ))["default_session"]
                .clone()
        };
        assert_eq!(default_session(InstrumentClass::Future), "extended");
        assert_eq!(default_session(InstrumentClass::Equity), "regular");
        settings.choose_session(
            InstrumentClass::Equity,
            EquitySession::H24,
            &crate::wire::ws::Stamper::booted(),
        );
        assert_eq!(default_session(InstrumentClass::Equity), "24h");
        assert_eq!(default_session(InstrumentClass::Future), "extended");
    }

    /// A product no provider holds a past of, a fund's holdings or a pair's
    /// quote, has a row still: who answers it as it stands.
    #[test]
    fn a_product_served_only_as_it_stands_names_its_providers() {
        let _vendors = crate::wire::fixture::composed();
        let extends = |class, product: &str| {
            let node = to_wire(class_coverage(class, &[], &Grants::default(), None));
            let row = (node["rows"].as_array().expect("rows").iter())
                .find(|row| row["product"] == product)
                .unwrap_or_else(|| panic!("no {product} row in {node}"))
                .clone();
            (row["extend"].as_array().expect("extend").iter())
                .map(|e| (e["link"].clone(), e["history"].clone()))
                .collect::<Vec<_>>()
        };
        let fmp = (json!("fmp"), json!("today"));
        assert!(extends(InstrumentClass::Equity, "constituents").contains(&fmp));
        assert!(extends(InstrumentClass::Forex, "quotes").contains(&fmp));
        // One with a past lists who holds it, not who only answers now.
        let quotes = extends(InstrumentClass::Equity, "quotes");
        assert!(
            quotes.iter().all(|(_, history)| history == "range"),
            "{quotes:?}"
        );
        assert!(!quotes.iter().any(|(link, _)| link == "fmp"), "{quotes:?}");
    }

    /// A future's intraday bars rows offer both its views off every linked
    /// source, its daily rows `regular` alone.
    #[test]
    fn a_futures_bars_rows_read_regular_and_extended() {
        let _vendors = crate::wire::fixture::composed();
        let linked: Vec<ProviderId> = capped().into_iter().map(|(p, _)| p).collect();
        let node = to_wire(class_coverage(
            InstrumentClass::Future,
            &linked,
            &Grants::default(),
            None,
        ));
        let mut seen = 0;
        for row in node["rows"].as_array().expect("rows") {
            let want = match (row["product"].as_str(), row["granularity"].as_str()) {
                (Some("bars"), Some("D")) => json!(["regular"]),
                (Some("bars"), Some(_)) => json!(["regular", "extended"]),
                _ => continue,
            };
            for source in row["sources"].as_array().expect("sources") {
                seen += 1;
                assert_eq!(source["sessions"], want, "{row}");
            }
        }
        assert!(seen > 0, "{node}");
    }

    /// A capped source's two years, as the hub writes them: coverage's equity row
    /// and routing read one depth, and a 2023 daily span skips it. Another
    /// linked source, whose plan Taji does not model, states no grant.
    #[test]
    fn a_basic_plan_narrows_coverage_and_routing_alike() {
        let _vendors = crate::wire::fixture::composed();
        use taji_brokerage::{Get, Policy, ReadError};
        use taji_trading::hub::source;
        const JUN_1_2023: i64 = 1_685_577_600;
        let dir = tempfile::tempdir().expect("a state dir");
        std::fs::create_dir_all(dir.path().join("sources")).expect("sources");
        std::fs::write(
            dir.path().join("sources").join("grants.json"),
            r#"{"massive":{"equity":{"access":"history","depth":{"rolling_days":730}}}}"#,
        )
        .expect("written");
        let grants = Grants::load(dir.path());
        let massive = [taji_massive::provider()];
        let rows: Vec<Value> = data_rows(
            &[taji_massive::provider(), taji_alpaca::provider()],
            &grants,
            &[],
        )
        .into_iter()
        .map(to_wire)
        .collect();
        let alpaca = rows
            .iter()
            .find(|row| row["provider"] == "alpaca" && row["class"] == "equity")
            .expect("an alpaca row");
        assert_eq!(alpaca["linked"], true, "{alpaca}");
        assert_eq!(alpaca["grant"]["access"], Value::Null, "unprobed: {alpaca}");
        let row = |class: InstrumentClass| {
            rows.iter()
                .find(|row| row["provider"] == "massive" && row["class"] == class.wire())
                .expect("a massive row")
        };
        let equity = row(InstrumentClass::Equity);
        assert_eq!(
            equity["depth"]["D"],
            json!({"rolling_days": 730}),
            "{equity}"
        );
        assert_eq!(
            equity["grant"],
            json!({
                "access": "history",
                "late_s": null,
                "depth": {"rolling_days": 730},
                "products": {},
            })
        );
        assert_eq!(row(InstrumentClass::Index)["grant"]["access"], Value::Null);
        assert_eq!(
            data_rows(&[], &grants, &[])
                .into_iter()
                .map(to_wire)
                .find(|row| row["provider"] == "massive")
                .map(|row| row["grant"].clone()),
            Some(Value::Null),
            "an unlinked provider states no grant"
        );
        let held = source::Held {
            grants,
            ..source::Held::linked(massive.to_vec())
        };
        let g = Get {
            timeframe: Some(taji_types::Timeframe::Daily),
            from: Some(JUN_1_2023),
            ..Get::new(
                DataProduct::Bars,
                vec!["equity:AAPL".parse().unwrap()],
                JUN_1_2023 + 86_400,
            )
        };
        let refused = source::order(
            &g,
            Span::History,
            InstrumentClass::Equity,
            &Policy::default(),
            &held,
        );
        assert!(
            matches!(&refused, Err(ReadError::NotServed { reason, .. })
                if reason == "massive: serves daily bars for the last 730 days on your plan"),
            "{refused:?}"
        );
    }

    /// An adapter's landing gives its vendor a `Venue` or `ProviderId` word,
    /// which must delete its no-adapter entry.
    #[test]
    fn no_adapter_words_have_no_adapter() {
        let _vendors = crate::wire::fixture::composed();
        let built: Vec<&str> = venues()
            .into_iter()
            .map(Venue::wire)
            .chain(capped().into_iter().map(|(p, _)| p.wire()))
            .collect();
        assert!(built.contains(&taji_alpaca::provider().wire()), "{built:?}");
        for word in no_adapter()
            .iter()
            .flat_map(|row| std::iter::once(row.word).chain(row.unclassed.iter().map(|u| u.1)))
        {
            assert!(!built.contains(&word), "{word} has an adapter");
        }
    }

    /// The fundamentals kinds each equity source serves, linked or not, match
    /// each source's declared kinds; a class that reads no fundamentals none.
    #[test]
    fn kinds_are_each_providers_whatever_is_linked() {
        let _vendors = crate::wire::fixture::composed();
        let kinds = |row: &Value| row["kinds"].clone();
        for linked in [
            &[][..],
            &[taji_massive::provider(), taji_schwab::provider()][..],
        ] {
            for row in data_rows(linked, &Grants::default(), &[])
                .into_iter()
                .map(to_wire)
            {
                let want = match (row["provider"].as_str(), row["class"].as_str()) {
                    (Some("robinhood-agentic"), Some("equity")) => {
                        json!(["analyst", "float", "income"])
                    }
                    (Some("edgar"), Some("equity")) => {
                        json!(["income", "balance", "cash_flow", "ratios"])
                    }
                    (Some("yahoo"), Some("equity")) => json!([
                        "income",
                        "balance",
                        "cash_flow",
                        "float",
                        "short_interest",
                        "analyst"
                    ]),
                    (Some("fmp"), Some("equity")) => {
                        json!(["income", "balance", "cash_flow", "float", "analyst"])
                    }
                    (Some("massive"), Some("equity")) => json!([
                        "income",
                        "balance",
                        "cash_flow",
                        "ratios",
                        "short_interest",
                        "short_volume",
                        "float"
                    ]),
                    _ => json!([]),
                };
                assert_eq!(kinds(&row), want, "{row}");
            }
        }
        let class = to_wire(class_coverage(
            InstrumentClass::Equity,
            &[taji_schwab::provider()],
            &Grants::default(),
            None,
        ));
        let row = class["rows"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["product"] == "fundamentals"))
            .expect("a fundamentals row");
        for entry in row["sources"].as_array().unwrap() {
            assert_eq!(entry["kinds"], json!([]), "{entry}");
        }
        let massive = row["extend"]
            .as_array()
            .and_then(|e| e.iter().find(|e| e["link"] == "massive"))
            .expect("massive extends");
        assert_eq!(massive["kinds"].as_array().map(Vec::len), Some(7));
    }

    /// An algo is one venue's word alone, on every class it trades but crypto,
    /// declared and offered: the guard and the router refuse it elsewhere.
    #[test]
    fn algo_is_ibkrs_word_alone() {
        let _vendors = crate::wire::fixture::composed();
        let has = |list: &Value| list.as_array().is_some_and(|w| w.contains(&json!("algo")));
        for row in execution_rows(&[], &[]).into_iter().map(to_wire) {
            let ibkr = row["venue"] == "ibkr"
                && ["equity", "option", "future", "future_option"]
                    .iter()
                    .any(|class| row["class"] == *class);
            assert_eq!(has(&row["constraints"]), ibkr, "{row}");
            assert_eq!(has(&row["offered_orders"]["constraints"]), ibkr, "{row}");
        }
    }

    /// A provider's `WORDS` holds only words its product takes: a word the
    /// product does not take is refused at the wire before any provider sees it.
    #[test]
    fn every_provider_word_is_one_its_product_takes() {
        let _vendors = crate::wire::fixture::composed();
        let takes: BTreeMap<String, Vec<String>> = (data_products().as_array().unwrap().iter())
            .map(|row| {
                let words = row["takes"].as_array().unwrap();
                let words = words.iter().map(|w| w.as_str().unwrap().to_string());
                (
                    row["product"].as_str().unwrap().to_string(),
                    words.collect(),
                )
            })
            .collect();
        let mut missed: BTreeSet<(String, String, String)> = BTreeSet::new();
        for (provider, _) in capped() {
            for (product, _, word) in products::words(provider) {
                if !products::KERNEL_WORDS.contains(word)
                    && !takes[product.wire()].iter().any(|taken| taken == word)
                {
                    missed.insert((
                        provider.wire().into(),
                        product.wire().into(),
                        word.to_string(),
                    ));
                }
            }
        }
        assert!(
            missed.is_empty(),
            "a WORDS entry its product's takes lacks: {missed:?}"
        );
    }

    /// A product only an option serves reads `with <label> on` in the row and on its provider's page.
    #[test]
    fn an_options_products_are_marked_with_its_label() {
        let _vendors = crate::wire::fixture::composed();
        let node = node();
        let (provider, option) = hub::declared_options()
            .into_iter()
            .find(|(_, option)| !option.products.is_empty())
            .expect("a source declares an option with products");
        let (class, product) = option.products[0];
        let mark = format!("with {} on", option.label);
        let row = rows(&node, "data")
            .into_iter()
            .find(|row| row["provider"] == provider.wire() && row["class"] == class.wire())
            .expect("the option's class row");
        assert_eq!(row["with_option"][product.wire()], mark.as_str(), "{row}");
        let other = rows(&node, "data")
            .into_iter()
            .find(|row| row["provider"] != provider.wire())
            .expect("another provider's row");
        assert!(
            other["with_option"]
                .as_object()
                .is_some_and(|m| m.is_empty())
        );
        let page = render_provider(&node, provider.wire());
        assert!(
            page.contains(&format!("{} {mark}", product.wire())),
            "{page}"
        );
    }

    fn node() -> Value {
        let reply = read(&[], &[], &[], &Grants::default(), &[]);
        serde_json::from_slice(&reply.body).expect("a reply body parses")
    }

    /// GitHub's sanitizer deletes `<placeholder>` text outside a code span, so a
    /// source's URL or path (`.../daily_prices/<SYM>_History.csv`) is one.
    #[test]
    fn a_source_with_a_placeholder_is_a_code_span() {
        let _vendors = crate::wire::fixture::composed();
        let node = node();
        let mut bare = Vec::new();
        for word in providers(&node) {
            for (n, line) in render_provider(&node, &word).lines().enumerate() {
                let outside = line.split('`').step_by(2).collect::<String>();
                if outside.contains('<') {
                    bare.push(format!("{word}:{}: {line}", n + 1));
                }
            }
        }
        assert!(bare.is_empty(), "{bare:#?}");
    }

    /// A provider's page prints what Taji reads off it: one line for a source
    /// that reads only class-less products, not a grid of `not measured` over
    /// every class; `depth by order` on the line of a class whose live `depth`
    /// comes so, not on another class's or provider's; and a product it sends
    /// even with no declared offer.
    #[test]
    fn a_providers_page_prints_what_it_reads_off_it() {
        let row = |class: &str| {
            serde_json::json!({
                "class": class, "provider": "src", "offered_data": null,
                "reads": {"history": [], "live": [], "realtime": []},
            })
        };
        let classless = serde_json::json!({
            "classes": ["equity", "index"],
            "data": [row("equity"), row("index")],
            "economic": {
                "provider": "src",
                "reads": {"history": ["economic"], "live": [], "realtime": []},
                "offered_data": {"history": ["economic"], "live": [], "realtime": []},
            },
        });
        let depth = |provider: &str, class: &str, by_order: bool| {
            serde_json::json!({
                "class": class, "provider": provider, "offered_data": null, "by_order": by_order,
                "reads": {"history": [], "live": ["depth"], "realtime": []},
            })
        };
        let by_order = serde_json::json!({
            "classes": ["equity", "future"],
            "data": [
                depth("book", "equity", false),
                depth("book", "future", true),
                depth("levels", "future", false),
            ],
        });
        let unoffered = serde_json::json!({
            "classes": ["equity"],
            "data": [{
                "class": "equity", "provider": "src", "offered_data": null,
                "reads": {"history": ["bars"], "live": ["bars"], "realtime": []},
            }],
        });
        for (case, node, provider, said, unsaid) in [
            (
                "no class served",
                &classless,
                "src",
                &["Serves no instrument class; it reads `economic`."][..],
                &["not measured", "| equity"][..],
            ),
            (
                "a class by order",
                &by_order,
                "book",
                &[
                    "- future: not measured · depth by order\n",
                    "- equity: not measured\n",
                ][..],
                &[][..],
            ),
            (
                "none by order",
                &by_order,
                "levels",
                &["- future: not measured\n"][..],
                &["by order"][..],
            ),
            (
                "no declared offer",
                &unoffered,
                "src",
                &["| bars | sent"][..],
                &["| bars | not measured"][..],
            ),
        ] {
            let page = render_provider(node, provider);
            for words in said {
                assert!(page.contains(words), "{case}: {words}: {page}");
            }
            for words in unsaid {
                assert!(!page.contains(words), "{case}: {words}: {page}");
            }
        }
        let readme = render(&classless);
        assert!(!readme.contains("| src | not measured"), "{readme}");
    }

    /// `get/quotes` takes `tape=1s`, answered off the store with nothing
    /// linked; another width is a 400 `bad_ask`.
    #[test]
    fn tape_word_reads_the_store_and_takes_1s_alone() {
        use hub::store::ProductKey;
        use taji_brokerage::{ProviderId, QuoteTick, Subject};
        const AT: i64 = 1_741_014_000;
        let (_tmp, store) = hub::fake::store();
        let spy: Subject = "equity:SPY".parse().unwrap();
        let alpaca: ProviderId = taji_alpaca::provider();
        let key = ProductKey::tape(alpaca, DataProduct::Quotes, &spy).expect("a class");
        let rows: Vec<(i64, String)> = (AT..AT + 5)
            .map(|s| {
                let tick = QuoteTick {
                    volume: None,
                    day: None,
                    symbol: "SPY".into(),
                    class: InstrumentClass::Equity,
                    provider: alpaca,
                    bid_price: Some(s.into()),
                    ask_price: Some((s + 1).into()),
                    bid_size: None,
                    ask_size: None,
                    ts_event: None,
                    ts_init: s * 1_000_000_000,
                    delayed: Some(false),
                    halted: None,
                    session: None,
                };
                (s, serde_json::to_string(&tick).expect("a tick"))
            })
            .collect();
        store.keep(&key, &rows, AT + 5).expect("kept");
        store.settled().expect("landed");
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let plane: std::sync::Arc<dyn hub::HistoryPlane> = hub::fake::stored_hub(&runtime, &store);
        let read = |tape: &str| {
            let request = super::super::Request {
                method: "GET".into(),
                path: format!(
                    "/get/quotes?symbols=equity:SPY&from={AT}&to={}&tape={tape}",
                    AT + 10
                ),
                body: Vec::new(),
                token: None,
                scope: taji_plugin::Scope::Local,
                hand: false,
                nonce: None,
                origin: None,
                upgrade: None,
                ws_key: None,
                accept_encoding: None,
                chat: None,
                client: None,
                by: None,
                asked: None,
                pane: None,
            };
            super::super::data::intercept(&request, &store, &plane, AT + 3_600, &|_| None)
                .expect("a data route")
        };
        let answered = read("1s");
        assert_eq!(
            answered.status,
            200,
            "{}",
            String::from_utf8_lossy(&answered.body)
        );
        let batch = taji_brokerage::read::decode_ipc(&answered.body).expect("Arrow");
        assert_eq!(batch.num_rows(), 5);
        let refused = read("5s");
        let said: Value = serde_json::from_slice(&refused.body).expect("JSON");
        assert_eq!(
            (refused.status, &said["error"], &said["reason"]),
            (
                400,
                &json!("bad_ask"),
                &json!("tape takes 1s alone: not 5s")
            )
        );
        let words = data_route_words("/get/quotes").expect("a data route");
        let tape = &words["properties"]["tape"];
        assert_eq!((&tape["type"], tape.get("enum")), (&json!("string"), None));
    }
}
