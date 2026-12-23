//! One data product for one instrument class, off one provider: the first of
//! [`Hub::source`]'s order that answers. What each
//! provider reads is its source file's `READS` (`sources/<provider>.rs`), which
//! `data/coverage` renders too, so a lane that teaches a provider a product
//! edits one file. `details` is composed off several ([`super::details`]), a
//! [`UNIONS`] product's rows unioned ([`super::join::union`]), and an unpinned
//! `trades`, `option_flow` or `quotes` span over several New York days stitched,
//! each day one provider's ([`stitch_ticks`]).
//!
//! Every ask is kept one of three ways ([`kept`]). THROUGH (`trades`,
//! `option_flow`, `quotes`, `depth`) is read off the vendor on each ask and never
//! stored ([`serve_ticks`] for ticks); identical asks at once share one call
//! ([`joined`]). A RANGE grows one series by its uncovered head or tail
//! ([`serve_range`]; bars by every gap against `held`, [`super::serve`]).
//! Every other ask is NOW: each answer appended to its ask's history, the
//! newest reused while [`reusable`] ([`serve_now`]). A metered provider buys
//! only through `fetch`.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::reference::FundamentalKind;
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Interval, Policy, ProviderId, ReadError,
    Source, Subject, Tried,
};
use taji_types::{Adjustment, Timeframe};
use tokio::sync::watch;

use super::plugin::{bars_cap, capped};
use super::store::{
    Available, Buyer, Paid, ProductKey, PullAsk, Reservation, Store, product_id, release_at,
};
use super::{HistoryAsk, Hub, grants, raw, sources};
use crate::error::TradingError;
pub use taji_plugin::vendor::Span;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use taji_plugin::vendor::chain::chain_body;
#[cfg(test)]
use taji_plugin::vendor::chain::listing_body;
pub use taji_plugin::vendor::chain::{stated, stated_row};
pub use taji_plugin::vendor::read::EVERY_US;
pub(crate) use taji_plugin::vendor::read::KIND_REFUSAL;
pub(crate) use taji_plugin::vendor::{Hotlist, Unit};
use taji_plugin::vendor::{Rows, VendorError};

#[derive(Debug)]
pub enum ProductRefusal {
    /// No linked provider serves the ask; `skipped` is every linked one
    /// passed over, with why, `continuous` those of them serving no continuous
    /// future.
    NotServed {
        product: DataProduct,
        class: Option<InstrumentClass>,
        skipped: Vec<(ProviderId, String)>,
        continuous: Vec<ProviderId>,
    },
    /// The named provider holds no credential here.
    NotLinked(ProviderId),
    /// A metered provider would have to buy `[from, to)`: `fetch` it.
    FetchFirst {
        provider: ProviderId,
        from: i64,
        to: i64,
    },
    Vendor(TradingError),
    /// No provider answered: `error` the first vendor failure or rate limit,
    /// else the first `NotListed`; `tried` every provider and why.
    Failed {
        error: TradingError,
        tried: Vec<Tried>,
    },
}

/// A walk's record of `provider` and why it did not answer.
fn tried(provider: ProviderId, why: impl Into<String>) -> Tried {
    Tried {
        provider,
        why: why.into(),
    }
}

/// What `provider` reads today, per class and span.
#[must_use]
pub fn reads(provider: ProviderId) -> &'static [(InstrumentClass, DataProduct, Span)] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.reads)
}

/// The optional columns `provider` fills, per class and product: its source
/// file's `FILLS`.
#[must_use]
pub fn fills(
    provider: ProviderId,
) -> &'static [(InstrumentClass, DataProduct, &'static [&'static str])] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.fills)
}

/// The classes whose live `depth` `provider` sends order by order: its
/// source's `Facts::by_order`.
#[must_use]
pub fn by_order(provider: ProviderId) -> &'static [InstrumentClass] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.by_order)
}

/// The words `provider` honours that not every provider does, per product and
/// span: its source file's `WORDS`.
#[must_use]
pub fn words(provider: ProviderId) -> &'static [(DataProduct, Span, &'static str)] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.words)
}

/// What `provider` reads with no class, per span: its source file's
/// `UNCLASSED`.
#[must_use]
pub fn unclassed(provider: ProviderId) -> &'static [(DataProduct, Span)] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.unclassed)
}

/// `g` as `economic`, off the linked providers whose [`unclassed`] holds it
/// ([`sources::economic::answer`]); with none linked, refused `not_linked`
/// naming the first not switched off, as a pin is. A pin (`g.provider`, else
/// `pin`) is that provider's part alone: `not_served` where it serves none,
/// `off` or `not_linked` where it is not read. `None` for any other
/// class-less product: the reference read routes it (`ipos`).
pub(crate) async fn unclassed_answer(
    hub: &Hub,
    g: &Get,
    pin: Option<ProviderId>,
    now: i64,
) -> Option<Result<taji_brokerage::Answer, ReadError>> {
    if g.product != DataProduct::Economic {
        return None;
    }
    let serving: Vec<ProviderId> = (capped().into_iter())
        .map(|(p, _)| p)
        .filter(|p| unclassed(*p).contains(&(g.product, Span::History)))
        .collect();
    let (linked, off) = (hub.linked(), hub.off());
    let unread = |p: ProviderId| match hub.unseated().into_iter().find(|(q, _)| *q == p) {
        Some((_, why)) => super::source::not_running(g.product, None, p, &why),
        None => super::source::not_linked(p, &hub.withheld()),
    };
    if let Some(pin) = g.provider.or(pin) {
        if !serving.contains(&pin) {
            return Some(Err(super::source::not_served(
                g.product,
                Some(InstrumentClass::Equity),
                vec![(pin, String::new())],
            )));
        }
        if off.contains(&pin) {
            return Some(Err(super::source::off(pin)));
        }
        if !linked.contains(&pin) {
            return Some(Err(unread(pin)));
        }
        let mut pinned = g.clone();
        pinned.provider = Some(pin);
        return Some(Box::pin(sources::economic::answer(hub, &pinned, now)).await);
    }
    if !serving.iter().any(|p| linked.contains(p)) {
        let withheld = hub.withheld();
        if let Some(&locked) = serving.iter().find(|p| withheld.contains(p)) {
            return Some(Err(super::source::not_linked(locked, &withheld)));
        }
        if let Some((p, why)) = (hub.unseated().into_iter()).find(|(p, _)| serving.contains(p)) {
            return Some(Err(super::source::not_running(g.product, None, p, &why)));
        }
        let named = serving
            .iter()
            .find(|p| !off.contains(p))
            .or(serving.first())?;
        return Some(Err(if off.contains(named) {
            super::source::off(*named)
        } else {
            unread(*named)
        }));
    }
    Some(Box::pin(sources::economic::answer(hub, g, now)).await)
}

/// The `fundamentals` kinds `provider` serves: its source file's `KINDS`.
#[must_use]
pub fn kinds(provider: ProviderId) -> &'static [FundamentalKind] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.kinds)
}

/// The products `provider` reads without `symbols`: its source file's
/// `MARKET_WIDE`.
#[must_use]
pub(crate) fn market_wide(provider: ProviderId) -> &'static [DataProduct] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.market_wide)
}

/// Whether some provider reads `product` without `symbols` ([`market_wide`]).
#[must_use]
pub fn any_market_wide(product: DataProduct) -> bool {
    (capped().into_iter()).any(|(p, _)| market_wide(p).contains(&product))
}

/// The nine standard hotlists by id, plus two rankings with no standard list,
/// each a provider's own ranked scan where one ranks it (`screener?list=`):
/// no provider ranks a market for Taji, and a near match (absolute range for
/// percent range) would be confidently wrong. The standard Most active ranks
/// dollar volume, which no provider ranks, so the two leader lists name share
/// volume and trade count, which keyed and OAuth sources rank.
pub const HOTLISTS: [&str; 11] = [
    "volume_gainers",
    "percent_change_gainers",
    "percent_change_losers",
    "percent_range_gainers",
    "percent_range_losers",
    "gap_gainers",
    "gap_losers",
    "percent_gap_gainers",
    "percent_gap_losers",
    "share_volume_leaders",
    "trade_count_leaders",
];

/// A provider-named list's provider and slug: `list=<provider>:<slug>`, a
/// list that provider alone names and serves; `None` for a standard hotlist.
#[must_use]
pub fn named_list(list: &str) -> Option<(&str, &str)> {
    list.split_once(':')
        .filter(|(provider, slug)| !provider.is_empty() && !slug.is_empty())
}

/// Why `provider`, declaring `slugs`, does not serve the named `list`
/// ([`named_list`]): another provider's, or a slug it does not declare.
fn named_why(provider: &str, slugs: &[&str], (named, slug): (&str, &str)) -> Option<String> {
    if named != provider {
        return Some(format!("the list is {named}'s"));
    }
    (!slugs.contains(&slug)).then(|| match slugs {
        [] => format!("names no lists; not {slug}"),
        _ => format!("names no list {slug}: one of {}", slugs.join(" ")),
    })
}

/// The hotlists `provider` ranks: its source file's `HOTLISTS`.
fn hotlists(provider: ProviderId) -> &'static [Hotlist] {
    super::plugin::facts(provider).map_or(&[], |facts| facts.hotlists)
}

/// `provider`'s scan for `list` on `market`; `None` where it ranks no such
/// list.
#[must_use]
pub(crate) fn hotlist(provider: ProviderId, list: &str, market: &str) -> Option<&'static Hotlist> {
    hotlists(provider)
        .iter()
        .find(|h| (h.list, h.market) == (list, market))
}

/// Whether `provider`'s live equity minutes run through the overnight session
/// (20:00–04:00 ET): a session source's poll asks for the overnight session
/// then, a keyed source holds its overnight socket beside the consolidated
/// one, a web source prints an extended-hours trade condition.
#[must_use]
pub fn overnight_live(provider: ProviderId) -> bool {
    super::plugin::facts(provider).is_some_and(|facts| facts.overnight_live)
}

/// Where `provider` is asked a `product` ask with `words`: a hotlist's
/// [`Hotlist::rank`]; every other ask, and a provider ranking none, alike.
#[must_use]
pub(crate) fn hotlist_rank(
    provider: ProviderId,
    product: DataProduct,
    words: &BTreeMap<String, String>,
) -> u8 {
    let Some(list) = words
        .get("list")
        .filter(|_| product == DataProduct::Screener)
    else {
        return u8::MAX;
    };
    let market = words.get("market").map_or(EVERY_US, String::as_str);
    hotlist(provider, list, market).map_or(u8::MAX, |h| h.rank)
}

/// `ask` as `provider` is asked it: a hotlist's `list` and `market` its own
/// scan words; any other ask, a provider-named list's among them, as it is.
fn scan_of(provider: ProviderId, ask: &Unit) -> Unit {
    let mut ask = ask.clone();
    if ask.product != DataProduct::Screener {
        return ask;
    }
    let Some(list) = ask.words.remove("list") else {
        return ask;
    };
    if named_list(&list).is_some() {
        ask.words.insert("list".to_string(), list);
        return ask;
    }
    let market = ask.words.remove("market");
    let words = hotlist(provider, &list, market.as_deref().unwrap_or(EVERY_US))
        .map_or(&[][..], |h| h.words);
    for (word, value) in words {
        ask.words.insert((*word).to_string(), (*value).to_string());
    }
    ask
}

/// Whether `provider` declares `word` on `product` at `span` in its `WORDS`.
#[must_use]
pub(crate) fn declares(provider: ProviderId, product: DataProduct, span: Span, word: &str) -> bool {
    words(provider).contains(&(product, span, word))
}

/// Whether `provider` takes `word` on `product` at `span`: every provider does
/// unless some provider declares it in its `WORDS`, and then only those.
#[must_use]
fn takes(provider: ProviderId, product: DataProduct, span: Span, word: &str) -> bool {
    declares(provider, product, span, word)
        || !(capped().into_iter()).any(|(p, _)| declares(p, product, span, word))
}

/// Why `provider` does not answer `product` for `class` at `span` with
/// `words` (name, value), or `None` where it does. A read takes a row at its
/// own `span` alone: a now read of `quotes` or `status` (no `from`) a `Now`
/// row, a ranged one a `History` row. Bars also at `interval`, where the ask
/// names one, off its bars row's intervals for the class, and at `session`: a future's intraday
/// bars at `extended` too; past the regular one, the sessions its facts
/// serve the class ([`super::plugin::Facts::sessions`]).
/// `instrument` gates on the `symbology` word (the item's
/// [`taji_plugin::vendor::read::symbology`]) by its facts'
/// [`super::plugin::Facts::symbology`]: `continuous` states the contract the
/// roll trades as, `parent` a point listing.
#[must_use]
pub(crate) fn why_not(
    provider: ProviderId,
    class: InstrumentClass,
    product: DataProduct,
    interval: Option<Interval>,
    session: EquitySession,
    span: Span,
    words: &[(&str, &str)],
) -> Option<String> {
    if !reads(provider).contains(&(class, product, span))
        && !unclassed(provider).contains(&(product, span))
    {
        return Some(format!("reads no {} {}", class.wire(), product.wire()));
    }
    let facts = super::plugin::facts(provider);
    let at_session = match session {
        EquitySession::Regular => true,
        // A future's whole Globex tape, which every provider of its bars serves.
        EquitySession::Extended
            if class == InstrumentClass::Future
                && product == DataProduct::Bars
                && interval.is_some_and(Interval::is_intraday) =>
        {
            true
        }
        _ => facts.is_some_and(|facts| {
            (facts.sessions.iter())
                .any(|(c, s, served)| (*c, *s) == (class, session) && served.contains(&product))
        }),
    };
    if !at_session {
        return Some(format!(
            "does not serve {} session {}",
            session.wire(),
            product.wire()
        ));
    }
    if product == DataProduct::Bars
        && let Some(interval) = interval
        && !bars_cap(provider).is_some_and(|cap| cap.intervals_of(class).contains(&interval))
    {
        return Some(format!("has no {} bars", interval.wire()));
    }
    let [_, _, symbology_word] = KERNEL_WORDS;
    let symbology = words
        .iter()
        .find(|(word, _)| *word == symbology_word)
        .map(|(_, value)| *value);
    if product == DataProduct::Instrument {
        let symbology = symbology.unwrap_or("raw_symbol");
        let futures = reads(provider)
            .iter()
            .any(|&(c, p, _)| (c, p) == (InstrumentClass::Future, DataProduct::Instrument));
        let takes = facts.map_or(super::plugin::Facts::NONE.symbology, |facts| {
            facts.symbology
        });
        if let Err(why) = takes(symbology, futures) {
            return Some(why);
        }
    }
    let word = |name: &str| words.iter().find(|(w, _)| *w == name).map(|(_, v)| *v);
    // A kind-less ask is `details`' own input; the client parse
    // ([`fundamental_kind`]) refuses an unknown or absent kind first.
    if product == DataProduct::Fundamentals
        && let Some(kind) = word("kind").and_then(FundamentalKind::of_word)
        && !kinds(provider).contains(&kind)
    {
        return Some(format!("serves no {} fundamentals", kind.word()));
    }
    if product == DataProduct::Screener
        && let Some(list) = word("list")
    {
        let why = match named_list(list) {
            Some(named) => {
                let slugs = facts.map_or(&[][..], |facts| facts.named_lists);
                named_why(provider.wire(), slugs, named)
            }
            None => {
                let market = word("market").unwrap_or(EVERY_US);
                (hotlist(provider, list, market).is_none())
                    .then(|| format!("ranks no {list} on {market}"))
            }
        };
        if why.is_some() {
            return why;
        }
    }
    if product == DataProduct::Search
        && let Some(why) = search_why_not(
            provider,
            class,
            word("search").is_none(),
            word("members").is_some() || word("lists").is_some(),
        )
    {
        return Some(why);
    }
    words
        .iter()
        .find(|(word, _)| !takes(provider, product, span, word))
        .map(|(word, _)| format!("does not take {word}"))
}

pub use taji_plugin::vendor::read::NOW_SLACK;

/// The past instant `g` reads at: its span's end, else its `to` word, more
/// than [`NOW_SLACK`] before `now`; `None` is a read at now.
#[must_use]
pub fn past_at(g: &Get, now: i64) -> Option<i64> {
    let at = match g.from {
        Some(_) => Some(g.to),
        None => g.words.get("to").and_then(|to| to.parse().ok()),
    };
    at.filter(|at| *at < now - NOW_SLACK)
}

/// Whether `provider` answers `product` of `class` only as it stands now, holding no
/// instant before it; a read of no class (`None`) is now-only where any class of it is. A free source's
/// statistics are; a gateway's and a keyed source's are not: a now figure's `ts_init` is
/// its fetch, which a past `at` cuts, and their series are history.
#[must_use]
pub fn now_only(
    provider: ProviderId,
    class: Option<InstrumentClass>,
    product: DataProduct,
) -> bool {
    if let Some(facts) = super::plugin::facts(provider) {
        return (facts.now_only.iter())
            .any(|&(c, p)| p == product && class.is_none_or(|class| class == c));
    }
    matches!(
        product,
        DataProduct::Search
            | DataProduct::Details
            | DataProduct::Instrument
            | DataProduct::Fundamentals
            // An offering is known when first fetched, so a past one is none.
            | DataProduct::Screener
            | DataProduct::Ipos
    )
}

/// Whether `ask` lists rather than finds: a `search` naming no text.
#[must_use]
pub(crate) fn lists(ask: &Unit) -> bool {
    ask.product == DataProduct::Search && !ask.words.contains_key("search")
}

/// [`now_only`] for `ask`: a listing asks the vendor's roster as it stands, so
/// a past instant is the vendor's answer, never the store's.
fn now_only_ask(ask: &Unit, provider: ProviderId) -> bool {
    now_only(provider, Some(ask.class), ask.product) && !lists(ask)
}

/// Why `provider` does not take a `search` for `class` that `listing` says
/// (names no text) or finds (names text), `None` where it does: it lists the
/// classes its facts list ([`super::plugin::Facts::lists`]), those it lists
/// off a symbol list only where `symbol_lists` (a `members` or `lists`
/// word), and finds every class but those it finds none of by text.
fn search_why_not(
    provider: ProviderId,
    class: InstrumentClass,
    listing: bool,
    symbol_lists: bool,
) -> Option<String> {
    let facts = super::plugin::facts(provider);
    let holds = |classes: fn(&super::plugin::Facts) -> &'static [InstrumentClass]| {
        facts.is_some_and(|facts| classes(facts).contains(&class))
    };
    let lists = holds(|facts| facts.lists) || (symbol_lists && holds(|facts| facts.lists_members));
    let finds = !holds(|facts| facts.finds_none);
    match (listing, lists, finds) {
        (true, false, _) => Some(format!("lists no {}", class.wire())),
        (false, _, false) => Some(format!("finds no {} by text", class.wire())),
        _ => None,
    }
}

/// The products whose unpinned read unions the rows of every provider in its
/// walk ([`super::join::union`]).
pub const UNIONS: &[DataProduct] = &[
    DataProduct::CorporateActions,
    DataProduct::Earnings,
    DataProduct::Ipos,
    DataProduct::News,
    DataProduct::Search,
    DataProduct::Statistics,
];

/// The products whose rows `listings` names at now ([`super::listings::name`]).
pub const NAMED: &[DataProduct] = &[DataProduct::CorporateActions, DataProduct::Earnings];

/// The order `product`'s field `group` fills from, read by [`super::join`]:
/// each of `listed`, the user's order, that the group names or that reads
/// `product`, then the build's
/// ([`Ties::groups`](taji_brokerage::data_request::Ties::groups)); empty where
/// it joins none.
#[must_use]
pub fn group_rank(product: DataProduct, group: &str, listed: &[ProviderId]) -> Vec<ProviderId> {
    let Some((.., named)) =
        (super::ties::build().groups.iter()).find(|(p, g, _)| (*p, *g) == (product, group))
    else {
        return Vec::new();
    };
    let named: Vec<ProviderId> = (named.iter())
        .filter_map(|id| ProviderId::from_wire(id))
        .collect();
    let states =
        |p: &ProviderId| named.contains(p) || reads(*p).iter().any(|(_, of, _)| *of == product);
    let mut order: Vec<ProviderId> = listed.iter().copied().filter(states).collect();
    order.extend(named.iter().filter(|p| !listed.contains(p)));
    order
}

/// Why a now-only `provider` refuses `product` at `at`.
#[must_use]
pub fn now_only_why(product: DataProduct, provider: ProviderId, at: i64) -> String {
    format!(
        "{} is now-only on {}; nothing stored at {at}",
        product.wire(),
        provider.wire()
    )
}

/// Whether `provider` answers `product` for `class` when asked: [`why_not`]
/// with no word.
#[must_use]
pub fn serves(
    provider: ProviderId,
    class: InstrumentClass,
    product: DataProduct,
    interval: Option<Interval>,
    session: EquitySession,
) -> bool {
    why_not(
        provider,
        class,
        product,
        interval,
        session,
        Span::History,
        &[],
    )
    .is_none()
}

pub(super) use taji_plugin::vendor::read::unit_at;
pub(crate) use taji_plugin::vendor::read::{default_session, session};

/// Whether `ask` is `trades`, `option_flow` or `quotes` with a `from`: ticks,
/// read through and never stored by a read; the recorder's tape is their one
/// writer ([`super::tape`]).
pub(crate) fn tick_span(ask: &Unit) -> bool {
    matches!(ask.product, DataProduct::Trades | DataProduct::OptionFlow)
        || (ask.product == DataProduct::Quotes && ask.from.is_some())
}

/// Whether `g` is a quote tail: `quotes` with a `limit` and no `from`, the
/// newest `limit` quotes at or before its `to` ([`serve_tail`]).
pub fn quote_tail(g: &Get) -> bool {
    g.product == DataProduct::Quotes && g.from.is_none() && g.limit.is_some()
}

/// [`quote_tail`] of the get `ask` is a unit of.
pub(crate) fn unit_tail(ask: &Unit) -> bool {
    quote_tail(&Get {
        from: ask.from,
        limit: ask.limit,
        ..Get::new(ask.product, Vec::new(), 0)
    })
}

/// How an ask off a provider is kept: grown as a stored span, appended to its
/// ask's history, or read through and never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kept {
    Range,
    Now,
    Through,
}

/// Whether `product` is read off the vendor on each ask, never stored by a
/// read (the recorder's tape is the one writer of ticks and a book): ticks,
/// a book, `economic` (its source's terms bar storing or
/// caching its content), `filing_sections`
/// (a filing's text, which the filings library's disk cache already holds), and a
/// plugin's own product (its plugin keeps its history).
#[must_use]
pub fn through(product: DataProduct) -> bool {
    matches!(
        product,
        DataProduct::Trades
            | DataProduct::OptionFlow
            | DataProduct::Quotes
            | DataProduct::Depth
            | DataProduct::Economic
            | DataProduct::FilingSections
            | DataProduct::Registered(_)
    )
}

/// Whether `ask` is a `filings` full-text search: its hits are not stored.
fn searches_filings(ask: &Unit) -> bool {
    ask.product == DataProduct::Filings && ask.words.contains_key("text")
}

/// Whether `ask` is `holdings` by symbol or the directory: read off the 13F
/// sets the store holds, which a stored answer would hide once another lands.
fn reads_13f_sets(ask: &Unit) -> bool {
    ask.product == DataProduct::Holdings && !ask.words.contains_key("filer")
}

/// How `provider`'s answer to `ask` is kept: bars, and a range product
/// (`earnings` among them) asked over a span, a stored range, but on a
/// now-only provider or one whose facts hold the product unranged
/// ([`super::plugin::Facts::unranged`]); [`through`] products, a
/// [`searches_filings`] ask and a [`reads_13f_sets`] ask through; every other
/// ask now.
pub(crate) fn kept(ask: &Unit, provider: ProviderId) -> Kept {
    if through(ask.product) || searches_filings(ask) || reads_13f_sets(ask) {
        return Kept::Through;
    }
    let ranged = match ask.product {
        DataProduct::Bars => return Kept::Range,
        DataProduct::News
        | DataProduct::Earnings
        | DataProduct::CorporateActions
        | DataProduct::Search
        | DataProduct::Statistics
        | DataProduct::Imbalance
        | DataProduct::Status
        | DataProduct::Series
        | DataProduct::IndexDaily => ask.from.is_some() && ask.to.is_some(),
        _ => false,
    };
    let unranged =
        super::plugin::facts(provider).is_some_and(|facts| facts.unranged.contains(&ask.product));
    if ranged && !now_only_ask(ask, provider) && !unranged {
        Kept::Range
    } else {
        Kept::Now
    }
}

/// How long a now answer off `provider` is reused, `None` until the next
/// session opens: the product's rate of change capped by the vendor's billing,
/// which no stored row states. A metered provider's is bought once a session.
fn reuse_secs(provider: ProviderId, product: DataProduct) -> Option<i64> {
    if metered(provider) {
        return None;
    }
    match product {
        DataProduct::Chains | DataProduct::Status | DataProduct::Imbalance => Some(5),
        DataProduct::Screener => Some(60),
        // Halts move intraday, a listing can appear any minute; `refresh=1` re-asks.
        DataProduct::Instrument
        | DataProduct::Search
        | DataProduct::Statistics
        | DataProduct::News
        | DataProduct::Filings
        | DataProduct::OwnershipStakes
        | DataProduct::InsiderTrades
        | DataProduct::PoliticalTrades
        | DataProduct::Ratings
        | DataProduct::Transcripts
        | DataProduct::CorporateActions => Some(300),
        _ => None,
    }
}

/// Whether a now answer fetched at `fetched` still answers at `now`.
pub(crate) fn reusable(provider: ProviderId, product: DataProduct, fetched: i64, now: i64) -> bool {
    !opened_between(fetched, now) && reuse_secs(provider, product).is_none_or(|s| now - fetched < s)
}

/// The newest stored answer to `ask` off `provider` while it is
/// [`reusable`], never under `refresh`, nor for a news ask's past `to`, which
/// its key ([`asked`]) does not hold.
fn reused(ask: &Unit, provider: ProviderId, store: &Store, now: i64) -> Option<(i64, Value)> {
    if ask.refresh || (ask.product == DataProduct::News && unit_at(ask, now).is_some()) {
        return None;
    }
    store
        .newest(&key(ask, provider), i64::MAX)
        .filter(|(at, _)| match ask.asked {
            // A vendor restates a roll's contract only between sessions: one
            // read a session, on the future's own calendar, whoever states it.
            Some(Subject::Continuous { .. }) if ask.product == DataProduct::Instrument => {
                now < next_open(ask.class, *at)
            }
            _ => reusable(provider, ask.product, *at, now),
        })
}

/// [`super::source::order`] for `ask` over what `held` says, in a product's
/// words: a test's.
#[cfg(test)]
pub(crate) fn order(
    ask: &Unit,
    named: Option<ProviderId>,
    preferred: Option<ProviderId>,
    held: &super::source::Held,
) -> Result<Vec<ProviderId>, ProductRefusal> {
    let policy = Policy {
        provider: named,
        prefer: preferred,
        ..Policy::default()
    };
    let g = super::tests::as_get(ask);
    super::source::order(&g, super::source::span(&g), ask.class, &policy, held)
        .map_err(|e| refused(ask.product, e))
}

/// [`order`] over `linked` alone, on [`grants::entitled`].
#[cfg(test)]
pub(crate) fn ordered(
    ask: &Unit,
    named: Option<ProviderId>,
    preferred: Option<ProviderId>,
    linked: &[ProviderId],
) -> Result<Vec<ProviderId>, ProductRefusal> {
    order(
        ask,
        named,
        preferred,
        &super::source::Held {
            grants: grants::entitled(),
            ties: super::ties::build(),
            ..super::source::Held::linked(linked.to_vec())
        },
    )
}

/// A now-ask of `product` for `class`, `symbol` none: a test's.
#[cfg(test)]
pub(crate) fn now_ask(product: DataProduct, class: InstrumentClass) -> Unit {
    Unit {
        product,
        class,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    }
}

/// [`Hub::source`]'s refusal in a product's words.
fn refused(product: DataProduct, e: ReadError) -> ProductRefusal {
    match e {
        ReadError::NotLinked { provider, .. } | ReadError::VaultLocked { provider, .. } => {
            ProductRefusal::NotLinked(provider)
        }
        ReadError::NotServed { class, skipped, .. } => ProductRefusal::NotServed {
            product,
            class,
            continuous: (skipped.iter())
                .filter(|s| s.continuous)
                .map(|s| s.provider)
                .collect(),
            skipped: skipped
                .into_iter()
                .map(|s| (s.provider, s.reason))
                .collect(),
        },
        e => ProductRefusal::Vendor(TradingError::Config(format!("{e:?}"))),
    }
}

/// Whether `provider` bills per ask, so only `fetch` may buy off it.
#[must_use]
pub fn metered(provider: ProviderId) -> bool {
    super::plugin::facts(provider).is_some_and(|facts| facts.metered)
}

/// Whether a key's plan decides what `provider` serves of `class`, so it
/// serves nothing known until a probe says (`hub::grants`). A keyed seat takes
/// the marker's tier for the classes it grants; an OAuth source's quotes carry
/// each entry's own real-time flag; a gateway probe reads each class.
pub(crate) fn gated(provider: ProviderId, class: InstrumentClass) -> bool {
    super::plugin::facts(provider).is_some_and(|facts| facts.gated.contains(&class))
}

/// Whether `provider` streams `product` on a plan no probe has learned, its
/// ticks labelled real-time or delayed as they arrive. An OAuth source's ticks, not its
/// bars: each row carries its own `delayed`.
/// A keyed source's are labelled from the grant.
pub(crate) fn unknown_streams(provider: ProviderId, product: DataProduct) -> bool {
    super::plugin::facts(provider).is_some_and(|facts| facts.unknown_streams.contains(&product))
}

/// Words that page an answer rather than name what it answers.
const PAGING: [&str; 2] = ["limit", "cursor"];

/// A listing's words but [`PAGING`]'s, by name: `exchanges=CBOE&underlying=SPX`.
fn listing_words(ask: &Unit) -> String {
    ask.words
        .iter()
        .filter(|(word, _)| !PAGING.contains(&word.as_str()))
        .map(|(word, value)| format!("{word}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// A listing's symbol is its words ([`listing_words`]), so two listings
/// never share a series; a now ask's history is keyed by its [`asked`].
pub(crate) fn key(ask: &Unit, provider: ProviderId) -> ProductKey {
    let symbol = match ask.product {
        DataProduct::Search if lists(ask) => Some(listing_words(ask)),
        _ => ask.symbol(),
    };
    ProductKey {
        provider,
        product: ask.product,
        class: ask.class,
        symbol,
        session: session(ask),
        asked: (kept(ask, provider) == Kept::Now).then(|| asked(ask)),
    }
}

/// What [`timeframe`] reads, for a refusal to name.
pub const TIMEFRAME_WORDS: &str = "1s 1m 5m 15m 30m 1h 4h D W M Y, or a multiple as 5s, 7m, 2h, 3D";

/// Every word [`EquitySession::of_wire`] takes, as a refusal names them.
pub const SESSION_WORDS: [&str; 5] = ["regular", "extended", "24h", "pre", "post"];

/// Why a future's intraday bars refuse a session past these two.
pub const FUTURE_SESSIONS: &str =
    "a future's bars take regular (RTH) or extended (its Globex session)";

/// Why `class`'s bars at `timeframe` refuse `session`, where its view
/// ([`EquitySession::for_bars`]) is another: a daily or coarser bar spans every
/// session, and a future's intraday bars take [`FUTURE_SESSIONS`]. Any other
/// class's intraday session is its providers' to refuse ([`why_not`]).
#[must_use]
pub fn bars_session_refusal(
    session: EquitySession,
    class: InstrumentClass,
    timeframe: Timeframe,
) -> Option<&'static str> {
    if session.for_bars(class, timeframe) == session {
        None
    } else if !timeframe.is_intraday() {
        Some("session applies to intraday bars")
    } else {
        (class == InstrumentClass::Future).then_some(FUTURE_SESSIONS)
    }
}

/// [`bars_session_refusal`] for `item`, naming it where intraday: a read,
/// a stream and a socket's bars refuse in these words.
#[must_use]
pub fn item_session_refusal(
    session: EquitySession,
    item: &Subject,
    class: InstrumentClass,
    timeframe: Timeframe,
) -> Option<String> {
    let reason = bars_session_refusal(session, class, timeframe)?;
    Some(if timeframe.is_intraday() {
        format!("{item}: {reason}")
    } else {
        reason.into()
    })
}

/// A `timeframe` word as its timeframe.
///
/// # Errors
/// The refusal's reason, naming [`TIMEFRAME_WORDS`].
pub fn timeframe_word(word: &str) -> Result<Timeframe, String> {
    Timeframe::from_word(word).ok_or_else(|| format!("timeframe {word}: {TIMEFRAME_WORDS}"))
}

/// A `session` word, `None` when absent (each item's
/// [`EquitySession::default_for`]). A word past the regular session on a daily
/// or coarser timeframe is refused: its bar spans every session, on every class.
///
/// # Errors
/// The refusal's reason.
pub fn session_word(
    word: Option<&str>,
    timeframe: Option<Timeframe>,
) -> Result<Option<EquitySession>, String> {
    let Some(word) = word else {
        return Ok(None);
    };
    let session = EquitySession::of_wire(word)
        .ok_or_else(|| format!("session: one of {}", SESSION_WORDS.join(" ")))?;
    if session != EquitySession::Regular && timeframe.is_some_and(|tf| !tf.is_intraday()) {
        return Err("session applies to intraday bars".into());
    }
    Ok(Some(session))
}

/// An `adjustment` word as its basis.
///
/// # Errors
/// The refusal's reason.
pub fn basis_word(word: &str) -> Result<Adjustment, String> {
    taji_brokerage::adjustment_of_word(word)
        .ok_or_else(|| format!("adjustment {word}: not a basis"))
}

/// Whether `get/<product>` takes query word `key`: `class`, `provider`,
/// `refresh`, `wait`, or one of the product's [`DataProduct::takes`].
///
/// # Errors
/// The refusal's reason, naming every word it takes.
pub fn query_word(product: DataProduct, key: &str) -> Result<(), String> {
    let takes = product.takes();
    if matches!(key, "class" | "provider" | "refresh" | "wait") || takes.contains(&key) {
        return Ok(());
    }
    Err(format!(
        "get/{} takes class, provider, refresh, wait, {}{}; not {key}",
        product.wire(),
        if super::streamed(product) {
            "hold (with session on quotes and trades), "
        } else {
            ""
        },
        takes.join(", ")
    ))
}

/// Whether a `fundamentals` get names a [`FundamentalKind`] word, the one
/// vocabulary of every provider and client; any other product passes.
///
/// # Errors
/// `BadAsk` listing the words.
pub fn fundamental_kind(g: &Get) -> Result<(), ReadError> {
    if g.product != DataProduct::Fundamentals
        || g.words
            .get("kind")
            .is_some_and(|kind| FundamentalKind::of_word(kind).is_some())
    {
        return Ok(());
    }
    Err(ReadError::BadAsk {
        reason: KIND_REFUSAL.into(),
    })
}

/// Whether an `estimates` get's `period` and a `transcripts` get's `call` are
/// words those take, and a `transcripts` get names one symbol; any other
/// product passes.
///
/// # Errors
/// `BadAsk` naming what is taken.
pub fn period_and_call(g: &Get) -> Result<(), ReadError> {
    let bad = |reason: String| Err(ReadError::BadAsk { reason });
    let quarter = |(year, quarter): (&str, &str)| {
        year.len() == 4
            && year.bytes().all(|b| b.is_ascii_digit())
            && matches!(quarter, "1" | "2" | "3" | "4")
    };
    match g.product {
        DataProduct::Estimates => match g.words.get("period").map(String::as_str) {
            None | Some("annual" | "quarterly") => Ok(()),
            Some(raw) => bad(format!("period {raw}: annual or quarterly")),
        },
        DataProduct::Transcripts if g.symbols.len() > 1 => {
            bad("get/transcripts reads one symbol".into())
        }
        DataProduct::Transcripts => match g.words.get("call") {
            Some(raw) if !raw.split_once('Q').is_some_and(quarter) => bad(format!(
                "call {raw}: a fiscal year, Q and its quarter 1 to 4, as 2025Q3"
            )),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

/// The words the kernel adds to a provider's ask itself, `[from, to, symbology]`:
/// a client never sends them, and a provider declares one to say it serves it.
pub const KERNEL_WORDS: [&str; 3] = ["from", "to", "symbology"];

/// `g` with its `timeframe`, `session` and `adjustment` words lifted to its
/// fields as `get/<product>` parses them: a seat's read names them as
/// words. On `bars`, `quotes` and `trades` (the wire's `parse_list`) the
/// timeframe bounds `session`. A word the product does not take is refused
/// as the wire refuses it ([`query_word`]), and an item it does not take
/// ([`taji_brokerage::read::takes`]); the window's and the step's
/// (`symbols`, `from`, `to`, `limit`, `at`, `store_only`) are the read's
/// own, never words.
///
/// # Errors
/// `BadAsk` naming the word.
pub fn lift(g: &mut Get) -> Result<(), ReadError> {
    let bad = |reason| ReadError::BadAsk { reason };
    for key in g.words.keys() {
        if matches!(
            key.as_str(),
            "symbols" | "from" | "to" | "limit" | "at" | "store_only"
        ) {
            return Err(bad(format!("{key} is the read's own, not a word")));
        }
        query_word(g.product, key).map_err(bad)?;
    }
    for item in &g.symbols {
        taji_brokerage::read::takes(g.product, item).map_err(bad)?;
        if g.product == DataProduct::Instrument {
            super::front_only(item).map_err(bad)?;
        }
    }
    fundamental_kind(g)?;
    period_and_call(g)?;
    let listed = matches!(
        g.product,
        DataProduct::Bars | DataProduct::Quotes | DataProduct::Trades
    );
    if let Some(word) = g.words.remove("timeframe") {
        g.timeframe = Some(timeframe_word(&word).map_err(bad)?);
    }
    if let Some(word) = g.words.remove("session") {
        let bounds = if listed { g.timeframe } else { None };
        g.session = session_word(Some(&word), bounds).map_err(bad)?;
    }
    if let Some(word) = g.words.remove("adjustment") {
        g.adjustment = Some(basis_word(&word).map_err(bad)?);
    }
    Ok(())
}

/// The basis a bars read takes off `provider`: split-spinoff where it states
/// it, else split where it states that (a keyed source), else its own (a plan-gated source is
/// raw).
#[must_use]
pub fn basis(provider: Option<ProviderId>) -> Adjustment {
    provider
        .and_then(bars_cap)
        .and_then(|cap| {
            [Adjustment::SplitSpinoff, Adjustment::Split]
                .into_iter()
                .find(|a| cap.adjustments.contains(a))
                .or_else(|| cap.adjustments.first().copied())
        })
        .unwrap_or(Adjustment::SplitSpinoff)
}

fn history_ask(ask: &Unit, provider: Option<ProviderId>) -> Result<HistoryAsk, TradingError> {
    let word = ask.words.get("timeframe").map_or("", String::as_str);
    // A tail's window is its rows', known once read: `from` stands at `to`.
    let (Some(item), Some(timeframe), Some(from), Some(to)) = (
        ask.asked.clone(),
        Timeframe::from_word(word),
        ask.from.or(ask.limit.and(ask.to)),
        ask.to,
    ) else {
        return Err(TradingError::Ask(
            "bars take a symbol, a timeframe, from and to".into(),
        ));
    };
    let session = session(ask);
    if let Some(reason) = bars_session_refusal(session, ask.class, timeframe) {
        return Err(TradingError::Ask(reason.into()));
    }
    Ok(HistoryAsk {
        item,
        timeframe,
        from,
        to,
        adjustment: basis(provider),
        session,
        limit: None,
    })
}

/// The part of `ask` the store does not hold off `provider`, or `None` where
/// the span is covered or the product is a point ([`unpaid`] answers those).
#[must_use]
pub(crate) fn uncovered(
    ask: &Unit,
    provider: ProviderId,
    grants: &grants::Grants,
    store: &Store,
    now: i64,
) -> Option<(i64, i64)> {
    let ask = &released_ask(ask, provider, now);
    let (from, to) = (ask.from?, ask.to?);
    let held = if ask.product == DataProduct::Bars {
        // The gaps `serve` fetches, a hole inside `held` among them.
        let history = history_ask(ask, Some(provider)).ok()?;
        let interval = Interval::of_item(history.timeframe, &history.item);
        // A refresh asks the whole window, so it is all bought.
        let held = store
            .find(
                &history.item.key(),
                interval,
                history.adjustment,
                Some(provider),
                history.session,
            )
            .filter(|_| !ask.refresh);
        let symbol = history.item.key().to_uppercase();
        return super::uncovered_span(
            held.as_ref(),
            interval,
            provider,
            grants,
            (&symbol, history.class().ok()?, history.session),
            (history.from, history.to),
            now,
        );
    } else if through(ask.product) {
        None
    } else if kept(ask, provider) == Kept::Range {
        store
            .range(&key(ask, provider))
            .map(|held| (held.from_utc, held.to_utc))
    } else {
        return None;
    };
    gap(held, from, to)
}

/// The part of `[from, to)` a held span does not cover, `None` where it covers
/// it all; a span missing both ends is asked whole.
#[must_use]
pub(crate) fn gap(held: Option<(i64, i64)>, from: i64, to: i64) -> Option<(i64, i64)> {
    match held {
        None => Some((from, to)),
        Some((start, end)) if start <= from && to <= end => None,
        Some((start, end)) if from < start && to > end => Some((from, to)),
        Some((start, _)) if from < start => Some((from, start.min(to))),
        Some((_, end)) => Some((end.max(from), to)),
    }
}

/// What a metered `provider` would buy to answer `ask`, or `None` where the
/// store already answers it or the read is unbilled (an `instrument` read is
/// a free symbol resolve, but a ranged parent's is a bought definition): a
/// range's [`uncovered`] span, a read-through span whole, and for any other
/// ask with no reusable stored answer the day a metered provider sells, or a
/// contract listing's range.
#[must_use]
fn unpaid(
    ask: &Unit,
    provider: ProviderId,
    grants: &grants::Grants,
    store: &Store,
    now: i64,
) -> Option<(i64, i64)> {
    let listing = match ask.product {
        DataProduct::Instrument => matches!(ask.asked, Some(Subject::Parent { .. })),
        DataProduct::Search => lists(ask) && ask.class == InstrumentClass::Future,
        _ => false,
    };
    let range = ask.from.zip(ask.to).filter(|_| listing);
    if ask.product == DataProduct::Instrument && range.is_none() {
        return None;
    }
    let day = || taji_plugin::vendor::read::point_span(ask, now);
    match kept(ask, provider) {
        Kept::Range => uncovered(ask, provider, grants, store, now),
        Kept::Through => Some(ask.from.zip(ask.to).unwrap_or_else(day)),
        Kept::Now if stored_at(ask, provider, now).is_some() => None,
        Kept::Now if vendor_past(ask, provider, now) => Some(range.unwrap_or_else(day)),
        Kept::Now => reused(ask, provider, store, now)
            .is_none()
            .then(|| range.unwrap_or_else(day)),
    }
}

/// The past instant a now-only `provider`'s history answers `ask` at: one
/// read as of the past, which the vendor cannot answer.
fn stored_at(ask: &Unit, provider: ProviderId, now: i64) -> Option<i64> {
    unit_at(ask, now).filter(|_| now_only_ask(ask, provider))
}

/// Whether `ask` reads a history `provider`'s past as of an instant (no
/// `from`): the vendor's answer, never this history's.
fn vendor_past(ask: &Unit, provider: ProviderId, now: i64) -> bool {
    ask.from.is_none() && unit_at(ask, now).is_some() && !now_only_ask(ask, provider)
}

/// Where `provider` would answer `ask` from: the store for a range it holds
/// whole, a now-only provider's past, or a reusable now answer; else the
/// vendor.
fn would_serve(
    ask: &Unit,
    provider: ProviderId,
    grants: &grants::Grants,
    store: &Store,
    now: i64,
) -> Source {
    match kept(ask, provider) {
        Kept::Range if ask.from.is_some() && ask.to.is_some() => {
            match uncovered(ask, provider, grants, store, now) {
                None => Source::Store,
                Some(_) => Source::Vendor,
            }
        }
        Kept::Now
            if stored_at(ask, provider, now).is_some()
                || (!vendor_past(ask, provider, now)
                    && reused(ask, provider, store, now).is_some()) =>
        {
            Source::Store
        }
        _ => Source::Vendor,
    }
}

/// When a row of an input becomes knowable, UTC seconds: a bar of `timeframe`
/// at its close, a daily bar of a symbol with a calendar at its session's
/// close (its `ts` is its ET date's UTC midnight, [`taji_types::bar_start`]);
/// a registered series' row at its `available` rule's minute
/// ([`release_at`]), held back for a row that arrived late (`arrived`, as
/// [`super::store::Custom::arrived`]) to the first minute whose bar closed
/// after it landed, since a live step before that could not have read it, so
/// a backtest reads it where live did. `None` withholds the row: a series
/// with no rule, or one the rule cannot place.
#[must_use]
pub fn known_at(
    timeframe: Option<(Timeframe, &str, InstrumentClass, EquitySession)>,
    available: Option<(&Available, &[[i64; 2]])>,
    columns: &[String],
    row: &(i64, Vec<f64>),
) -> Option<i64> {
    if let Some((timeframe, symbol, class, session)) = timeframe {
        return Some(crate::hub::store::knowable::bar(
            timeframe, symbol, class, session, row.0,
        ));
    }
    let (available, arrived) = available?;
    let at = release_at(available, columns, row)?;
    let Some([_, secs]) = arrived.iter().rev().find(|[after, _]| row.0 > *after) else {
        return Some(at);
    };
    // The open of the first bar that closes at or after `secs`.
    let closes = secs + (60 - secs.rem_euclid(60)) % 60;
    Some(at.max(closes - 60))
}

/// How long `product`'s tail past the last complete session answers from
/// the store before the vendor is asked again; `None` keeps no tail. A
/// reopened card may show an earnings actual up to 15 minutes late
/// (a news feed behind a keyed source posts actuals minutes after a release), a
/// declared dividend an hour, a story five minutes (its now answer's
/// [`reuse_secs`]).
pub(super) fn tail_fresh(product: DataProduct) -> Option<i64> {
    match product {
        DataProduct::News => Some(300),
        DataProduct::Earnings => Some(900),
        DataProduct::CorporateActions => Some(3_600),
        _ => None,
    }
}

/// When a joined read's candidate is read behind again ([`super::Hub::behind`]):
/// once a New York date, a [`tail_fresh`] product's once each freshness
/// window of it.
pub(crate) fn behind_epoch(product: DataProduct, now: i64) -> String {
    let Some(at) = jiff::Timestamp::from_second(now)
        .ok()
        .and_then(|at| at.in_tz("America/New_York").ok())
    else {
        return String::new();
    };
    let date = at.date().to_string();
    match tail_fresh(product) {
        Some(fresh) => {
            let secs = i64::from(at.hour()) * 3_600 + i64::from(at.minute()) * 60;
            format!("{date}/{}", (secs + i64::from(at.second())) / fresh)
        }
        None => date,
    }
}

/// How far back into the stored span a refetch reaches to prove the vendor
/// still tells the same story.
fn overlap(product: DataProduct) -> i64 {
    match product {
        DataProduct::Statistics | DataProduct::Imbalance => 60,
        _ => 86_400,
    }
}

/// Whether `product`'s rows carry an [`identity`] that holds wherever the
/// vendor stamps them: `news` and `corporate_actions`, whose typed rows'
/// `id` each provider declares. `earnings` has none: a keyless source states
/// no fiscal quarter, and a report's date moves.
fn identified(product: DataProduct) -> bool {
    matches!(product, DataProduct::News | DataProduct::CorporateActions)
}

/// The `id` of the typed row `provider` maps the stored `row` of an
/// [`identified`] `product` to; `None` where it maps none, a row no read serves.
fn identity(provider: ProviderId, product: DataProduct, row: &str) -> Option<String> {
    let row: Value = serde_json::from_str(row).ok()?;
    match (super::plugin::facts(provider)?.rows)(product, &json!({ "rows": [row] }), 0) {
        Rows::News(rows) => rows.into_iter().next().map(|row| row.id),
        Rows::CorporateActions(rows) => rows.into_iter().next().map(|row| row.id),
        _ => None,
    }
}

/// Whether the rows a piece states `inside` the held span restate the held
/// `rows`, `mine` those between its first and last: a held row it no longer
/// states, or a row it adds whose [`identity`] is held, the same row moved
/// (every added row, where the product is not [`identified`]). Any other added
/// row was published late and joins.
fn restated(
    provider: ProviderId,
    product: DataProduct,
    rows: &[(i64, String)],
    mine: &[&(i64, String)],
    inside: &[&(i64, String)],
) -> bool {
    if mine.iter().any(|row| inside.binary_search(row).is_err()) {
        return true;
    }
    let mut added = inside.iter().filter(|row| !mine.contains(row)).peekable();
    if added.peek().is_none() {
        return false;
    }
    if !identified(product) {
        return true;
    }
    let held: HashSet<String> = (rows.iter())
        .filter_map(|(_, row)| identity(provider, product, row))
        .collect();
    added.any(|(_, row)| identity(provider, product, row).is_some_and(|id| held.contains(&id)))
}

/// The store's algorithm for a range product that is not bars, the vendor handed
/// in: the stored span, the uncovered head or tail alone off `fetch` (a
/// search the span does not cover is listed whole again), the
/// overlap compared as text (a [`restated`] one refetches and REPLACES the
/// whole span; a late row joins), the rows inside the span and before [`super::complete_before`]
/// written, the reply cut to the ask. A [`tail_fresh`] product's ask past
/// that keeps the rest as its tail, beside the held end, which answers again
/// with the held span while fresh unless `refresh`. A vendor refusal on a partial hit
/// answers what is held, with the refusal under `error`. `fetch` answers its
/// rows and, where the vendor holds none before a start past the piece's
/// (a session source's 8 quarters), that reach: nothing before it is claimed, so a
/// store-only read there stays a miss, and an ask wholly before it is refused.
///
/// # Errors
/// The vendor's refusal where nothing is held, [`TradingError::NoSource`] for an
/// ask before the reach with no row held, the store's words, or
/// [`TradingError::FetchFirst`] where a metered vendor restated the overlap.
pub(crate) async fn serve_range<
    F: Future<Output = Result<(Vec<Value>, Option<i64>), TradingError>>,
>(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    fetch: impl Fn(i64, i64) -> F,
) -> Result<Value, TradingError> {
    let ask = &released_ask(ask, provider, now);
    let (Some(from), Some(to)) = (ask.from, ask.to) else {
        return Err(TradingError::Vendor("from and to are required".into()));
    };
    // Wholly past a lagged product's release: no row is out yet, and `pieces`
    // would refetch the held span.
    if to <= from && !lists(ask) {
        return Ok(range_body(ask, &[], "cache", now));
    }
    let key = key(ask, provider);
    // An empty span is a forgotten series: its ledger, no rows.
    let held = || {
        store
            .range(&key)
            .filter(|held| held.from_utc < held.to_utc)
            .and_then(|held| match store.load(&key, held.from_utc, held.to_utc) {
                Ok(rows) => Some((held, rows)),
                Err(why) => {
                    log::warn!(
                        "hub: {} would not read ({why}); refetching",
                        super::store::product_id(&key)
                    );
                    None
                }
            })
    };
    let complete = range_complete(&key, now);
    // The span is held only to the last complete session; an ask past it (a
    // card's next report, a declared dividend) keeps the rest as its tail.
    let fresh = tail_fresh(ask.product);
    let tail = (fresh.is_some() && to > complete).then(|| tail_key(&key));
    let fresh_tail = |held: &super::store::Held, rows: &[(i64, String)]| {
        let tail = tail.as_ref().filter(|_| !ask.refresh)?;
        if held.from_utc > from || complete > held.to_utc {
            return None;
        }
        let (at, body) = store.newest(tail, now)?;
        // A tail that reached its own fetch answers a later read at now, whose
        // `to` is the wire's clock.
        if now - at >= fresh? || body["to_utc"].as_i64()? < to.min(at - NOW_SLACK) {
            return None;
        }
        let mut union = rows.to_vec();
        union.extend(serde_json::from_value::<Vec<(i64, String)>>(body["rows"].clone()).ok()?);
        union.sort();
        union.dedup();
        Some(range_body(ask, &union, "cache", at))
    };
    let covered = |stored: &Option<(super::store::Held, Vec<(i64, String)>)>| match stored {
        Some((held, rows)) if held.from_utc <= from && to <= held.to_utc => {
            Some(range_body(ask, rows, "cache", held.fetched_at_utc))
        }
        Some((held, rows)) => fresh_tail(held, rows),
        None => None,
    };
    let mut stored = held();
    if let Some(body) = covered(&stored) {
        return Ok(body);
    }
    let fetching = store.product_fetch_lock(&key);
    let _fetching = fetching.lock().await;
    // Read again: a fetch this one waited for may have stored it, once it lands;
    // still queued, it is fetched again.
    stored = held();
    if let Some(body) = covered(&stored) {
        return Ok(body);
    }
    // A listing's rows are stamped at its ask's start, so a piece's would sit
    // beside the held ones as a second copy: a wider listing is read whole.
    if lists(ask) && stored.is_some() {
        store.forget(&key).map_err(TradingError::Config)?;
        stored = None;
    }
    let pieces = pieces(
        ask.product,
        (from, to),
        stored.as_ref().map(|(h, _)| (h.from_utc, h.to_utc)),
    );
    let mut fetched = Vec::new();
    let mut reach = None;
    for (a, b) in pieces {
        log::info!(
            "hub: {} {} {} asks {a}..{b}",
            provider.wire(),
            ask.product.wire(),
            ask.symbol().as_deref().unwrap_or("-")
        );
        match fetch(a, b).await {
            Ok((rows, reached)) => {
                fetched.extend(row_texts(rows));
                reach = reach.max(reached);
            }
            Err(e) => {
                return match stored {
                    Some((held, rows))
                        if !matches!(
                            e,
                            TradingError::NoSource(_) | TradingError::PlanRefused(_)
                        ) && rows.iter().any(|(ts, _)| (from..to).contains(ts)) =>
                    {
                        let mut body = range_body(ask, &rows, "cache", held.fetched_at_utc);
                        body["error"] = e.to_string().into();
                        Ok(body)
                    }
                    _ => Err(e),
                };
            }
        }
    }
    fetched.sort();
    fetched.dedup();

    let span = stored.as_ref().map_or((from, to), |(h, _)| {
        (h.from_utc.min(from), h.to_utc.max(to))
    });
    if let Some((held, rows)) = &stored {
        let inside: Vec<&(i64, String)> = fetched
            .iter()
            .filter(|(ts, _)| (held.from_utc..held.to_utc).contains(ts))
            .collect();
        if let (Some(first), Some(last)) = (inside.first(), inside.last()) {
            let mine: Vec<&(i64, String)> = rows
                .iter()
                .filter(|(ts, _)| (first.0..=last.0).contains(ts))
                .collect();
            if restated(provider, ask.product, rows, &mine, &inside) {
                let whole = span;
                // A metered vendor's whole span is bought through the budget
                // gate as any uncovered one is; the ledger stays.
                if metered(provider) {
                    log::warn!(
                        "hub: {} was restated over {}..{}; fetch_first the whole span",
                        super::store::product_id(&key),
                        first.0,
                        last.0
                    );
                    store.forget_restated(&key).map_err(TradingError::Config)?;
                    return Err(TradingError::FetchFirst {
                        provider,
                        from: whole.0,
                        to: whole.1,
                    });
                }
                log::warn!(
                    "hub: {} was restated over {}..{}; refetching the whole span",
                    super::store::product_id(&key),
                    first.0,
                    last.0
                );
                let (rows, reached) = fetch(whole.0, whole.1).await?;
                fetched = row_texts(rows);
                fetched.dedup();
                reach = reached;
                store.forget(&key).map_err(TradingError::Config)?;
                stored = None;
            }
        }
    }

    // A reach past the held end leaves a gap the vendor cannot fill: a store
    // holds one span, so the old one goes rather than claim the gap.
    if let (Some((held, _)), Some(reach)) = (&stored, reach)
        && reach > held.to_utc
    {
        store.forget(&key).map_err(TradingError::Config)?;
        stored = None;
    }
    let reachable = |ts: i64| reach.map_or(ts, |reach| ts.max(reach));
    // Restated or past the reach, `stored` is gone: the span starts at the
    // reach.
    let start = stored
        .as_ref()
        .map_or(reachable(span.0), |(h, _)| h.from_utc.min(reachable(from)));
    let end = span.1.min(complete);
    // A whole-history vendor answers rows outside the span; held, a later
    // change to one would sit beside it as a second copy.
    let keep: Vec<(i64, String)> = fetched
        .iter()
        .filter(|(ts, _)| (start..end).contains(ts))
        .cloned()
        .collect();
    let range = (end > start).then_some((keep.as_slice(), (start, end)));
    let tail = tail.map(|tail| (tail, tail_body(&fetched, complete, end, to)));
    if range.is_some() || tail.is_some() {
        store
            .write_with_tail(&key, range, tail.as_ref().map(|(k, b)| (k, b)), now)
            .map_err(TradingError::Config)?;
    }
    let mut union: Vec<(i64, String)> = stored.map(|(_, rows)| rows).unwrap_or_default();
    union.extend(fetched);
    union.sort();
    union.dedup();
    let body = range_body(ask, &union, provider.wire(), now);
    if let Some(reach) = reach.filter(|reach| to <= *reach && body["count"] == 0) {
        return Err(TradingError::NoSource(format!(
            "{} holds no {} before {}",
            provider.wire(),
            ask.product.wire(),
            super::source::utc_day(reach),
        )));
    }
    Ok(body)
}

/// Each row stamped `ts_utc` as the store's text, ascending.
fn row_texts(rows: Vec<Value>) -> Vec<(i64, String)> {
    let mut rows = by_second(rows);
    rows.sort();
    rows
}

/// Each row stamped `ts_utc` as the store's text, ascending by second, a
/// second's rows in the order given.
fn by_second(rows: Vec<Value>) -> Vec<(i64, String)> {
    let mut rows: Vec<(i64, String)> = rows
        .into_iter()
        .filter_map(|row| Some((row["ts_utc"].as_i64()?, row.to_string())))
        .collect();
    rows.sort_by_key(|(ts, _)| *ts);
    rows
}

/// The instant `key`'s span is held to, as read at `now`.
fn range_complete(key: &ProductKey, now: i64) -> i64 {
    let symbol = key.symbol.as_deref().unwrap_or_default();
    released(key.provider, key.product, key.class, symbol, now).unwrap_or_else(|| {
        super::complete_before(
            (symbol, key.class, EquitySession::Regular),
            Timeframe::Daily,
            now,
        )
    })
}

/// The instant `provider`'s rows of a product it lags ([`super::plugin::lag`])
/// are held to at `now`: its calendar's last complete day, still over a
/// weekend, held back until that day's row is released; `None` where
/// `provider` declares no lag for `product`.
pub(crate) fn released(
    provider: ProviderId,
    product: DataProduct,
    class: InstrumentClass,
    symbol: &str,
    now: i64,
) -> Option<i64> {
    let lag = super::plugin::lag(provider, product)?;
    let calendar = super::complete_before(
        (symbol, class, EquitySession::Regular),
        Timeframe::Daily,
        now,
    );
    Some(calendar.min((now - lag).div_euclid(86_400) * 86_400 + 86_400))
}

/// `ask` off `provider`, its `to` cut to `provider`'s release ([`released`]):
/// no row past it is out yet.
pub(crate) fn released_ask(ask: &Unit, provider: ProviderId, now: i64) -> Unit {
    let symbol = ask.symbol().unwrap_or_default();
    let cut = released(provider, ask.product, ask.class, &symbol, now);
    Unit {
        to: ask.to.map(|to| cut.map_or(to, |cut| to.min(cut))),
        ..ask.clone()
    }
}

/// The now history of `key`'s rows past its span.
fn tail_key(key: &ProductKey) -> ProductKey {
    ProductKey {
        asked: Some("tail=1".into()),
        ..key.clone()
    }
}

/// `fetched`'s rows from `complete` on, as [`tail_key`]'s history holds them.
fn tail_body(fetched: &[(i64, String)], complete: i64, end: i64, to: i64) -> Value {
    let rows: Vec<&(i64, String)> = fetched.iter().filter(|(ts, _)| *ts >= complete).collect();
    json!({ "from_utc": end, "to_utc": to, "rows": rows })
}

/// What a kept pull's raw answer writes, as its serve wrote it.
pub(in crate::hub) enum Replayed {
    /// [`serve_now`]'s answer to `ask`, landed at `at`.
    Now {
        ask: Unit,
        key: ProductKey,
        at: i64,
        body: Value,
        /// The chain a live read holds of `body`, and its underlying.
        chain: Option<Box<(taji_brokerage::chain::Chain, Subject)>>,
    },
    /// [`serve_range`]'s rows over `span`, what a listing asks whole holding only
    /// its own (`whole`), and the tail past them.
    Range {
        key: ProductKey,
        rows: Vec<(i64, String)>,
        span: Option<(i64, i64)>,
        whole: bool,
        tail: Option<(ProductKey, Value)>,
    },
}

/// A pull's raw answer `pages` of `format` under `dataset`, what [`source_read`]
/// logged, as [`Replayed`]. `at_utc` is its read's `now`, `done_utc` when it landed.
///
/// # Errors
/// An ask this does not read back to `dataset`, or the parser's words.
pub(in crate::hub) fn replayed(
    provider: ProviderId,
    pull_ask: &Value,
    product: &str,
    dataset: i64,
    format: &str,
    pages: &[bytes::Bytes],
    (at_utc, done_utc): (i64, i64),
) -> Result<Replayed, String> {
    // `ALL` omits the unclassed products, which grants and coverage must not
    // name; a pull of one is still a pull to replay.
    let product_word = DataProduct::of_wire(product)
        .or_else(|| {
            [
                DataProduct::Series,
                DataProduct::Economic,
                DataProduct::Ipos,
            ]
            .into_iter()
            .find(|unclassed| unclassed.wire() == product)
        })
        .ok_or(format!("product {product}"))?;
    let class = pull_ask["class"].as_str().ok_or("no class in the ask")?;
    let class = InstrumentClass::of_wire(class).ok_or(format!("class {class}"))?;
    let ask = Unit {
        product: product_word,
        class,
        asked: match pull_ask["underlying"].as_str() {
            Some(item) => Some(item.parse()?),
            None => pull_ask["symbol"]
                .as_str()
                .map(|symbol| match symbol.ends_with(".FUT") {
                    // A parent's key is no row's spelling.
                    true if class == InstrumentClass::Future => format!("parent:{symbol}").parse(),
                    _ => Subject::of_row(class, symbol),
                })
                .transpose()?,
        },
        from: pull_ask["from"].as_i64(),
        to: pull_ask["to"].as_i64(),
        limit: pull_ask["limit"]
            .as_u64()
            .and_then(|limit| usize::try_from(limit).ok()),
        words: serde_json::from_value(pull_ask["words"].clone()).map_err(|e| e.to_string())?,
        refresh: false,
    };
    let key = key(&ask, provider);
    if super::store::layout::dataset_id(&product_id(&key)) != dataset {
        return Err(format!("{} is not this pull's dataset", product_id(&key)));
    }
    let mut body = raw::parse(provider, format, pages, &ask, at_utc)?;
    if kept(&ask, provider) != Kept::Range {
        body["source"] = provider.wire().into();
        body["fetched_at_utc"] = done_utc.into();
        let chain = if ask.product == DataProduct::Chains && ask.class == InstrumentClass::Option {
            let span = ask.from.map(|from| (from, ask.to.unwrap_or(i64::MAX)));
            (super::options::held_chain(body.clone(), span)?.zip(ask.asked.clone())).map(Box::new)
        } else {
            None
        };
        return Ok(Replayed::Now {
            ask,
            key,
            at: done_utc,
            body,
            chain,
        });
    }
    let (from, to) = ask.from.zip(ask.to).ok_or("no span in the ask")?;
    let mut fetched = row_texts(body["rows"].as_array().cloned().unwrap_or_default());
    fetched.dedup();
    let complete = range_complete(&key, at_utc);
    let end = to.min(complete);
    let rows = fetched
        .iter()
        .filter(|(ts, _)| (from..end).contains(ts))
        .cloned()
        .collect();
    let tail = (tail_fresh(ask.product).is_some() && to > complete)
        .then(|| (tail_key(&key), tail_body(&fetched, complete, end, to)));
    Ok(Replayed::Range {
        key,
        rows,
        span: (from < end).then_some((from, end)),
        whole: lists(&ask),
        tail,
    })
}

/// A tick span off the vendor on every read, nothing written: its ticks paged
/// as [`range_body`] pages a range, on each tick's `ts_init` second, under the
/// product's own wire word in place of `rows`. A metered span is bought whole,
/// so it answers every row bought, unpaged: a page past it would buy it again. A
/// fetch the vendor clamped is answered `clamped`, its last second dropped so
/// the page ends whole and `last_utc + 1` is the next; a metered provider's too,
/// re-buying from there beats losing the rest of that second.
///
/// # Errors
/// The vendor's refusal; a clamped fetch inside one second.
async fn serve_ticks<F: Future<Output = Result<(Vec<Value>, bool), TradingError>>>(
    ask: &Unit,
    provider: ProviderId,
    now: i64,
    fetch: impl Fn(i64, i64) -> F,
) -> Result<Value, TradingError> {
    let (Some(from), Some(to)) = (ask.from, ask.to) else {
        return Err(TradingError::Vendor("from and to are required".into()));
    };
    log::info!(
        "hub: {} {} {} asks {from}..{to}",
        provider.wire(),
        ask.product.wire(),
        ask.symbol().as_deref().unwrap_or("-")
    );
    let (ticks, clamped) = fetch(from, to).await?;
    let mut rows: Vec<(i64, String)> = ticks
        .into_iter()
        .filter_map(|tick| {
            let second = tick["ts_init"]
                .as_str()?
                .parse::<i64>()
                .ok()?
                .div_euclid(1_000_000_000);
            Some((second, tick.to_string()))
        })
        .collect();
    rows.sort_by_key(|(second, _)| *second);
    if let (true, Some(last)) = (clamped, rows.last().map(|(second, _)| *second)) {
        if rows[0].0 == last {
            return Err(TradingError::Ask(format!(
                "one second of {} {} holds more rows than {} answers at once; narrow the span",
                ask.symbol().as_deref().unwrap_or("-"),
                ask.product.wire(),
                provider.wire()
            )));
        }
        rows.retain(|(second, _)| *second < last);
    }
    let whole;
    let ask = if metered(provider) {
        whole = Unit {
            limit: None,
            ..ask.clone()
        };
        &whole
    } else {
        ask
    };
    let mut body = range_body(ask, &rows, provider.wire(), now);
    body[ask.product.wire()] = body
        .as_object_mut()
        .and_then(|fields| fields.remove("rows"))
        .unwrap_or_else(|| json!([]));
    if clamped {
        body["clamped"] = true.into();
    }
    Ok(body)
}

/// A quote tail off the vendor, its `limit` carried there: of what the vendor
/// answers, the newest `limit` quotes at or before `to`, oldest first, under
/// the product's wire word as [`serve_ticks`] answers a span; `clamped` where
/// the vendor's answer was.
///
/// # Errors
/// The vendor's refusal.
async fn serve_tail(
    ask: &Unit,
    provider: ProviderId,
    now: i64,
    (to, limit): (i64, usize),
    read: impl Future<Output = Result<Value, TradingError>>,
) -> Result<Value, TradingError> {
    let body = read.await?;
    let mut ticks: Vec<(i64, Value)> = (body["rows"].as_array().into_iter().flatten())
        .filter_map(|tick| {
            let ns = tick["ts_init"].as_str()?.parse::<i64>().ok()?;
            (ns <= to.saturating_mul(1_000_000_000)).then(|| (ns, tick.clone()))
        })
        .collect();
    ticks.sort_by_key(|(ns, _)| *ns);
    let ticks = &ticks[ticks.len().saturating_sub(limit)..];
    Ok(json!({
        "symbol": ask.symbol(),
        "from_utc": ask.from,
        "to_utc": ask.to,
        "count": ticks.len(),
        "clamped": body["clamped"] == true,
        "last_utc": ticks.last().map(|(ns, _)| ns.div_euclid(1_000_000_000)),
        ask.product.wire(): ticks.iter().map(|(_, tick)| tick.clone()).collect::<Vec<Value>>(),
        "source": provider.wire(),
        "fetched_at_utc": now,
    }))
}

/// A tick span's New York days, each `[from, to)` cut to the span, oldest
/// first; none for any other ask.
fn tick_days(ask: &Unit) -> Vec<(i64, i64)> {
    if !tick_span(ask) {
        return Vec::new();
    }
    let (Some(from), Some(to)) = (ask.from, ask.to) else {
        return Vec::new();
    };
    super::get::et_days(from, to)
        .into_iter()
        .map(|(_, (start, end))| (start.max(from), end.min(to)))
        .filter(|(start, end)| start < end)
        .collect()
}

/// A tick span over `days` stitched, a New York day the unit: each day,
/// oldest first, asked by `walk` down `order` (a refusal spills there) for what
/// the page still holds, a member answering it with no rows passing it to the
/// members after it. The page ends clamped at a clamped day, at `limit` with
/// days left unasked (the next page may find them empty), or at a day refused
/// after rows, which the next page meets. `segments` name each provider's run,
/// the newest its provider.
///
/// # Errors
/// A day's refusal before any row, where no member answered it empty.
async fn stitch_ticks<F, Fut>(
    ask: &Unit,
    days: &[(i64, i64)],
    order: &[ProviderId],
    mut walk: F,
) -> Result<(ProviderId, Value), Refused>
where
    F: FnMut(Unit, Vec<ProviderId>) -> Fut,
    Fut: Future<Output = Result<(ProviderId, Value), Refused>>,
{
    let list = ask.product.wire();
    let empty = |body: &Value| body[list].as_array().is_none_or(Vec::is_empty);
    let mut rows = Vec::new();
    let mut segments: Vec<taji_brokerage::read::Segment> = Vec::new();
    let (mut clamped, mut fetched, mut last_answered) = (false, None, None);
    let mut good_through = 0;
    for (at, &(from, to)) in days.iter().enumerate() {
        let unit = Unit {
            from: Some(from),
            to: Some(to),
            limit: ask.limit.map(|limit| limit - rows.len()),
            ..ask.clone()
        };
        let mut members = order.to_vec();
        let mut passed = None;
        let day = loop {
            match walk(unit.clone(), members.clone()).await {
                Ok(found) if !empty(&found.1) => break Ok(found),
                Ok(found) => {
                    let after = members.iter().position(|p| *p == found.0);
                    members.drain(..after.map_or(members.len(), |at| at + 1));
                    if members.is_empty() {
                        break Ok(found);
                    }
                    passed = Some(found);
                }
                Err(e) => break passed.take().ok_or(e),
            }
        };
        let (provider, body) = match day {
            Ok(day) => day,
            Err(e) if rows.is_empty() => return Err(e),
            Err(_) => {
                clamped = true;
                break;
            }
        };
        let ticks = body[list].as_array().cloned().unwrap_or_default();
        rows.extend_from_slice(&ticks);
        let full = ask.limit.is_some_and(|limit| rows.len() >= limit) && at + 1 < days.len();
        clamped = body["clamped"] == true || full;
        if !ticks.is_empty() {
            match segments.last_mut() {
                Some(last) if last.provider == provider => last.to_utc = to,
                _ => segments.push(taji_brokerage::read::Segment {
                    provider,
                    from_utc: from,
                    to_utc: to,
                }),
            }
            // Where the page ends if it clamps here or at a refused next day.
            good_through = body["last_utc"].as_i64().map_or(to, |last| last + 1);
        }
        fetched = fetched.max(body["fetched_at_utc"].as_i64());
        last_answered = Some(provider);
        if clamped {
            break;
        }
    }
    if clamped && let Some(last) = segments.last_mut() {
        last.to_utc = good_through;
    }
    let provider = (segments.last().map(|s| s.provider))
        .or(last_answered)
        .expect("a stitched span answers a day or refuses");
    let body = json!({
        "symbol": ask.symbol(),
        "from_utc": ask.from,
        "to_utc": ask.to,
        "count": rows.len(),
        "clamped": clamped,
        "source": provider.wire(),
        "fetched_at_utc": fetched,
        "segments": segments,
        list: rows,
    });
    Ok((provider, body))
}

/// The windows a range ask fetches past the `held` span: the whole ask where
/// nothing is held (or the ask is disjoint from it, the union), else the
/// uncovered head and tail, each reaching [`overlap`] into the held span.
fn pieces(
    product: DataProduct,
    (from, to): (i64, i64),
    held: Option<(i64, i64)>,
) -> Vec<(i64, i64)> {
    let lap = overlap(product);
    match held {
        None => vec![(from, to)],
        Some((start, end)) if to < start || from > end => vec![(from.min(start), to.max(end))],
        Some((start, end)) => {
            let mut pieces = Vec::new();
            if from < start {
                pieces.push((from, start + lap));
            }
            if to > end {
                pieces.push((end - lap, to));
            }
            pieces
        }
    }
}

/// A search's body with `listed`, the rows of `listings` matching it,
/// `contracts`, the stored contracts matching it, and `held`, the symbols the
/// store charts, which its rows lead with in that order
/// ([`super::reference`]); `held` its provider series, those of `ask.class`
/// holding the search, case-blind, a pair's separator aside, exact then prefix
/// then the rest, up to `limit` (25). Nothing linked serving search, they are
/// the whole answer, as listings and contracts are on any refusal; with none
/// listed, kept or held the refusal stands.
pub(super) fn held_first(
    ask: &Unit,
    store: &Store,
    listed: Vec<Value>,
    contracts: Vec<Value>,
    answered: Result<Value, Refused>,
) -> Result<Value, Refused> {
    use super::listings::{bare, closeness};
    let search = bare(ask.words.get("search").map_or("", String::as_str));
    let mut held: Vec<String> = super::store::list(&store.root)
        .into_iter()
        .filter_map(|p| p.request().cloned())
        .filter(|request| {
            let key = request.item.key();
            request.item.class() == Some(ask.class)
                && (bare(&key).contains(&search) || closeness(&key, &search) < 2)
        })
        .map(|request| request.item.key())
        .collect();
    held.sort_by_key(|symbol| (closeness(symbol, &search), bare(symbol)));
    held.dedup();
    held.truncate(ask.limit.unwrap_or(25));
    let mut body = match answered {
        Ok(body) => body,
        Err((_, ProductRefusal::NotServed { .. })) if !held.is_empty() => {
            stamped(json!({}), ask, None)
        }
        Err(_) if !listed.is_empty() || !contracts.is_empty() => stamped(json!({}), ask, None),
        Err(refused) => return Err(refused),
    };
    body["listed"] = listed.into();
    body["contracts"] = contracts.into();
    body["held"] = held.into();
    Ok(body)
}

/// A ranged ask's rows off whichever provider's held series covers it whole,
/// `pin`'s alone where set, stamped with that provider.
pub(super) fn held_range(ask: &Unit, pin: Option<ProviderId>, store: &Store) -> Option<Value> {
    let (mut from, to) = ask.from.zip(ask.to).filter(|_| !through(ask.product))?;
    // A listing is read by `to` and liveness (`range_body`): rows before its
    // first held one are none, not a gap.
    if lists(ask) {
        from = to;
    }
    let (held_key, held) = store.held_any(pin, |provider| key(ask, provider), from, to)?;
    let rows = store.load(&held_key, held.from_utc, held.to_utc).ok()?;
    Some(stamped(
        range_body(ask, &rows, "cache", held.fetched_at_utc),
        ask,
        Some(held_key.provider),
    ))
}

/// A pinned store-only ask of a [`tail_fresh`] product past what
/// [`held_range`] covers: `provider`'s held span holding `from`, and the rows
/// at or after its end of the newest tail written at or before that end, of
/// any age and reach, so a held row always beats a staler tail copy.
pub(super) fn held_tail(ask: &Unit, provider: ProviderId, store: &Store) -> Option<Value> {
    let from = ask.from.filter(|_| ask.to.is_some())?;
    let key = key(ask, provider);
    let held = store
        .range(&key)
        .filter(|held| held.from_utc <= from && held.from_utc < held.to_utc)?;
    let mut rows = store.load(&key, held.from_utc, held.to_utc).ok()?;
    let tail = ProductKey {
        asked: Some("tail=1".into()),
        ..key
    };
    let tail = store.newest(&tail, i64::MAX).filter(|(_, body)| {
        body["from_utc"]
            .as_i64()
            .is_some_and(|start| start <= held.to_utc)
    });
    if tail.is_none() && held.to_utc <= from {
        return None;
    }
    let mut fetched_at = held.fetched_at_utc;
    if let Some((at, body)) = tail {
        let more: Vec<(i64, String)> = serde_json::from_value(body["rows"].clone()).ok()?;
        rows.extend(more.into_iter().filter(|(ts, _)| *ts >= held.to_utc));
        rows.sort();
        fetched_at = fetched_at.max(at);
    }
    Some(stamped(
        range_body(ask, &rows, "cache", fetched_at),
        ask,
        Some(provider),
    ))
}

/// A range reply: the rows inside the ask, the first `limit`, and where to page
/// on from. A listing's row is inside while its member is live: listed by
/// `to`, expiring (a date) on or after `from`'s.
pub(super) fn range_body(
    ask: &Unit,
    rows: &[(i64, String)],
    source: &str,
    fetched_at: i64,
) -> Value {
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let live = |row: &str| {
        let row: Value = serde_json::from_str(row).unwrap_or(Value::Null);
        row["expiry"]
            .as_str()
            .and_then(|expiry| expiry.parse::<jiff::civil::Date>().ok())
            .and_then(|expiry| expiry.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
            .is_none_or(|expiry| expiry.timestamp().as_second() + 86_400 > from)
    };
    let inside: Vec<&(i64, String)> = rows
        .iter()
        .filter(|(ts, row)| match ask.product {
            DataProduct::Search => *ts <= to && live(row),
            _ => (from..to).contains(ts),
        })
        .collect();
    let (kept, clamped) = page(&inside, ask.limit.unwrap_or(usize::MAX));
    let mut body = range_head(
        ask,
        (kept.len(), clamped, kept.last().map(|(ts, _)| *ts)),
        source,
        fetched_at,
    );
    body["rows"] = kept
        .iter()
        .map(|(_, row)| serde_json::from_str(row).unwrap_or(Value::Null))
        .collect();
    body
}

/// A [`range_body`] with no `rows`: a page of `count` rows, `clamped`, its last row's second `last_utc`.
pub(super) fn range_head(
    ask: &Unit,
    (count, clamped, last_utc): (usize, bool, Option<i64>),
    source: &str,
    fetched_at: i64,
) -> Value {
    json!({
        "symbol": ask.symbol(),
        "from_utc": ask.from,
        "to_utc": ask.to,
        "count": count,
        "clamped": clamped,
        "last_utc": last_utc,
        "rows": [],
        "source": source,
        "fetched_at_utc": fetched_at,
    })
}

/// The first `limit` rows, ending on a SECOND boundary so that
/// `from = last_utc + 1` is the next page: prints are sub-second, and a page cut
/// mid-second would lose the rest of that second. A first second wider than
/// `limit` is the page whole, over the limit.
pub(super) fn page<'a, T>(rows: &'a [&'a (i64, T)], limit: usize) -> (&'a [&'a (i64, T)], bool) {
    if rows.len() <= limit {
        return (rows, false);
    }
    let kept = &rows[..limit];
    let whole = kept.last().map_or(0, |last| {
        kept.iter().take_while(|(ts, _)| *ts < last.0).count()
    });
    let end = if whole > 0 {
        whole
    } else {
        rows.iter().take_while(|(ts, _)| *ts == rows[0].0).count()
    };
    (&rows[..end], end < rows.len())
}

/// The words a now answer's history is keyed by, `k=v&…` sorted by word: every
/// word given, `from` and `to` where it asks a span (a `to` alone is the
/// read's instant, not what it asks about; a news span's `to` is its read's
/// instant too, the wire's now, so a reopened page reads one key; a future's
/// statistics span's too, its now-only answer the same whatever its `to`), and
/// a news, stakes, political trades or ratings ask's `limit`, which sizes what the vendor was asked. The
/// symbol is the key's own.
pub(super) fn asked(ask: &Unit) -> String {
    let mut words: BTreeMap<&str, String> = ask
        .words
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    if let Some(from) = ask.from {
        words.insert("from", from.to_string());
        let instant = ask.product == DataProduct::News
            || (ask.product == DataProduct::Statistics && ask.class == InstrumentClass::Future);
        if let Some(to) = ask.to.filter(|_| !instant) {
            words.insert("to", to.to_string());
        }
    }
    if matches!(
        ask.product,
        DataProduct::News
            | DataProduct::OwnershipStakes
            | DataProduct::PoliticalTrades
            | DataProduct::Ratings
    ) && let Some(limit) = ask.limit
    {
        words.insert("limit", limit.to_string());
    }
    words
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Whether a session opened in `(at, now]`.
fn opened_between(at: i64, now: i64) -> bool {
    // A test's read on the real clock must not turn on a real 09:30 falling
    // inside its run; a test of the open pins `now`.
    #[cfg(test)]
    if (taji_types::clock::now().as_second() - now).abs() < 3_600 {
        return false;
    }
    let mut day = at - at.rem_euclid(86_400);
    for _ in 0..14 {
        if day > now {
            return false;
        }
        // 17:00 UTC is the same New York date, so the bounds are that day's.
        if let Some((open, _)) = super::session_bounds(day + 61_200)
            && at < open
            && open <= now
        {
            return true;
        }
        day += 86_400;
    }
    true
}

/// The first session open after `now` on `class`'s calendar: a future's
/// Globex open (18:00 ET the evening before its trade date), an equity's,
/// option's or index's 09:30 ET; a day on for a class that never closes.
pub(crate) fn next_open(class: InstrumentClass, now: i64) -> i64 {
    let day_on = now.saturating_add(86_400);
    let Some(calendar) = SessionCalendar::of(class) else {
        return day_on;
    };
    let Some(today) = jiff::Timestamp::from_second(now)
        .ok()
        .and_then(|at| at.in_tz("America/New_York").ok())
        .map(|at| at.date())
    else {
        return day_on;
    };
    today
        .series(jiff::ToSpan::day(1))
        .take(16)
        .filter_map(|date| match calendar.globex() {
            Some(globex) => calendar
                .is_session_day(date)
                .then(|| globex.opens(date))
                .flatten(),
            None => calendar.session(date).map(|session| session.open),
        })
        .map(|open| open.as_second())
        .find(|&open| open > now)
        .unwrap_or(day_on)
}

/// `fetch`'s answer stamped with `provider` and the instant it landed, timed on
/// tokio's clock (a paused one in a test): a vendor slower than a reuse bound
/// would otherwise file an answer already stale.
async fn landed<F: Future<Output = Result<Value, TradingError>>>(
    provider: ProviderId,
    now: i64,
    fetch: impl FnOnce() -> F,
) -> Result<(i64, Value), TradingError> {
    let asked = tokio::time::Instant::now();
    let mut body = fetch().await?;
    // A raw answer states when its pull landed: its replay stamps the same.
    let at = body["fetched_at_utc"].as_i64().unwrap_or_else(|| {
        now.saturating_add(i64::try_from(asked.elapsed().as_secs()).unwrap_or(i64::MAX))
    });
    body["source"] = provider.wire().into();
    body["fetched_at_utc"] = at.into();
    Ok((at, body))
}

/// A now ask. Read as of a past instant, a now-only provider answers the
/// newest stored at or before it, else refuses, never asking the vendor
/// ([`stored_at`]); a history provider asked as of a past instant is asked,
/// its past never written ([`vendor_past`]). Otherwise the newest stored
/// answer while [`reusable`] and not `refresh`, else `fetch`, appended to the
/// ask's history.
///
/// # Errors
/// The vendor's refusal, or [`TradingError::NoSource`] for a now-only past.
async fn serve_now<F: Future<Output = Result<Value, TradingError>>>(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    fetch: impl Fn() -> F,
) -> Result<Value, TradingError> {
    let key = key(ask, provider);
    let cached = |(at, mut body): (i64, Value)| {
        body["source"] = "cache".into();
        body["fetched_at_utc"] = at.into();
        body
    };
    if let Some(at) = stored_at(ask, provider, now) {
        return store
            .newest(&key, at)
            .map(cached)
            .ok_or_else(|| TradingError::NoSource(now_only_why(ask.product, provider, at)));
    }
    if vendor_past(ask, provider, now) {
        return landed(provider, now, fetch).await.map(|(_, body)| body);
    }
    if let Some(held) = reused(ask, provider, store, now) {
        return Ok(cached(held));
    }
    let fetching = store.product_fetch_lock(&key);
    let _fetching = fetching.lock().await;
    // Read again: a fetch this one waited for may have stored it, once it lands;
    // still queued, it is fetched again.
    if let Some(held) = reused(ask, provider, store, now) {
        return Ok(cached(held));
    }
    let (at, body) = landed(provider, now, fetch).await?;
    if let Err(why) = store.append(&key, at, &body) {
        log::warn!(
            "hub: a {} answer was not stored ({why})",
            ask.product.wire()
        );
    }
    Ok(body)
}

/// A walk's refusal, and the provider that gave it where one did.
pub(super) type Refused = (Option<ProviderId>, ProductRefusal);

/// One ask's outcome down [`Hub::walk`]: the provider that answered, its
/// answer and, where it has no rows, every provider tried.
pub(super) type Walked<T> = Result<(ProviderId, T, Vec<Tried>), Refused>;

impl Hub {
    /// One product ask on the providers this hub was booted for, `named` else
    /// [`Hub::source`]'s order lifting `preferred`, through [`Hub::walk`]; its
    /// pulls name `paid`'s buyer, and a buy's (`buy`) take its reservation.
    pub(super) async fn answered(
        &self,
        g: &Get,
        ask: &Unit,
        named: Option<ProviderId>,
        preferred: Option<ProviderId>,
        store: &Store,
        (paid, buy): (&Paid, bool),
    ) -> Result<Value, Refused> {
        if lists(ask) && listing_words(ask).is_empty() {
            return Err((
                None,
                ProductRefusal::Vendor(TradingError::Ask(
                    "a search names text, symbols, exchanges, contracts, members or lists".into(),
                )),
            ));
        }
        // Older 13F sets are hundreds of megabytes: a `/fetch`'s, quoted first.
        if ask.product == DataProduct::Holdings && ask.words.contains_key("quarters") && !buy {
            return Err((
                None,
                ProductRefusal::Vendor(TradingError::Ask(
                    "holdings: quarters is a /fetch's word (dry_run quotes its bytes)".into(),
                )),
            ));
        }
        let policy = Policy {
            provider: named,
            prefer: preferred,
            ..Policy::default()
        };
        let judged = match self.judged(g, super::source::span(g), ask.class, &policy) {
            Ok(judged) => judged,
            // Nothing linked serves a ranged ask, and the store may hold it.
            Err(e @ ReadError::NotServed { .. }) => {
                return held_range(ask, None, store).ok_or_else(|| (None, refused(ask.product, e)));
            }
            Err(e) => return Err((None, refused(ask.product, e))),
        };
        let days = tick_days(ask);
        let answer = if named.is_none() && days.len() > 1 {
            let (order, skipped) = judged;
            // Boxed: its nested walks overflow a caller's `Send` check.
            futures_util::FutureExt::boxed(stitch_ticks(ask, &days, &order, |day, members| {
                let skipped = skipped.clone();
                async move {
                    (self.walked(&day, None, (members, skipped), store, (paid, buy))).await
                }
            }))
            .await
        } else {
            self.walked(ask, named, judged, store, (paid, buy)).await
        };
        answer.map(|(provider, body)| stamped(body, ask, Some(provider)))
    }

    /// `ask` down [`Hub::walk`], its body off the provider that answered.
    async fn walked(
        &self,
        ask: &Unit,
        named: Option<ProviderId>,
        judged: super::source::Judged,
        store: &Store,
        (paid, buy): (&Paid, bool),
    ) -> Result<(ProviderId, Value), Refused> {
        let (provider, mut body, tried) = self
            .walk(
                std::slice::from_ref(ask),
                named,
                judged,
                store,
                buy,
                |_| Ok(()),
                move |provider, (), _| async move {
                    let now = taji_types::clock::now().as_second();
                    let read = self.serve_product_at(provider, ask, store, now, (paid, buy));
                    vec![read.await]
                },
                |body| answered_rows(body) == 0,
            )
            .await
            .pop()
            .expect("one ask, one answer")?;
        if !tried.is_empty() && body.is_object() {
            body["tried"] = json!(tried);
        }
        Ok((provider, body))
    }

    /// `asks` (one product and class, a symbol each) down `judged`'s order:
    /// each provider is asked what is still unanswered, `gate` first (once,
    /// asked again only to word each refusal: a [`TradingError`] does not
    /// clone), then `serve`. An unnamed metered provider that would have to
    /// buy is passed over for a free one, unless `buy`, and is the `FetchFirst`
    /// when none serves; a named one is that `FetchFirst` at once. An answer
    /// `empty` says has no rows, a `NoSource` or `NoContinuous`, and an
    /// unnamed ask's `Ask`, `NotListed`, vendor error or rate limit, fall to
    /// the next provider; anything else is the ask's answer. Where none
    /// answers rows, the first empty answer is the ask's, with every provider
    /// tried and why (the third member, empty on an answer with rows); else
    /// the first `FetchFirst`, then the first vendor error or rate limit, then
    /// `NotListed`, these two carrying them.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn walk<G, T, F: Future<Output = Vec<Result<T, TradingError>>>>(
        &self,
        asks: &[Unit],
        named: Option<ProviderId>,
        (order, skipped): super::source::Judged,
        store: &Store,
        buy: bool,
        gate: impl Fn(ProviderId) -> Result<G, TradingError>,
        mut serve: impl FnMut(ProviderId, G, Vec<usize>) -> F,
        empty: impl Fn(&T) -> bool,
    ) -> Vec<Walked<T>> {
        let now = taji_types::clock::now().as_second();
        let grants = &self.grants();
        let (product, class) = (asks[0].product, asks[0].class);
        let mut out: Vec<Option<Walked<T>>> = asks.iter().map(|_| None).collect();
        let mut trail: Vec<Vec<Tried>> = (asks.iter())
            .map(|_| skipped.iter().map(|(p, why)| tried(*p, why)).collect())
            .collect();
        let mut skipped: Vec<Vec<(ProviderId, String)>> =
            asks.iter().map(|_| skipped.clone()).collect();
        let mut empties: Vec<Option<(ProviderId, T)>> = asks.iter().map(|_| None).collect();
        let mut continuous: Vec<Vec<ProviderId>> = asks.iter().map(|_| Vec::new()).collect();
        let mut fetch_first: Vec<Option<(ProviderId, i64, i64)>> =
            asks.iter().map(|_| None).collect();
        // A word's value one provider has none of is skipped for the next that
        // may; it is the ask's 400 only when named, or when none answers.
        let mut unasked: Vec<Option<String>> = asks.iter().map(|_| None).collect();
        let mut failed: Vec<Option<(ProviderId, TradingError)>> =
            asks.iter().map(|_| None).collect();
        let mut unlisted: Vec<Option<(ProviderId, TradingError)>> =
            asks.iter().map(|_| None).collect();
        let entitled = |provider: ProviderId| {
            if !super::plugin::facts(provider).is_some_and(|facts| facts.grants_first) {
                return Ok(());
            }
            match grants::why_not(
                &self.grants(),
                provider,
                class,
                product,
                Span::History,
                false,
            ) {
                Some(why) => Err(TradingError::NoSource(format!(
                    "{}: {why}",
                    provider.wire()
                ))),
                None => Ok(()),
            }
        };
        for provider in order {
            let mut pending = Vec::new();
            for (i, ask) in asks.iter().enumerate() {
                if out[i].is_some() {
                    continue;
                }
                if !buy
                    && metered(provider)
                    && let Some((from, to)) = unpaid(ask, provider, grants, store, now)
                {
                    if named.is_some() {
                        let refusal = ProductRefusal::FetchFirst { provider, from, to };
                        out[i] = Some(Err((Some(provider), refusal)));
                    } else {
                        trail[i].push(tried(
                            provider,
                            format!("would buy [{from}, {to}): fetch it"),
                        ));
                        fetch_first[i].get_or_insert((provider, from, to));
                    }
                    continue;
                }
                pending.push(i);
            }
            let mut answer = |i: usize, served: Result<T, TradingError>| match served {
                Ok(found) if empty(&found) => {
                    trail[i].push(tried(provider, "empty"));
                    empties[i].get_or_insert((provider, found));
                }
                Ok(found) => out[i] = Some(Ok((provider, found, Vec::new()))),
                Err(e @ TradingError::NoSource(_)) => {
                    trail[i].push(tried(provider, e.to_string()));
                    skipped[i].push((provider, e.to_string()));
                }
                Err(TradingError::NoContinuous(why)) => {
                    trail[i].push(tried(provider, &why));
                    skipped[i].push((provider, why));
                    continuous[i].push(provider);
                }
                Err(TradingError::PlanRefused(why)) => {
                    self.learn_refusal(provider, class, product, Span::History);
                    trail[i].push(tried(provider, &why));
                    skipped[i].push((provider, why));
                }
                Err(TradingError::Ask(why)) if named.is_none() => {
                    trail[i].push(tried(provider, &why));
                    skipped[i].push((provider, why.clone()));
                    unasked[i].get_or_insert(why);
                }
                Err(
                    e @ (TradingError::Vendor(_)
                    | TradingError::RateLimited { .. }
                    | TradingError::RateLimitedPart { .. }),
                ) if named.is_none() => {
                    trail[i].push(tried(provider, e.to_string()));
                    failed[i].get_or_insert((provider, e));
                }
                Err(TradingError::NoStoredCredentials) => {
                    out[i] = Some(Err((Some(provider), ProductRefusal::NotLinked(provider))));
                }
                Err(TradingError::FetchFirst { provider, from, to }) => {
                    let refusal = ProductRefusal::FetchFirst { provider, from, to };
                    out[i] = Some(Err((Some(provider), refusal)));
                }
                Err(e @ TradingError::NotListed { .. }) if named.is_none() => {
                    trail[i].push(tried(provider, e.to_string()));
                    unlisted[i].get_or_insert((provider, e));
                }
                Err(e) => out[i] = Some(Err((Some(provider), ProductRefusal::Vendor(e)))),
            };
            let mut granted = None;
            let mut unbuilt = None;
            while let Some(&i) = pending.first() {
                match entitled(provider).and_then(|()| gate(provider)) {
                    Ok(g) => {
                        granted = Some(g);
                        break;
                    }
                    // Unpinned, a provider whose client does not build is
                    // passed over like one that does not serve.
                    Err(e) if named.is_none() => {
                        unbuilt = Some((std::mem::take(&mut pending), e.to_string()));
                    }
                    Err(e) => {
                        answer(i, Err(e));
                        pending.remove(0);
                    }
                }
            }
            if let Some(g) = granted {
                for (i, served) in pending
                    .iter()
                    .zip(serve(provider, g, pending.clone()).await)
                {
                    answer(*i, served);
                }
            }
            if let Some((pending, why)) = unbuilt {
                for i in pending {
                    trail[i].push(tried(provider, &why));
                    skipped[i].push((provider, why.clone()));
                }
            }
        }
        out.into_iter()
            .zip(skipped.into_iter().zip(trail).zip(empties))
            .zip(fetch_first.into_iter().zip(unasked))
            .zip(failed.into_iter().zip(unlisted))
            .zip(continuous)
            .map(
                |(
                    (
                        ((answered, ((skipped, tried), empty)), (fetch_first, unasked)),
                        (failed, unlisted),
                    ),
                    continuous,
                )| {
                    answered.unwrap_or_else(|| {
                        if let Some((provider, found)) = empty {
                            return Ok((provider, found, tried));
                        }
                        if let Some((provider, from, to)) = fetch_first {
                            let refusal = ProductRefusal::FetchFirst { provider, from, to };
                            return Err((None, refusal));
                        }
                        if let Some((provider, error)) = failed.or(unlisted) {
                            return Err((Some(provider), ProductRefusal::Failed { error, tried }));
                        }
                        Err((
                            None,
                            unasked
                                .map(|why| ProductRefusal::Vendor(TradingError::Ask(why)))
                                .unwrap_or(ProductRefusal::NotServed {
                                    product,
                                    class: Some(class),
                                    skipped,
                                    continuous,
                                }),
                        ))
                    })
                },
            )
            .collect()
    }

    /// A `dry_run` read's price: the first provider that
    /// would answer, its quote for the windows [`serve_range`] would fetch,
    /// or for the one point it would buy — 0 for a free provider or what the
    /// store already answers — and where it would answer from.
    pub(super) async fn price_product(
        &self,
        g: &Get,
        ask: &Unit,
        named: Option<ProviderId>,
        preferred: Option<ProviderId>,
        store: &Store,
    ) -> Result<(ProviderId, Decimal, Source), Refused> {
        let now = taji_types::clock::now().as_second();
        let grants = &self.grants();
        let mut skipped = Vec::new();
        let policy = Policy {
            provider: named,
            prefer: preferred,
            ..Policy::default()
        };
        let order = self
            .source(g, super::source::span(g), ask.class, &policy)
            .map_err(|e| (None, refused(ask.product, e)))?;
        'providers: for provider in order {
            let ask = &released_ask(ask, provider, now);
            if let Some(at) = stored_at(ask, provider, now)
                && store.newest(&key(ask, provider), at).is_none()
            {
                skipped.push((provider, now_only_why(ask.product, provider, at)));
                continue;
            }
            let source = would_serve(&scan_of(provider, ask), provider, grants, store, now);
            if !metered(provider) || unpaid(ask, provider, grants, store, now).is_none() {
                return Ok((provider, Decimal::ZERO, source));
            }
            let windows: Vec<Unit> = match (kept(ask, provider), ask.from, ask.to) {
                (Kept::Range, Some(from), Some(to)) => {
                    let held = store
                        .range(&key(ask, provider))
                        .map(|held| (held.from_utc, held.to_utc))
                        .filter(|(start, end)| start < end);
                    pieces(ask.product, (from, to), held)
                        .into_iter()
                        .map(|(from, to)| Unit {
                            from: Some(from),
                            to: Some(to),
                            ..ask.clone()
                        })
                        .collect()
                }
                _ => vec![ask.clone()],
            };
            let mut total = Decimal::ZERO;
            for window in &windows {
                let quoted = match self.plugin(provider) {
                    Ok(source) => source.cost(&self.cx(provider), window).await,
                    Err(_) => Ok(Decimal::ZERO),
                };
                match quoted {
                    Ok(cost) => total += cost,
                    Err(e @ VendorError::NoSource(_)) => {
                        skipped.push((provider, e.to_string()));
                        continue 'providers;
                    }
                    Err(e) => return Err((Some(provider), ProductRefusal::Vendor(e.into()))),
                }
            }
            return Ok((provider, total, source));
        }
        Err((
            None,
            ProductRefusal::NotServed {
                product: ask.product,
                class: Some(ask.class),
                skipped,
                continuous: Vec::new(),
            },
        ))
    }

    pub(super) async fn serve_product(
        &self,
        provider: ProviderId,
        ask: &Unit,
        store: &Store,
    ) -> Result<Value, TradingError> {
        let now = taji_types::clock::now().as_second();
        (self.serve_product_at(provider, ask, store, now, (&Paid::default(), false))).await
    }

    /// `ask` off `provider` at `now`, its pulls naming `paid`'s buyer and, on a
    /// buy (`buy`), taking its reservation.
    pub(super) async fn serve_product_at(
        &self,
        provider: ProviderId,
        ask: &Unit,
        store: &Store,
        now: i64,
        (paid, buy): (&Paid, bool),
    ) -> Result<Value, TradingError> {
        let buyer = paid.buyer.as_ref();
        let held = paid.reserved.as_deref().filter(|_| buy);
        serve_read(&scan_of(provider, ask), provider, store, now, move |ask| {
            source_read(self, provider, ask, now, (buyer, held))
        })
        .await
    }
}

/// [`source_answer`], or its raw answer where `provider` keeps this product's
/// ([`raw`]), as one pull, at `ask`'s quote, read at `now`. A pull of an answer the
/// serve stores nowhere says `through`. An answer that does not parse keeps its
/// bytes and cost; a metered provider's is read again, not bought again, unless
/// `refresh`. No pull where the provider's facts store none
/// ([`super::plugin::Facts::stores_none`]), nor off Synthetic, which reaches
/// no vendor. The pull names `buyer`, and takes its cost off `held`, a buy's
/// reservation.
async fn source_read(
    hub: &Hub,
    provider: ProviderId,
    ask: Unit,
    now: i64,
    (buyer, held): (Option<&Buyer>, Option<&Reservation>),
) -> Result<Value, TradingError> {
    let ask = &ask;
    if provider == ProviderId::SYNTHETIC
        || super::plugin::facts(provider).is_some_and(|facts| facts.stores_none)
    {
        return source_answer(hub, provider, ask, buyer).await;
    }
    // A chain's class is its options', so its symbol alone does not name the item.
    let chain_item = (ask.product == DataProduct::Chains)
        .then(|| ask.asked.as_ref().map(Subject::to_string))
        .flatten();
    let dataset = product_id(&key(ask, provider));
    let mut asked = PullAsk {
        at_utc: now,
        provider: provider.wire(),
        product: ask.product.wire(),
        dataset: &dataset,
        ask: json!({
            "underlying": chain_item,
            "symbol": ask.symbol(),
            "class": ask.class.wire(),
            "from": ask.from,
            "to": ask.to,
            "limit": ask.limit,
            "words": ask.words,
            "tail": super::store::key_tail(&key(ask, provider)),
            "through": kept(ask, provider) == Kept::Through
                || vendor_past(ask, provider, now),
        }),
        cost_usd: Decimal::ZERO,
    };
    if metered(provider)
        && !ask.refresh
        && let Some(paid) = hub.store.unparsed(&asked).map_err(TradingError::Config)?
    {
        let mut body = raw::parse(provider, &paid.format, &[paid.pages], ask, paid.at_utc)
            .map_err(|why| not_bought_again(&why))?;
        hub.store.parsed(paid.id, answered_rows(&body));
        body["fetched_at_utc"] = paid.done_utc.into();
        return Ok(body);
    }
    let cost_usd = source_quote(hub, provider, ask, now).await?;
    asked.cost_usd = cost_usd;
    let store = hub.store.buying(buyer);
    let mut pull = store
        .pull_held(&asked, held)
        .map_err(TradingError::Config)?;
    let Some(answer) = raw::read(hub, provider, ask).await else {
        pull.call(json!({ "op": "read" }));
        let answer = source_answer(hub, provider, ask, buyer).await;
        pull.ended(&answer, answered_rows);
        return answer;
    };
    let raw = match answer {
        Ok(raw) => raw,
        Err(e) => {
            pull.refused(&e);
            return Err(e);
        }
    };
    let parsed = match raw::parse(provider, raw.format, &raw.pages, ask, now) {
        Ok(mut body) => {
            let landed = pull.stored(answered_rows(&body), &raw);
            body["fetched_at_utc"] = landed.into();
            super::assets::pulled(&store, provider, ask, &body, landed)
                .map(|()| body)
                .map_err(TradingError::Config)
        }
        Err(why) => {
            let e = TradingError::Vendor(why);
            pull.unparsed(&raw, &e);
            Err(e)
        }
    };
    // Never awaited here: the caller stores the answer once this returns, and a
    // read dropped while pricing would re-buy what it paid for.
    if cost_usd > Decimal::ZERO
        && let Some(hub) = hub.me.upgrade()
    {
        let (runtime, ask) = (hub.runtime.clone(), ask.clone());
        runtime.spawn(async move {
            pull.billed(source_billed(&hub, provider, &ask, &raw).await);
        });
    }
    parsed
}

/// A kept, paid answer that still does not parse: refused as its first read was.
pub(super) fn not_bought_again(why: &str) -> TradingError {
    TradingError::Vendor(format!(
        "{why}; the answer paid for is kept and not bought again, refresh buys it again"
    ))
}

/// What [`source_answer`] of `ask` would cost, as [`Hub::price_product`]
/// quotes it. A quote that fails refuses the read: an unpriced buy would
/// understate the spend the ceiling holds.
async fn source_quote(
    hub: &Hub,
    provider: ProviderId,
    ask: &Unit,
    now: i64,
) -> Result<Decimal, TradingError> {
    if !metered(provider) || unpaid(ask, provider, &hub.grants(), &hub.store, now).is_none() {
        return Ok(Decimal::ZERO);
    }
    match hub.plugin(provider) {
        Ok(source) => Ok(source.cost(&hub.cx(provider), ask).await?),
        Err(_) => Ok(Decimal::ZERO),
    }
}

/// What `raw` cost where a quote can miss what was bought; zero otherwise, and
/// where pricing it fails: the quote stands.
async fn source_billed(
    hub: &Hub,
    provider: ProviderId,
    ask: &Unit,
    raw: &taji_brokerage::traits::Raw,
) -> Decimal {
    let billed = match hub.plugin(provider) {
        Ok(source) => source.billed(&hub.cx(provider), ask, raw).await,
        Err(_) => Ok(Decimal::ZERO),
    };
    billed.unwrap_or_else(|e| {
        log::warn!(
            "{} {} not priced as bought: {e}",
            provider.wire(),
            ask.product.wire()
        );
        Decimal::ZERO
    })
}

/// The rows of a source's answer: its `rows`, or one for a body of any other shape.
fn answered_rows(body: &Value) -> usize {
    match body {
        Value::Null => 0,
        Value::Array(rows) => rows.len(),
        body => body["rows"].as_array().map_or(1, Vec::len),
    }
}

/// `ask` off `provider`'s own source, on `buyer`'s buy where one asks it.
async fn source_answer(
    hub: &Hub,
    provider: ProviderId,
    ask: &Unit,
    buyer: Option<&Buyer>,
) -> Result<Value, TradingError> {
    // Boxed: a source's read future, held inline, outgrows a 2 MiB worker
    // stack once a read nests another (`get/details` reads its sources').
    match provider {
        ProviderId::SYNTHETIC => Err(TradingError::NoSource("synthetic serves nothing".into())),
        _ => {
            let cx = hub.cx(provider).buying(buyer.cloned());
            Ok(hub.plugin(provider)?.read(&cx, ask).await?)
        }
    }
}

/// `read` off `provider` kept as [`kept`] says; a read-through ask [`joined`]
/// to an identical one in flight, but under `refresh`.
pub(super) async fn serve_read<F: Future<Output = Result<Value, TradingError>>>(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    read: impl Fn(Unit) -> F,
) -> Result<Value, TradingError> {
    let call = served(ask, provider, store, now, read);
    if kept(ask, provider) != Kept::Through || ask.refresh {
        return call.await;
    }
    // The whole ask, `to` and `limit` among it: a read cut at another `at`
    // or paged otherwise never joins.
    joined(&store.root, format!("{}:{ask:?}", provider.wire()), call).await
}

type Landed = Option<Result<Value, TradingError>>;
type Flights = HashMap<(PathBuf, String), watch::Receiver<Landed>>;

/// The read-through calls in flight, by store root and ask.
static IN_FLIGHT: LazyLock<Mutex<Flights>> = LazyLock::new(Default::default);

fn in_flight() -> MutexGuard<'static, Flights> {
    IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Unregisters a call when it lands or its caller drops it.
struct Flight((PathBuf, String));

impl Drop for Flight {
    fn drop(&mut self) {
        in_flight().remove(&self.0);
    }
}

/// `call`, else the answer of the identical call in flight under `id`, its
/// refusal [`copied`]. The entry goes as the call lands, so a later ask calls
/// again: nothing is reused once landed.
async fn joined(
    root: &Path,
    id: String,
    call: impl Future<Output = Result<Value, TradingError>>,
) -> Result<Value, TradingError> {
    let id = (root.to_path_buf(), id);
    let sender = loop {
        let mut landing = match in_flight().entry(id.clone()) {
            Entry::Occupied(flight) => flight.get().clone(),
            Entry::Vacant(free) => {
                let (sender, landing) = watch::channel(None);
                free.insert(landing);
                break sender;
            }
        };
        // Its caller dropped the call before it landed: ask again.
        if let Ok(landed) = landing.wait_for(Option::is_some).await {
            return match landed.as_ref().expect("landed") {
                Ok(body) => Ok(body.clone()),
                Err(e) => Err(copied(e)),
            };
        }
    };
    let flight = Flight(id);
    let out = call.await;
    drop(flight);
    if sender.receiver_count() > 0 {
        sender.send_replace(Some(match &out {
            Ok(body) => Ok(body.clone()),
            Err(e) => Err(copied(e)),
        }));
    }
    out
}

/// `e` again for an ask that joined its call: a read's refusals exactly, any
/// other in its words.
fn copied(e: &TradingError) -> TradingError {
    match e {
        TradingError::Vendor(why) => TradingError::Vendor(why.clone()),
        TradingError::NoSource(why) => TradingError::NoSource(why.clone()),
        TradingError::PlanRefused(why) => TradingError::PlanRefused(why.clone()),
        TradingError::NoContinuous(why) => TradingError::NoContinuous(why.clone()),
        TradingError::Ask(why) => TradingError::Ask(why.clone()),
        TradingError::Config(why) => TradingError::Config(why.clone()),
        TradingError::Unsupported(why) => TradingError::Unsupported(why.clone()),
        TradingError::NoStoredCredentials => TradingError::NoStoredCredentials,
        TradingError::RateLimited { retry_after_ms } => TradingError::RateLimited {
            retry_after_ms: *retry_after_ms,
        },
        TradingError::NotListed { provider, symbol } => TradingError::NotListed {
            provider: *provider,
            symbol: symbol.clone(),
        },
        TradingError::FetchFirst { provider, from, to } => TradingError::FetchFirst {
            provider: *provider,
            from: *from,
            to: *to,
        },
        e => TradingError::Vendor(e.to_string()),
    }
}

async fn served<F: Future<Output = Result<Value, TradingError>>>(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    read: impl Fn(Unit) -> F,
) -> Result<Value, TradingError> {
    let fetch = |from: i64, to: i64| {
        let body = read(Unit {
            from: Some(from),
            to: Some(to),
            limit: None,
            ..ask.clone()
        });
        async move {
            let body = body.await?;
            Ok((
                body["rows"].as_array().cloned().unwrap_or_default(),
                body["clamped"] == true,
            ))
        }
    };
    if let (Kept::Through, Some(to), Some(limit)) = (kept(ask, provider), ask.to, ask.limit)
        && unit_tail(ask)
    {
        return serve_tail(ask, provider, now, (to, limit), read(ask.clone())).await;
    }
    let mut body = match (kept(ask, provider), ask.from.zip(ask.to)) {
        (Kept::Range, _) => {
            return serve_range(ask, provider, store, now, |from: i64, to: i64| {
                let body = read(Unit {
                    from: Some(from),
                    to: Some(to),
                    limit: None,
                    ..ask.clone()
                });
                async move {
                    let body = body.await?;
                    let reach = body["reach_utc"].as_i64();
                    Ok((body["rows"].as_array().cloned().unwrap_or_default(), reach))
                }
            })
            .await;
        }
        (Kept::Through, _) if tick_span(ask) => {
            return serve_ticks(ask, provider, now, fetch).await;
        }
        // A now-only book (a session source's) is the current one, stamped when the
        // venue answers, at or past the span's `to`: answered whole.
        (Kept::Through, Some((from, to)))
            if !now_only(provider, Some(ask.class), ask.product) && !searches_filings(ask) =>
        {
            let (fetched, _) = fetch(from, to).await?;
            // A plugin's own row landing during a read at now is its answer.
            let end = if ask.product.own().is_some() && unit_at(ask, now).is_none() {
                to.max(taji_brokerage::read::open_end(
                    taji_types::clock::now().as_second(),
                ))
            } else {
                to
            };
            let answered = Unit {
                to: Some(end),
                ..ask.clone()
            };
            // Stored nowhere, so in the source's order: a plugin product's is its declared instant's.
            return Ok(range_body(
                &answered,
                &by_second(fetched),
                provider.wire(),
                now,
            ));
        }
        (Kept::Through, _) => landed(provider, now, || read(ask.clone())).await?.1,
        (Kept::Now, _) => serve_now(ask, provider, store, now, move || read(ask.clone())).await?,
    };
    // A now answer is stored whole, its history keyed without `limit`, so the
    // ask's cut is here: a top-N, never a page, so never `clamped`.
    if let (Some(limit), Some(rows)) = (ask.limit, body["rows"].as_array_mut()) {
        rows.truncate(limit);
    }
    Ok(body)
}

#[cfg(test)]
pub(crate) use crate::hub::store::chain::ChainWindow;

/// The `chains` get at now of a chain input's `underlying` under its
/// `words` (`k=v&…`), as a replay's chain input names them.
#[must_use]
pub fn chain_ask(underlying: &Subject, words: &str) -> Get {
    Get {
        words: words
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Get::new(
            DataProduct::Chains,
            vec![underlying.clone()],
            taji_types::clock::now().as_second(),
        )
    }
}

/// The rows of a held chain a chain input `g` reads (`chain:<U>:<words>`,
/// its words `chains`'): [`crate::hub::store::chain::listed`] under its window
/// as of each row's own `knowable` ET date.
///
/// # Errors
/// [`chain_window`]'s.
pub fn chain_input(
    g: &Get,
    rows: Vec<super::store::StampedRow>,
) -> Result<Vec<super::store::StampedRow>, TradingError> {
    crate::hub::store::chain::listed(rows, |at| {
        crate::hub::store::chain::chain_window(&g.words, None, at)
    })
    .map_err(TradingError::Ask)
}

/// The product, the class and who answered, on a reply; an `instrument`
/// row's `trades_as` and `until` where its source stated none ([`traded`]).
#[must_use]
pub(crate) fn stamped(mut body: Value, ask: &Unit, provider: Option<ProviderId>) -> Value {
    body["product"] = ask.product.wire().into();
    body["class"] = ask.class.wire().into();
    body["provider"] = provider.map(ProviderId::wire).into();
    if ask.product == DataProduct::Instrument {
        traded(&mut body, ask.class);
    }
    body
}

/// Each `instrument` row of `class` its source left unsaid: an instrument
/// trades as itself through its `expiry`; anything else (a continuous future
/// whose source states no contract) as none.
fn traded(body: &mut Value, class: InstrumentClass) {
    for row in body["rows"].as_array_mut().into_iter().flatten() {
        if row.get("trades_as").is_some() {
            continue;
        }
        let itself = row["symbol"]
            .as_str()
            .and_then(|symbol| Subject::of_row(class, symbol).ok())
            .filter(|item| matches!(item, Subject::Instrument(_)));
        row["until"] = if itself.is_some() {
            row["expiry"].clone()
        } else {
            Value::Null
        };
        row["trades_as"] = itself.map(|item| item.to_string()).into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::tests::read_body;
    use InstrumentClass::{Equity, Option as Opt};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use taji_plugin::vendor::chain::per_expiry;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn run<T>(read: impl Future<Output = T>) -> T {
        futures_util::FutureExt::now_or_never(read).expect("a sync fake answers at once")
    }

    // The serve fns below shadow the module's: each over a sync fake, run to
    // its end, so they serve inside a test's runtime too, and back once what
    // it wrote has landed: a read after it reuses it.
    fn serve_read(
        ask: &Unit,
        provider: ProviderId,
        store: &Store,
        now: i64,
        read: &dyn Fn(&Unit) -> Result<Value, TradingError>,
    ) -> Result<Value, TradingError> {
        let served = run(super::serve_read(ask, provider, store, now, |ask| {
            std::future::ready(read(&ask))
        }));
        store.settled().expect("landed");
        served
    }

    fn serve_range(
        ask: &Unit,
        provider: ProviderId,
        store: &Store,
        now: i64,
        fetch: &dyn Fn(i64, i64) -> Result<Vec<Value>, TradingError>,
    ) -> Result<Value, TradingError> {
        let served = run(super::serve_range(ask, provider, store, now, |from, to| {
            std::future::ready(fetch(from, to).map(|rows| (rows, None)))
        }));
        store.settled().expect("landed");
        served
    }

    fn serve_now(
        ask: &Unit,
        provider: ProviderId,
        store: &Store,
        now: i64,
        fetch: &dyn Fn() -> Result<Value, TradingError>,
    ) -> Result<Value, TradingError> {
        let served = run(super::serve_now(ask, provider, store, now, || {
            std::future::ready(fetch())
        }));
        store.settled().expect("landed");
        served
    }

    /// A bar is known at its close; a series row at its rule's minute, held
    /// to the minute it landed when late; a series with no rule is withheld.
    #[test]
    fn a_bar_is_known_at_its_close_and_a_series_row_by_its_rule() {
        let open = 1_704_205_800;
        let bar = (open, vec![]);
        assert_eq!(
            known_at(
                Some((
                    Timeframe::OneMinute,
                    "AAPL",
                    InstrumentClass::Equity,
                    EquitySession::Regular,
                )),
                None,
                &[],
                &bar
            ),
            Some(open + 60)
        );
        // 2024-01-02's daily bar: its 16:00 ET close; 2024-07-03's, a half
        // day, at 13:00; a crypto pair's a day on.
        let (jan2, jul3) = (1_704_153_600, 1_719_964_800);
        let daily = |symbol, ts| {
            let class = if symbol == "AAPL" {
                InstrumentClass::Equity
            } else {
                InstrumentClass::Crypto
            };
            known_at(
                Some((Timeframe::Daily, symbol, class, EquitySession::Regular)),
                None,
                &[],
                &(ts, vec![]),
            )
        };
        assert_eq!(daily("AAPL", jan2), Some(1_704_229_200));
        assert_eq!(daily("AAPL", jul3), Some(1_720_026_000));
        assert_eq!(daily("BTC/USD", jan2), Some(jan2 + 86_400));
        let rule = Available::Column {
            column: "at".into(),
        };
        let columns = ["at".to_string()];
        let row = (open, vec![(open + 30) as f64]);
        assert_eq!(
            known_at(None, Some((&rule, &[])), &columns, &row),
            Some(open + 60)
        );
        let late = [[open - 1, open + 200]];
        assert_eq!(
            known_at(None, Some((&rule, &late)), &columns, &row),
            Some(open + 180)
        );
        assert_eq!(known_at(None, None, &columns, &row), None);
    }

    /// The body keeps each expiry's strikes nearest spot, says what it could
    /// not do, and derives `expiries` off what it kept.
    #[test]
    fn a_chain_body_centres_and_warns() {
        use taji_brokerage::chain::ChainRow;
        let day = jiff::civil::date;
        let window = ChainWindow {
            from: day(2026, 10, 7),
            to: day(2026, 12, 6),
            root: None,
            strikes: Some(2),
            right: None,
            today: day(2026, 10, 7),
            band: crate::hub::store::chain::StrikeBand::default(),
            keep: crate::hub::store::chain::ChainKeep::default(),
        };
        let rows: Vec<ChainRow> = [490, 495, 500, 505]
            .into_iter()
            .flat_map(|k| {
                ["C", "P"]
                    .map(|r| ChainRow::listing("SPY", &format!("SPY261016{r}00{k}000")).unwrap())
            })
            .chain([ChainRow::listing("SPY", "SPY270115C00500000").unwrap()])
            .collect();
        let spot = Some(rust_decimal::Decimal::from(501));
        let body = chain_body(
            "SPY",
            taji_alpaca::provider(),
            spot,
            rows.clone(),
            &window,
            Vec::new(),
        );
        let kept: Vec<&str> = body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["strike"].as_str().unwrap())
            .collect();
        assert_eq!(kept, ["500", "500", "505", "505"], "{body}");
        assert_eq!(
            body["expiries"],
            json!([{"expiry": "2026-10-16", "root": "SPY", "dte": 9}])
        );
        assert_eq!(body["warnings"], json!([]));
        let blind = chain_body(
            "SPY",
            taji_alpaca::provider(),
            None,
            rows.clone(),
            &window,
            Vec::new(),
        );
        assert_eq!(
            blind["warnings"],
            json!(["no spot: the first 2 strikes of each expiry"])
        );
        let spxw = ChainWindow {
            root: Some("SPXW".into()),
            ..window
        };
        let none = chain_body(
            "SPY",
            taji_alpaca::provider(),
            spot,
            rows.clone(),
            &spxw,
            Vec::new(),
        );
        assert_eq!(none["warnings"], json!(["alpaca lists no SPXW on SPY"]));
        let listing = ChainWindow {
            strikes: Some(0),
            root: None,
            ..spxw
        };
        let listed = chain_body(
            "SPY",
            taji_alpaca::provider(),
            spot,
            rows,
            &listing,
            Vec::new(),
        );
        assert_eq!(listed["rows"], json!([]));
        assert_eq!(
            listed["expiries"],
            json!([{"expiry": "2026-10-16", "root": "SPY", "dte": 9}])
        );
        assert_eq!(listed["warnings"], json!([]));
    }

    /// A listing keeps the expiries inside the window and its root, once
    /// each, in `(expiry, root)` order, and no rows.
    #[test]
    fn a_listing_body_cuts_to_the_window_and_root() {
        use taji_brokerage::chain::Expiry;
        let day = jiff::civil::date;
        let today = day(2026, 10, 7);
        let window = ChainWindow {
            from: today,
            to: day(2026, 12, 6),
            root: Some("SPXW".into()),
            strikes: Some(0),
            right: None,
            today,
            band: crate::hub::store::chain::StrikeBand::default(),
            keep: crate::hub::store::chain::ChainKeep::default(),
        };
        let listed = |d, root: &str| Expiry::listed(d, root.into(), today);
        let body = listing_body(
            "SPX",
            taji_schwab::provider(),
            None,
            vec![
                listed(day(2026, 10, 9), "SPXW"),
                listed(day(2026, 10, 8), "SPXW"),
                listed(day(2026, 10, 8), "SPXW"),
                listed(day(2026, 10, 16), "SPX"),
                listed(day(2027, 1, 15), "SPXW"),
            ],
            &window,
            Vec::new(),
        );
        assert_eq!(body["rows"], json!([]));
        assert_eq!(
            body["expiries"],
            json!([
                {"expiry": "2026-10-08", "root": "SPXW", "dte": 1},
                {"expiry": "2026-10-09", "root": "SPXW", "dte": 2},
            ])
        );
        assert_eq!(body["spot"], Value::Null);
    }

    /// One expiry failing is its `warnings` line beside the others' rows;
    /// every one failing is the first's error.
    #[test]
    fn per_expiry_keeps_the_answered_and_warns_the_refused() {
        use taji_brokerage::chain::ChainRow;
        let row = |occ: &str| ChainRow::listing("SPY", occ).unwrap();
        let fetch = |date: &'static str| {
            std::future::ready(match date {
                "2026-10-16" => Ok(vec![row("SPY261016C00500000")]),
                "2026-10-23" => Ok(vec![row("SPY261023C00500000")]),
                _ => Err(VendorError::Vendor(format!("{date} refused"))),
            })
        };
        let groups = |dates: &[&'static str]| -> Vec<(String, &'static str)> {
            dates.iter().map(|d| ((*d).to_string(), *d)).collect()
        };
        let (rows, warnings) = run(per_expiry(
            groups(&["2026-10-16", "2026-10-20", "2026-10-23"]),
            fetch,
        ))
        .unwrap();
        let contracts: Vec<&str> = rows.iter().map(|r| r.contract.as_str()).collect();
        assert_eq!(contracts, ["SPY261016C00500000", "SPY261023C00500000"]);
        assert_eq!(warnings, ["2026-10-20: 2026-10-20 refused".to_string()]);
        let all = run(per_expiry(groups(&["2026-10-20", "2026-10-21"]), fetch));
        assert_eq!(
            all.map_err(|e| e.to_string()),
            Err("2026-10-20 refused".into())
        );
    }

    /// A chain word is every provider's: `right` and `dte` route past
    /// TradeStation as a word no provider declares does.
    #[test]
    fn a_chain_word_routes_to_every_provider() {
        let mut ask = Unit {
            product: DataProduct::Chains,
            class: Opt,
            asked: Some("equity:SPY".parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::from([("nobody_declares".into(), "1".into())]),
            refresh: false,
        };
        let linked = [taji_tradestation::provider(), taji_alpaca::provider()];
        for (word, value) in [("right", "put"), ("dte", "0"), ("root", "SPY")] {
            ask.words.insert(word.into(), value.into());
            assert_eq!(
                ordered(&ask, None, None, &linked).ok(),
                Some(vec![taji_tradestation::provider(), taji_alpaca::provider()]),
                "{word}"
            );
        }
    }

    /// A provider-named list is passed over by every provider but the named
    /// one, which serves only a slug it declares, its own words unchanged.
    #[test]
    fn a_named_list_is_its_providers_alone() {
        assert_eq!(named_list("acme:top-100"), Some(("acme", "top-100")));
        for standard in ["volume_gainers", ":top-100", "acme:"] {
            assert_eq!(named_list(standard), None, "{standard}");
        }
        let slugs = ["top-100", "new-on-the-street"];
        assert_eq!(named_why("acme", &slugs, ("acme", "top-100")), None);
        assert_eq!(
            named_why("other", &slugs, ("acme", "top-100")).as_deref(),
            Some("the list is acme's")
        );
        assert_eq!(
            named_why("acme", &slugs, ("acme", "nope")).as_deref(),
            Some("names no list nope: one of top-100 new-on-the-street")
        );
        assert_eq!(
            named_why("acme", &[], ("acme", "nope")).as_deref(),
            Some("names no lists; not nope")
        );

        let mut ask = now_ask(DataProduct::Screener, Equity);
        ask.words = BTreeMap::from([("list".to_string(), "acme:top-100".to_string())]);
        assert_eq!(scan_of(taji_alpaca::provider(), &ask).words, ask.words);
        let alpaca = taji_alpaca::provider();
        assert_eq!(
            why_not(
                alpaca,
                Equity,
                DataProduct::Screener,
                None,
                EquitySession::Regular,
                Span::History,
                &[("list", "acme:top-100")],
            )
            .as_deref(),
            Some("the list is acme's")
        );
        assert_eq!(
            why_not(
                alpaca,
                Equity,
                DataProduct::Screener,
                None,
                EquitySession::Regular,
                Span::History,
                &[("list", "alpaca:top-100")],
            )
            .as_deref(),
            Some("names no lists; not top-100")
        );
        // A provider's own list is asked by the `list` word, which it must declare once any provider does.
        for provider in capped().into_iter().map(|(p, _)| p) {
            let named = crate::hub::plugin::facts(provider).map_or(&[][..], |f| f.named_lists);
            for slug in named {
                let list = format!("{}:{slug}", provider.wire());
                assert_eq!(
                    why_not(
                        provider,
                        Equity,
                        DataProduct::Screener,
                        None,
                        EquitySession::Regular,
                        Span::History,
                        &[("list", &list)],
                    ),
                    None,
                    "{list}"
                );
            }
        }
    }

    /// A hotlist names a standard list, never a vendor's scan: each linked
    /// provider ranking it on the market is asked its own scan words, and one
    /// ranking none is passed over naming the list, a named one refused so.
    #[test]
    fn a_hotlist_is_each_providers_own_scan() {
        let words = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
                .collect()
        };
        // Massive's plan probed as serving equity: unprobed, it ranks last.
        let grants = Mutex::new(grants::Grants::default());
        let realtime = grants::ClassGrant {
            access: Some(taji_brokerage::data_request::Access::Realtime),
            ..grants::ClassGrant::default()
        };
        let classes = BTreeMap::from([(Equity, Some(realtime))]);
        grants::seat(&grants, Path::new(""), taji_massive::provider(), classes);
        let grants = grants.into_inner().expect("unpoisoned");
        let ordered = |ask: &Unit, named, preferred, linked: &[ProviderId]| {
            let held = crate::hub::source::Held {
                grants: grants.clone(),
                ties: crate::hub::ties::build(),
                ..crate::hub::source::Held::linked(linked.to_vec())
            };
            order(ask, named, preferred, &held)
        };
        let linked = [
            taji_robinhood::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
            taji_massive::provider(),
            taji_alpaca::provider(),
        ];
        let mut ask = now_ask(DataProduct::Screener, Equity);
        ask.words = words(&[("list", "percent_change_losers")]);
        // Rows carrying prices first, whatever the linked order or preference:
        // IBKR's scan rows carry no figures.
        assert_eq!(
            ordered(&ask, None, None, &linked).ok(),
            Some(vec![
                taji_alpaca::provider(),
                taji_massive::provider(),
                taji_schwab::provider(),
                taji_ibkr::provider()
            ])
        );
        ask.words = words(&[("list", "percent_change_gainers")]);
        assert_eq!(
            ordered(
                &ask,
                None,
                None,
                &[taji_ibkr::provider(), taji_alpaca::provider()]
            )
            .ok(),
            Some(vec![taji_alpaca::provider(), taji_ibkr::provider()])
        );
        assert_eq!(
            ordered(
                &ask,
                None,
                Some(taji_ibkr::provider()),
                &[taji_ibkr::provider(), taji_alpaca::provider()]
            )
            .ok(),
            Some(vec![taji_alpaca::provider(), taji_ibkr::provider()])
        );
        ask.words = words(&[("list", "percent_change_losers")]);
        assert_eq!(
            scan_of(taji_alpaca::provider(), &ask).words,
            words(&[("scan", "losers")])
        );
        ask.words = words(&[("list", "percent_change_gainers")]);
        assert_eq!(
            scan_of(taji_alpaca::provider(), &ask).words,
            words(&[("scan", "gainers")])
        );
        ask.words = words(&[("list", "percent_change_losers")]);
        assert_eq!(
            scan_of(taji_massive::provider(), &ask).words,
            words(&[("scan", "losers")])
        );
        assert_eq!(
            scan_of(taji_schwab::provider(), &ask).words,
            words(&[("scan", "EQUITY_ALL"), ("sort", "PERCENT_CHANGE_DOWN")])
        );
        assert_eq!(
            scan_of(taji_ibkr::provider(), &ask).words,
            words(&[("scan", "TOP_PERC_LOSE")])
        );

        ask.words.insert("market".into(), "NASDAQ".into());
        assert_eq!(
            ordered(&ask, None, None, &linked).ok(),
            Some(vec![taji_schwab::provider()])
        );
        assert_eq!(
            scan_of(taji_schwab::provider(), &ask).words,
            words(&[("scan", "NASDAQ"), ("sort", "PERCENT_CHANGE_DOWN")])
        );

        ask.words = words(&[("list", "percent_range_gainers")]);
        let Err(ProductRefusal::NotServed { skipped, .. }) = ordered(&ask, None, None, &linked)
        else {
            panic!("no provider ranks percent range");
        };
        assert_eq!(skipped.len(), linked.len());
        assert!(
            skipped
                .iter()
                .all(|(_, why)| why == "ranks no percent_range_gainers on US"),
            "{skipped:?}"
        );

        for (list, alpaca, schwab) in [
            (
                "share_volume_leaders",
                words(&[("scan", "most_actives"), ("sort", "VOLUME")]),
                "VOLUME",
            ),
            (
                "trade_count_leaders",
                words(&[("scan", "most_actives"), ("sort", "TRADES")]),
                "TRADES",
            ),
        ] {
            ask.words = words(&[("list", list)]);
            assert_eq!(
                ordered(&ask, None, None, &linked).ok(),
                Some(vec![taji_alpaca::provider(), taji_schwab::provider()])
            );
            assert_eq!(scan_of(taji_alpaca::provider(), &ask).words, alpaca);
            assert_eq!(
                scan_of(taji_schwab::provider(), &ask).words,
                words(&[("scan", "EQUITY_ALL"), ("sort", schwab)])
            );
            let Err(ProductRefusal::NotServed { skipped, .. }) = ordered(
                &ask,
                None,
                None,
                &[
                    taji_ibkr::provider(),
                    taji_massive::provider(),
                    taji_robinhood::provider(),
                ],
            ) else {
                panic!("only Alpaca and Schwab rank {list}");
            };
            assert_eq!(skipped.len(), 3);
            assert!(
                skipped
                    .iter()
                    .all(|(_, why)| *why == format!("ranks no {list} on US")),
                "{skipped:?}"
            );
            ask.words.insert("market".into(), "NASDAQ".into());
            assert_eq!(
                ordered(&ask, None, None, &linked).ok(),
                Some(vec![taji_schwab::provider()])
            );
            assert_eq!(
                scan_of(taji_schwab::provider(), &ask).words,
                words(&[("scan", "NASDAQ"), ("sort", schwab)])
            );
        }

        ask.words = words(&[("list", "volume_gainers")]);
        assert!(matches!(
            ordered(&ask, Some(taji_alpaca::provider()), None, &[taji_alpaca::provider(), taji_ibkr::provider()]),
            Err(ProductRefusal::NotServed { skipped, .. })
                if skipped == [(taji_alpaca::provider(), "ranks no volume_gainers on US".to_string())]
        ));
        assert_eq!(
            ordered(
                &ask,
                None,
                None,
                &[taji_alpaca::provider(), taji_ibkr::provider()]
            )
            .ok(),
            Some(vec![taji_ibkr::provider()])
        );
    }

    /// `instrument` gates on its item's kind: a dated future goes to
    /// TradeStation past a preferred Databento, a continuous one to any
    /// futures `instrument` reader, which states the contract it trades as.
    #[test]
    fn a_dated_future_instrument_routes_past_databento() {
        let mut ask = Unit {
            product: DataProduct::Instrument,
            class: InstrumentClass::Future,
            asked: Some("future:MNQZ26".parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let linked = [taji_databento::provider(), taji_tradestation::provider()];
        assert_eq!(
            ordered(&ask, None, Some(taji_databento::provider()), &linked).ok(),
            Some(vec![taji_tradestation::provider()])
        );
        ask.asked = Some("continuous:MNQ.c.0".parse().unwrap());
        assert_eq!(
            ordered(
                &ask,
                None,
                None,
                &[taji_tradestation::provider(), taji_databento::provider()]
            )
            .ok(),
            Some(vec![
                taji_tradestation::provider(),
                taji_databento::provider()
            ])
        );
        ask.class = Equity;
        assert!(matches!(
            ordered(&ask, Some(taji_alpaca::provider()), None, &[taji_alpaca::provider()]),
            Err(ProductRefusal::NotServed { skipped, .. })
                if skipped == [(taji_alpaca::provider(), "does not take symbology continuous".to_string())]
        ));
    }

    /// A `continuous:` item's `symbology` is Databento's word: a continuous
    /// future's bars skip TradeStation, which refuses it named, and a dated
    /// one asks none.
    #[test]
    fn a_continuous_future_record_routes_to_databento() {
        let mut ask = Unit {
            product: DataProduct::Bars,
            class: InstrumentClass::Future,
            asked: Some("continuous:ES.c.0".parse().unwrap()),
            from: Some(1_735_689_600),
            to: Some(1_735_689_660),
            limit: None,
            words: BTreeMap::from([("timeframe".to_string(), "1m".to_string())]),
            refresh: false,
        };
        let linked = [taji_tradestation::provider(), taji_databento::provider()];
        assert_eq!(
            ordered(&ask, None, None, &linked).ok(),
            Some(vec![taji_databento::provider()])
        );
        assert!(matches!(
            ordered(&ask, Some(taji_tradestation::provider()), None, &linked),
            Err(ProductRefusal::NotServed { skipped, .. })
                if skipped == [(taji_tradestation::provider(), "does not take symbology".to_string())]
        ));
        ask.asked = Some("future:ESZ26".parse().unwrap());
        assert_eq!(
            ordered(&ask, Some(taji_tradestation::provider()), None, &linked).ok(),
            Some(vec![taji_tradestation::provider()])
        );
    }

    /// Behaviour change 4: one bars span names one provider whether it comes
    /// as `fetch`'s request or as `get/bars`' product ask.
    #[test]
    fn a_bars_span_names_one_provider_on_both_paths() {
        use super::super::source::{Held, bars_span, order};
        use taji_brokerage::DataRequest;
        let from = 1_735_828_200;
        let ask = Unit {
            product: DataProduct::Bars,
            class: Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: Some(from),
            to: Some(from + 3_600),
            limit: None,
            words: BTreeMap::from([("timeframe".to_string(), "1m".to_string())]),
            refresh: false,
        };
        let request = DataRequest {
            item: "equity:AAPL".parse().unwrap(),
            interval: Interval::OneMinute,
            start: from,
            end: from + 3_600,
            adjustment: Adjustment::SplitSpinoff,
            session: EquitySession::Regular,
        };
        let held = Held {
            ties: crate::hub::ties::build(),
            ..Held::linked(vec![
                taji_databento::provider(),
                taji_alpaca::provider(),
                taji_robinhood::provider(),
            ])
        };
        let first = |read: &Get| {
            order(read, Span::History, Equity, &Policy::default(), &held).map(|o| o[0])
        };
        let ask = crate::hub::tests::as_get(&ask);
        // Robinhood's minutes reach 41 days back, short of this 2025 span.
        assert_eq!(first(&ask), Ok(taji_alpaca::provider()));
        let aapl = "equity:AAPL".parse().unwrap();
        assert_eq!(first(&bars_span(&aapl, &request)), first(&ask));
    }

    #[test]
    fn a_named_provider_is_linked_and_serving_or_the_refusal() {
        let linked = [taji_alpaca::provider()];
        assert!(matches!(
            ordered(
                &now_ask(DataProduct::Quotes, Equity),
                Some(taji_databento::provider()),
                None,
                &linked
            ),
            Err(ProductRefusal::NotLinked(p)) if p == taji_databento::provider()
        ));
        assert!(matches!(
            ordered(&now_ask(DataProduct::Fundamentals, Equity), Some(taji_alpaca::provider()), None, &linked),
            Err(ProductRefusal::NotServed { skipped, .. }) if skipped.iter().map(|(p, _)| *p).eq([taji_alpaca::provider()])
        ));
        assert_eq!(
            ordered(
                &now_ask(DataProduct::Quotes, Equity),
                Some(taji_alpaca::provider()),
                None,
                &linked
            )
            .ok(),
            Some(vec![taji_alpaca::provider()])
        );
    }

    #[test]
    fn the_preference_leads_and_every_linked_non_server_is_skipped() {
        let linked = [
            taji_databento::provider(),
            taji_alpaca::provider(),
            taji_tradestation::provider(),
        ];
        assert_eq!(
            ordered(
                &now_ask(DataProduct::Bars, Equity),
                None,
                Some(taji_tradestation::provider()),
                &linked
            )
            .ok(),
            // Metered last, as `fetch` ranks.
            Some(vec![
                taji_tradestation::provider(),
                taji_alpaca::provider(),
                taji_databento::provider()
            ])
        );
        assert!(matches!(
            ordered(&now_ask(DataProduct::Fundamentals, Equity), None, None, &[taji_alpaca::provider()]),
            Err(ProductRefusal::NotServed { skipped, .. }) if skipped.iter().map(|(p, _)| *p).eq([taji_alpaca::provider()])
        ));
        assert_eq!(
            ordered(&now_ask(DataProduct::Quotes, Opt), None, None, &linked).ok(),
            // Databento reads option quotes history alone: no now quote.
            Some(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
    }

    /// `get/quotes` with no `from` is a now read: a provider that reads a
    /// point quote for the class answers it, TradeStation's futures included.
    #[test]
    fn a_point_quote_routes_to_a_provider_that_reads_one() {
        for class in [Equity, InstrumentClass::Index, InstrumentClass::Future, Opt] {
            assert_eq!(
                ordered(
                    &now_ask(DataProduct::Quotes, class),
                    Some(taji_tradestation::provider()),
                    None,
                    &[taji_alpaca::provider(), taji_tradestation::provider()]
                )
                .ok(),
                Some(vec![taji_tradestation::provider()]),
                "{class:?}"
            );
        }
    }

    /// A source's bars history is what its bars row ranks for `fetch`: the
    /// two never disagree about who serves a class.
    #[test]
    fn bars_history_is_the_providers_table() {
        let _table = crate::hub::plugin::TABLE.blocking_read();
        for (provider, cap) in capped() {
            for class in InstrumentClass::ALL {
                assert_eq!(
                    serves(
                        provider,
                        class,
                        DataProduct::Bars,
                        None,
                        EquitySession::Regular
                    ),
                    cap.classes.contains(&class),
                    "{provider:?} {class:?}"
                );
            }
        }
    }

    /// Robinhood's index takes `minute` (`get_index_historicals`' `interval`,
    /// the vendor's `tools/list`).
    #[test]
    fn bars_are_served_at_the_providers_intervals() {
        use InstrumentClass::Index;
        let minute = Some(Interval::OneMinute);
        let bars = |class| {
            serves(
                taji_robinhood::provider(),
                class,
                DataProduct::Bars,
                minute,
                EquitySession::Regular,
            )
        };
        assert!(bars(Opt) && bars(Equity) && bars(Index));
        assert_eq!(
            ordered(
                &Unit {
                    words: BTreeMap::from([("timeframe".to_string(), "1m".to_string())]),
                    ..now_ask(DataProduct::Bars, Index)
                },
                Some(taji_robinhood::provider()),
                None,
                &[taji_robinhood::provider()]
            )
            .ok(),
            Some(vec![taji_robinhood::provider()])
        );
    }

    /// Bars no linked provider serves, the store holding none, are
    /// `not_served` naming who was skipped, never the store's `no source`.
    #[tokio::test]
    async fn unserved_bars_the_store_lacks_are_not_served() {
        let hub = super::super::tests::hub_over_many(vec![(
            taji_databento::provider(),
            super::super::tests::FakeStream::new(),
        )]);
        let ask = Unit {
            class: InstrumentClass::Crypto,
            asked: Some("crypto:BTC/USD".parse().unwrap()),
            words: BTreeMap::from([("timeframe".into(), "1m".into())]),
            ..ask(DataProduct::Bars, Some(0), Some(3_600))
        };
        for named in [None, Some(taji_databento::provider())] {
            let refused = super::super::tests::wire_bars(&*hub, &ask, named).await;
            assert!(
                matches!(&refused, Err(ReadError::NotServed { skipped, .. }) if skipped.iter().map(|s| s.provider).eq([taji_databento::provider()])),
                "{named:?}: {refused:?}"
            );
        }
    }

    /// The store holding one daily Alpaca bar of the equity `symbol`.
    fn hold(store: &Store, symbol: &str) {
        let series = super::super::store::Series {
            symbol: symbol.into(),
            class: InstrumentClass::Equity,
            interval: taji_brokerage::Interval::Daily,
            adjustment: Adjustment::SplitSpinoff,
            provider: taji_alpaca::provider(),
            session: taji_brokerage::EquitySession::Regular,
        };
        let bar = taji_types::OHLCV {
            time: TUESDAY_RTH - TUESDAY_RTH % DAY,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            vwap: None,
            ..taji_types::OHLCV::default()
        };
        let fetch = super::super::store::Fetch {
            at_utc: TUESDAY_RTH,
            from: bar.time,
            to: bar.time + DAY,
            rows: 1,
            cost_usd: Decimal::ZERO,
        };
        store
            .seed(
                &series,
                &[bar],
                (bar.time, bar.time + DAY),
                false,
                fetch,
                None,
                None,
            )
            .expect("the series");
    }

    /// With nothing linked, a search lists the symbols the store holds bars
    /// for, never `not_served`; none held, the refusal stands.
    #[tokio::test]
    async fn a_search_with_nothing_linked_lists_what_the_store_holds() {
        let (_tmp, store) = store();
        for symbol in ["AAPU", "AAPL", "MSFT"] {
            hold(&store, symbol);
        }
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let search = |word: &str| Unit {
            class: Equity,
            words: BTreeMap::from([("search".to_string(), word.to_string())]),
            ..ask(DataProduct::Search, None, None)
        };
        let found = read_body(&hub, &search("aap"), None)
            .await
            .expect("the held symbols");
        assert_eq!(found["held"], json!(["AAPL", "AAPU"]));
        let typed = super::super::reference::typed(DataProduct::Search, Equity, None, &found)
            .expect("the search rows");
        let column = |name: &str| -> Vec<Option<String>> {
            use arrow::array::AsArray;
            let column = typed.column_by_name(name).expect("the column");
            column
                .as_string::<i32>()
                .iter()
                .map(|v| v.map(str::to_string))
                .collect()
        };
        assert_eq!(column("symbol"), [Some("AAPL".into()), Some("AAPU".into())]);
        assert_eq!(
            column("provider"),
            [Some("store".into()), Some("store".into())]
        );
        let found = read_body(&hub, &search("AAPL"), None)
            .await
            .expect("the held symbol");
        assert_eq!(found["held"][0], "AAPL");
        assert!(matches!(
            read_body(&hub, &search("ZZZQ"), None).await,
            Err(ReadError::NotServed { .. })
        ));
    }

    /// `exact` answers each class's rows whose symbol is the text, each its
    /// own item (NASDAQ:NDX an index, a held NDX an equity);
    /// none is an empty answer, not a refusal.
    #[tokio::test]
    async fn an_exact_search_answers_each_class_its_own_item() {
        let (_tmp, store) = store();
        hold(&store, "NDX");
        hold(&store, "NDXX");
        super::super::listings::embed(&store).expect("the listings");
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let items = async |class: InstrumentClass, text: &str| -> Vec<Option<String>> {
            let ask = Unit {
                class,
                words: BTreeMap::from([
                    ("search".to_string(), text.to_string()),
                    ("exact".to_string(), "1".to_string()),
                ]),
                ..ask(DataProduct::Search, None, None)
            };
            let found = read_body(&hub, &ask, None).await.expect("an answer");
            let typed = super::super::reference::typed(DataProduct::Search, class, None, &found)
                .expect("the search rows");
            use arrow::array::AsArray;
            typed
                .column_by_name("item")
                .expect("item")
                .as_string::<i32>()
                .iter()
                .map(|v| v.map(str::to_string))
                .collect()
        };
        assert_eq!(
            items(InstrumentClass::Index, "ndx").await,
            [Some("index:$NDX".into())]
        );
        assert_eq!(items(Equity, "ndx").await, [Some("equity:NDX".into())]);
        assert_eq!(items(Equity, "ZZZQ").await, Vec::<Option<String>>::new());
    }

    /// A malformed filter is the client's ask, refused before Alpaca is asked.
    #[tokio::test]
    async fn a_malformed_filter_is_the_asks_fault() {
        let hub = super::super::tests::hub_over_many(vec![(
            taji_alpaca::provider(),
            super::super::tests::FakeStream::new(),
        )]);
        let ask = Unit {
            class: Opt,
            asked: Some("equity:AAPL".parse().unwrap()),
            words: BTreeMap::from([("right".into(), "sideways".into())]),
            ..ask(DataProduct::Chains, None, None)
        };
        let refused = read_body(&hub, &ask, None).await;
        assert!(
            matches!(&refused, Err(ReadError::BadAsk { .. })),
            "{refused:?}"
        );
    }

    /// A read the vendor clamped answers its rows `clamped`, and the same ask
    /// goes to the vendor again (IBKR's four-page tick cap).
    #[test]
    fn a_clamped_read_is_answered_and_never_stored() {
        let from = SATURDAY - 7 * DAY;
        let ask = Unit {
            asked: Some("equity:SPY".parse().unwrap()),
            ..ask(DataProduct::Trades, Some(from), Some(from + 60))
        };
        let (_tmp, store) = store();
        let asked = std::cell::Cell::new(0);
        let read = |_: &Unit| {
            asked.set(asked.get() + 1);
            let ticks: Vec<Value> = [0, 1]
                .iter()
                .map(|s| json!({ "ts_init": ((from + s) * 1_000_000_000).to_string(), "price": "1.0" }))
                .collect();
            Ok(json!({ "rows": ticks, "clamped": true }))
        };
        for _ in 0..2 {
            let body =
                serve_read(&ask, taji_ibkr::provider(), &store, SATURDAY, &read).expect("the rows");
            assert_eq!(body["clamped"], true, "{body}");
            assert_eq!(body["source"], "ibkr", "{body}");
            assert_eq!(body["count"], 1, "{body}");
        }
        assert_eq!(asked.get(), 2);
    }

    /// A tick span the vendor clamped ends on a whole second: the ticks of the
    /// last second reached are dropped, so `last_utc + 1` is the next page.
    #[test]
    fn a_clamped_tick_span_ends_on_a_whole_second() {
        let from = SATURDAY - 7 * DAY;
        let ask = Unit {
            asked: Some("equity:SPY".parse().unwrap()),
            ..ask(DataProduct::Trades, Some(from), Some(from + 60))
        };
        let (_tmp, store) = store();
        let read = |_: &Unit| {
            let ticks: Vec<Value> = [0, 0, 1, 1]
                .iter()
                .map(|s| json!({ "ts_init": ((from + s) * 1_000_000_000).to_string(), "price": "1.0" }))
                .collect();
            Ok(json!({ "rows": ticks, "clamped": true }))
        };
        let body =
            serve_read(&ask, taji_ibkr::provider(), &store, SATURDAY, &read).expect("the ticks");
        assert_eq!(body["trades"].as_array().map(Vec::len), Some(2), "{body}");
        assert_eq!(body["clamped"], true, "{body}");
        assert_eq!(body["last_utc"], from, "{body}");
    }

    /// One second holding the whole clamped page cannot be cut on a second.
    #[test]
    fn a_clamped_tick_span_of_one_second_is_refused() {
        let from = SATURDAY - 7 * DAY;
        let ask = Unit {
            asked: Some("equity:SPY".parse().unwrap()),
            ..ask(DataProduct::Trades, Some(from), Some(from + 60))
        };
        let (_tmp, store) = store();
        let read = |_: &Unit| {
            let ticks: Vec<Value> = (0..3)
                .map(|_| json!({ "ts_init": (from * 1_000_000_000).to_string(), "price": "1.0" }))
                .collect();
            Ok(json!({ "rows": ticks, "clamped": true }))
        };
        let refused = serve_read(&ask, taji_ibkr::provider(), &store, SATURDAY, &read)
            .expect_err("one second is the whole page");
        assert!(
            matches!(&refused, TradingError::Ask(why) if why.contains("narrow the span")),
            "{refused:?}"
        );
    }

    /// A point answer's `limit` is a top-N: it never says a cursor follows.
    #[test]
    fn a_point_answers_limit_rows_and_is_never_clamped() {
        let ask = Unit {
            limit: Some(2),
            ..ask(DataProduct::Screener, None, None)
        };
        let (_tmp, store) = store();
        let read = |_: &Unit| Ok(json!({ "rows": [{ "n": 1 }, { "n": 2 }, { "n": 3 }] }));
        let body =
            serve_read(&ask, taji_alpaca::provider(), &store, SATURDAY, &read).expect("rows");
        assert_eq!(body["rows"].as_array().map(Vec::len), Some(2), "{body}");
        assert!(body.get("clamped").is_none_or(|c| c.is_null()), "{body}");
    }

    /// A metered tick span is bought whole once, so its answer is every row
    /// bought, past the ask's `limit`: paging it would buy it again.
    #[test]
    fn a_bought_tick_span_answers_every_row_unpaged() {
        let from = SATURDAY - 7 * DAY;
        let ask = Unit {
            asked: Some("equity:AAPL".parse().unwrap()),
            limit: Some(5),
            ..ask(DataProduct::Trades, Some(from), Some(from + 60))
        };
        let (_tmp, store) = store();
        let asked = std::cell::Cell::new(0);
        let read = |_: &Unit| {
            asked.set(asked.get() + 1);
            let ticks: Vec<Value> = (0..8)
                .map(|s| json!({ "ts_init": ((from + s) * 1_000_000_000).to_string(), "price": "1.0" }))
                .collect();
            Ok(json!({ "rows": ticks }))
        };
        let body = serve_read(&ask, taji_databento::provider(), &store, SATURDAY, &read)
            .expect("the ticks");
        assert_eq!(asked.get(), 1);
        assert_eq!(body["trades"].as_array().map(Vec::len), Some(8), "{body}");
        assert_eq!(
            (body["count"].clone(), body["clamped"].clone()),
            (json!(8), json!(false))
        );
    }

    /// Schwab lists a future root's contracts and, as TradeStation, finds none by text.
    #[test]
    fn schwab_lists_a_futures_root_and_finds_none_by_text() {
        let why = |listing| {
            search_why_not(
                taji_schwab::provider(),
                InstrumentClass::Future,
                listing,
                false,
            )
        };
        assert_eq!(why(true), None);
        assert_eq!(why(false).as_deref(), Some("finds no future by text"));
    }

    /// TradeStation lists a root's contracts as they stand now and over no
    /// range, its listing stating no listing date; equities only as a symbol
    /// list's `members` or the `lists`.
    #[test]
    fn tradestation_lists_a_roots_contracts_now_and_not_over_a_range() {
        let search = |class, words: &[(&str, &str)]| {
            why_not(
                taji_tradestation::provider(),
                class,
                DataProduct::Search,
                None,
                EquitySession::Regular,
                Span::History,
                words,
            )
        };
        assert_eq!(
            search(InstrumentClass::Future, &[("contracts", "NQ")]),
            None
        );
        assert_eq!(
            search(
                InstrumentClass::Future,
                &[("contracts", "NQ"), ("from", ""), ("to", "")]
            )
            .as_deref(),
            Some("does not take from")
        );
        assert!(search(Equity, &[("contracts", "NQ")]).is_some());
        assert_eq!(search(Equity, &[("members", "SP500")]), None);
        assert_eq!(search(Equity, &[("lists", "all")]), None);
        assert_eq!(
            search(Equity, &[("symbols", "equity:KO")]).as_deref(),
            Some("lists no equity")
        );
        assert_eq!(
            why_not(
                taji_alpaca::provider(),
                Equity,
                DataProduct::Search,
                None,
                EquitySession::Regular,
                Span::History,
                &[("members", "SP500")],
            )
            .as_deref(),
            Some("does not take members"),
            "a symbol list is TradeStation's alone"
        );
        assert_eq!(
            why_not(
                taji_databento::provider(),
                InstrumentClass::Future,
                DataProduct::Search,
                None,
                EquitySession::Regular,
                Span::History,
                &[("contracts", "NQ"), ("from", ""), ("to", "")],
            ),
            None,
            "Databento's definition history is the range's listing date"
        );
    }

    /// TradeStation's quote figures are `statistics` for equity, index and future.
    #[test]
    fn tradestation_serves_its_quote_figures_as_statistics() {
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Index,
            InstrumentClass::Future,
        ] {
            assert_eq!(
                why_not(
                    taji_tradestation::provider(),
                    class,
                    DataProduct::Statistics,
                    None,
                    EquitySession::Regular,
                    Span::History,
                    &[],
                ),
                None
            );
        }
    }

    /// A bars ask is held to its class's own intervals: Robinhood serves a future's and a pair's at every one (the
    /// window's chart set to it), an equity's from 1m. No live tier above 1m asks its window: the hub folds it off
    /// the 1m wire (`Hub::open`).
    #[test]
    fn a_bars_ask_is_held_to_its_classs_intervals() {
        let _table = crate::hub::plugin::TABLE.blocking_read();
        let at = |class, interval, span| {
            why_not(
                taji_robinhood::provider(),
                class,
                DataProduct::Bars,
                Some(interval),
                EquitySession::Regular,
                span,
                &[],
            )
        };
        for class in [InstrumentClass::Future, InstrumentClass::Crypto] {
            for interval in Interval::ALL {
                assert_eq!(
                    at(class, interval, Span::History),
                    None,
                    "{class:?} {interval:?}"
                );
            }
            assert_eq!(
                at(class, Interval::OneMinute, Span::Live),
                None,
                "{class:?}"
            );
        }
        assert_eq!(
            at(Equity, Interval::OneSecond, Span::History).as_deref(),
            Some("has no 1s bars")
        );
    }

    /// A provider serves the fundamentals kinds it declares: Massive its seven,
    /// Robinhood `analyst`, `float` and `income`; a kind-less ask is `details`' own
    /// input and passes; one that serves no kind reads no fundamentals.
    #[test]
    fn a_provider_serves_the_fundamentals_kinds_it_declares() {
        let _table = crate::hub::plugin::TABLE.blocking_read();
        let kind = |provider, words: &[(&str, &str)]| {
            why_not(
                provider,
                Equity,
                DataProduct::Fundamentals,
                None,
                EquitySession::Regular,
                Span::History,
                words,
            )
        };
        assert_eq!(kind(taji_massive::provider(), &[("kind", "income")]), None);
        assert_eq!(
            kind(taji_robinhood::provider(), &[("kind", "analyst")]),
            None
        );
        assert_eq!(kind(taji_robinhood::provider(), &[("kind", "float")]), None);
        assert_eq!(
            kind(taji_robinhood::provider(), &[("kind", "income")]),
            None
        );
        assert_eq!(
            kind(taji_robinhood::provider(), &[("kind", "balance")]).as_deref(),
            Some("serves no balance fundamentals")
        );
        assert_eq!(
            kind(taji_massive::provider(), &[("kind", "analyst")]).as_deref(),
            Some("serves no analyst fundamentals")
        );
        assert_eq!(kind(taji_robinhood::provider(), &[]), None);
        for (provider, _) in capped() {
            assert!(
                !kinds(provider).is_empty()
                    || !reads(provider)
                        .iter()
                        .any(|&(_, p, _)| p == DataProduct::Fundamentals),
                "{provider:?} reads fundamentals of no kind"
            );
        }
        assert_eq!(kinds(taji_massive::provider()).len(), 7);
        assert!(kinds(taji_alpaca::provider()).is_empty());
        assert_eq!(
            kinds(taji_massive::provider())
                .iter()
                .map(|k| k.word())
                .collect::<std::collections::BTreeSet<_>>(),
            taji_massive::KINDS
                .into_iter()
                .chain([FundamentalKind::Ratios.word()])
                .collect()
        );
    }

    /// A `fundamentals` get names a kind word; every other product passes.
    #[test]
    fn a_fundamentals_get_names_a_kind() {
        let get = |product, words: &[(&str, &str)]| Get {
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            ..Get::new(product, vec!["equity:AAPL".parse().unwrap()], SATURDAY)
        };
        assert!(fundamental_kind(&get(DataProduct::Fundamentals, &[("kind", "float")])).is_ok());
        for words in [&[][..], &[("kind", "financials")][..]] {
            assert!(matches!(
                fundamental_kind(&get(DataProduct::Fundamentals, words)),
                Err(ReadError::BadAsk { reason }) if reason.starts_with("kind: one of income")
            ));
        }
        assert!(fundamental_kind(&get(DataProduct::Earnings, &[])).is_ok());
        let mut g = get(DataProduct::Fundamentals, &[]);
        assert!(matches!(lift(&mut g), Err(ReadError::BadAsk { .. })));
    }

    /// `period` and `call` are held to their words, and `transcripts` to one
    /// symbol, on the read a seat makes as on the wire's.
    #[test]
    fn a_period_and_a_call_are_held_to_their_words() {
        let get = |product, words: &[(&str, &str)]| Get {
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            ..Get::new(product, vec!["equity:SYNA".parse().unwrap()], SATURDAY)
        };
        let refusal = |mut g: Get| match lift(&mut g) {
            Err(ReadError::BadAsk { reason }) => Some(reason),
            Ok(()) => None,
            Err(other) => panic!("{other:?}"),
        };
        for words in [&[][..], &[("period", "annual")], &[("period", "quarterly")]] {
            assert_eq!(refusal(get(DataProduct::Estimates, words)), None);
        }
        assert_eq!(
            refusal(get(DataProduct::Estimates, &[("period", "ttm")])).as_deref(),
            Some("period ttm: annual or quarterly")
        );
        for words in [&[][..], &[("call", "2025Q3")]] {
            assert_eq!(refusal(get(DataProduct::Transcripts, words)), None);
        }
        for call in [
            "2025", "2025Q5", "2025Q0", "25Q3", "2025q3", "Q32025", "2025Q33",
        ] {
            assert_eq!(
                refusal(get(DataProduct::Transcripts, &[("call", call)])),
                Some(format!(
                    "call {call}: a fiscal year, Q and its quarter 1 to 4, as 2025Q3"
                ))
            );
        }
        let mut two = get(DataProduct::Transcripts, &[]);
        two.symbols.push("equity:SYNB".parse().unwrap());
        assert_eq!(
            refusal(two).as_deref(),
            Some("get/transcripts reads one symbol")
        );
    }

    /// Past the regular session, Alpaca serves bars and trades `24h` and
    /// extended, Robinhood agentic bars both, TradeStation and Databento
    /// extended bars, and no other provider any.
    #[test]
    fn a_session_is_served_by_the_tapes_that_carry_it() {
        use EquitySession::{Extended, H24};
        let minute = Some(Interval::OneMinute);
        let bars = |provider, session| serves(provider, Equity, DataProduct::Bars, minute, session);
        assert!(bars(taji_alpaca::provider(), H24));
        assert!(!bars(taji_tradestation::provider(), H24));
        assert!(bars(taji_alpaca::provider(), Extended));
        assert!(bars(taji_tradestation::provider(), Extended));
        assert!(bars(taji_databento::provider(), Extended));
        assert!(!bars(taji_databento::provider(), H24));
        assert!(bars(taji_robinhood::provider(), Extended));
        assert!(bars(taji_robinhood::provider(), H24));
        assert!(!serves(
            taji_robinhood::provider(),
            Equity,
            DataProduct::Trades,
            None,
            Extended
        ));
        assert!(serves(
            taji_alpaca::provider(),
            Equity,
            DataProduct::Trades,
            None,
            H24
        ));
        assert!(!serves(
            taji_databento::provider(),
            Equity,
            DataProduct::Trades,
            None,
            H24
        ));

        let mut daily = ask(DataProduct::Bars, Some(SATURDAY - DAY), Some(SATURDAY));
        daily.words.insert("timeframe".into(), "D".into());
        assert!(history_ask(&daily, Some(taji_alpaca::provider())).is_ok());
        daily.words.insert("session".into(), "extended".into());
        assert!(history_ask(&daily, Some(taji_alpaca::provider())).is_err());
        daily.words.insert("timeframe".into(), "1m".into());
        assert_eq!(
            history_ask(&daily, Some(taji_alpaca::provider()))
                .map(|h| h.session)
                .ok(),
            Some(Extended)
        );
    }

    const DAY: i64 = 86_400;
    /// Saturday 2026-09-19 12:00 UTC: no session runs, so every row stores.
    const SATURDAY: i64 = 1_789_819_200;
    /// Tuesday 2026-09-15 14:00 UTC, 10:00 ET: that session is still running.
    const TUESDAY_RTH: i64 = 1_789_480_800;

    fn store() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().join("store"));
        (tmp, store)
    }

    fn ask(product: DataProduct, from: Option<i64>, to: Option<i64>) -> Unit {
        Unit {
            product,
            class: Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from,
            to,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        }
    }

    /// A vendor of one headline a day at midnight, `edit` rewriting the headline
    /// of one day, logging every window it is asked for.
    fn vendor(
        log: &std::cell::RefCell<Vec<(i64, i64)>>,
        edit: Option<i64>,
    ) -> impl Fn(i64, i64) -> Result<Vec<Value>, TradingError> + '_ {
        move |from, to| {
            log.borrow_mut().push((from, to));
            let first = from + (DAY - from.rem_euclid(DAY)) % DAY;
            let rows = (first..to)
                .step_by(86_400)
                .map(|ts| {
                    let words = if Some(ts) == edit { "restated" } else { "news" };
                    json!({ "ts_utc": ts, "headline": format!("{words} {ts}") })
                })
                .collect();
            Ok(rows)
        }
    }

    fn stamps(body: &Value) -> Vec<i64> {
        body["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["ts_utc"].as_i64().expect("ts_utc"))
            .collect()
    }

    /// A listing is stamped at its ask's start, so a search asked wider is
    /// listed whole again: each contract once, at the new start.
    #[test]
    fn a_search_asked_from_earlier_lists_each_contract_once() {
        let (_tmp, store) = store();
        // 2026-10-01, -05, -09 and -12, midnight UTC.
        let (oct1, oct5, oct9, now) = (1_790_812_800, 1_791_158_400, 1_791_504_000, 1_791_763_200);
        let listing = |from: i64, _to: i64| -> Result<Vec<Value>, TradingError> {
            Ok(["NQZ26", "NQH27"]
                .iter()
                .map(|s| json!({"ts_utc": from, "symbol": s, "expiry": "2026-12-18"}))
                .collect())
        };
        let search = |from: i64| Unit {
            class: InstrumentClass::Future,
            asked: None,
            words: [("contracts".to_string(), "NQ".to_string())].into(),
            ..ask(DataProduct::Search, Some(from), Some(oct9))
        };
        serve_range(
            &search(oct5),
            taji_tradestation::provider(),
            &store,
            now,
            &listing,
        )
        .expect("first");
        let body = serve_range(
            &search(oct1),
            taji_tradestation::provider(),
            &store,
            now,
            &listing,
        )
        .expect("wider");
        let symbols: Vec<&Value> = body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| &r["symbol"])
            .collect();
        assert_eq!(symbols, [&json!("NQH27"), &json!("NQZ26")], "{body}");
        assert_eq!(stamps(&body), [oct1, oct1]);
    }

    /// A range read that fetches answers off its own fetch while the writer is
    /// held: its write queues behind the held one.
    #[test]
    fn a_range_product_read_that_fetches_answers_while_a_write_is_held() {
        let (_tmp, store) = store();
        let midnight = SATURDAY - SATURDAY.rem_euclid(DAY);
        let (from, to) = (midnight - 5 * DAY, midnight);
        let release = crate::hub::fake::hold_writer(&store);
        let (done, answered) = std::sync::mpsc::channel();
        let reader = store.clone();
        let reading = std::thread::spawn(move || {
            let headlines = |from: i64, to: i64| {
                std::future::ready(Ok((
                    (from..to)
                        .step_by(86_400)
                        .map(|ts| json!({ "ts_utc": ts, "headline": "news" }))
                        .collect(),
                    None,
                )))
            };
            let ask = ask(DataProduct::News, Some(from), Some(to));
            let served = run(super::serve_range(
                &ask,
                taji_alpaca::provider(),
                &reader,
                SATURDAY,
                headlines,
            ));
            let _ = done.send(served);
        });
        let read = answered
            .recv_timeout(crate::hub::fake::HANG)
            .expect("the read waited on the writer");
        release.send(()).expect("the writer waits");
        reading.join().expect("the reader");
        let body = read.expect("the vendor answers");
        assert_eq!(body["source"], "alpaca", "{body}");
        assert_eq!(
            stamps(&body),
            (from..to).step_by(86_400).collect::<Vec<_>>()
        );
    }

    /// A whole-history vendor (Massive's earnings) answers rows outside the
    /// span: only the span's are written, so a row it changes before the span
    /// grows over it is held once.
    #[test]
    fn a_row_outside_the_span_is_not_held() {
        let (_tmp, store) = store();
        let q = |n: i64| SATURDAY - SATURDAY.rem_euclid(DAY) - n * 91 * DAY;
        let history = |old: &'static str| {
            move |_: i64, _: i64| -> Result<Vec<Value>, TradingError> {
                Ok([3, 2, 1]
                    .map(
                        |n| json!({ "ts_utc": q(n), "eps_actual": if n == 3 { old } else { "1" } }),
                    )
                    .to_vec())
            }
        };
        let first = ask(DataProduct::Earnings, Some(q(2)), Some(q(1) + DAY));
        serve_range(
            &first,
            taji_massive::provider(),
            &store,
            SATURDAY,
            &history("1.00"),
        )
        .expect("first");
        let grown = ask(DataProduct::Earnings, Some(q(3)), Some(q(1) + DAY));
        serve_range(
            &grown,
            taji_massive::provider(),
            &store,
            SATURDAY + 60,
            &history("1.10"),
        )
        .expect("grown");
        let held = held_range(&grown, Some(taji_massive::provider()), &store).expect("held");
        assert_eq!(stamps(&held), [q(3), q(2), q(1)], "{held}");
        assert_eq!(held["rows"][0]["eps_actual"], "1.10", "{held}");
    }

    /// An earnings ask past the last complete session answers again from its
    /// held span and tail 10 s on; 901 s on, or under `refresh`, it asks the
    /// vendor again.
    #[test]
    fn an_earnings_tail_answers_from_the_store_for_fifteen_minutes() {
        let (_tmp, store) = store();
        let next = SATURDAY + 10 * DAY;
        let fetches = std::cell::Cell::new(0);
        let rows = |_: i64, _: i64| -> Result<Vec<Value>, TradingError> {
            fetches.set(fetches.get() + 1);
            Ok(vec![
                json!({ "ts_utc": quarter(1), "eps_actual": "1" }),
                json!({ "ts_utc": next, "eps_estimate": "2" }),
            ])
        };
        let card = ask(
            DataProduct::Earnings,
            Some(quarter(2)),
            Some(SATURDAY + 30 * DAY),
        );
        let first =
            serve_range(&card, taji_yahoo::provider(), &store, SATURDAY, &rows).expect("first");
        assert_eq!(stamps(&first), [quarter(1), next], "{first}");
        let asked = fetches.get();
        let again = serve_range(&card, taji_yahoo::provider(), &store, SATURDAY + 10, &rows)
            .expect("again");
        assert_eq!(fetches.get(), asked);
        assert_eq!(stamps(&again), [quarter(1), next], "{again}");
        assert_eq!(again["source"], "cache", "{again}");
        serve_range(&card, taji_yahoo::provider(), &store, SATURDAY + 901, &rows).expect("stale");
        assert!(fetches.get() > asked);
        let asked = fetches.get();
        let refresh = Unit {
            refresh: true,
            ..card.clone()
        };
        serve_range(
            &refresh,
            taji_yahoo::provider(),
            &store,
            SATURDAY + 910,
            &rows,
        )
        .expect("refresh");
        assert!(fetches.get() > asked);
    }

    /// A read at now (`to` the wire's clock) takes the tail a read at now
    /// wrote a minute before, asking no vendor: that tail reached its own
    /// fetch.
    #[test]
    fn a_tail_that_reached_its_fetch_answers_a_later_read_at_now() {
        let (_tmp, store) = store();
        let fetches = std::cell::Cell::new(0);
        let rows = |_: i64, _: i64| -> Result<Vec<Value>, TradingError> {
            fetches.set(fetches.get() + 1);
            Ok(vec![json!({ "ts_utc": SATURDAY - 600 })])
        };
        let at = |now: i64| ask(DataProduct::News, Some(SATURDAY - 7 * DAY), Some(now));
        serve_range(
            &at(SATURDAY),
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &rows,
        )
        .expect("first");
        let asked = fetches.get();
        let again = serve_range(
            &at(SATURDAY + 60),
            taji_alpaca::provider(),
            &store,
            SATURDAY + 60,
            &rows,
        )
        .expect("again");
        assert_eq!(fetches.get(), asked, "{again}");
        assert_eq!(again["source"], "cache", "{again}");
        assert_eq!(stamps(&again), [SATURDAY - 600], "{again}");
    }

    /// After one vendor read past the last complete session, a pinned
    /// store-only `earnings` or `corporate_actions` read, or a market
    /// `earnings` week's (Yahoo's calendar), answers the held rows and the
    /// tail, and still does 3601 s on, when the epoch that reads it behind
    /// again has moved; an unpinned one misses.
    #[test]
    fn a_pinned_store_only_read_answers_the_held_span_and_its_tail() {
        use super::super::read::stored;
        let yahoo = taji_yahoo::provider();
        let next = SATURDAY + 10 * DAY;
        let rows = |_: i64, _: i64| -> Result<Vec<Value>, TradingError> {
            Ok(vec![
                json!({ "ts_utc": quarter(1) }),
                json!({ "ts_utc": next }),
            ])
        };
        for (product, market) in [
            (DataProduct::Earnings, false),
            (DataProduct::CorporateActions, false),
            (DataProduct::Earnings, true),
        ] {
            let (_tmp, store) = store();
            let mut asked = ask(product, Some(quarter(2)), Some(SATURDAY + 30 * DAY));
            if market {
                asked.asked = None;
            }
            serve_range(&asked, yahoo, &store, SATURDAY, &rows).expect("the vendor read");
            assert!(held_range(&asked, Some(yahoo), &store).is_none());
            let Some(taji_brokerage::Rows::Native(bodies)) =
                stored(&asked, Some(yahoo), &store).map(|p| p.rows)
            else {
                panic!("{product:?}: no held answer");
            };
            assert_eq!(stamps(&bodies[0]), [quarter(1), next], "{}", bodies[0]);
            assert_eq!(bodies[0]["source"], "cache");
            assert_ne!(
                behind_epoch(product, SATURDAY),
                behind_epoch(product, SATURDAY + 3_601)
            );
            assert!(stored(&asked, Some(yahoo), &store).is_some());
            assert!(stored(&asked, None, &store).is_none());
        }
        assert_eq!(
            behind_epoch(DataProduct::Fundamentals, SATURDAY),
            behind_epoch(DataProduct::Fundamentals, SATURDAY + 3_601)
        );
    }

    /// The quarter `n` back from [`SATURDAY`]'s day.
    fn quarter(n: i64) -> i64 {
        SATURDAY - SATURDAY.rem_euclid(DAY) - n * 91 * DAY
    }

    /// Robinhood's earnings: these quarters whatever the span, the first its
    /// reach.
    fn quarters(rows: &[(i64, &'static str)], asked: i64) -> Result<Value, TradingError> {
        let mut body = json!({
            "rows": rows
                .iter()
                .map(|(ts, eps)| json!({ "ts_utc": ts, "eps_actual": eps }))
                .collect::<Vec<_>>(),
        });
        if asked < rows[0].0 {
            body["reach_utc"] = rows[0].0.into();
        }
        Ok(body)
    }

    /// [`super::serve_range`] over [`quarters`], as [`super::served`] reads a
    /// source's body.
    fn serve_quarters(
        ask: &Unit,
        store: &Store,
        rows: &[(i64, &'static str)],
    ) -> Result<Value, TradingError> {
        let body = run(super::served(
            ask,
            taji_robinhood::provider(),
            store,
            SATURDAY,
            |unit| std::future::ready(quarters(rows, unit.from.unwrap_or_default())),
        ));
        store.settled().expect("landed");
        body
    }

    /// A live read from before Robinhood's reach answers the reachable
    /// quarters and holds their span alone: the head stays uncovered, so a
    /// store-only read of it is no answer, never an empty one.
    #[test]
    fn a_read_before_the_reach_answers_and_holds_the_reachable_quarters() {
        let (_tmp, store) = store();
        let rows = [(quarter(3), "1"), (quarter(2), "1"), (quarter(1), "1")];
        let asked = ask(
            DataProduct::Earnings,
            Some(quarter(5)),
            Some(quarter(1) + DAY),
        );
        let body = serve_quarters(&asked, &store, &rows).expect("the reachable quarters");
        assert_eq!(
            stamps(&body),
            [quarter(3), quarter(2), quarter(1)],
            "{body}"
        );
        let held = store
            .range(&key(&asked, taji_robinhood::provider()))
            .expect("held");
        assert_eq!((held.from_utc, held.to_utc), (quarter(3), quarter(1) + DAY));
        assert!(held_range(&asked, Some(taji_robinhood::provider()), &store).is_none());
        let head = ask(DataProduct::Earnings, Some(quarter(5)), Some(quarter(3)));
        assert!(held_range(&head, Some(taji_robinhood::provider()), &store).is_none());
        assert_eq!(
            uncovered(
                &head,
                taji_robinhood::provider(),
                &grants::Grants::default(),
                &store,
                SATURDAY
            ),
            Some((quarter(5), quarter(3)))
        );
    }

    /// A span wholly before the reach is no answer, for an empty one would say
    /// the vendor lists none there; with rows held in it, they answer.
    #[test]
    fn a_span_wholly_before_the_reach_is_no_source_unless_rows_are_held() {
        let (_tmp, store) = store();
        let old = ask(DataProduct::Earnings, Some(quarter(6)), Some(quarter(4)));
        let rows = [(quarter(3), "1"), (quarter(2), "1"), (quarter(1), "1")];
        let refused = serve_quarters(&old, &store, &rows).expect_err("no answer");
        assert!(
            matches!(&refused, TradingError::NoSource(why) if why.contains("before")),
            "{refused:?}"
        );

        let wide = ask(
            DataProduct::Earnings,
            Some(quarter(5)),
            Some(quarter(2) + DAY),
        );
        serve_quarters(&wide, &store, &rows).expect("held from the third back");
        let moved = [(quarter(2), "1"), (quarter(1), "1")];
        let held = ask(
            DataProduct::Earnings,
            Some(quarter(5)),
            Some(quarter(3) + DAY),
        );
        let body = serve_quarters(&held, &store, &moved).expect("the held quarter");
        assert_eq!(stamps(&body), [quarter(3)], "{body}");
    }

    /// A reach past the held span's end leaves a gap no row can fill: the old
    /// span is forgotten and the reachable one claimed alone, so the gap stays
    /// a miss, never an empty answer.
    #[test]
    fn a_reach_past_the_held_end_claims_no_gap() {
        let (_tmp, store) = store();
        let asked = ask(
            DataProduct::Earnings,
            Some(quarter(8)),
            Some(quarter(1) + DAY),
        );
        let old: Vec<(i64, String)> = [8, 7]
            .map(|n| {
                (
                    quarter(n),
                    json!({ "ts_utc": quarter(n), "eps_actual": "1" }).to_string(),
                )
            })
            .to_vec();
        let key = key(&asked, taji_robinhood::provider());
        store
            .write(
                &key,
                &old,
                (quarter(8), quarter(7) + DAY),
                SATURDAY - 400 * DAY,
            )
            .unwrap();
        store.settled().expect("landed");
        let rows = [(quarter(3), "1"), (quarter(2), "1"), (quarter(1), "1")];
        let body = serve_quarters(&asked, &store, &rows).expect("the reachable quarters");
        let gap = ask(
            DataProduct::Earnings,
            Some(quarter(7) + DAY),
            Some(quarter(3)),
        );
        assert!(
            held_range(&gap, Some(taji_robinhood::provider()), &store).is_none(),
            "the gap is held"
        );
        assert_eq!(
            uncovered(
                &gap,
                taji_robinhood::provider(),
                &grants::Grants::default(),
                &store,
                SATURDAY
            ),
            Some((quarter(7) + DAY, quarter(3)))
        );
        assert_eq!(
            stamps(&body),
            [quarter(3), quarter(2), quarter(1)],
            "{body}"
        );
        let held = store.range(&key).expect("held");
        assert_eq!((held.from_utc, held.to_utc), (quarter(3), quarter(1) + DAY));
    }

    /// A quarter restated once the reach has moved past the held start
    /// refetches from the reach, forgets the span and rewrites it.
    #[test]
    fn a_restated_quarter_past_the_reach_refetches_and_rewrites() {
        let (_tmp, store) = store();
        let asked = ask(
            DataProduct::Earnings,
            Some(quarter(2)),
            Some(quarter(1) + DAY),
        );
        let old: Vec<(i64, String)> = [4, 3, 2]
            .map(|n| {
                (
                    quarter(n),
                    json!({ "ts_utc": quarter(n), "eps_actual": "1" }).to_string(),
                )
            })
            .to_vec();
        let key = key(&asked, taji_robinhood::provider());
        store
            .write(
                &key,
                &old,
                (quarter(4), quarter(2) + DAY),
                SATURDAY - 30 * DAY,
            )
            .unwrap();
        store.settled().expect("landed");
        let rows = [(quarter(3), "1"), (quarter(2), "1.10"), (quarter(1), "1")];
        let body = serve_quarters(&asked, &store, &rows).expect("refetched");
        assert_eq!(stamps(&body), [quarter(2), quarter(1)], "{body}");
        assert_eq!(body["rows"][0]["eps_actual"], "1.10", "{body}");
        let held = store.range(&key).expect("held");
        assert_eq!((held.from_utc, held.to_utc), (quarter(3), quarter(1) + DAY));
        let stored: Vec<i64> = store
            .load(&key, held.from_utc, held.to_utc)
            .unwrap()
            .into_iter()
            .map(|(ts, _)| ts)
            .collect();
        assert_eq!(stored, [quarter(3), quarter(2), quarter(1)]);
    }

    #[test]
    fn a_range_ask_past_the_stored_span_fetches_the_tail_alone_and_answers_both() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let first = ask(DataProduct::News, Some(start), Some(start + 5 * DAY));
        let body = serve_range(
            &first,
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &vendor(&log, None),
        )
        .expect("first");
        assert_eq!(body["source"], "alpaca");
        assert_eq!(stamps(&body).len(), 5);

        let again = serve_range(
            &first,
            taji_alpaca::provider(),
            &store,
            SATURDAY + 60,
            &vendor(&log, None),
        )
        .expect("again");
        assert_eq!(again["source"], "cache", "{again}");
        assert_eq!(again["fetched_at_utc"], SATURDAY);
        assert_eq!(log.borrow().len(), 1, "a covered ask asks no vendor");

        let wider = ask(DataProduct::News, Some(start), Some(start + 6 * DAY));
        let body = serve_range(
            &wider,
            taji_alpaca::provider(),
            &store,
            SATURDAY + 120,
            &vendor(&log, None),
        )
        .expect("wider");
        assert_eq!(
            log.borrow()[1],
            (start + 4 * DAY, start + 6 * DAY),
            "one narrowed request: the new day and one day of overlap"
        );
        assert_eq!(
            stamps(&body),
            (0..6).map(|d| start + d * DAY).collect::<Vec<_>>()
        );
        let held = store
            .range(&key(&wider, taji_alpaca::provider()))
            .expect("held");
        assert_eq!((held.from_utc, held.to_utc), (start, start + 6 * DAY));
        assert_eq!(
            store
                .load(
                    &key(&wider, taji_alpaca::provider()),
                    start,
                    start + 6 * DAY
                )
                .expect("rows")
                .len(),
            6,
            "equal overlap rows are one union"
        );
    }

    #[test]
    fn an_altered_overlap_row_replaces_the_whole_span() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let first = ask(DataProduct::News, Some(start), Some(start + 5 * DAY));
        serve_range(
            &first,
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &vendor(&log, None),
        )
        .expect("first");

        let wider = ask(DataProduct::News, Some(start), Some(start + 6 * DAY));
        let restated = start + 4 * DAY;
        let body = serve_range(
            &wider,
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &vendor(&log, Some(restated)),
        )
        .expect("restated");
        assert_eq!(
            log.borrow().last(),
            Some(&(start, start + 6 * DAY)),
            "the whole span is asked again"
        );
        let rows = store
            .load(
                &key(&wider, taji_alpaca::provider()),
                start,
                start + 6 * DAY,
            )
            .expect("rows");
        assert_eq!(rows.len(), 6, "replaced, not a union of both stories");
        assert!(
            rows.iter()
                .any(|(ts, row)| *ts == restated && row.contains("restated"))
        );
        assert_eq!(stamps(&body).len(), 6);
    }

    /// A metered provider's restated overlap forgets the held rows and is
    /// `fetch_first` over the whole span, never a refetch.
    #[test]
    fn a_metered_restatement_is_fetch_first() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let first = ask(DataProduct::News, Some(start), Some(start + 5 * DAY));
        serve_range(
            &first,
            taji_databento::provider(),
            &store,
            SATURDAY,
            &vendor(&log, None),
        )
        .expect("first");

        let wider = ask(DataProduct::News, Some(start), Some(start + 6 * DAY));
        let refused = serve_range(
            &wider,
            taji_databento::provider(),
            &store,
            SATURDAY,
            &vendor(&log, Some(start + 4 * DAY)),
        );
        assert!(
            matches!(
                refused,
                Err(TradingError::FetchFirst { provider, from, to })
                    if provider == taji_databento::provider() && (from, to) == (start, start + 6 * DAY)
            ),
            "{refused:?}"
        );
        assert_eq!(log.borrow().len(), 2, "no whole-span refetch");
        assert_eq!(
            uncovered(
                &wider,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                i64::MAX
            ),
            Some((start, start + 6 * DAY))
        );
    }

    /// A row published late inside the overlap, every held row restated as
    /// held, is joined from the tail's own fetch: nothing is refetched or
    /// forgotten, metered or not.
    #[test]
    fn a_late_row_in_the_overlap_joins_without_a_refetch() {
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let late = start + 4 * DAY + 3_600;
        for provider in [taji_databento::provider(), taji_alpaca::provider()] {
            let (_tmp, store) = store();
            let log = std::cell::RefCell::new(Vec::new());
            let first = ask(DataProduct::News, Some(start), Some(start + 5 * DAY));
            serve_range(&first, provider, &store, SATURDAY, &vendor(&log, None)).expect("first");
            let wider = ask(DataProduct::News, Some(start), Some(start + 6 * DAY));
            let with_late = |from, to| -> Result<Vec<Value>, TradingError> {
                let mut rows = vendor(&log, None)(from, to)?;
                rows.push(json!({ "ts_utc": late, "headline": "late" }));
                Ok(rows)
            };
            let body = serve_range(&wider, provider, &store, SATURDAY, &with_late)
                .unwrap_or_else(|e| panic!("{provider:?}: {e:?}"));
            assert_eq!(log.borrow().len(), 2, "{provider:?}: no whole-span refetch");
            assert!(stamps(&body).contains(&late), "{body}");
            let rows = store
                .load(&key(&wider, provider), start, start + 6 * DAY)
                .expect("rows");
            assert_eq!(rows.len(), 7, "{provider:?}: the six held and the late one");
        }
    }

    #[test]
    fn rows_inside_the_running_session_are_answered_and_not_written() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let midnight = TUESDAY_RTH - TUESDAY_RTH.rem_euclid(DAY);
        let asked = ask(
            DataProduct::News,
            Some(midnight - 3 * DAY),
            Some(TUESDAY_RTH),
        );
        let body = serve_range(
            &asked,
            taji_alpaca::provider(),
            &store,
            TUESDAY_RTH,
            &vendor(&log, None),
        )
        .expect("answered");
        assert_eq!(
            stamps(&body).last(),
            Some(&midnight),
            "today's row is answered"
        );
        let held = store
            .range(&key(&asked, taji_alpaca::provider()))
            .expect("held");
        assert_eq!(
            held.to_utc, midnight,
            "the span stops at the running session"
        );
        assert!(
            store
                .load(&key(&asked, taji_alpaca::provider()), i64::MIN, i64::MAX)
                .expect("rows")
                .iter()
                .all(|(ts, _)| *ts < midnight)
        );
    }

    #[test]
    fn a_vendor_refusal_on_a_partial_hit_answers_what_is_held() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        serve_range(
            &ask(DataProduct::News, Some(start), Some(start + 2 * DAY)),
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &vendor(&log, None),
        )
        .expect("first");
        let body = serve_range(
            &ask(DataProduct::News, Some(start), Some(start + 3 * DAY)),
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &|_, _| Err(TradingError::Vendor("429".into())),
        )
        .expect("the held part");
        assert_eq!(body["source"], "cache");
        assert_eq!(stamps(&body).len(), 2);
        assert!(
            body["error"].as_str().is_some_and(|e| e.contains("429")),
            "{body}"
        );
    }

    /// A now answer past its bound is asked again and appended: the history
    /// holds both, each at its fetch instant.
    #[test]
    fn a_now_answer_past_its_bound_appends_a_second_row() {
        let (_tmp, store) = store();
        let ask = Unit {
            class: InstrumentClass::Future,
            asked: Some("future:MNQZ26".parse().unwrap()),
            ..ask(DataProduct::Instrument, None, None)
        };
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({"rows": [{"symbol": "MNQZ26", "n": calls.get()}]}))
        };
        let (t1, t2) = (TUESDAY_RTH, TUESDAY_RTH + 3_600);
        serve_now(&ask, taji_tradestation::provider(), &store, t1, &fetch).expect("first");
        let held = serve_now(&ask, taji_tradestation::provider(), &store, t1 + 60, &fetch)
            .expect("reused");
        assert_eq!(held["source"], "cache");
        let again =
            serve_now(&ask, taji_tradestation::provider(), &store, t2, &fetch).expect("past 300 s");
        assert_eq!(again["source"], "tradestation");
        assert_eq!(calls.get(), 2);
        let key = key(&ask, taji_tradestation::provider());
        let first = store.newest(&key, t1).expect("the first row");
        assert_eq!((first.0, first.1["rows"][0]["n"].clone()), (t1, json!(1)));
        assert_eq!(store.newest(&key, t2).map(|(at, _)| at), Some(t2));
    }

    /// A Yahoo news answer at `to` = T is the key of the same read a minute
    /// on (a news key holds no `to`): it answers store-first and is reused;
    /// a read whose `to` is before T is served neither.
    #[test]
    fn a_news_answer_answers_a_minute_on_but_never_before_it() {
        use super::super::read::stored;
        let (_tmp, store) = store();
        let t = TUESDAY_RTH;
        let at = |to: i64| ask(DataProduct::News, Some(t - 7 * DAY), Some(to));
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [] }))
        };
        serve_now(&at(t), taji_yahoo::provider(), &store, t, &fetch).expect("first");
        assert!(stored(&at(t + 60), Some(taji_yahoo::provider()), &store).is_some());
        let held =
            serve_now(&at(t + 60), taji_yahoo::provider(), &store, t + 60, &fetch).expect("reused");
        assert_eq!(held["source"], "cache");
        assert_eq!(calls.get(), 1);
        assert!(stored(&at(t - 120), Some(taji_yahoo::provider()), &store).is_none());
        let past =
            serve_now(&at(t - 120), taji_yahoo::provider(), &store, t + 60, &fetch).expect("asked");
        assert_eq!(past["source"], "yahoo");
        assert_eq!(calls.get(), 2);
    }

    /// A now answer's bound runs from its answer, not its ask: a vendor slower
    /// than a second (IB's chain frame after hours) is stamped when it
    /// lands, so it is reused a bound past that.
    #[tokio::test(start_paused = true)]
    async fn a_slow_now_answer_is_stamped_when_it_arrives() {
        let (_tmp, store) = store();
        let fetch = || async {
            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
            Ok(json!({ "symbol": "AAPL", "contracts": [] }))
        };
        let chains = ask(DataProduct::Chains, None, None);
        let first = super::serve_now(&chains, taji_alpaca::provider(), &store, SATURDAY, fetch)
            .await
            .expect("first");
        assert_eq!(first["fetched_at_utc"], SATURDAY + 1);
        store.settled().expect("landed");
        let held = super::serve_now(
            &chains,
            taji_alpaca::provider(),
            &store,
            SATURDAY + 5,
            || async { unreachable!("reused 5 s from its landing") },
        )
        .await
        .expect("held");
        assert_eq!(held["source"], "cache");
    }

    /// Two chain reads at once, the writer busy: the second waits out the
    /// first's fetch, finds its answer still queued and asks the vendor again;
    /// once it lands, a third read is served it.
    #[tokio::test(start_paused = true)]
    async fn a_now_read_beside_a_queued_answer_fetches_again() {
        let (_tmp, store) = store();
        let release = crate::hub::fake::hold_writer(&store);
        let calls = &std::sync::atomic::AtomicUsize::new(0);
        let fetch = move || async move {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            Ok(json!({ "symbol": "AAPL", "contracts": [] }))
        };
        let chains = ask(DataProduct::Chains, None, None);
        let (a, b) = tokio::join!(
            super::serve_now(&chains, taji_alpaca::provider(), &store, SATURDAY, fetch),
            super::serve_now(&chains, taji_alpaca::provider(), &store, SATURDAY, fetch),
        );
        let sources = [a, b].map(|body| body.expect("an answer")["source"].clone());
        assert_eq!(sources, [json!("alpaca"), json!("alpaca")]);
        drop(release);
        store.settled().expect("landed");
        let held =
            super::serve_now(&chains, taji_alpaca::provider(), &store, SATURDAY, fetch).await;
        assert_eq!(held.expect("an answer")["source"], "cache");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// Two news reads of one span at once, the writer busy: the second waits
    /// out the first's fetch, finds its rows still queued and asks the vendor
    /// again; once they land, a third read is served them.
    #[tokio::test(start_paused = true)]
    async fn a_range_read_beside_a_queued_write_fetches_again() {
        let (_tmp, store) = store();
        let release = crate::hub::fake::hold_writer(&store);
        let calls = &std::sync::atomic::AtomicUsize::new(0);
        let fetch = move |from: i64, to: i64| async move {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let first = from + (DAY - from.rem_euclid(DAY)) % DAY;
            Ok((
                (first..to)
                    .step_by(86_400)
                    .map(|ts| json!({ "ts_utc": ts, "headline": format!("news {ts}") }))
                    .collect(),
                None,
            ))
        };
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let news = ask(DataProduct::News, Some(start), Some(start + 5 * DAY));
        let (a, b) = tokio::join!(
            super::serve_range(&news, taji_alpaca::provider(), &store, SATURDAY, fetch),
            super::serve_range(&news, taji_alpaca::provider(), &store, SATURDAY, fetch),
        );
        let sources = [a, b].map(|body| body.expect("an answer")["source"].clone());
        assert_eq!(sources, [json!("alpaca"), json!("alpaca")]);
        drop(release);
        store.settled().expect("landed");
        let held =
            super::serve_range(&news, taji_alpaca::provider(), &store, SATURDAY, fetch).await;
        assert_eq!(held.expect("an answer")["source"], "cache");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// Two overlapping news spans at once, the writer busy: the later waits
    /// out the earlier's fetch and, its rows still queued, asks its whole span.
    #[tokio::test(start_paused = true)]
    async fn overlapping_range_reads_beside_a_queued_write_ask_their_whole_spans() {
        let (_tmp, store) = store();
        let release = crate::hub::fake::hold_writer(&store);
        let asked = &std::sync::Mutex::new(Vec::new());
        let fetch = move |from: i64, to: i64| async move {
            asked.lock().unwrap().push((from, to));
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let first = from + (DAY - from.rem_euclid(DAY)) % DAY;
            Ok((
                (first..to)
                    .step_by(86_400)
                    .map(|ts| json!({ "ts_utc": ts, "headline": format!("news {ts}") }))
                    .collect(),
                None,
            ))
        };
        let start = SATURDAY - 20 * DAY - SATURDAY.rem_euclid(DAY);
        let early = ask(DataProduct::News, Some(start), Some(start + 10 * DAY));
        let late = ask(
            DataProduct::News,
            Some(start + 5 * DAY),
            Some(start + 15 * DAY),
        );
        let (a, b) = tokio::join!(
            super::serve_range(&early, taji_alpaca::provider(), &store, SATURDAY, fetch),
            async {
                // Enters while the early span is being fetched.
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                super::serve_range(&late, taji_alpaca::provider(), &store, SATURDAY, fetch).await
            },
        );
        assert_eq!(
            *asked.lock().unwrap(),
            [
                (start, start + 10 * DAY),
                (start + 5 * DAY, start + 15 * DAY)
            ]
        );
        for body in [a, b] {
            assert_eq!(stamps(&body.expect("an answer")).len(), 10);
        }
        drop(release);
    }

    /// A search is asked again five minutes on, so a same-day listing is found.
    #[test]
    fn a_search_is_reused_five_minutes() {
        let reused = |after: i64| {
            reusable(
                taji_alpaca::provider(),
                DataProduct::Search,
                SATURDAY,
                SATURDAY + after,
            )
        };
        assert!(reused(299));
        assert!(!reused(301));
    }

    /// A roll's `instrument` is reused to its next Globex open, Sunday 18:00
    /// ET from a Saturday, not five minutes.
    #[test]
    fn a_rolls_instrument_is_reused_to_the_next_globex_open() {
        let roll = Unit {
            class: InstrumentClass::Future,
            asked: Some("continuous:@NQ".parse().unwrap()),
            ..ask(DataProduct::Instrument, None, None)
        };
        let opens = SATURDAY + 34 * 3_600;
        assert_eq!(next_open(InstrumentClass::Future, SATURDAY), opens);
        let (_tmp, store) = store();
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [{ "symbol": "@NQ", "trades_as": "future:NQZ26" }] }))
        };
        for now in [SATURDAY, opens - 1, opens] {
            serve_now(&roll, taji_tradestation::provider(), &store, now, &fetch).expect("stated");
        }
        assert_eq!(calls.get(), 2, "asked again at the open");
    }

    #[test]
    fn a_now_answer_is_reused_inside_its_bound_and_fetched_past_it() {
        let (_tmp, store) = store();
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "symbol": "AAPL", "contracts": calls.get() }))
        };
        let chains = ask(DataProduct::Chains, None, None);
        let first =
            serve_now(&chains, taji_alpaca::provider(), &store, SATURDAY, &fetch).expect("first");
        assert_eq!(first["source"], "alpaca");
        let held = serve_now(
            &chains,
            taji_alpaca::provider(),
            &store,
            SATURDAY + 4,
            &fetch,
        )
        .expect("held");
        assert_eq!(held["source"], "cache");
        assert_eq!(held["fetched_at_utc"], SATURDAY);
        assert_eq!(calls.get(), 1);
        let stale = serve_now(
            &chains,
            taji_alpaca::provider(),
            &store,
            SATURDAY + 5,
            &fetch,
        )
        .expect("stale");
        assert_eq!(stale["source"], "alpaca", "past its bound is not reused");
        let forced = Unit {
            refresh: true,
            ..chains
        };
        serve_now(
            &forced,
            taji_alpaca::provider(),
            &store,
            SATURDAY + 6,
            &fetch,
        )
        .expect("refresh");
        assert_eq!(calls.get(), 3, "refresh asks the vendor inside the bound");
    }

    #[test]
    fn a_quote_now_is_read_off_the_vendor_every_time() {
        let (_tmp, store) = store();
        let calls = std::cell::Cell::new(0);
        let read = |_: &Unit| {
            calls.set(calls.get() + 1);
            Ok(json!({ "symbol": "AAPL", "bid": calls.get() }))
        };
        let quotes = ask(DataProduct::Quotes, None, None);
        for now in [SATURDAY, SATURDAY + 1] {
            let body =
                serve_read(&quotes, taji_alpaca::provider(), &store, now, &read).expect("a quote");
            assert_eq!(body["source"], "alpaca");
        }
        assert_eq!(calls.get(), 2);
        assert_eq!(
            store.newest(&key(&quotes, taji_alpaca::provider()), i64::MAX),
            None
        );
    }

    /// A book is read through: a Databento `depth` span and a Robinhood book
    /// each reach the vendor on every read, and nothing is stored.
    #[test]
    fn a_book_is_read_through_and_never_stored() {
        let (_tmp, store) = store();
        let rh = taji_robinhood::provider();
        let span = ask(DataProduct::Depth, Some(SATURDAY - 60), Some(SATURDAY));
        let book = ask(DataProduct::Depth, None, None);
        for (asked, provider) in [(&span, taji_databento::provider()), (&book, rh)] {
            let calls = std::cell::Cell::new(0);
            let read = |_: &Unit| {
                calls.set(calls.get() + 1);
                Ok(json!({ "symbol": "AAPL", "bids": [],
                    "rows": [{ "ts_utc": SATURDAY - 30, "bid": "1" }] }))
            };
            assert_eq!(kept(asked, provider), Kept::Through);
            for _ in 0..2 {
                let body = serve_read(asked, provider, &store, SATURDAY, &read).expect("a book");
                assert_eq!(body["source"], provider.wire(), "{body}");
            }
            assert_eq!(calls.get(), 2, "{provider:?}");
            let key = key(asked, provider);
            assert_eq!(store.range(&key), None);
            assert_eq!(store.newest(&key, i64::MAX), None);
        }
        assert!(super::super::store::list(&store.root).is_empty());
    }

    /// A `filings` text search reaches EDGAR on every read, a span or none,
    /// its body whole and cut to `limit`, and is never stored; the index is.
    #[test]
    fn a_filings_text_search_is_never_stored() {
        let (_tmp, store) = store();
        let calls = std::cell::Cell::new(0);
        let read = |_: &Unit| {
            calls.set(calls.get() + 1);
            Ok(json!({ "symbol": null, "text": "tariff", "total": 9,
                "rows": [{ "accession": "a" }, { "accession": "b" }] }))
        };
        let mut span = ask(
            DataProduct::Filings,
            Some(SATURDAY - 86_400),
            Some(SATURDAY),
        );
        span.words.insert("text".into(), "tariff".into());
        span.limit = Some(1);
        let mut now = ask(DataProduct::Filings, None, None);
        now.words.insert("text".into(), "tariff".into());
        for asked in [&span, &now] {
            assert_eq!(kept(asked, taji_edgar::provider()), Kept::Through);
            let body =
                serve_read(asked, taji_edgar::provider(), &store, SATURDAY, &read).expect("hits");
            assert_eq!(body["total"], 9);
            assert_eq!(
                body["rows"].as_array().unwrap().len(),
                asked.limit.unwrap_or(2)
            );
        }
        assert_eq!(calls.get(), 2);
        assert!(super::super::store::list(&store.root).is_empty());
        let index = ask(DataProduct::Filings, None, None);
        assert_eq!(kept(&index, taji_edgar::provider()), Kept::Now);
    }

    /// A read-through vendor answering after 5 s, its call count, and whether
    /// it refuses.
    fn slow_vendor<'a>(
        calls: &'a AtomicUsize,
        refuse: &'a AtomicBool,
    ) -> impl Fn(Unit) -> futures_util::future::LocalBoxFuture<'a, Result<Value, TradingError>> + Copy
    {
        move |ask: Unit| {
            Box::pin(async move {
                let n = calls.fetch_add(1, SeqCst) + 1;
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                if refuse.load(SeqCst) {
                    return Err(TradingError::RateLimited {
                        retry_after_ms: 1_000,
                    });
                }
                let from = ask.from.unwrap_or(SATURDAY);
                Ok(
                    json!({ "symbol": "AAPL", "bids": [{ "price": "1", "n": n }],
                    "rows": [{ "ts_init": (from * 1_000_000_000).to_string(), "n": n }] }),
                )
            })
        }
    }

    /// Two Robinhood book reads at once make one vendor call and answer
    /// alike, a refusal alike too; nothing is stored.
    #[tokio::test(start_paused = true)]
    async fn concurrent_books_share_one_call() {
        let (_tmp, store) = store();
        let (calls, refuse) = (AtomicUsize::new(0), AtomicBool::new(false));
        let read = slow_vendor(&calls, &refuse);
        let (rh, book) = (
            taji_robinhood::provider(),
            ask(DataProduct::Depth, None, None),
        );
        let (a, b) = tokio::join!(
            super::serve_read(&book, rh, &store, SATURDAY, read),
            super::serve_read(&book, rh, &store, SATURDAY, read),
        );
        assert_eq!(a.expect("a book"), b.expect("a book"));
        assert_eq!(calls.load(SeqCst), 1);
        refuse.store(true, SeqCst);
        let (a, b) = tokio::join!(
            super::serve_read(&book, rh, &store, SATURDAY, read),
            super::serve_read(&book, rh, &store, SATURDAY, read),
        );
        for refused in [a, b] {
            assert!(
                matches!(
                    refused,
                    Err(TradingError::RateLimited {
                        retry_after_ms: 1_000
                    })
                ),
                "{refused:?}"
            );
        }
        assert_eq!(calls.load(SeqCst), 2);
        assert!(super::super::store::list(&store.root).is_empty());
    }

    /// A book read after another landed calls again: nothing is reused.
    #[tokio::test(start_paused = true)]
    async fn sequential_books_call_twice() {
        let (_tmp, store) = store();
        let (calls, refuse) = (AtomicUsize::new(0), AtomicBool::new(false));
        let read = slow_vendor(&calls, &refuse);
        let book = ask(DataProduct::Depth, None, None);
        for _ in 0..2 {
            super::serve_read(&book, taji_robinhood::provider(), &store, SATURDAY, read)
                .await
                .expect("a book");
        }
        assert_eq!(calls.load(SeqCst), 2);
    }

    /// Two Databento trade reads of one span at once make one vendor call.
    #[tokio::test(start_paused = true)]
    async fn concurrent_trade_spans_share_one_call() {
        let (_tmp, store) = store();
        let (calls, refuse) = (AtomicUsize::new(0), AtomicBool::new(false));
        let read = slow_vendor(&calls, &refuse);
        let span = ask(DataProduct::Trades, Some(SATURDAY - 60), Some(SATURDAY));
        let (a, b) = tokio::join!(
            super::serve_read(&span, taji_databento::provider(), &store, SATURDAY, read),
            super::serve_read(&span, taji_databento::provider(), &store, SATURDAY, read),
        );
        assert_eq!(a.expect("the ticks"), b.expect("the ticks"));
        assert_eq!(calls.load(SeqCst), 1);
        assert!(super::super::store::list(&store.root).is_empty());
    }

    /// Two Databento trade reads of different spans at once call twice.
    #[tokio::test(start_paused = true)]
    async fn concurrent_different_spans_call_twice() {
        let (_tmp, store) = store();
        let (calls, refuse) = (AtomicUsize::new(0), AtomicBool::new(false));
        let read = slow_vendor(&calls, &refuse);
        let early = ask(
            DataProduct::Trades,
            Some(SATURDAY - 120),
            Some(SATURDAY - 60),
        );
        let late = ask(DataProduct::Trades, Some(SATURDAY - 60), Some(SATURDAY));
        let (a, b) = tokio::join!(
            super::serve_read(&early, taji_databento::provider(), &store, SATURDAY, read),
            super::serve_read(&late, taji_databento::provider(), &store, SATURDAY, read),
        );
        assert_ne!(a.expect("the ticks"), b.expect("the ticks"));
        assert_eq!(calls.load(SeqCst), 2);
    }

    /// An `instrument` span on a metered provider, asked before the bell, is
    /// reused until the session opens, then asked again.
    #[test]
    fn a_metered_span_is_reused_until_the_next_open() {
        let (_tmp, store) = store();
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [] }))
        };
        let premarket = TUESDAY_RTH - 3 * 3_600;
        let today = ask(
            DataProduct::Instrument,
            Some(premarket - DAY),
            Some(premarket),
        );
        serve_now(
            &today,
            taji_databento::provider(),
            &store,
            premarket,
            &fetch,
        )
        .expect("first");
        let held = serve_now(
            &today,
            taji_databento::provider(),
            &store,
            premarket + 600,
            &fetch,
        )
        .expect("held");
        assert_eq!(held["source"], "cache");
        let again = serve_now(
            &today,
            taji_databento::provider(),
            &store,
            TUESDAY_RTH,
            &fetch,
        )
        .expect("again");
        assert_eq!(again["source"], "databento", "the session opened since");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_metered_provider_names_the_span_it_would_buy() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let news = ask(DataProduct::News, Some(start), Some(start + 5 * DAY));
        assert_eq!(
            uncovered(
                &news,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                i64::MAX
            ),
            Some((start, start + 5 * DAY))
        );
        serve_range(
            &news,
            taji_databento::provider(),
            &store,
            SATURDAY,
            &vendor(&log, None),
        )
        .expect("bought");
        assert_eq!(
            uncovered(
                &news,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                i64::MAX
            ),
            None
        );
        let wider = ask(DataProduct::News, Some(start), Some(start + 7 * DAY));
        assert_eq!(
            uncovered(
                &wider,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                i64::MAX
            ),
            Some((start + 5 * DAY, start + 7 * DAY))
        );
        assert!(metered(taji_databento::provider()) && !metered(taji_alpaca::provider()));
        assert_eq!(
            basis(Some(taji_databento::provider())),
            Adjustment::Raw,
            "what fetch stores"
        );
        assert_eq!(
            basis(Some(taji_alpaca::provider())),
            Adjustment::SplitSpinoff
        );
        assert_eq!(basis(None), Adjustment::SplitSpinoff);
        assert_eq!(
            uncovered(
                &ask(DataProduct::Quotes, None, None),
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                i64::MAX
            ),
            None
        );
    }

    /// A metered now ask is unpaid while a reusable answer is stored:
    /// Databento's chain is reused hours later in the session, not a free
    /// provider's five seconds, and bought again once the next session opens.
    #[test]
    fn a_metered_chain_is_reused_the_session_and_refetched_after_the_next_open() {
        let (_tmp, store) = store();
        let chains = Unit {
            class: Opt,
            words: BTreeMap::from([("expiry".to_string(), "2026-10-16".to_string())]),
            ..ask(DataProduct::Chains, None, None)
        };
        let now = TUESDAY_RTH;
        assert_eq!(
            unpaid(
                &chains,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                now
            ),
            Some(taji_plugin::vendor::read::point_span(&chains, now))
        );
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [] }))
        };
        serve_now(&chains, taji_databento::provider(), &store, now, &fetch).expect("bought");
        let hours = now + 5 * 3_600;
        assert_eq!(
            unpaid(
                &chains,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                hours
            ),
            None
        );
        let forced = Unit {
            refresh: true,
            ..chains.clone()
        };
        assert!(
            unpaid(
                &forced,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                hours
            )
            .is_some()
        );
        let held =
            serve_now(&chains, taji_databento::provider(), &store, hours, &fetch).expect("held");
        assert_eq!(held["source"], "cache");
        assert_eq!(
            would_serve(
                &chains,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                hours
            ),
            Source::Store
        );
        assert!(
            unpaid(
                &chains,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                now + DAY
            )
            .is_some(),
            "a session opened since"
        );
        let next = serve_now(
            &chains,
            taji_databento::provider(),
            &store,
            now + DAY,
            &fetch,
        )
        .expect("again");
        assert_eq!(next["source"], "databento");
        assert_eq!(calls.get(), 2);
        assert!(
            serve_now(
                &chains,
                taji_alpaca::provider(),
                &store,
                now + DAY + 5,
                &fetch
            )
            .is_ok()
                && calls.get() == 3,
            "a free provider's chain is its own history"
        );
    }

    /// Databento's `instrument` is unbilled symbology: with nothing held it is
    /// no `fetch_first`, and two spans never share a history.
    #[test]
    fn an_instrument_ask_is_unbilled_and_keyed_by_its_span() {
        let (_tmp, store) = store();
        let month = Unit {
            class: InstrumentClass::Future,
            asked: Some("continuous:ES.C.0".parse().unwrap()),
            ..ask(
                DataProduct::Instrument,
                Some(SATURDAY - 30 * DAY),
                Some(SATURDAY),
            )
        };
        assert_eq!(
            unpaid(
                &month,
                taji_databento::provider(),
                &grants::Grants::default(),
                &store,
                SATURDAY
            ),
            None
        );
        let week = Unit {
            from: Some(SATURDAY - 7 * DAY),
            ..month.clone()
        };
        assert_eq!(
            asked(&month),
            format!("from={}&to={SATURDAY}", SATURDAY - 30 * DAY)
        );
        assert_ne!(
            key(&month, taji_databento::provider()),
            key(&week, taji_databento::provider())
        );
        // The router's read (`hub::instrument`) is keyed by its symbol alone.
        let router = Unit {
            words: BTreeMap::new(),
            ..ask(DataProduct::Instrument, None, None)
        };
        assert_eq!(asked(&router), "");
        assert_eq!(
            super::super::store::product_id(&key(&router, taji_databento::provider())),
            "instrument:databento:equity:AAPL:regular?"
        );
    }

    /// A Massive `instrument` read at a past `to` is history the vendor holds:
    /// it is asked, and its past is never appended to the now history.
    #[test]
    fn a_past_read_on_a_history_provider_reaches_the_vendor_unwritten() {
        let (_tmp, store) = store();
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [{ "symbol": "AAPL" }] }))
        };
        let past = ask(DataProduct::Instrument, None, Some(SATURDAY - DAY));
        let body = serve_now(&past, taji_massive::provider(), &store, SATURDAY, &fetch)
            .expect("the vendor's past");
        assert_eq!(body["source"], "massive");
        let again = serve_now(&past, taji_massive::provider(), &store, SATURDAY, &fetch)
            .expect("asked again");
        assert_eq!(again["source"], "massive");
        assert_eq!(calls.get(), 2);
        assert_eq!(
            store.newest(&key(&past, taji_massive::provider()), i64::MAX),
            None
        );
    }

    /// A past `at` on the IPO calendar is refused on every provider, the
    /// vendor never asked: an offering is known when first fetched.
    #[test]
    fn a_past_ipo_calendar_is_refused() {
        let (_tmp, store) = store();
        let end = SATURDAY - DAY;
        let span = ask(DataProduct::Ipos, Some(end - DAY), Some(end));
        let never = || unreachable!("a now-only past asks no vendor");
        for provider in [taji_massive::provider(), taji_yahoo::provider()] {
            let refused =
                serve_now(&span, provider, &store, SATURDAY, &never).expect_err("none stored");
            assert!(
                refused
                    .to_string()
                    .contains(&now_only_why(DataProduct::Ipos, provider, end)),
                "{refused}"
            );
        }
    }

    /// Robinhood's news is the Legend window's latest stories: a past `to` or span is the store's alone, refused
    /// with nothing stored by then, never today's stories.
    #[test]
    fn robinhoods_news_at_a_past_time_is_refused() {
        let (_tmp, store) = store();
        let rh = taji_robinhood::provider();
        let end = SATURDAY - DAY;
        let never = || unreachable!("a now-only past asks no vendor");
        for past in [
            ask(DataProduct::News, None, Some(end)),
            ask(DataProduct::News, Some(end - DAY), Some(end)),
        ] {
            let refused = serve_now(&past, rh, &store, SATURDAY, &never).expect_err("none stored");
            assert!(
                refused
                    .to_string()
                    .contains(&now_only_why(DataProduct::News, rh, end)),
                "{refused}"
            );
        }
    }

    /// A past span on a now-only provider (IBKR's next dividend) is the
    /// store's alone: refused with nothing stored by its end, answered off
    /// what was; the vendor is never asked.
    #[test]
    fn a_now_only_past_span_answers_the_store_or_refuses() {
        let (_tmp, store) = store();
        let ibkr = taji_ibkr::provider();
        let end = SATURDAY - DAY;
        let span = ask(DataProduct::CorporateActions, Some(end - DAY), Some(end));
        let never = || unreachable!("a now-only past asks no vendor");
        let refused = serve_now(&span, ibkr, &store, SATURDAY, &never).expect_err("none stored");
        assert!(
            refused
                .to_string()
                .contains(&now_only_why(DataProduct::CorporateActions, ibkr, end)),
            "{refused}"
        );
        assert_eq!(
            unpaid(&span, ibkr, &grants::Grants::default(), &store, SATURDAY),
            None
        );
        store
            .append(&key(&span, ibkr), end - 10, &json!({ "rows": [] }))
            .expect("stored");
        store.settled().expect("landed");
        let body = serve_now(&span, ibkr, &store, SATURDAY, &never).expect("stored by then");
        assert_eq!(
            (body["source"].clone(), body["fetched_at_utc"].clone()),
            (json!("cache"), json!(end - 10))
        );
        assert_eq!(
            would_serve(&span, ibkr, &grants::Grants::default(), &store, SATURDAY),
            Source::Store
        );
    }

    /// A Databento `statistics` span stays a stored range.
    #[test]
    fn a_databento_statistics_span_stays_a_held_range() {
        let (_tmp, store) = store();
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let stats = ask(DataProduct::Statistics, Some(start), Some(start + 3 * DAY));
        assert_eq!(kept(&stats, taji_databento::provider()), Kept::Range);
        let read = |asked: &Unit| {
            let (from, to) = (asked.from.expect("a span"), asked.to.expect("a span"));
            Ok(json!({ "rows": (from..to).step_by(86_400)
                .map(|ts| json!({ "ts_utc": ts, "stat": "settlement" }))
                .collect::<Vec<_>>() }))
        };
        serve_read(&stats, taji_databento::provider(), &store, SATURDAY, &read).expect("bought");
        let key = key(&stats, taji_databento::provider());
        assert_eq!(key.asked, None);
        assert_eq!(
            store.range(&key).map(|h| (h.from_utc, h.to_utc)),
            Some((start, start + 3 * DAY))
        );
        let held = serve_read(
            &stats,
            taji_databento::provider(),
            &store,
            SATURDAY,
            &|_| unreachable!("a held range asks no vendor"),
        )
        .expect("held");
        assert_eq!(held["source"], "cache");
    }

    /// An IBKR `statistics` span is a now ask filed under its span: asked
    /// twice inside 300 s it reaches the vendor once.
    #[test]
    fn an_ibkr_statistics_span_is_reused_under_its_span() {
        let (_tmp, store) = store();
        let ibkr = taji_ibkr::provider();
        let stats = ask(
            DataProduct::Statistics,
            Some(SATURDAY - DAY),
            Some(SATURDAY),
        );
        assert_eq!(kept(&stats, ibkr), Kept::Now);
        let calls = std::cell::Cell::new(0);
        let read = |_: &Unit| {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [] }))
        };
        serve_read(&stats, ibkr, &store, SATURDAY, &read).expect("first");
        let held = serve_read(&stats, ibkr, &store, SATURDAY + 299, &read).expect("held");
        assert_eq!(held["source"], "cache");
        assert_eq!(calls.get(), 1);
        let key = key(&stats, ibkr);
        assert_eq!(
            key.asked.as_deref(),
            Some(format!("from={}&to={SATURDAY}", SATURDAY - DAY).as_str())
        );
        assert!(store.newest(&key, SATURDAY).is_some());
    }

    /// A future's statistics span is reused across its `to`, the read's
    /// clock: a settlement landing after the first read is seen once the
    /// reuse window ends, and a new session reads afresh.
    #[test]
    fn a_futures_statistics_span_is_reused_across_its_rolling_to() {
        let (_tmp, store) = store();
        let ibkr = taji_ibkr::provider();
        let at = |to: i64| Unit {
            class: InstrumentClass::Future,
            asked: Some("future:ESZ26".parse().unwrap()),
            ..ask(DataProduct::Statistics, Some(TUESDAY_RTH - DAY), Some(to))
        };
        let calls = std::cell::Cell::new(0);
        let read = |_: &Unit| {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [] }))
        };
        for now in [TUESDAY_RTH, TUESDAY_RTH + 10, TUESDAY_RTH + 299] {
            serve_read(&at(now), ibkr, &store, now, &read).expect("a read");
        }
        assert_eq!(calls.get(), 1, "inside the window");
        let later = TUESDAY_RTH + 300;
        serve_read(&at(later), ibkr, &store, later, &read).expect("a read");
        assert_eq!(calls.get(), 2, "past the window");
        // Within 300 s of the last read, across Wednesday's open.
        let (wednesday, _) = crate::hub::session_bounds(TUESDAY_RTH + DAY).expect("a session");
        let (before, after) = (wednesday - 10, wednesday + 10);
        serve_read(&at(before), ibkr, &store, before, &read).expect("a read");
        assert_eq!(calls.get(), 3, "past the window again");
        serve_read(&at(after), ibkr, &store, after, &read).expect("a read");
        assert_eq!(calls.get(), 4, "a new session");
    }

    /// A `to` with no `from` is the read's instant, not what it asks: the
    /// ask with it and without it share one history.
    #[test]
    fn a_to_without_from_shares_the_key_of_the_ask_without_it() {
        let (_tmp, store) = store();
        let bare = ask(DataProduct::Fundamentals, None, None);
        let dated = ask(DataProduct::Fundamentals, None, Some(SATURDAY - 10));
        assert_eq!(
            key(&bare, taji_alpaca::provider()),
            key(&dated, taji_alpaca::provider())
        );
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(json!({ "rows": [] }))
        };
        serve_now(&bare, taji_alpaca::provider(), &store, SATURDAY, &fetch).expect("first");
        let held =
            serve_now(&dated, taji_alpaca::provider(), &store, SATURDAY, &fetch).expect("held");
        assert_eq!(held["source"], "cache");
        assert_eq!(calls.get(), 1);
    }

    /// A product series sits beside the bars series and leaves the dataset
    /// list, the ids and the catalog rows as they were.
    #[test]
    fn a_product_series_leaves_the_bars_datasets_as_they_were() {
        let (_tmp, store) = store();
        let log = std::cell::RefCell::new(Vec::new());
        let start = SATURDAY - 10 * DAY - SATURDAY.rem_euclid(DAY);
        let bars: Vec<taji_types::OHLCV> = (0..3)
            .map(|k| taji_types::OHLCV {
                time: start + k * DAY,
                open: d(1.0),
                high: d(1.0),
                low: d(1.0),
                close: d(1.0),
                volume: d(1.0),
                vwap: None,
                ..taji_types::OHLCV::default()
            })
            .collect();
        let series = super::super::store::Series {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            interval: Interval::Daily,
            adjustment: Adjustment::SplitSpinoff,
            provider: taji_alpaca::provider(),
            session: EquitySession::Regular,
        };
        let fetch = super::super::store::Fetch {
            at_utc: SATURDAY,
            from: start,
            to: start + 3 * DAY,
            rows: 3,
            cost_usd: Decimal::ZERO,
        };
        let written = store
            .seed(
                &series,
                &bars,
                (start, start + 3 * DAY),
                false,
                fetch,
                None,
                None,
            )
            .expect("bars");
        serve_range(
            &ask(DataProduct::News, Some(start), Some(start + 3 * DAY)),
            taji_alpaca::provider(),
            &store,
            SATURDAY,
            &vendor(&log, None),
        )
        .expect("news");
        let listed = super::super::store::list(&store.root);
        assert_eq!(listed, vec![written.clone()]);
        assert_eq!(written.id, "bars:alpaca:AAPL:D:split-spinoff");
        assert_eq!(
            store.find(
                "AAPL",
                Interval::Daily,
                Adjustment::SplitSpinoff,
                Some(taji_alpaca::provider()),
                EquitySession::Regular,
            ),
            Some(written)
        );
    }

    /// A news answer is filed under its `limit`: a wider ask is a second
    /// vendor ask, the same one reused.
    #[test]
    fn a_news_answer_is_filed_under_its_limit() {
        let (_tmp, store) = store();
        let asked = std::cell::RefCell::new(Vec::new());
        let read = |limit: usize| {
            let news = Unit {
                limit: Some(limit),
                ..ask(DataProduct::News, Some(SATURDAY - DAY), Some(SATURDAY))
            };
            let fetch = || {
                asked.borrow_mut().push(limit);
                Ok(json!({ "rows": [] }))
            };
            serve_now(&news, taji_ibkr::provider(), &store, SATURDAY, &fetch).expect("the answer")
                ["source"]
                .clone()
        };
        assert_eq!(read(2), "ibkr");
        assert_eq!(read(5), "ibkr");
        assert_eq!(read(2), "cache");
        assert_eq!(*asked.borrow(), [2, 5]);
    }

    /// A stored stakes, political trades or ratings answer is reused only
    /// under its own `limit`: a default read after a `limit=10` one reads on.
    #[test]
    fn a_stakes_answer_is_filed_under_its_limit() {
        for product in [
            DataProduct::OwnershipStakes,
            DataProduct::PoliticalTrades,
            DataProduct::Ratings,
        ] {
            let (_tmp, store) = store();
            let asked = std::cell::RefCell::new(Vec::new());
            let read = |limit: Option<usize>| {
                let disclosed = Unit {
                    limit,
                    ..ask(product, None, Some(SATURDAY))
                };
                let fetch = || {
                    asked.borrow_mut().push(limit);
                    Ok(json!({ "rows": [] }))
                };
                serve_now(&disclosed, taji_edgar::provider(), &store, SATURDAY, &fetch)
                    .expect("the answer")["source"]
                    .clone()
            };
            assert_eq!(read(Some(10)), "edgar", "{product:?}");
            assert_eq!(read(None), "edgar", "{product:?}");
            assert_eq!(read(Some(10)), "cache", "{product:?}");
            assert_eq!(*asked.borrow(), [Some(10), None], "{product:?}");
        }
    }

    /// Two asks that differ in `call` or `period`, or in naming one, never
    /// share a stored answer; the same ask is reused, a list of calls for 300 s
    /// and an estimate past them.
    #[test]
    fn a_call_and_a_period_each_file_their_own_answer() {
        for (product, word, values, held) in [
            (
                DataProduct::Transcripts,
                "call",
                ["2025Q3", "2025Q2"],
                false,
            ),
            (
                DataProduct::Estimates,
                "period",
                ["annual", "quarterly"],
                true,
            ),
        ] {
            let (_tmp, store) = store();
            let asked = std::cell::RefCell::new(Vec::new());
            let read = |value: Option<&'static str>, now: i64| {
                let mut unit = ask(product, None, Some(now));
                unit.words
                    .extend(value.map(|value| (word.to_string(), value.to_string())));
                let fetch = || {
                    asked.borrow_mut().push(value);
                    Ok(json!({ "rows": [] }))
                };
                serve_now(&unit, taji_edgar::provider(), &store, now, &fetch).expect("the answer")
                    ["source"]
                    .clone()
            };
            let asks = [None, Some(values[0]), Some(values[1])];
            for value in asks {
                assert_eq!(read(value, SATURDAY), "edgar", "{product:?} {value:?}");
            }
            for value in asks {
                assert_eq!(
                    read(value, SATURDAY + 299),
                    "cache",
                    "{product:?} {value:?}"
                );
            }
            assert_eq!(*asked.borrow(), asks, "{product:?}");
            let source = if held { "cache" } else { "edgar" };
            assert_eq!(read(None, SATURDAY + 300), source, "{product:?}");
        }
    }

    /// 2025-12-01 and 2025-12-12 00:00 UTC.
    const DEC_1_2025: i64 = 1_764_547_200;
    const DEC_12_2025: i64 = 1_765_497_600;

    fn listing(words: &[(&str, &str)], class: InstrumentClass) -> Unit {
        Unit {
            class,
            asked: None,
            words: words
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..ask(DataProduct::Search, Some(DEC_1_2025), Some(DEC_12_2025))
        }
    }

    fn contract(symbol: &str, listed: i64, expiry: Option<&str>) -> (i64, String) {
        (
            listed,
            json!({"ts_utc": listed, "knowable": listed, "symbol": symbol, "expiry": expiry,
                "facts": {"multiplier": "20", "ticks": "0.25"}, "tradable": true})
            .to_string(),
        )
    }

    fn symbols(body: &Value) -> Vec<&str> {
        body["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["symbol"].as_str())
            .collect()
    }

    /// A range the store holds under any provider answers with nothing
    /// linked, stamped with the provider that holds it; outside its span it
    /// is `not_served`. Checked on a future search and an equity search.
    #[tokio::test]
    async fn a_held_range_product_answers_with_nothing_linked() {
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let store = hub.store.clone();
        let year = 365 * DAY;
        for asked in [
            listing(&[("contracts", "NQ")], InstrumentClass::Future),
            listing(&[("exchanges", "NYSE")], Equity),
        ] {
            let rows = [
                contract("A", DEC_1_2025 - year, None),
                contract("B", DEC_1_2025 + DAY, None),
                contract("C", DEC_1_2025 + 2 * DAY, None),
            ];
            store
                .write(
                    &key(&asked, taji_tradestation::provider()),
                    &rows,
                    (DEC_1_2025 - year, DEC_12_2025 + year),
                    SATURDAY,
                )
                .expect("held");
            store.settled().expect("landed");
            let body = read_body(&hub, &asked, None)
                .await
                .unwrap_or_else(|e| panic!("{:?}: {e:?}", asked.product));
            assert_eq!(body["provider"], "tradestation", "{body}");
            assert_eq!(symbols(&body).len(), 3, "{body}");
            let outside = Unit {
                from: Some(DEC_1_2025 - 2 * year),
                ..asked.clone()
            };
            // A listing is read by `to` and liveness: before its first row
            // there are none, not a gap.
            let early = read_body(&hub, &outside, None)
                .await
                .unwrap_or_else(|e| panic!("from before the held span: {e:?}"));
            assert_eq!(symbols(&early), symbols(&body));
            let late = Unit {
                to: Some(DEC_12_2025 + 2 * year),
                ..asked.clone()
            };
            let refused = read_body(&hub, &late, None).await;
            assert!(
                matches!(refused, Err(ReadError::NotServed { .. })),
                "{refused:?}"
            );
        }
    }

    /// A contracts listing fetched over a span is filed as the range a
    /// keyless read of that span finds: fetched through `POST /fetch` and read
    /// by a backtest with nothing linked.
    #[tokio::test]
    async fn a_fetched_listing_answers_its_span_with_nothing_linked() {
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let store = hub.store.clone();
        let fetched = listing(&[("contracts", "MNQ")], InstrumentClass::Future);
        let vendor = |asked: &Unit| -> Result<Value, TradingError> {
            let listed = asked.from.expect("a ranged ask");
            Ok(json!({"rows": [
                json!({"ts_utc": listed, "symbol": "MNQZ25", "expiry": "2025-12-19", "tradable": true}),
                json!({"ts_utc": listed, "symbol": "MNQH26", "expiry": "2026-03-20", "tradable": true}),
            ]}))
        };
        serve_read(
            &fetched,
            taji_tradestation::provider(),
            &store,
            SATURDAY,
            &vendor,
        )
        .expect("fetched");
        let run = Unit {
            from: Some(DEC_1_2025 + DAY),
            to: Some(DEC_12_2025 - DAY),
            ..fetched
        };
        let body = read_body(&hub, &run, None)
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(symbols(&body), ["MNQZ25", "MNQH26"], "{body}");
        let later = Unit {
            to: Some(DEC_12_2025 + 400 * DAY),
            ..run
        };
        match read_body(&hub, &later, None).await {
            Err(ReadError::NotServed { reason, .. }) => {
                assert_eq!(reason, "no linked provider serves future");
            }
            other => panic!("{other:?}"),
        }
    }

    /// A search naming text goes to the providers that find, one naming none
    /// to those that list: Databento and TradeStation's futures only list.
    #[test]
    fn a_search_is_routed_by_whether_it_names_text() {
        let linked = [
            taji_databento::provider(),
            taji_tradestation::provider(),
            taji_alpaca::provider(),
        ];
        let route = |class, words: &[(&str, &str)]| {
            let mut ask = now_ask(DataProduct::Search, class);
            ask.words = words
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            assert_eq!(lists(&ask), !ask.words.contains_key("search"));
            ordered(&ask, None, None, &linked).ok()
        };
        assert_eq!(
            route(Equity, &[("search", "aapl")]),
            Some(vec![taji_tradestation::provider(), taji_alpaca::provider()])
        );
        assert_eq!(
            route(Equity, &[("symbols", "equity:KO")]),
            Some(vec![taji_alpaca::provider()])
        );
        let future = InstrumentClass::Future;
        assert_eq!(route(future, &[("search", "ES")]), None);
        assert_eq!(
            route(future, &[("contracts", "ES")]),
            Some(vec![
                taji_tradestation::provider(),
                taji_databento::provider()
            ])
        );
    }

    /// A search is keyed by its words: two roots never share a dataset,
    /// and a store holding NQ's contracts refuses an MNQ ask.
    #[tokio::test]
    async fn two_roots_never_share_a_search_dataset() {
        let id = |words: &[(&str, &str)], class| {
            super::super::store::product_id(&key(
                &listing(words, class),
                taji_tradestation::provider(),
            ))
        };
        let future = InstrumentClass::Future;
        assert_eq!(
            id(&[("contracts", "NQ")], future),
            "search:tradestation:future:CONTRACTS=NQ:regular"
        );
        assert_ne!(
            id(&[("contracts", "NQ")], future),
            id(&[("contracts", "MNQ")], future)
        );
        assert_eq!(
            id(&[("exchanges", "NYSE")], Equity),
            "search:tradestation:equity:EXCHANGES=NYSE:regular"
        );
        assert_eq!(
            id(
                &[
                    ("symbols", "equity:AAPL,equity:MSFT"),
                    ("limit", "5"),
                    ("cursor", "c1")
                ],
                Equity
            ),
            "search:tradestation:equity:SYMBOLS=EQUITY:AAPL,EQUITY:MSFT:regular"
        );
        // Every word keys it, not a list of known ones.
        assert_eq!(
            id(&[("underlying", "SPX"), ("exchanges", "CBOE")], Equity),
            "search:tradestation:equity:EXCHANGES=CBOE&UNDERLYING=SPX:regular"
        );
        assert_ne!(
            id(&[("exchanges", "CBOE"), ("underlying", "SPX")], Equity),
            id(&[("exchanges", "CBOE"), ("underlying", "NDX")], Equity)
        );
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let store = hub.store.clone();
        let nq = listing(&[("contracts", "NQ")], future);
        store
            .write(
                &key(&nq, taji_tradestation::provider()),
                &[contract(
                    "NQZ25",
                    DEC_1_2025 - 300 * DAY,
                    Some("2025-12-19"),
                )],
                (0, DEC_12_2025 + DAY),
                SATURDAY,
            )
            .expect("held");
        store.settled().expect("landed");
        let bare = listing(&[("limit", "5")], future);
        let refused = read_body(&hub, &bare, None).await;
        assert!(
            matches!(refused, Err(ReadError::BadAsk { .. })),
            "a search with no words: {refused:?}"
        );
        let mnq = listing(&[("contracts", "MNQ")], future);
        let refused = read_body(&hub, &mnq, None).await;
        assert!(
            matches!(refused, Err(ReadError::NotServed { .. })),
            "{refused:?}"
        );
    }

    /// A listing row is in range while its member is live: listed before the
    /// range and expiring inside or after it, not one that expired before.
    #[tokio::test]
    async fn a_contract_listed_before_the_range_is_a_member() {
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let store = hub.store.clone();
        let nq = listing(&[("contracts", "NQ")], InstrumentClass::Future);
        let rows = [
            contract("NQU25", DEC_1_2025 - 450 * DAY, Some("2025-09-19")),
            contract("NQZ25", DEC_1_2025 - 340 * DAY, Some("2025-12-19")),
            contract("NQH26", DEC_1_2025 - 250 * DAY, Some("2026-03-20")),
            contract("NQZ26", DEC_12_2025, Some("2026-12-18")),
        ];
        store
            .write(
                &key(&nq, taji_tradestation::provider()),
                &rows,
                (0, DEC_12_2025 + DAY),
                SATURDAY,
            )
            .expect("held");
        store.settled().expect("landed");
        let body = read_body(&hub, &nq, None).await.expect("held listing");
        assert_eq!(symbols(&body), ["NQZ25", "NQH26", "NQZ26"], "{body}");
    }

    /// `walk` over `Alpaca` then `Schwab` (or `named` alone) for one ask,
    /// `serve` answering each provider, `""` an answer of no rows; the
    /// providers asked, in order.
    fn walked(
        named: Option<ProviderId>,
        serve: impl Fn(ProviderId) -> Result<&'static str, TradingError>,
    ) -> (Walked<&'static str>, Vec<ProviderId>) {
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let (_tmp, store) = store();
        let asked = std::cell::RefCell::new(Vec::new());
        let order = named.map_or(
            vec![taji_alpaca::provider(), taji_schwab::provider()],
            |p| vec![p],
        );
        let mut answers = run(hub.walk(
            &[now_ask(DataProduct::Statistics, Equity)],
            named,
            (order, Vec::new()),
            &store,
            true,
            |_| Ok(()),
            |provider, (), pending| {
                asked.borrow_mut().push(provider);
                std::future::ready(pending.iter().map(|_| serve(provider)).collect())
            },
            |found| found.is_empty(),
        ));
        (
            answers.pop().expect("one ask, one answer"),
            asked.into_inner(),
        )
    }

    fn limited() -> TradingError {
        TradingError::RateLimited { retry_after_ms: 7 }
    }

    /// A rate limit is a provider down, not the ask's answer: unpinned, the
    /// next provider answers, as bars do (`compose::spills`).
    #[tokio::test]
    async fn an_unpinned_walk_spills_past_a_rate_limit() {
        let (answer, asked) = walked(None, |p| match p {
            p if p == taji_alpaca::provider() => Err(limited()),
            _ => Ok("schwab"),
        });
        assert!(
            matches!(answer, Ok((p, "schwab", _)) if p == taji_schwab::provider()),
            "{answer:?}"
        );
        assert_eq!(asked, [taji_alpaca::provider(), taji_schwab::provider()]);
    }

    /// Where no later provider serves, the first rate limit is the answer.
    #[tokio::test]
    async fn the_first_rate_limit_is_the_answer_where_none_serves() {
        let (answer, asked) = walked(None, |p| match p {
            p if p == taji_alpaca::provider() => Err(limited()),
            _ => Err(TradingError::NoSource("none".into())),
        });
        assert!(
            matches!(
                answer,
                Err((
                    Some(p),
                    ProductRefusal::Failed {
                        error: TradingError::RateLimited { retry_after_ms: 7 },
                        ..
                    }
                )) if p == taji_alpaca::provider()
            ),
            "{answer:?}"
        );
        assert_eq!(asked, [taji_alpaca::provider(), taji_schwab::provider()]);
    }

    #[tokio::test]
    async fn one_provider_rate_limited_is_the_answer() {
        let (answer, _) = walked(None, |_| Err(limited()));
        assert!(
            matches!(
                answer,
                Err((
                    Some(p),
                    ProductRefusal::Failed {
                        error: TradingError::RateLimited { .. },
                        ..
                    }
                )) if p == taji_alpaca::provider()
            ),
            "{answer:?}"
        );
    }

    #[tokio::test]
    async fn a_named_walk_ends_at_a_rate_limit() {
        let (answer, asked) = walked(Some(taji_alpaca::provider()), |_| Err(limited()));
        assert!(
            matches!(
                answer,
                Err((
                    Some(p),
                    ProductRefusal::Vendor(TradingError::RateLimited { .. })
                )) if p == taji_alpaca::provider()
            ),
            "{answer:?}"
        );
        assert_eq!(asked, [taji_alpaca::provider()]);
    }

    fn not_listed(provider: ProviderId) -> TradingError {
        TradingError::NotListed {
            provider,
            symbol: "NOPE".into(),
        }
    }

    /// An unpinned read falls past `NotListed` to the next provider (or names
    /// the first where all are `NotListed`, behind any vendor failure); a pin
    /// refuses at once.
    #[tokio::test]
    async fn an_unpinned_read_falls_past_not_listed_and_a_pin_does_not() {
        let (_, two) = walked(None, |_| Err(TradingError::NoSource(String::new())));
        let (first, second) = (two[0], two[1]);

        let (answer, asked) = walked(None, |p| {
            if p == first {
                Err(not_listed(first))
            } else {
                Ok("second")
            }
        });
        assert!(
            matches!(answer, Ok((p, "second", _)) if p == second),
            "{answer:?}"
        );
        assert_eq!(asked, [first, second]);

        let (answer, asked) = walked(None, |p| Err(not_listed(p)));
        assert!(
            matches!(
                answer,
                Err((
                    Some(p),
                    ProductRefusal::Failed {
                        error: TradingError::NotListed { provider, .. },
                        ..
                    }
                )) if p == first && provider == first
            ),
            "{answer:?}"
        );
        assert_eq!(asked, [first, second]);

        let (answer, asked) = walked(None, |p| {
            if p == first {
                Err(TradingError::Vendor("down".into()))
            } else {
                Err(not_listed(second))
            }
        });
        assert!(
            matches!(
                answer,
                Err((Some(p), ProductRefusal::Failed { error: TradingError::Vendor(ref why), .. }))
                    if p == first && why == "down"
            ),
            "{answer:?}"
        );
        assert_eq!(asked, [first, second]);

        let (answer, asked) = walked(Some(first), |p| Err(not_listed(p)));
        assert!(
            matches!(
                answer,
                Err((
                    Some(p),
                    ProductRefusal::Vendor(TradingError::NotListed { provider, .. })
                )) if p == first && provider == first
            ),
            "{answer:?}"
        );
        assert_eq!(asked, [first]);
    }

    fn whys(tried: &[Tried]) -> Vec<(ProviderId, &str)> {
        tried.iter().map(|t| (t.provider, t.why.as_str())).collect()
    }

    /// An answer of no rows is no answer: the next provider is asked, and its
    /// rows are the ask's.
    #[tokio::test]
    async fn the_walk_moves_past_an_empty_answer_to_the_next_providers_rows() {
        let (answer, asked) = walked(None, |p| match p {
            p if p == taji_alpaca::provider() => Ok(""),
            _ => Ok("schwab"),
        });
        assert!(
            matches!(&answer, Ok((p, "schwab", tried)) if *p == taji_schwab::provider() && tried.is_empty()),
            "{answer:?}"
        );
        assert_eq!(asked, [taji_alpaca::provider(), taji_schwab::provider()]);
    }

    /// Where none answers rows, the first empty answer stands and names every
    /// provider tried, a failure beside an empty answer included.
    #[tokio::test]
    async fn no_rows_anywhere_is_the_first_empty_answer_naming_each_provider() {
        let (alpaca, schwab) = (taji_alpaca::provider(), taji_schwab::provider());
        let (answer, _) = walked(None, |p| match p {
            p if p == alpaca => Ok(""),
            _ => Err(TradingError::Vendor("down".into())),
        });
        let Ok((p, "", tried)) = answer else {
            panic!("{answer:?}")
        };
        assert_eq!(p, alpaca);
        assert_eq!(whys(&tried), [(alpaca, "empty"), (schwab, "down")]);
    }

    /// An empty free answer, then a metered provider the store holds nothing
    /// of: the empty answer stands, naming what the metered one would buy,
    /// never a `FetchFirst` (which that provider alone is).
    #[tokio::test]
    async fn an_empty_answer_before_a_metered_provider_is_no_fetch_first() {
        let (alpaca, databento) = (taji_alpaca::provider(), taji_databento::provider());
        let ask = Unit {
            from: Some(JAN_2_NY),
            to: Some(JAN_2_NY + DAY),
            ..now_ask(DataProduct::Statistics, Equity)
        };
        let walk = |order: Vec<ProviderId>| {
            let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
            let (_tmp, store) = store();
            let asked = std::cell::RefCell::new(Vec::new());
            let answer = run(hub.walk(
                std::slice::from_ref(&ask),
                None,
                (order, Vec::new()),
                &store,
                false,
                |_| Ok(()),
                |provider, (), pending| {
                    asked.borrow_mut().push(provider);
                    std::future::ready(pending.iter().map(|_| Ok("")).collect())
                },
                |found: &&str| found.is_empty(),
            ))
            .pop()
            .expect("one ask, one answer");
            (answer, asked.into_inner())
        };
        let (alone, asked) = walk(vec![databento]);
        assert!(
            matches!(alone, Err((None, ProductRefusal::FetchFirst { provider, .. })) if provider == databento),
            "{alone:?}"
        );
        assert!(asked.is_empty());
        let (answer, asked) = walk(vec![alpaca, databento]);
        assert_eq!(asked, [alpaca]);
        let Ok((p, "", tried)) = answer else {
            panic!("{answer:?}")
        };
        assert_eq!(p, alpaca);
        assert_eq!(
            tried.iter().map(|t| t.provider).collect::<Vec<_>>(),
            [alpaca, databento]
        );
        assert!(tried[1].why.starts_with("would buy"), "{tried:?}");
    }

    /// Both providers failing: the refusal is the first failure's, naming both.
    #[tokio::test]
    async fn both_providers_failing_name_both() {
        let (alpaca, schwab) = (taji_alpaca::provider(), taji_schwab::provider());
        let (answer, asked) = walked(None, |p| match p {
            p if p == alpaca => Err(TradingError::Vendor("down".into())),
            _ => Err(limited()),
        });
        assert_eq!(asked, [alpaca, schwab]);
        let Err((Some(p), ProductRefusal::Failed { error, tried })) = answer else {
            panic!("{answer:?}")
        };
        assert_eq!(p, alpaca);
        assert!(
            matches!(error, TradingError::Vendor(ref why) if why == "down"),
            "{error:?}"
        );
        assert_eq!(
            tried.iter().map(|t| t.provider).collect::<Vec<_>>(),
            [alpaca, schwab]
        );
        assert_eq!(tried[1].why, limited().to_string());
    }

    /// 2024-01-02 00:00 in New York.
    const JAN_2_NY: i64 = 1_704_171_600;

    /// A trades span over 2024-01-02..04 stitched off `Alpaca` then `Schwab`,
    /// `serve` answering each provider's day (its start) with a tick count.
    fn stitched(
        serve: impl Fn(ProviderId, i64) -> Result<usize, TradingError>,
    ) -> Result<(ProviderId, Value), Refused> {
        stitched_with(None, None, serve)
    }

    /// [`stitched`] with a `limit`, and `clamped` the day whose answer says so;
    /// a day's rows end 100 seconds into it.
    fn stitched_with(
        limit: Option<usize>,
        clamped: Option<i64>,
        serve: impl Fn(ProviderId, i64) -> Result<usize, TradingError>,
    ) -> Result<(ProviderId, Value), Refused> {
        let hub = Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let (_tmp, store) = store();
        let ask = Unit {
            from: Some(JAN_2_NY),
            to: Some(JAN_2_NY + 3 * DAY),
            limit,
            ..now_ask(DataProduct::Trades, Equity)
        };
        let days = tick_days(&ask);
        let serve = &serve;
        let (hub, store) = (&hub, &store);
        run(stitch_ticks(
            &ask,
            &days,
            &[taji_alpaca::provider(), taji_schwab::provider()],
            |unit, members| async move {
                hub.walk(
                    std::slice::from_ref(&unit),
                    None,
                    (members, Vec::new()),
                    store,
                    true,
                    |_| Ok(()),
                    |provider, (), pending| {
                        let day = unit.from.expect("a day");
                        std::future::ready(
                            pending
                                .iter()
                                .map(|_| {
                                    serve(provider, day).map(|n| {
                                        let tick = json!({"provider": provider.wire(), "day": day});
                                        json!({
                                            "trades": vec![tick; n],
                                            "quotes": [],
                                            "clamped": clamped == Some(day),
                                            "last_utc": day + 100,
                                        })
                                    })
                                })
                                .collect(),
                        )
                    },
                    |body| answered_rows(body) == 0,
                )
                .await
                .pop()
                .expect("one ask, one answer")
                .map(|(provider, body, _)| (provider, body))
            },
        ))
    }

    fn segments(body: &Value) -> Vec<(String, i64, i64)> {
        let segments: Vec<taji_brokerage::read::Segment> =
            serde_json::from_value(body["segments"].clone()).expect("segments");
        segments
            .iter()
            .map(|s| (s.provider.wire().to_string(), s.from_utc, s.to_utc))
            .collect()
    }

    fn row_providers(body: &Value) -> Vec<String> {
        body["trades"]
            .as_array()
            .expect("trades")
            .iter()
            .map(|t| t["provider"].as_str().expect("a provider").to_string())
            .collect()
    }

    /// A day Alpaca answers empty passes to Schwab; rows are oldest first and
    /// each run of a provider is one segment.
    #[tokio::test]
    async fn a_tick_span_is_stitched_per_day() {
        let (provider, body) = stitched(|p, day| match (p, day) {
            (p, JAN_2_NY) if p == taji_alpaca::provider() => Ok(0),
            _ => Ok(1),
        })
        .expect("stitched");
        assert_eq!(provider, taji_alpaca::provider());
        assert_eq!(row_providers(&body), ["schwab", "alpaca", "alpaca"]);
        assert_eq!(
            segments(&body),
            [
                ("schwab".into(), JAN_2_NY, JAN_2_NY + DAY),
                ("alpaca".into(), JAN_2_NY + DAY, JAN_2_NY + 3 * DAY)
            ]
        );
    }

    /// A day Alpaca is rate-limited on is Schwab's.
    #[tokio::test]
    async fn a_rate_limited_tick_day_spills() {
        let (_, body) = stitched(|p, day| match (p, day) {
            (p, d) if p == taji_alpaca::provider() && d == JAN_2_NY + DAY => Err(limited()),
            _ => Ok(1),
        })
        .expect("stitched");
        assert_eq!(row_providers(&body), ["alpaca", "schwab", "alpaca"]);
    }

    /// The first clamped day, oldest first, ends the answer where its rows do.
    #[tokio::test]
    async fn a_clamped_tick_day_ends_the_stitch() {
        let day_2 = JAN_2_NY + DAY;
        let (_, body) = stitched_with(None, Some(day_2), |_, _| Ok(1)).expect("stitched");
        assert_eq!(row_providers(&body), ["alpaca", "alpaca"]);
        assert_eq!(body["clamped"], true);
        assert_eq!(segments(&body), [("alpaca".into(), JAN_2_NY, day_2 + 101)]);
    }

    /// A stitched page holds `limit`: reached with rows still to come it ends
    /// clamped where its rows do, and the last day reaching it is no clamp.
    #[tokio::test]
    async fn a_stitch_stops_at_its_limit() {
        let day_2 = JAN_2_NY + DAY;
        let (_, body) = stitched_with(Some(2), None, |_, _| Ok(1)).expect("stitched");
        assert_eq!(row_providers(&body), ["alpaca", "alpaca"]);
        assert_eq!(body["clamped"], true);
        assert_eq!(segments(&body), [("alpaca".into(), JAN_2_NY, day_2 + 101)]);
        let (_, whole) = stitched_with(Some(3), None, |_, _| Ok(1)).expect("stitched");
        assert_eq!(row_providers(&whole).len(), 3);
        assert_eq!(whole["clamped"], false);
    }

    /// Each day is asked oldest first for what the page still holds, and none
    /// past a full page: a metered provider buys no day the page does not show.
    #[tokio::test]
    async fn a_stitch_asks_nothing_past_its_page() {
        for provider in [taji_alpaca::provider(), taji_databento::provider()] {
            let ask = Unit {
                from: Some(JAN_2_NY),
                to: Some(JAN_2_NY + 3 * DAY),
                limit: Some(3),
                ..now_ask(DataProduct::Trades, Equity)
            };
            let asked = std::sync::Mutex::new(Vec::new());
            let asked = &asked;
            let (_, body) = run(stitch_ticks(
                &ask,
                &tick_days(&ask),
                &[provider],
                |unit, _| async move {
                    let day = unit.from.expect("a day");
                    asked.lock().unwrap().push((day, unit.limit));
                    let tick = json!({"provider": provider.wire(), "day": day});
                    Ok((
                        provider,
                        json!({"trades": vec![tick; 2 - usize::from(unit.limit == Some(1))], "last_utc": day + 100}),
                    ))
                },
            ))
            .expect("stitched");
            assert_eq!(
                *asked.lock().unwrap(),
                [(JAN_2_NY, Some(3)), (JAN_2_NY + DAY, Some(1))]
            );
            assert_eq!(body["count"], 3);
            assert_eq!(body["clamped"], true);
        }
    }

    /// Only a tick span is cut into New York days: an earnings ask from 1970
    /// walks none of its ~20,000.
    #[test]
    fn only_a_tick_span_is_cut_into_days() {
        let ask = |product| Unit {
            from: Some(0),
            to: Some(JAN_2_NY + 3 * DAY),
            ..now_ask(product, Equity)
        };
        assert_eq!(tick_days(&ask(DataProduct::Earnings)), []);
        assert_eq!(tick_days(&ask(DataProduct::Trades)).len(), 19_728);
    }

    /// A day every member refuses after rows ends the page clamped at the last
    /// good row, its later days unasked; the next page meets the refusal.
    #[tokio::test]
    async fn a_refused_tick_day_after_rows_ends_the_page() {
        let day_2 = JAN_2_NY + DAY;
        let asked = std::sync::Mutex::new(Vec::new());
        let (_, body) = stitched(|_, day| {
            asked.lock().unwrap().push(day);
            if day == day_2 { Err(limited()) } else { Ok(1) }
        })
        .expect("the rows before it");
        assert_eq!(row_providers(&body), ["alpaca"]);
        assert_eq!(body["clamped"], true);
        assert_eq!(
            segments(&body),
            [("alpaca".into(), JAN_2_NY, JAN_2_NY + 101)]
        );
        assert!(!asked.lock().unwrap().contains(&(JAN_2_NY + 2 * DAY)));
    }

    /// A refused first day refuses the read.
    #[tokio::test]
    async fn a_refused_first_tick_day_refuses() {
        let answer = stitched(|_, day| {
            if day == JAN_2_NY {
                Err(limited())
            } else {
                Ok(1)
            }
        });
        assert!(answer.is_err());
    }

    /// Every member empty is an empty answer, not a refusal.
    #[tokio::test]
    async fn every_member_empty_is_an_empty_span() {
        let (_, body) = stitched(|_, _| Ok(0)).expect("an empty answer");
        assert!(row_providers(&body).is_empty());
        assert!(segments(&body).is_empty());
    }

    /// `DataProduct::of_wire` omits the unclassed products so grants and
    /// coverage never name them; a replay still reads their pulls.
    #[test]
    fn a_replay_names_the_unclassed_products() {
        for product in [
            DataProduct::Series,
            DataProduct::Economic,
            DataProduct::Ipos,
        ] {
            assert_eq!(DataProduct::of_wire(product.wire()), None);
            let ask = json!({"class": "equity", "words": {}});
            let refused = replayed(
                taji_massive::provider(),
                &ask,
                product.wire(),
                0,
                "massive.x.v1",
                &[],
                (0, 0),
            )
            .err()
            .expect("a dataset no pull holds");
            assert!(refused.contains("is not this pull's dataset"), "{refused}");
        }
        let refused = replayed(
            taji_massive::provider(),
            &json!({"class": "equity"}),
            "nope",
            0,
            "f",
            &[],
            (0, 0),
        )
        .err()
        .expect("no such product");
        assert_eq!(refused, "product nope");
    }

    /// `docs/plugins/provider.md` requires a futures bars provider to state what a
    /// roll trades as (`hub::trades_as`); this makes that a test failure.
    #[test]
    fn every_futures_bars_provider_states_what_a_roll_trades_as() {
        let all = [
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_databento::provider(),
            taji_robinhood::provider(),
            taji_massive::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
            taji_tradovate::provider(),
            taji_edgar::provider(),
            taji_fred::provider(),
            taji_yahoo::provider(),
            cboe_daily::provider(),
            ProviderId::SYNTHETIC,
        ];
        for provider in all {
            let read_set = reads(provider);
            let bars = read_set
                .iter()
                .any(|(c, p, _)| *c == InstrumentClass::Future && *p == DataProduct::Bars);
            let states = read_set.iter().any(|(c, p, _)| {
                *c == InstrumentClass::Future
                    && matches!(p, DataProduct::Instrument | DataProduct::Search)
            });
            assert!(
                !bars || states,
                "{provider:?} serves futures bars but states no hub::trades_as: \
                 declare a futures Instrument or Search read in its READS"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn source_answer_reaches_a_registered_source() {
        use crate::hub::tests::reached::{news, reached_hub};
        let (hub, p) = reached_hub();
        let answer = source_answer(&hub, p, &news(), None)
            .await
            .expect("answered");
        assert_eq!(answer, json!({ "reached": "news" }));
    }

    #[test]
    fn a_failed_fetch_with_no_stored_row_in_the_span_refuses() {
        let (_tmp, store) = store();
        let provider = ProviderId::register("range-fail").expect("id");
        let seed = ask(
            DataProduct::News,
            Some(SATURDAY - 10 * DAY),
            Some(SATURDAY - 5 * DAY),
        );
        serve_range(&seed, provider, &store, SATURDAY, &|_, _| {
            Ok(vec![json!({ "ts_utc": SATURDAY - 8 * DAY })])
        })
        .expect("seeded");
        let fail = |_, _| Err(TradingError::Vendor("down".into()));
        let disjoint = ask(
            DataProduct::News,
            Some(SATURDAY - 3 * DAY),
            Some(SATURDAY - DAY),
        );
        assert!(matches!(
            serve_range(&disjoint, provider, &store, SATURDAY, &fail),
            Err(TradingError::Vendor(ref why)) if why == "down"
        ));
        let partial = ask(
            DataProduct::News,
            Some(SATURDAY - 9 * DAY),
            Some(SATURDAY - DAY),
        );
        let kept = serve_range(&partial, provider, &store, SATURDAY, &fail).expect("partial hit");
        assert_eq!(stamps(&kept), [SATURDAY - 8 * DAY]);
        assert_eq!(kept["error"], "down");
    }

    /// A read-through span is its source's answer in its order: a plugin
    /// product's second keeps its rows in `ts_ms` order, which their text
    /// (`"5000.5"` before `"5000.75"`) would invert.
    #[test]
    fn a_read_through_span_keeps_its_sources_order_within_a_second() {
        use arrow::datatypes::{DataType, Field, Schema};
        let (_tmp, store) = store();
        let product = DataProduct::register(
            "order-toy.prints",
            "",
            &[],
            std::sync::Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("ts_ms", DataType::Int64, false),
                Field::new("price", DataType::Utf8, false),
            ])),
        )
        .expect("registered");
        let provider = ProviderId::register("order-toy").expect("an id");
        let rows = json!([
            { "ts_utc": 10, "ts_ms": 10_157, "price": "5000.75" },
            { "ts_utc": 10, "ts_ms": 10_264, "price": "5000.5" },
            { "ts_utc": 11, "ts_ms": 11_002, "price": "5000.5" },
        ]);
        let asked = ask(product, Some(0), Some(20));
        let body = run(super::served(&asked, provider, &store, 100, |_| {
            std::future::ready(Ok(json!({ "rows": rows.clone() })))
        }))
        .expect("served");
        assert_eq!(body["rows"], rows, "{body}");
    }

    /// A row a plugin's product lands during a read at now is that read's, at or past its `to`;
    /// a past span ends at its own.
    #[test]
    fn a_plugins_span_at_now_keeps_a_row_landing_during_the_read() {
        use arrow::datatypes::{DataType, Field, Schema};
        let (_tmp, store) = store();
        let product = DataProduct::register(
            "landing-toy.levels",
            "",
            &[],
            std::sync::Arc::new(Schema::new(vec![Field::new(
                "ts_utc",
                DataType::Int64,
                false,
            )])),
        )
        .expect("registered");
        let provider = ProviderId::register("landing-toy").expect("an id");
        let now = taji_types::clock::now().as_second();
        let (held, landed, ahead) = (now - 7_200, now - 1, now + 3_600);
        let kept = |to: i64| {
            let asked = ask(product, Some(now - DAY), Some(to));
            let body = run(super::served(&asked, provider, &store, now, |_| {
                let rows = [held, landed, ahead].map(|ts| json!({ "ts_utc": ts }));
                std::future::ready(Ok(json!({ "rows": rows })))
            }));
            stamps(&body.expect("served"))
        };
        assert_eq!(kept(now - 3_600), [held]);
        assert_eq!(kept(now - 5), [held, landed]);
    }

    /// A release lag is its provider's: a `statistics` source posting a day
    /// late holds its span to its newest released day, asks nothing more that
    /// evening and asks for the day once released, while another source's
    /// `statistics` holds the day its session closed.
    #[test]
    fn a_statistics_release_lag_holds_its_own_providers_span_alone() {
        static LATE: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "late-stats",
            available: &[(DataProduct::Statistics, 100_800)],
            ..taji_plugin::vendor::Facts::NONE
        };
        crate::hub::plugin::admit(&[&LATE]).expect("admitted");
        let late = ProviderId::register("late-stats").expect("an id");
        let prompt = ProviderId::register("prompt-stats").expect("an id");
        // Tuesday 2026-09-15 22:00 UTC, 18:00 ET: the session closed.
        let evening = TUESDAY_RTH + 8 * 3_600;
        let tuesday = evening - evening.rem_euclid(DAY);
        let from = tuesday - 7 * DAY;
        let spx = |to: i64| Unit {
            class: InstrumentClass::Index,
            asked: Some("index:$SPX".parse().unwrap()),
            ..ask(DataProduct::Statistics, Some(from), Some(to))
        };
        let posted = std::cell::Cell::new(tuesday);
        let log = std::cell::RefCell::new(Vec::new());
        let vendor = |a: i64, b: i64| {
            log.borrow_mut().push((a, b));
            let first = a + (DAY - a.rem_euclid(DAY)) % DAY;
            Ok((first..b.min(posted.get()))
                .step_by(86_400)
                .map(|ts| json!({ "ts_utc": ts, "stat": "iv", "value": "0.16" }))
                .collect())
        };
        let (_tmp, store) = store();
        let span = |p: ProviderId| {
            store
                .range(&key(&spx(evening), p))
                .map(|held| (held.from_utc, held.to_utc))
        };

        serve_range(&spx(evening), late, &store, evening, &vendor).expect("served");
        assert_eq!(span(late), Some((from, tuesday)), "held to Monday");
        serve_range(&spx(evening + 60), late, &store, evening + 60, &vendor).expect("held");
        assert_eq!(log.borrow().len(), 1, "nothing more that evening");

        posted.set(tuesday + DAY);
        serve_range(&spx(evening), prompt, &store, evening, &vendor).expect("served");
        assert_eq!(span(prompt), Some((from, evening)), "Tuesday held");

        // Wednesday 05:00 UTC: past the late source's release of Tuesday.
        let next = tuesday + DAY + 5 * 3_600;
        let body = serve_range(&spx(next), late, &store, next, &vendor).expect("served");
        assert_eq!(stamps(&body).last(), Some(&tuesday), "{body}");
        assert_eq!(span(late), Some((from, tuesday + DAY)));
    }
}
