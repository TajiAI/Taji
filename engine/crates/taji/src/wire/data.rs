//! Every data product on the wire: `get/<product>?symbols=…`, one
//! [`parse_product`] and one [`HistoryPlane::fetch`], the provider the one
//! named (a provider word or an account handle), else the first of
//! [`HistoryPlane::source`] that answers. `bars`, `quotes` and `trades` take a
//! `symbols` list ([`parse_list`]), `chains` its underlyings. The typed reads
//! answer Arrow ([`arrow_reply`]): a bars span, `chains` and `series` through
//! [`HistoryPlane::get`] (a store miss 409 with its gaps, a page past
//! `limit` a cursor), a bars tail and quotes now through
//! [`HistoryPlane::fetch`]. A product no linked provider
//! reads is `501 not_served` naming every provider passed over. Every answer
//! the hub fetches is written to the store under the provider that gave it,
//! and every ask is served from the store first (`source: "cache"`); a
//! metered provider (one billed per ask) answers an uncovered span `409 fetch_first`,
//! because only `fetch` buys. The window's chart corpus is NOT a source here:
//! the store is the one local store, and the
//! corpus is the window's chart history only.
//!
//! `fetch`, `data/register` and `data/dump` are the writes. `fetch` answers a
//! desk's request from the cache, else prices it with [`HistoryPlane::source`]'s
//! first provider (or the one named), refuses above the
//! device's `data_budget`, and otherwise fetches it once into
//! [`taji_trading::hub::store`]; `register` ([`super::register`]) takes a
//! file the agent brought and declares it as a dataset under `series:<name>`,
//! read back as `get/series`; `dump` drops a dataset's rows and coverage and
//! keeps its pulls, so a read buys it again.
//!
//! Answered on the connection thread, not the kernel loop: a store read
//! or a paged vendor fetch would block every other request that bounces through
//! it. That is why `kernel.rs` intercepts these routes before `send_event`.

use crate::wire::Code;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use arrow::array::RecordBatch;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub(crate) use taji_brokerage::data_request::ADJUSTMENTS;
use taji_brokerage::read::meta as read_meta;
use taji_brokerage::read::{QUOTE_DAY, StatedDay, open_end, takes};
use taji_brokerage::{
    Answer, DataProduct, DataRequest, EquitySession, Get, Got, InstrumentClass, Interval, Miss,
    Missing, Need, Part, Policy, ProviderId, ReadError, Rows, StreamAsk, Subject, Update,
    adjustment_word, parse_symbols,
};
use taji_trading::hub::products::{self, Span};
use taji_trading::hub::source;
use taji_trading::hub::sources::economic;
use taji_trading::hub::store::{self, Buyer, Paid, Store};
use taji_trading::hub::{
    DEFAULT_LIMIT, HistoryPlane, MAX_LIMIT, Page, Upstream, UpstreamStatus, conflates, got,
    held_through, next_page, page, sole_body, sole_part, stated_gaps, streamed,
};
use taji_types::{Adjustment, Timeframe, Venue};

use super::{Reply, Request, Served, answers, coverage};
use crate::data::budget;
use crate::data::chart_types::{self, ChartType};
use taji_brokerage::read::usd_string::text as usd;
use taji_trading::fold::{Fold, Grid, Slice, Step};
use taji_trading::unescape;

/// The named words `GET /read/data` lists. `get/bars` takes any multiple of a
/// unit too (`7m`), folded from the store's tier, 1m, 5m, 30m, 1h, 4h or D.
pub const TIMEFRAMES: [&str; 10] = ["1m", "5m", "15m", "30m", "1h", "4h", "D", "W", "M", "Y"];

/// `hold`'s bound on how long one live read blocks, and on its rows.
const MIN_HOLD_MS: u64 = 100;
const MAX_HOLD_MS: u64 = 60_000;
const MAX_LIVE_LIMIT: usize = 1_000;
/// The most `ticks` or `levels` a depth read takes.
pub(super) const MAX_FOLD: u16 = 1_000;
/// How often a live read looks for rows.
const LIVE_POLL: std::time::Duration = std::time::Duration::from_millis(20);
/// The reads beside the products, which take no class.
const NODE_READS: [&str; 7] = [
    "datasets",
    "coverage",
    "hub",
    "liveness",
    "freshness",
    "cache",
    "panels",
];

/// Prints are the one read whose ROW COUNT the range decides — `fetch_trades`
/// pages the whole span internally and takes no cap, and the substrate is
/// read-only. An hour of one symbol's SIP prints is what this thread will hold
/// in memory; a longer window is 400; `cursor` pages inside it.
const MAX_TRADES_SPAN: i64 = 3_600;
/// A corporate-actions endpoint is dated, not paged by count: five years
/// of one symbol is a few dozen rows, and a wider ask is a scan, not a question.
pub(crate) const MAX_ACTIONS_SPAN: i64 = 5 * 366 * 86_400;
const MAX_CALENDAR_SPAN: i64 = 366 * 86_400;
/// A market calendar (`earnings` or `corporate_actions` without `symbols`,
/// `ipos`) is read a vendor call per day, so a month at most.
const MAX_MARKET_SPAN: i64 = 31 * 86_400;
/// The products whose rows are stamped at their date's midnight (UTC; New
/// York on a venue's actions, inside the same UTC day): a date
/// reads from UTC midnight, as a daily bar's does.
pub(crate) const DATED: [DataProduct; 4] = [
    DataProduct::Earnings,
    DataProduct::CorporateActions,
    DataProduct::Ipos,
    DataProduct::IndexDaily,
];

/// The one refusal for a word a read cannot run without.
pub(super) fn needs(read: &str, word: &str) -> Reply {
    bad_ask(format!("get/{read} needs {word}"))
}

/// `product.requires()` against the query: the first word it lacks is 400,
/// before any parse and any provider is asked.
fn judge(product: DataProduct, words: &Words) -> Result<(), Reply> {
    for need in product.requires() {
        match need {
            Need::Word(word) if words.field(word).is_none() => {
                return Err(needs(product.wire(), word));
            }
            Need::OneOf(any) if !any.iter().any(|word| words.field(word).is_some()) => {
                return Err(needs(product.wire(), &format!("one of {}", any.join(", "))));
            }
            _ => {}
        }
    }
    Ok(())
}

/// One query string, read in words, each value percent-decoded, and whether
/// a date reads from UTC midnight ([`DATED`]). Every read on this node takes
/// its inputs the same way, and a field that is there but empty is an absent
/// one.
pub(super) struct Words<'a>(Vec<(&'a str, String)>, bool);

impl<'a> Words<'a> {
    pub(super) fn new(query: &'a str) -> Self {
        Self(
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .map(|(k, v)| (k, unescape(&v.replace('+', " "))))
                .collect(),
            false,
        )
    }

    /// The words of a read of `product`.
    fn of(product: DataProduct, query: &'a str) -> Self {
        Self(Self::new(query).0, DATED.contains(&product))
    }

    /// Each word and its value, as they are written.
    pub(super) fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(word, value)| (*word, value.as_str()))
    }

    pub(super) fn field(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }

    /// An instant in: see [`instant`]; a daily ask (`timeframe`) or a
    /// [`DATED`] read reads a date from UTC midnight.
    pub(super) fn seconds(&self, key: &str) -> Result<Option<i64>, Reply> {
        let Some(raw) = self.field(key) else {
            return Ok(None);
        };
        let daily = self.1
            || self
                .field("timeframe")
                .and_then(taji_types::Timeframe::from_word)
                .is_some_and(|tf| !tf.is_intraday());
        instant(key, raw, daily).map(Some)
    }

    /// `symbols` through [`parse_symbols`]: each item `kind:text`, the legs
    /// after a `spread:` one spread, each asked once. Beside them `class` is
    /// a 400: each item names its own, and one `product` does not take
    /// ([`takes`]).
    fn symbols(&self, product: DataProduct) -> Result<Vec<Subject>, Reply> {
        let read = product.wire();
        let raw = self
            .field("symbols")
            .ok_or_else(|| needs(read, "symbols"))?;
        if self.field("class").is_some() {
            return Err(bad_ask(format!(
                "get/{read} takes class only without symbols: each item names its kind (equity:AAPL)"
            )));
        }
        let items = parse_symbols(raw).map_err(bad_ask)?;
        for item in &items {
            takes(product, item).map_err(bad_ask)?;
            if product == DataProduct::Instrument {
                taji_trading::hub::front_only(item).map_err(bad_ask)?;
            }
        }
        Ok(items)
    }

    fn limit(&self, default: usize, max: usize) -> Result<usize, Reply> {
        match self.field("limit") {
            None => Ok(default),
            Some(raw) => raw
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=max).contains(n))
                .ok_or_else(|| bad_ask(format!("limit {raw}: 1..{max}"))),
        }
    }

    fn class(&self, read: &str) -> Result<InstrumentClass, Reply> {
        let word = self.field("class").ok_or_else(|| needs(read, "class"))?;
        InstrumentClass::of_wire(word).ok_or_else(|| {
            bad_ask(format!(
                "class {word}: one of {}",
                InstrumentClass::ALL.map(InstrumentClass::wire).join(" ")
            ))
        })
    }

    /// A `0|1` (or `false|true`) word, absent false.
    pub(super) fn flag(&self, key: &str) -> Result<bool, Reply> {
        match self.field(key) {
            None | Some("0" | "false") => Ok(false),
            Some("1" | "true") => Ok(true),
            Some(raw) => Err(bad_ask(format!("{key} {raw}: 0 or 1"))),
        }
    }

    /// The provider named, `None` for "choose".
    pub(super) fn provider(&self, state_dir: &Path) -> Result<Option<ProviderId>, Reply> {
        self.field("provider")
            .map(|word| provider_word(state_dir, word))
            .transpose()
    }

    /// `to`, else through `now`'s second ([`open_end`]); an `at` ask's
    /// `now` is its `at`.
    fn to(&self, now: i64) -> Result<i64, Reply> {
        Ok(self.seconds("to")?.unwrap_or(open_end(now)))
    }

    /// `from` required, `to` as [`Self::to`], and a span the read can serve —
    /// `i64::MAX` for a read that caps nothing, which is `bars`.
    fn range(&self, read: &str, now: i64, span: i64, said: &str) -> Result<(i64, i64), Reply> {
        let from = self.seconds("from")?.ok_or_else(|| needs(read, "from"))?;
        let to = self.to(now)?;
        if from >= to {
            return Err(bad_ask(format!("from {from} is not before to {to}")));
        }
        if to.saturating_sub(from) > span {
            return Err(bad_ask(format!("get/{read} spans {said}")));
        }
        Ok((from, to))
    }
}

/// An instant in, for `from`, `to` and `at` on every data read and `/fetch`:
/// epoch seconds; a `YYYY-MM-DD` New York session date, its start, or for `to`
/// the next day's so the date is whole (a daily bar is stamped at its date's
/// UTC midnight, so a `daily` ask's day starts there); or RFC 3339 with `Z` or
/// an offset, a fraction floored.
fn instant(key: &str, raw: &str, daily: bool) -> Result<i64, Reply> {
    if let Ok(seconds) = raw.parse::<i64>() {
        return Ok(seconds);
    }
    let refused = || {
        bad_ask(format!(
            "{key} is not epoch seconds, YYYY-MM-DD or RFC 3339: {raw}"
        ))
    };
    if let Ok(at) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Ok(at.timestamp());
    }
    let date = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| refused())?;
    let date = if key == "to" {
        date.succ_opt().ok_or_else(refused)?
    } else {
        date
    };
    let midnight = date.and_time(chrono::NaiveTime::MIN);
    if daily {
        return Ok(midnight.and_utc().timestamp());
    }
    taji_brokerage::reference::new_york(date, chrono::NaiveTime::MIN).ok_or_else(refused)
}

/// A `/fetch` body's `from` or `to` through [`instant`]: epoch seconds as a
/// number or a string, a date or RFC 3339 as a string; `None` where null.
pub(super) fn fetch_instant(key: &str, value: &Value, daily: bool) -> Result<Option<i64>, Reply> {
    match value {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_i64()
            .map(Some)
            .ok_or_else(|| bad_ask(format!("{key} is not an instant: {n}"))),
        Value::String(raw) => instant(key, raw, daily).map(Some),
        other => Err(bad_ask(format!("{key} is not an instant: {other}"))),
    }
}

/// `session`'s word through [`products::session_word`].
fn session_word(
    word: Option<&str>,
    timeframe: Option<Timeframe>,
) -> Result<Option<EquitySession>, Reply> {
    products::session_word(word, timeframe).map_err(bad_ask)
}

/// Whether a bars query is a tail: no `from`, a `limit`.
fn tail(words: &Words) -> bool {
    words.field("from").is_none() && words.field("limit").is_some()
}

/// The reference and tick products keyed by `symbols`, a list: one answer,
/// each row naming its symbol (`news`, `earnings` and the [`DISCLOSED`] feeds without `symbols` are the market's).
pub(crate) const KEYED: [DataProduct; 21] = [
    DataProduct::CorporateActions,
    DataProduct::News,
    DataProduct::Fundamentals,
    DataProduct::Earnings,
    DataProduct::Filings,
    DataProduct::InsiderTrades,
    DataProduct::Holdings,
    DataProduct::OwnershipStakes,
    DataProduct::ExecutiveComp,
    DataProduct::PoliticalTrades,
    DataProduct::Estimates,
    DataProduct::Ratings,
    DataProduct::Transcripts,
    DataProduct::Instrument,
    DataProduct::Details,
    DataProduct::Depth,
    DataProduct::Imbalance,
    DataProduct::Statistics,
    DataProduct::Status,
    DataProduct::IndexDaily,
    DataProduct::Constituents,
];

/// The SEC forms' and Congress's disclosures and analysts' ratings: US
/// equities, so `class` defaults to equity.
const DISCLOSED: [DataProduct; 7] = [
    DataProduct::FilingSections,
    DataProduct::InsiderTrades,
    DataProduct::Holdings,
    DataProduct::OwnershipStakes,
    DataProduct::ExecutiveComp,
    DataProduct::PoliticalTrades,
    DataProduct::Ratings,
];

/// One `get/bars`, `get/quotes` or `get/trades` query over `symbols`,
/// validated, as the read's ask and the wire's policy (the provider named,
/// `refresh`). Each item names its kind, and kinds mix; a `parent:` is a 400.
/// Bars take a timeframe and a span or a tail (no `from`, a `limit`); trades a
/// span of an hour at most; quotes a span, else now. `limit` is per symbol,
/// 1..=10,000, default 5,000.
///
/// # Errors
/// A 400 naming the missing or unknown word.
pub fn parse_list(
    product: DataProduct,
    query: &str,
    now: i64,
    state_dir: &Path,
) -> Result<(Get, Policy), Reply> {
    let read = product.wire();
    let words = Words::new(query);
    let takes = product.takes();
    for (key, _) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        products::query_word(product, key).map_err(bad_ask)?;
    }
    declared_words(product, &words)?;
    judge(product, &words)?;
    let symbols = words.symbols(product)?;
    let timeframe = words
        .field("timeframe")
        .map(|word| products::timeframe_word(word).map_err(bad_ask))
        .transpose()?;
    let session = session_word(words.field("session"), timeframe)?;
    let span = |cap: i64, said: &str| {
        words
            .range(read, now, cap, said)
            .map(|(from, to)| (Some(from), to))
    };
    let mut rest = BTreeMap::new();
    let (from, to) = match product {
        // A tail with no `to` runs to the walk's clock, whatever the caller's.
        DataProduct::Bars | DataProduct::Quotes if tail(&words) => (
            None,
            words
                .seconds("to")?
                .unwrap_or(now.max(taji_types::clock::now().as_second())),
        ),
        DataProduct::Trades | DataProduct::OptionFlow => span(MAX_TRADES_SPAN, "an hour at most")?,
        _ if product == DataProduct::Bars || words.field("from").is_some() => span(i64::MAX, "")?,
        // A now read's `to` rides as its word.
        _ => {
            if let Some(to) = words.seconds("to")? {
                rest.insert("to".to_string(), to.to_string());
            }
            (None, now)
        }
    };
    for key in takes {
        if !taji_plugin::READ_WORDS.contains(key)
            && let Some(value) = words.field(key)
        {
            rest.insert((*key).to_string(), value.to_string());
        }
    }
    let adjustment = basis_word(&words)?;
    let refresh = words.flag("refresh")?;
    // A quote read without `from` is a tail only when it asks a `limit`.
    let limit = if product == DataProduct::Quotes && from.is_none() && !tail(&words) {
        None
    } else {
        Some(words.limit(DEFAULT_LIMIT, MAX_LIMIT)?)
    };
    let policy = Policy {
        provider: words.provider(state_dir)?,
        refresh,
        wait: words.flag("wait")?,
        store_only: words.flag("store_only")?,
        ..Policy::default()
    };
    let g = Get {
        provider: policy.provider,
        timeframe,
        adjustment,
        session,
        words: rest,
        limit,
        from,
        ..Get::new(product, symbols, to)
    };
    Ok((g, policy))
}

/// A query's `adjustment` word as its basis.
fn basis_word(words: &Words) -> Result<Option<Adjustment>, Reply> {
    words
        .field("adjustment")
        .map(|word| products::basis_word(word).map_err(bad_ask))
        .transpose()
}

/// One `get/<product>` query, validated: a `class`, only the words the
/// product `takes`, the provider named (`None` is "choose"), and the range
/// rules. `to` defaults through now where `from` is given ([`Words::to`]),
/// and without one rides as its word; `limit` to 5,000.
///
/// # Errors
/// A 400 naming the missing or unknown word.
pub fn parse_product(
    product: DataProduct,
    query: &str,
    now: i64,
    state_dir: &Path,
) -> Result<(Get, Policy), Reply> {
    let read = product.wire();
    let words = Words::of(product, query);
    let takes = product.takes();
    for (key, _) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        products::query_word(product, key).map_err(bad_ask)?;
    }
    judge(product, &words)?;
    // A product some source reads market-wide, the disclosure feeds and a
    // filings text search without symbols are the market's.
    let market_wide = (products::any_market_wide(product)
        || DISCLOSED.contains(&product)
        || (product == DataProduct::Filings && words.field("text").is_some()))
        && words.field("symbols").is_none();
    let symbols = if (KEYED.contains(&product) && !market_wide) || product == DataProduct::Chains {
        words.symbols(product)?
    } else {
        Vec::new()
    };
    // A search naming no text is a listing of equities, or of a root's
    // futures, unless the query names a class; a read of items is each
    // item's own.
    let contracts = words.field("contracts").is_some();
    let text = words.field("search").is_some();
    let class = match (product, words.field("class"), contracts) {
        _ if !symbols.is_empty() => None,
        (DataProduct::Search, None, false) if !text => Some(InstrumentClass::Equity),
        (DataProduct::Search, None, true) if !text => Some(InstrumentClass::Future),
        (p, None, _) if DISCLOSED.contains(&p) => Some(InstrumentClass::Equity),
        // Every offering is an equity listing: no class to choose.
        (DataProduct::Ipos, None, _) => Some(InstrumentClass::Equity),
        (DataProduct::Ipos, Some(_), _) => return Err(bad_ask("get/ipos takes no class")),
        _ => Some(words.class(read)?),
    };
    if product == DataProduct::Search {
        // Text finds, its absence lists: a word of the other mode is a mistake.
        let (other, said) = match text {
            true => (
                &[
                    "symbols",
                    "exchanges",
                    "contracts",
                    "members",
                    "lists",
                    "from",
                    "to",
                ][..],
                "without search",
            ),
            false => (
                &["criteria", "projection", "exact", "first"][..],
                "with search",
            ),
        };
        if let Some(word) = other.iter().find(|word| words.field(word).is_some()) {
            return Err(bad_ask(format!("get/search takes {word} {said}")));
        }
        // An exact lookup is the kernel's listings, contracts and store alone.
        if words.flag("exact")? && words.field("provider").is_some() {
            return Err(bad_ask("get/search takes exact without provider"));
        }
    }
    if contracts && class != Some(InstrumentClass::Future) {
        return Err(bad_ask("get/search takes contracts on class future"));
    }
    // A listing's `symbols` names equities, each an item.
    if product == DataProduct::Search
        && let Some(listed) = words.field("symbols")
    {
        let items = parse_symbols(listed).map_err(bad_ask)?;
        if let Some(item) = items
            .iter()
            .find(|item| item.class() != Some(InstrumentClass::Equity))
        {
            return Err(bad_ask(format!("get/search lists equities, not {item}")));
        }
    }
    // A symbol list (a `members` or `lists` word) is its own listing, of equities.
    if let Some(word) = ["members", "lists"]
        .into_iter()
        .find(|word| words.field(word).is_some())
    {
        if class != Some(InstrumentClass::Equity) {
            return Err(bad_ask(format!("get/search takes {word} on class equity")));
        }
        let listing = ["symbols", "exchanges", "contracts", "members", "lists"];
        if let Some(other) = listing
            .iter()
            .find(|other| **other != word && words.field(other).is_some())
        {
            return Err(bad_ask(format!("get/search takes {word} without {other}")));
        }
    }
    if product == DataProduct::Search
        && !contracts
        && (words.field("from").is_some() || words.field("to").is_some())
    {
        return Err(bad_ask("get/search takes from and to with contracts"));
    }
    let provider = words.provider(state_dir)?;
    let session = session_word(words.field("session"), None)?;
    let (from, to) = match product {
        DataProduct::Ipos => words
            .range(read, now, MAX_MARKET_SPAN, "31 days at most")
            .map(|(f, t)| (Some(f), Some(t)))?,
        DataProduct::Earnings | DataProduct::CorporateActions if market_wide => words
            .range(
                read,
                now,
                MAX_MARKET_SPAN,
                "31 days at most without symbols",
            )
            .map(|(f, t)| (Some(f), Some(t)))?,
        DataProduct::CorporateActions => words
            .range(read, now, MAX_ACTIONS_SPAN, "5 years at most")
            .map(|(f, t)| (Some(f), Some(t)))?,
        // Its store span needs both ends (`products::serve_range`).
        DataProduct::News => words
            .range(read, now, i64::MAX, "")
            .map(|(f, t)| (Some(f), Some(t)))?,
        // Its span ends at `at`, not now ([`parse_chains`]).
        DataProduct::Chains => (None, None),
        DataProduct::Instrument if words.field("from").is_some() => words
            .range(read, now, MAX_CALENDAR_SPAN, "a year at most")
            .map(|(f, t)| (Some(f), Some(t)))?,
        _ if words.field("from").is_some() => words
            .range(read, now, i64::MAX, "")
            .map(|(f, t)| (Some(f), Some(t)))?,
        _ => (None, words.seconds("to")?),
    };
    // A text search keeps its own cut (25), the insider feed its own count
    // (100 filings), and a fund's holdings its whole report and an index or a
    // fund its every member, unless `limit` is named.
    let found = (product == DataProduct::Search && text
        || product == DataProduct::InsiderTrades
        || product == DataProduct::Constituents
        || product == DataProduct::Holdings && words.field("filer").is_some())
        && words.field("limit").is_none();
    // A filings page is the hundred newest, EFTS's page; a stakes page a
    // hundred rows, each a filing's request.
    let default = if matches!(product, DataProduct::Filings | DataProduct::OwnershipStakes) {
        100
    } else {
        DEFAULT_LIMIT
    };
    let limit = if takes.contains(&"limit") && !found {
        Some(words.limit(default, MAX_LIMIT)?)
    } else {
        None
    };
    let mut rest = BTreeMap::new();
    for key in takes {
        let named =
            *key == "symbols" && (product == DataProduct::Chains || KEYED.contains(&product));
        if !named
            && !matches!(
                *key,
                "from"
                    | "to"
                    | "limit"
                    | "at"
                    | "store_only"
                    | "session"
                    | "adjustment"
                    | "first"
                    | "where"
                    | "sort_by"
            )
            && let Some(value) = words.field(key)
        {
            rest.insert((*key).to_string(), value.to_string());
        }
    }
    if product == DataProduct::Chains
        && rest.keys().any(|k| k.starts_with("expiry"))
        && rest.keys().any(|k| k.starts_with("dte"))
    {
        return Err(bad_ask("expiry words and dte words do not mix"));
    }
    if product == DataProduct::Screener {
        hotlist_words(class.unwrap_or(InstrumentClass::Equity), &rest)?;
    }
    if let (None, Some(to)) = (from, to) {
        rest.insert("to".to_string(), to.to_string());
    }
    let adjustment = basis_word(&words)?;
    let policy = Policy {
        provider,
        refresh: words.flag("refresh")?,
        wait: words.flag("wait")?,
        first: words.flag("first")?,
        ..Policy::default()
    };
    let g = Get {
        provider,
        class,
        timeframe: rest
            .get("timeframe")
            .and_then(|word| Timeframe::from_word(word)),
        adjustment,
        session,
        words: rest,
        limit,
        from,
        ..Get::new(product, symbols, to.unwrap_or(now))
    };
    products::fundamental_kind(&g).map_err(read_refusal)?;
    products::period_and_call(&g).map_err(read_refusal)?;
    Ok((g, policy))
}

/// A seated plugin product's words, each one named held to its declaration:
/// its type, bounds and `values`. Another product passes.
///
/// # Errors
/// A 400 naming the word and what it falls short of.
fn declared_words(product: DataProduct, words: &Words) -> Result<(), Reply> {
    let Some(declared) = crate::plugin::product_words(product.wire()) else {
        return Ok(());
    };
    for word in &declared {
        let Some(raw) = words.field(&word.name) else {
            continue;
        };
        word_value(word, raw)
            .and_then(|value| taji_indicators_host::taken(word, &value))
            .map_err(|why| bad_ask(format!("get/{} {}={raw}: {why}", product.wire(), word.name)))?;
    }
    Ok(())
}

/// `raw`, a query's text, as plugin word `word`'s type holds it.
///
/// # Errors
/// The sentence saying it is not of that type.
pub(crate) fn word_value(word: &taji_plugin::Word, raw: &str) -> Result<Value, String> {
    let (value, a) = match word.r#type {
        taji_plugin::WordType::Int => (raw.parse::<i64>().ok().map(Value::from), "an int"),
        taji_plugin::WordType::Float => (
            (raw.parse::<f64>().ok())
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number),
            "a float",
        ),
        taji_plugin::WordType::Bool => (
            match raw {
                "0" | "false" => Some(Value::Bool(false)),
                "1" | "true" => Some(Value::Bool(true)),
                _ => None,
            },
            "a bool",
        ),
        taji_plugin::WordType::String => (Some(Value::from(raw)), "a string"),
    };
    value.ok_or_else(|| format!("{raw} is not {a}"))
}

/// A `screener` ask's hotlist words: `list` one of the standard
/// hotlists ([`products::HOTLISTS`]) or a provider-named list
/// ([`products::named_list`]), on equities, alone of the scan words a provider
/// names its own scan by; `market` only beside a standard one. Which provider
/// ranks it on that market, or names it, is the hub's (`products::why_not`).
fn hotlist_words(class: InstrumentClass, rest: &BTreeMap<String, String>) -> Result<(), Reply> {
    let Some(list) = rest.get("list") else {
        return match rest.contains_key("market") {
            true => Err(bad_ask("get/screener takes market with list")),
            false => Ok(()),
        };
    };
    let named = products::named_list(list).is_some();
    if !named && !products::HOTLISTS.contains(&list.as_str()) {
        return Err(bad_ask(format!(
            "list {list}: one of {}, or <provider>:<slug>",
            products::HOTLISTS.join(" ")
        )));
    }
    if named && rest.contains_key("market") {
        return Err(bad_ask(format!(
            "list {list} is its provider's; not market"
        )));
    }
    if class != InstrumentClass::Equity {
        return Err(bad_ask("get/screener takes list on class equity"));
    }
    if let Some(word) = ["scan", "sort", "filter", "frequency"]
        .into_iter()
        .find(|word| rest.contains_key(*word))
    {
        return Err(bad_ask(format!(
            "list names its scan per provider; not {word}"
        )));
    }
    Ok(())
}

/// The screener's figures a `where` test or a `sort_by` names.
const FIGURES: [&str; 5] = ["last", "change", "change_pct", "volume", "trade_count"];

/// `get/screener`'s and a plugin product's own words, which the kernel applies
/// to the rows served and asks of no provider: `where`, tests `<figure>.gt.<n>`
/// or `<figure>.lt.<n>` joined by commas, each row passing every one (a row
/// without the figure fails it); `sort_by`, `symbol` or a figure, then `.asc`
/// (the default) or `.desc`, empty values last either way and ties in the
/// served order. A figure is one of [`FIGURES`] on the screener, one of its
/// number columns ([`Screen::numbers`]) on a plugin product, whose rows hold no
/// `symbol` to sort by.
#[derive(Default)]
struct Screen {
    /// Each test's figure, whether it is `gt` (else `lt`), and its bound.
    tests: Vec<(&'static str, bool, Decimal)>,
    /// The column and whether it sorts descending.
    sort: Option<(&'static str, bool)>,
}

impl Screen {
    fn of(words: &Words, figures: &[&'static str], by_symbol: bool) -> Result<Self, Reply> {
        let figure = |name: &str| figures.iter().copied().find(|f| *f == name);
        let tests = words
            .field("where")
            .into_iter()
            .flat_map(|tests| tests.split(','))
            .map(|test| {
                let mut parts = test.splitn(3, '.');
                let (name, op, bound) = (parts.next(), parts.next(), parts.next());
                let figure = name.and_then(figure);
                let above = match op {
                    Some("gt") => Some(true),
                    Some("lt") => Some(false),
                    _ => None,
                };
                let bound = bound.and_then(|b| b.parse::<Decimal>().ok());
                figure
                    .zip(above)
                    .zip(bound)
                    .map(|((figure, above), bound)| (figure, above, bound))
                    .ok_or_else(|| {
                        bad_ask(format!(
                            "where {test}: <figure>.gt.<n> or <figure>.lt.<n>, a figure one of {}",
                            figures.join(" ")
                        ))
                    })
            })
            .collect::<Result<_, _>>()?;
        let sort = words
            .field("sort_by")
            .map(|raw| {
                let (name, dir) = raw.split_once('.').unwrap_or((raw, "asc"));
                let column = if by_symbol && name == "symbol" {
                    Some("symbol")
                } else {
                    figure(name)
                };
                let descending = match dir {
                    "asc" => Some(false),
                    "desc" => Some(true),
                    _ => None,
                };
                column.zip(descending).ok_or_else(|| {
                    bad_ask(format!(
                        "sort_by {raw}: {}a figure ({}), then .asc or .desc",
                        if by_symbol { "symbol or " } else { "" },
                        figures.join(" ")
                    ))
                })
            })
            .transpose()?;
        Ok(Self { tests, sort })
    }

    /// `product`'s Float64, Int64 and Decimal128 columns but the kernel's.
    fn numbers(product: DataProduct) -> Vec<&'static str> {
        use arrow::datatypes::DataType;
        (product.own().into_iter())
            .flat_map(|own| own.schema.fields().iter())
            .filter(|f| {
                matches!(
                    f.data_type(),
                    DataType::Float64 | DataType::Int64 | DataType::Decimal128(..)
                ) && !taji_plugin::KERNELS.contains(&f.name().as_str())
            })
            .map(|f| f.name().as_str())
            .collect()
    }

    fn is_empty(&self) -> bool {
        self.tests.is_empty() && self.sort.is_none()
    }

    /// `reply`, a plugin product's 200 Arrow answer, screened (a fold's rows hold its
    /// product's columns): 422 where it pages on by a cursor, whose pages take no other word.
    fn answer(&self, reply: Reply) -> Reply {
        let unread = |e: &dyn std::fmt::Display| {
            Reply::refusal(Code::Internal, format!("a screened answer unread: {e}"))
        };
        let rows = match taji_brokerage::read::decode_ipc(&reply.body) {
            Ok(rows) => rows,
            Err(e) => return unread(&e),
        };
        if rows.schema().metadata().contains_key("cursor") {
            return read_refusal(ReadError::TooManyRows {
                reason: "too many rows to filter or sort; narrow from/to".into(),
            });
        }
        match self.apply(rows) {
            Ok(rows) => Reply {
                body: taji_brokerage::read::encode_ipc(&rows),
                ..reply
            },
            Err(e) => unread(&e),
        }
    }

    /// `rows` kept to those passing every test, then sorted.
    fn apply(&self, rows: RecordBatch) -> Result<RecordBatch, arrow::error::ArrowError> {
        use arrow::array::{Array, AsArray, BooleanArray, UInt32Array};
        use arrow::datatypes::{DataType, Decimal128Type, Float64Type, Int64Type};
        fn number(column: &dyn Array, i: usize) -> Option<Decimal> {
            if column.is_null(i) {
                return None;
            }
            match column.data_type() {
                DataType::Float64 => <Decimal as rust_decimal::prelude::FromPrimitive>::from_f64(
                    column.as_primitive::<Float64Type>().value(i),
                ),
                DataType::Int64 => Some(column.as_primitive::<Int64Type>().value(i).into()),
                _ => taji_brokerage::read::dec_at(column.as_primitive::<Decimal128Type>(), i),
            }
        }
        let mut rows = rows;
        if !self.tests.is_empty() {
            let tests = self
                .tests
                .iter()
                .map(|(figure, above, bound)| {
                    let column = rows.column(rows.schema().index_of(figure)?).clone();
                    Ok((column, *above, *bound))
                })
                .collect::<Result<Vec<_>, arrow::error::ArrowError>>()?;
            let keep: BooleanArray = (0..rows.num_rows())
                .map(|i| {
                    Some(
                        tests
                            .iter()
                            .all(|(column, above, bound)| match number(column, i) {
                                Some(value) if *above => value > *bound,
                                Some(value) => value < *bound,
                                None => false,
                            }),
                    )
                })
                .collect();
            rows = arrow::compute::filter_record_batch(&rows, &keep)?;
        }
        if let Some((name, descending)) = self.sort {
            let column = rows.column(rows.schema().index_of(name)?);
            let options = arrow::compute::SortOptions {
                descending,
                nulls_first: false,
            };
            let order = arrow::array::make_comparator(column, column, options)?;
            let mut at: Vec<usize> = (0..rows.num_rows()).collect();
            at.sort_by(|a, b| order(*a, *b));
            let at = UInt32Array::from_iter_values(at.into_iter().map(|i| i as u32));
            rows = arrow::compute::take_record_batch(&rows, &at)?;
        }
        Ok(rows)
    }
}

/// A provider word or an account handle, as `link.prefer` takes it.
pub(super) fn provider_word(state_dir: &Path, word: &str) -> Result<ProviderId, Reply> {
    taji_trading::hub::provider_of_word(state_dir, word).ok_or_else(|| {
        bad_ask(format!(
            "provider {word}: a provider ({}) or an account handle off link.accounts",
            (taji_trading::hub::capped().into_iter())
                .map(|(p, _)| p.wire())
                .collect::<Vec<_>>()
                .join(" ")
        ))
    })
}

/// The first of the user's list for `product` of `class`, the ask's own lift.
pub(crate) fn preferred(product: DataProduct, class: InstrumentClass) -> Option<ProviderId> {
    taji_trading::hub::preferred(&taji_persist::state_dir(), product, class)
        .first()
        .copied()
}

/// 422: a provider the ask names holds no credential here, or its data is
/// switched off; 409 where the locked vault holds it.
fn not_linked(provider: ProviderId) -> Reply {
    read_refusal(crate::entitlements::link::not_read(provider))
}

/// Whether an ask may name `p`: a data provider here, or one `hub` holds
/// unseated (a refused plugin's source among them), whose read `hub` refuses
/// in its own words.
pub(super) fn pinnable(hub: &dyn HistoryPlane, p: ProviderId) -> bool {
    crate::entitlements::link::data_providers().contains(&p) || unseated(hub, p).is_some()
}

/// Whether an ask may pin `p`: `None` a data provider linked and on; `Some`
/// one `hub` holds unseated, with what a read pinned to it is refused
/// ([`taji_trading::hub::source::not_running`]'s `why`). Else
/// [`crate::entitlements::link::not_read`]'s refusal: `not_linked`,
/// `vault_locked` or off.
///
/// # Errors
/// That refusal.
pub(crate) fn pin(hub: &dyn HistoryPlane, p: ProviderId) -> Result<Option<String>, ReadError> {
    if let Some(why) = unseated(hub, p) {
        return Ok(Some(why));
    }
    if !pinnable(hub, p) || crate::entitlements::link::locked_providers().contains(&p) {
        return Err(crate::entitlements::link::not_read(p));
    }
    Ok(None)
}

/// What `hub` refuses a read of `p` for, where it holds `p` unseated.
fn unseated(hub: &dyn HistoryPlane, p: ProviderId) -> Option<String> {
    let unseated = hub.hub()?.unseated();
    unseated
        .into_iter()
        .find(|(q, _)| *q == p)
        .map(|(_, why)| why)
}

/// A typed read's answer: one Arrow IPC stream, one batch.
pub const ARROW: &str = "application/vnd.apache.arrow.stream";

/// `get/bars`: a span through [`HistoryPlane::get`], a tail through
/// [`HistoryPlane::fetch`]. A span with `at` and no `to` ends through `at`'s
/// second.
fn parse_bars(query: &str, now: i64) -> Result<(Get, Policy), Reply> {
    let at = Words::new(query).seconds("at")?;
    let ends_at = at.filter(|_| Words::new(query).field("to").is_none());
    let (g, policy) = parse_list(
        DataProduct::Bars,
        query,
        ends_at.unwrap_or(now),
        &taji_persist::state_dir(),
    )?;
    if at.is_some() && g.from.is_none() {
        return Err(bad_ask("get/bars with at needs a from"));
    }
    Ok((Get { at, ..g }, policy))
}

/// `get/bars` as the hub answers it: the bars of a span or a tail. Every
/// in-kernel reader of bars reads this, never the wire's Arrow.
///
/// # Errors
/// The wire's JSON refusal: a 400 word, a 409 miss, or the read's refusal
/// (every symbol missing: the first entry's status, the whole answer).
pub fn bars(query: &str, hub: &dyn HistoryPlane, now: i64) -> Result<Answer, Reply> {
    let (g, policy) = parse_bars(query, now)?;
    first_answer(&g, &policy, hub, now)
}

/// A typed `g`'s first page as the hub answers it, for an in-kernel reader
/// that names its items rather than spelling a query
/// ([`crate::indicators::read_actions`], [`crate::watches::read_bars`]).
///
/// # Errors
/// As [`bars`].
pub fn answer(g: &Get, policy: &Policy, hub: &dyn HistoryPlane, now: i64) -> Result<Answer, Reply> {
    first_answer(g, policy, hub, now)
}

/// A `get/<read>` refusal as an in-kernel reader words it: its `error`,
/// then its `reason`.
pub(crate) fn refusal_words(refused: &Reply, read: &str) -> String {
    let body: Value = serde_json::from_slice(&refused.body).unwrap_or_default();
    let why = body["error"].as_str().map_or_else(
        || format!("{} from get/{read}", refused.status),
        str::to_string,
    );
    match body["reason"].as_str().filter(|reason| !reason.is_empty()) {
        Some(reason) => format!("{why}: {reason}"),
        None => why,
    }
}

/// `g`'s first page as an answer, every refusal the wire's JSON reply.
fn first_answer(
    g: &Get,
    policy: &Policy,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Result<Answer, Reply> {
    let answer = match typed_page(g, policy, hub, now)? {
        Err(refused) => return Err(read_refusal(refused)),
        Ok(Err(miss)) => return Err(miss_reply(&miss)),
        Ok(Ok(page)) => page.answer,
    };
    match whole_refusal(&answer) {
        Some(refused) => Err(refused),
        None => Ok(answer),
    }
}

/// `g`'s first page at `now`: a bars tail and quotes now off
/// [`HistoryPlane::fetch`], any other read [`page`]'s. A named provider not
/// linked now is 422.
fn typed_page(
    g: &Get,
    policy: &Policy,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Result<Result<Result<Page, Miss>, ReadError>, Reply> {
    linked_pin(hub, policy)?;
    let whole = |answer: Result<Answer, ReadError>| {
        answer.map(|answer| {
            Ok(Page {
                answer,
                cursor: None,
            })
        })
    };
    let answer = match (g.product, g.from, g.at) {
        (DataProduct::Bars, None, None) => {
            whole(crate::block_on(hub.fetch(g, policy, &Paid::default())))
        }
        (DataProduct::Quotes, None, _) if products::quote_tail(g) => {
            whole(crate::block_on(hub.fetch(g, policy, &Paid::default())))
        }
        (DataProduct::Quotes, None, _) => whole(crate::block_on(async {
            let g = Get {
                at: Some(taji_types::clock::now().as_second()),
                ..g.clone()
            };
            let mut answer = hub.fetch(&g, policy, &Paid::default()).await?;
            with_day(&mut answer, hub, now).await;
            Ok(answer)
        })),
        _ => crate::block_on(page(hub, g, policy, now)),
    };
    let late_by = |mut page: Page| {
        late(&mut page.answer, g.product, hub);
        page
    };
    Ok(answer.map(|page| page.map(late_by)))
}

/// A chains part's metadata key: how many seconds late a delayed feed's chain runs.
pub(super) const DELAY_S: &str = "delay_s";

/// How many seconds late `batch`, a chain `provider` served of an underlying of `class`, runs:
/// its provider's declared delay where its feed is delayed
/// ([`taji_trading::hub::chain_delay_s`]), `None` where it is not or none is declared.
pub(super) fn chain_late(
    batch: &RecordBatch,
    provider: ProviderId,
    class: Option<InstrumentClass>,
    grants: &taji_trading::hub::grants::Grants,
) -> Option<i64> {
    read_meta::of(batch, read_meta::FEED)
        .is_some_and(taji_trading::hub::delayed_feed)
        .then(|| taji_trading::hub::chain_delay_s(provider, class, grants))
        .flatten()
}

/// Each `quotes` or `trades` part's delayed rows with how many seconds late its provider runs
/// ([`taji_brokerage::read::with_delay`] of [`taji_trading::hub::delay_s`]), and a delayed
/// feed's `chains` part with it as its [`DELAY_S`]; any other product's as they are.
fn late(answer: &mut Answer, product: DataProduct, hub: &dyn HistoryPlane) {
    if !matches!(
        product,
        DataProduct::Quotes | DataProduct::Trades | DataProduct::Chains
    ) {
        return;
    }
    let grants = hub.grants();
    for part in &mut answer.parts {
        let (Some(provider), Some(class), Some(batch)) =
            (part.provider, part.class, part.rows.batch())
        else {
            continue;
        };
        if product != DataProduct::Chains {
            let delay_s = taji_trading::hub::delay_s(provider, class, Some(product), &grants);
            part.rows = Rows::Batch(taji_brokerage::read::with_delay(batch.clone(), delay_s));
            continue;
        }
        let Some(delay_s) = chain_late(batch, provider, Some(class), &grants) else {
            continue;
        };
        let mut meta = batch.schema().metadata().clone();
        meta.insert(DELAY_S.to_string(), delay_s.to_string());
        let schema = std::sync::Arc::new(batch.schema().as_ref().clone().with_metadata(meta));
        part.rows = Rows::Batch(batch.clone().with_schema(schema).expect("metadata alone"));
    }
}

/// A read naming a provider not [`pinnable`] is refused.
fn linked_pin(hub: &dyn HistoryPlane, policy: &Policy) -> Result<(), Reply> {
    match policy.provider {
        Some(named) if !pinnable(hub, named) => Err(not_linked(named)),
        _ => Ok(()),
    }
}

/// Each quote part's rows with their day figures ([`Days::fill`]).
async fn with_day(answer: &mut Answer, hub: &dyn HistoryPlane, now: i64) {
    use taji_brokerage::read::{QuoteRow, quotes_batch};
    let now = jiff::Timestamp::from_second(now).unwrap_or_else(|_| taji_types::clock::now());
    let mut days = Days::default();
    for part in &mut answer.parts {
        let Some(batch) = part.rows.batch() else {
            continue;
        };
        let mut rows: Vec<QuoteRow> = (0..batch.num_rows())
            .filter_map(|i| QuoteRow::of(batch, i))
            .collect();
        if rows.len() != batch.num_rows() {
            continue;
        }
        let Some(item) = part.symbol.clone() else {
            continue;
        };
        days.fill(&mut rows, &[item], hub, now).await;
        part.rows = Rows::Batch(quotes_batch(&rows));
    }
}

/// Each symbol's [`taji_trading::quotes::Day`], held by the watch host for
/// the watchlist's rows and by each tick stream, read once and again only
/// once its next session began, or [`taji_trading::quotes::PREV_REREAD_S`]
/// on while its previous close is not served. A refused read holds an empty day until a
/// retry, 60 s after the refusal and doubling per consecutive one to 15 min;
/// the count rides in the entry's third field.
#[derive(Default)]
pub(crate) struct Days(BTreeMap<Subject, (taji_trading::quotes::Day, Option<i64>, u32)>);

impl Days {
    /// `item`'s day at `now`, read off `hub` where none is held or its next
    /// session began; `None` for a class with none (forex), and for a spread,
    /// whose row states no day.
    pub(crate) async fn day(
        &mut self,
        item: &Subject,
        hub: &dyn HistoryPlane,
        now: jiff::Timestamp,
    ) -> Option<&taji_trading::quotes::Day> {
        use InstrumentClass::{Crypto, Equity, Future, Index};
        if matches!(item, Subject::Spread(_))
            || !matches!(
                item.class(),
                Some(Equity | Index | Future | Crypto | InstrumentClass::Option)
            )
        {
            return None;
        }
        Some(self.held_day(item, hub, now).await)
    }

    /// [`Self::day`] for any class: the watchlist states a pair's day too.
    pub(crate) async fn held_day(
        &mut self,
        item: &Subject,
        hub: &dyn HistoryPlane,
        now: jiff::Timestamp,
    ) -> &taji_trading::quotes::Day {
        use taji_trading::quotes;
        let stale = self
            .0
            .get(item)
            .is_none_or(|(_, next, _)| next.is_some_and(|at| now.as_second() >= at));
        if stale {
            let refusals = self.0.get(item).map_or(0, |held| held.2);
            let (day, next, refusals) = match quotes::day(hub, item, now).await {
                Ok(day) => {
                    let mut next = quotes::figures(&day, None, now).next.map(|next| next.at);
                    // A previous daily bar not served yet, read again.
                    if day.prev_close.is_none() {
                        let soon = now.as_second() + quotes::PREV_REREAD_S;
                        next = Some(next.map_or(soon, |at| at.min(soon)));
                    }
                    (day, next, 0)
                }
                Err(refused) => {
                    let why = taji_trading::hub::reason(&refused);
                    log::warn!("quotes: no day for {item}: {why}");
                    let wait = (60_i64 << refusals.min(4)).min(15 * 60);
                    let retry = now.as_second() + wait;
                    (quotes::Day::of(item, now), Some(retry), refusals + 1)
                }
            };
            self.0.insert(item.clone(), (day, next, refusals));
        }
        &self.0[item].0
    }

    /// Drops `item`'s held day, so the next [`Self::day`] reads it again.
    pub(crate) fn forget(&mut self, item: &Subject) {
        self.0.remove(item);
    }

    /// The earliest UTC second a held day is read again.
    pub(super) fn due(&self) -> Option<i64> {
        self.0.values().filter_map(|(_, next, _)| *next).min()
    }

    /// Each row among `items` (a row names its item's key) as [`Self::figure`].
    pub(super) async fn fill(
        &mut self,
        rows: &mut [taji_brokerage::read::QuoteRow],
        items: &[Subject],
        hub: &dyn HistoryPlane,
        now: jiff::Timestamp,
    ) {
        for row in rows {
            let Some(item) = items.iter().find(|item| item.key() == row.symbol) else {
                continue;
            };
            self.figure(row, item, hub, now).await;
        }
    }

    /// `row`, of `item`, with its day figures in place: what its provider
    /// states of the day, where it is [`taji_trading::quotes::standing`], the
    /// rest [`taji_trading::quotes`]' over its [`Self::day`] and its `last`, each
    /// named in `computed`. A class with no day has the change off a stated
    /// previous close alone.
    pub(super) async fn figure(
        &mut self,
        row: &mut taji_brokerage::read::QuoteRow,
        item: &Subject,
        hub: &dyn HistoryPlane,
        now: jiff::Timestamp,
    ) {
        use taji_trading::quotes::{on_one_base, standing, stated_figures};
        let mut stated = StatedDay {
            prev_close: row.prev_close,
            change: row.change,
            change_pct: row.change_pct,
        };
        let served = if let Some(day) = self.day(item, hub, now).await {
            let last = row
                .last
                .map(|price| (price, row.last_ts.unwrap_or(row.ts) / 1_000_000));
            stated = standing(day, stated, now);
            let figures = stated_figures(day, stated, last, now);
            row.session_close = figures.session_close;
            row.session_change = figures.session_change;
            row.session_change_pct = figures.session_change_pct;
            row.market_session = figures.session.map(str::to_string);
            row.next_session = figures.next.map(|next| next.session.to_string());
            row.next_at = figures.next.map(|next| next.at * 1_000_000);
            StatedDay {
                prev_close: figures.prev_close,
                change: figures.change,
                change_pct: figures.change_pct,
            }
        } else {
            on_one_base(stated, None, row.last)
        };
        (row.prev_close, row.change, row.change_pct) =
            (served.prev_close, served.change, served.change_pct);
        // A change stated beside no base was not served: Taji's is.
        let kept = stated.prev_close.map(|_| stated).unwrap_or_default();
        let figures = [
            (kept.prev_close, row.prev_close),
            (kept.change, row.change),
            (kept.change_pct, row.change_pct),
            (None, row.session_close),
            (None, row.session_change),
            (None, row.session_change_pct),
        ];
        row.computed = (QUOTE_DAY.iter().zip(figures))
            .filter(|(_, (stated, served))| stated.is_none() && served.is_some())
            .map(|(name, _)| (*name).to_string())
            .collect();
    }
}

/// A quotes stream's ticks folded per symbol: each a row of the symbol's
/// newest book beside its newest print ([`QuoteRow::of_ticks`]). A tick that
/// states no day keeps the previous close its provider stated last, so its
/// change is worked out on that base while it is
/// [`standing`](taji_trading::quotes::standing).
///
/// [`QuoteRow::of_ticks`]: taji_brokerage::read::QuoteRow::of_ticks
#[derive(Default)]
pub(super) struct Quoted(BTreeMap<String, Ticked>);

/// One symbol's newest ticks.
#[derive(Default)]
struct Ticked {
    quote: Option<taji_brokerage::QuoteTick>,
    trade: Option<taji_brokerage::TradeTick>,
    /// The previous close stated last, by whom and when (ns).
    base: Option<(Decimal, ProviderId, i64)>,
}

impl Quoted {
    /// The row of `update`'s symbol after it; `None` for an update no tick.
    pub(super) fn fold(&mut self, update: &Update) -> Option<taji_brokerage::read::QuoteRow> {
        let (symbol, class, provider, at, stated) = match update {
            Update::Quote(q) => (&q.symbol, q.class, q.provider, q.ts_init, q.day),
            Update::Trade(t) => (&t.symbol, t.class, t.provider, t.ts_init, None),
            _ => return None,
        };
        let held = self.0.entry(symbol.clone()).or_default();
        match update {
            Update::Quote(q) => held.quote = Some(q.clone()),
            Update::Trade(t) => held.trade = Some(t.clone()),
            _ => {}
        }
        if let Some(prev_close) = stated.and_then(|day| day.prev_close) {
            held.base = Some((prev_close, provider, at));
        }
        if let Some(quote) = &mut held.quote {
            quote.day = stated.or_else(|| {
                let (prev_close, by, since) = held.base?;
                (by == provider && one_session((class, symbol), since, at)).then(|| StatedDay {
                    prev_close: Some(prev_close),
                    ..StatedDay::default()
                })
            });
        }
        Some(taji_brokerage::read::QuoteRow::of_ticks(
            symbol,
            Some(provider),
            held.quote.as_ref(),
            held.trade.as_ref(),
        ))
    }
}

/// Whether `a` and `b` (ns) are in one session of the item's quote day
/// ([`taji_trading::quotes::Day::of`]): past it, a previous close is of the
/// session before.
fn one_session((class, symbol): (InstrumentClass, &str), a: i64, b: i64) -> bool {
    let Ok(item) = Subject::of_row(class, symbol) else {
        return false;
    };
    let session = |ns: i64| {
        let at = jiff::Timestamp::from_nanosecond(i128::from(ns)).ok()?;
        Some(taji_trading::quotes::Day::of(&item, at).session_date)
    };
    session(a) == session(b)
}

/// `g` as its Arrow answer ([`arrow_reply`]), its rows `screen`ed.
fn typed_reply(
    g: &Get,
    policy: &Policy,
    screen: &Screen,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Reply {
    let page = match typed_page(g, policy, hub, now) {
        Ok(page) => page,
        Err(refused) => return refused,
    };
    let meta = Meta {
        asked: Some((g.timeframe, g.adjustment)),
        basis: products::basis(policy.provider),
    };
    let rows = arrow_rows(g.product, page, meta).and_then(|rows| {
        screen
            .apply(rows)
            .map_err(|e| unanswered(g.product, g.class, e))
    });
    rows.map_or_else(|refused| refused, |rows| ipc_reply(&rows))
}

/// What a page's metadata says beyond its rows: the ask's timeframe and
/// basis (`None` for a cursor's page, whose rows say them), and the basis an
/// equity read defaults to.
struct Meta {
    asked: Option<(Option<Timeframe>, Option<Adjustment>)>,
    basis: Adjustment,
}

/// `missing` as the contract's entries ([`entry`]).
fn entries(missing: &[Missing]) -> Vec<Value> {
    missing.iter().map(entry).collect()
}

/// A missing symbol as the contract's entry: its `status` beside its
/// `error` object.
pub(super) fn entry(missing: &Missing) -> Value {
    let mut body = json!(missing);
    body["status"] = missing.error.status().into();
    body
}

/// Every symbol missing: the first entry's refusal, `error` its code, plus
/// every entry as `missing` ([`entries`]).
fn whole_refusal(answer: &Answer) -> Option<Reply> {
    if !answer.parts.is_empty() {
        return None;
    }
    let first = answer.missing.first()?;
    let mut body = json!(first.error);
    body["missing"] = Value::Array(entries(&answer.missing));
    Some(Reply::json(first.error.status(), &body))
}

/// A typed page as one Arrow IPC stream of `product`'s schema, its metadata
/// the contract's: `source` and `provider` by symbol ([`by_item`]), `cursor` on a clamped page, bars' `timeframe`,
/// `adjustment`, `dataset_id`, `segments` and `gaps`, chains' `expiries`, `spot` and `feed` keyed
/// by underlying, any product's `summary` by symbol ([`summary_meta`]), economic's `providers` (its parts', in order), and `missing` beside served rows, each one of [`entries`].
/// A [`Miss`] is 409: a `fetch_first` body
/// over its hull, plus `gaps` and `quote_usd`.
fn arrow_reply(
    product: DataProduct,
    page: Result<Result<Page, Miss>, ReadError>,
    meta: Meta,
) -> Reply {
    arrow_rows(product, page, meta).map_or_else(|refused| refused, |rows| ipc_reply(&rows))
}

/// [`arrow_reply`]'s batch, its metadata on its schema, else the refusal.
fn arrow_rows(
    product: DataProduct,
    page: Result<Result<Page, Miss>, ReadError>,
    meta: Meta,
) -> Result<RecordBatch, Reply> {
    let Page { mut answer, cursor } = match page {
        Err(refused) => return Err(read_refusal(refused)),
        Ok(Err(miss)) => return Err(miss_reply(&miss)),
        Ok(Ok(page)) => page,
    };
    if let Some(refused) = whole_refusal(&answer) {
        return Err(refused);
    }
    let metadata = page_metadata(product, &mut answer, cursor, &meta);
    let rows = match got(product, Ok(Ok(answer))) {
        Ok(Got::Rows(rows)) => rows,
        Ok(Got::Miss(miss)) => return Err(miss_reply(&miss)),
        Err(refused) => return Err(read_refusal(refused)),
    };
    Ok(with_metadata(rows, metadata))
}

/// [`arrow_reply`]'s metadata of `answer`, its `missing` taken.
fn page_metadata(
    product: DataProduct,
    answer: &mut Answer,
    cursor: Option<String>,
    meta: &Meta,
) -> std::collections::HashMap<String, String> {
    let mut metadata = std::collections::HashMap::new();
    metadata.extend(cursor.map(|cursor| ("cursor".to_string(), cursor)));
    metadata.insert(
        "source".into(),
        by_item(answer, |part| json!(part.source)).to_string(),
    );
    metadata.insert(
        "provider".into(),
        by_item(answer, |part| json!(part.provider.map(ProviderId::wire))).to_string(),
    );
    match product {
        DataProduct::Bars => metadata.extend(bars_meta(answer, meta)),
        DataProduct::Chains => metadata.extend(chains_meta(answer)),
        DataProduct::Depth => metadata.extend(depth_scope(answer)),
        DataProduct::Economic => {
            let providers: Vec<&str> = answer
                .parts
                .iter()
                .filter_map(|part| part.provider.map(ProviderId::wire))
                .collect();
            metadata.insert("providers".into(), json!(providers).to_string());
        }
        _ => {}
    }
    metadata.extend(summary_meta(answer));
    let missing = std::mem::take(&mut answer.missing);
    if !missing.is_empty() {
        metadata.insert(
            "missing".into(),
            Value::Array(entries(&missing)).to_string(),
        );
    }
    metadata
}

/// `rows` with `metadata` over its schema's.
pub(super) fn with_metadata(
    mut rows: RecordBatch,
    metadata: std::collections::HashMap<String, String>,
) -> RecordBatch {
    rows.schema_metadata_mut().extend(metadata);
    rows
}

/// Whose words `reply`, a `get/` of `product`, carries: a plugin product's
/// plugin's; a core product's vendor's where a text column other than the
/// kernel's own `symbol`, `provider` and `version` holds them, text at any
/// depth of one, or a `lapsed` note; a refusal of code `vendor` too.
pub(super) fn origin(product: DataProduct, reply: &Reply) -> Option<super::DataOrigin> {
    use arrow::datatypes::DataType;
    fn text(kind: &DataType) -> bool {
        match kind {
            DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => true,
            DataType::List(item)
            | DataType::LargeList(item)
            | DataType::FixedSizeList(item, _)
            | DataType::ListView(item)
            | DataType::LargeListView(item) => text(item.data_type()),
            DataType::Dictionary(_, value) => text(value),
            DataType::Struct(fields) => fields.iter().any(|f| text(f.data_type())),
            DataType::Map(entries, _) => text(entries.data_type()),
            _ => false,
        }
    }
    // A string at any depth of `value`.
    fn worded(value: &Value) -> bool {
        match value {
            Value::String(_) => true,
            Value::Array(items) => items.iter().any(worded),
            Value::Object(fields) => fields.values().any(worded),
            _ => false,
        }
    }
    const KERNELS: [&str; 3] = ["symbol", "provider", "version"];
    let vendor = || super::DataOrigin::Vendor {
        product: product.wire().into(),
    };
    if let DataProduct::Registered(_) = product {
        let word = product.wire();
        let id = word.split_once('.').map_or(word, |(id, _)| id);
        return Some(super::DataOrigin::Plugin { id: id.into() });
    }
    if !(200..300).contains(&reply.status) {
        // A refusal's `reason` is the vendor's message where the code is `vendor`.
        let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        return (body["error"] == json!(Code::Vendor)).then(vendor);
    }
    let texted = if reply.content_type == ARROW {
        arrow::ipc::reader::StreamReader::try_new(reply.body.as_slice(), None).is_ok_and(|read| {
            let schema = read.schema();
            schema.metadata().contains_key("lapsed")
                || (schema.fields().iter())
                    .any(|f| !KERNELS.contains(&f.name().as_str()) && text(f.data_type()))
        })
    } else {
        // A JSON listing's rows, a fetch's rows or its one row; `item` is the
        // kernel's own, as `symbol` is.
        let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        let rows = match &body {
            Value::Array(rows) => rows.as_slice(),
            Value::Object(_) => body["rows"]
                .as_array()
                .map_or(std::slice::from_ref(&body), Vec::as_slice),
            _ => &[],
        };
        rows.iter()
            .filter_map(Value::as_object)
            .flatten()
            .any(|(key, value)| match value {
                Value::String(_) => key != "item" && !KERNELS.contains(&key.as_str()),
                _ => worded(value),
            })
    };
    texted.then(vendor)
}

/// `rows` as a 200 Arrow IPC stream.
pub(super) fn ipc_reply(rows: &RecordBatch) -> Reply {
    Reply {
        status: 200,
        content_type: ARROW,
        body: taji_brokerage::read::encode_ipc(rows),
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    }
}

/// A page's metadata keyed by each part's item (`""` for none), each value
/// `word` or an array of `word`s in part order where several parts served it.
fn by_item(answer: &Answer, word: impl Fn(&Part) -> Value) -> Value {
    let mut by: serde_json::Map<String, Value> = serde_json::Map::new();
    for part in &answer.parts {
        let value = word(part);
        let item = part.symbol.as_ref().map(ToString::to_string);
        match by.entry(item.unwrap_or_default()) {
            serde_json::map::Entry::Vacant(at) => {
                at.insert(value);
            }
            serde_json::map::Entry::Occupied(mut at) => match at.get_mut() {
                Value::Array(values) => values.push(value),
                one => *one = json!([one.take(), value]),
            },
        }
    }
    Value::Object(by)
}

/// A bars page's `timeframe` (the serde word), `adjustment` (`raw` when no
/// part is an equity, else the basis its rows are on, else the one asked, else
/// the default), `dataset_id` (a
/// one-part page's), off its parts' batches' [`meta`], and `segments` (a
/// composed part's) and `gaps` ([`stated_gaps`]) keyed by symbol.
fn bars_meta(answer: &Answer, meta: &Meta) -> Vec<(String, String)> {
    let said = |key: &str| -> Vec<Option<&str>> {
        answer
            .parts
            .iter()
            .filter_map(|part| part.rows.batch())
            .map(|batch| read_meta::of(batch, key))
            .collect()
    };
    let (asked_timeframe, asked_basis) = meta.asked.unwrap_or_default();
    let mut out = Vec::new();
    let timeframe = said(read_meta::TIMEFRAME)
        .first()
        .copied()
        .flatten()
        .map(str::to_string);
    if let Some(word) = timeframe.or_else(|| {
        asked_timeframe
            .and_then(|tf| serde_json::to_value(tf).ok())
            .and_then(|word| word.as_str().map(str::to_string))
    }) {
        out.push(("timeframe".to_string(), word));
    }
    let no_equity = !answer.parts.is_empty()
        && (answer.parts.iter()).all(|part| {
            (part.symbol.as_ref())
                .and_then(|symbol| symbol.class())
                .is_some_and(|class| class != InstrumentClass::Equity)
        });
    let basis = if no_equity {
        "raw".to_string()
    } else {
        said(read_meta::ADJUSTMENT)
            .into_iter()
            .flatten()
            .next()
            .map_or_else(
                || adjustment_word(asked_basis.unwrap_or(meta.basis)).to_string(),
                str::to_string,
            )
    };
    out.push(("adjustment".to_string(), basis));
    if let [Some(id)] = said(read_meta::DATASET_ID).as_slice() {
        out.push(("dataset_id".to_string(), (*id).to_string()));
    }
    let by_symbol = |said: &dyn Fn(&Part) -> Vec<Value>| -> Option<String> {
        let by: serde_json::Map<String, Value> = (answer.parts.iter())
            .map(|part| (part, said(part)))
            .filter(|(_, said)| !said.is_empty())
            .map(|(part, said)| {
                let symbol = part.symbol.as_ref().map(ToString::to_string);
                (symbol.unwrap_or_default(), Value::Array(said))
            })
            .collect();
        (!by.is_empty()).then(|| Value::Object(by).to_string())
    };
    let segments = by_symbol(&|part| part.segments.iter().map(|s| json!(s)).collect());
    out.extend(segments.map(|said| ("segments".to_string(), said)));
    let gaps = by_symbol(&|part| part.rows.batch().map_or_else(Vec::new, stated_gaps));
    out.extend(gaps.map(|said| ("gaps".to_string(), said)));
    out
}

/// A chains page's `expiries`, `spot`, `feed` and `delay_s` (a delayed feed's seconds late,
/// [`late`]), each a JSON object keyed by underlying item (its newest snapshot's), a key absent
/// where unknown.
fn chains_meta(answer: &Answer) -> Vec<(String, String)> {
    let (mut expiries, mut spot, mut feed, mut delay) = (
        serde_json::Map::new(),
        serde_json::Map::new(),
        serde_json::Map::new(),
        serde_json::Map::new(),
    );
    for part in &answer.parts {
        let Some(batch) = part.rows.batch() else {
            continue;
        };
        let underlying = part
            .symbol
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        let said = |key| read_meta::of(batch, key);
        let listed = said(read_meta::EXPIRIES)
            .and_then(|listed| serde_json::from_str::<Value>(listed).ok())
            .unwrap_or_else(|| json!([]));
        expiries.insert(underlying.clone(), listed);
        if let Some(at) = said(read_meta::SPOT) {
            spot.insert(underlying.clone(), json!(at));
        }
        if let Some(late_s) = said(DELAY_S).and_then(|s| s.parse::<i64>().ok()) {
            delay.insert(underlying.clone(), json!(late_s));
        }
        if let Some(from) = said(read_meta::FEED) {
            feed.insert(underlying, json!(from));
        }
    }
    let delay = (!delay.is_empty()).then_some(("delay_s", delay));
    [("expiries", expiries), ("spot", spot), ("feed", feed)]
        .into_iter()
        .chain(delay)
        .map(|(key, by)| (key.to_string(), Value::Object(by).to_string()))
        .collect()
}

/// A depth answer's `scope` metadata (`{"levels": n|null, "venues": [..]|null}`),
/// from its answering provider's [`taji_plugin::vendor::Facts::book`]; `None`
/// where none is stated for the item's class.
fn depth_scope(answer: &Answer) -> Option<(String, String)> {
    let scope = answer.parts.iter().find_map(|part| {
        let provider = part.provider?;
        let class = part
            .class
            .or_else(|| part.symbol.as_ref().and_then(Subject::class))?;
        taji_trading::hub::book_scope(provider, class)
    })?;
    Some((read_meta::SCOPE.to_string(), json!(scope).to_string()))
}

/// A page's `summary`: a JSON object keyed by the part's symbol (`""` for a
/// symbol-less part) of each part's [`read_meta::SUMMARY`] object; no key
/// where no part states one.
fn summary_meta(answer: &Answer) -> Option<(String, String)> {
    let by: serde_json::Map<String, Value> = answer
        .parts
        .iter()
        .filter_map(|part| {
            let said = read_meta::of(part.rows.batch()?, read_meta::SUMMARY)?;
            let figures = serde_json::from_str::<Value>(said).ok()?;
            let item = part.symbol.as_ref().map(ToString::to_string);
            Some((item.unwrap_or_default(), figures))
        })
        .collect();
    (!by.is_empty()).then(|| ("summary".to_string(), Value::Object(by).to_string()))
}

/// A [`Miss`] as its 409.
fn miss_reply(miss: &Miss) -> Reply {
    read_refusal(fetch_first(miss))
}

/// A [`Miss`] as `fetch_first`: the vendor's refusal as its `reason`, else the
/// store's, over the gaps' hull.
pub(crate) fn fetch_first(miss: &Miss) -> ReadError {
    let first = miss.gaps.first().expect("a miss holds a gap");
    ReadError::FetchFirst {
        provider: first.provider,
        from: miss
            .gaps
            .iter()
            .map(|gap| gap.from)
            .min()
            .unwrap_or(first.from),
        to: miss.gaps.iter().map(|gap| gap.to).max().unwrap_or(first.to),
        gaps: miss.gaps.clone(),
        quote_usd: miss.quote_usd,
        reason: miss.reason.clone().unwrap_or_else(|| {
            format!(
                "the store does not hold {} span(s) of this read: fetch them on a desk first",
                miss.gaps.len()
            )
        }),
    }
}

/// `get/chains` through [`HistoryPlane::get`]: each underlying's
/// chain now, else with `at` the held snapshots of `at`'s New York day up to
/// it, with `store_only` alone today's through now, from `from` where given
/// (the page after a clamped one starts there).
fn parse_chains(query: &str, now: i64) -> Result<(Get, Policy), Reply> {
    let words = Words::new(query);
    let (at, store_only) = (words.seconds("at")?, words.flag("store_only")?);
    let from = words.seconds("from")?;
    let (g, policy) = parse_product(DataProduct::Chains, query, now, &taji_persist::state_dir())?;
    let policy = Policy {
        prefer: (g.class).and_then(|class| preferred(DataProduct::Chains, class)),
        store_only,
        ..policy
    };
    let (from, to) = match (at, store_only) {
        (Some(at), _) => (from.unwrap_or_else(|| new_york_day(at)), at),
        (None, true) => (from.unwrap_or_else(|| new_york_day(now)), open_end(now)),
        (None, false) if from.is_some() => {
            return Err(bad_ask("get/chains takes from with at or store_only"));
        }
        (None, false) => (now, now),
    };
    let g = Get {
        limit: Some(DEFAULT_LIMIT),
        from: Some(from),
        to,
        at,
        ..g
    };
    Ok((g, policy))
}

/// `get/series?symbols=&from=&to=&limit=`: registered tables' rows off the
/// store, each a `series:<table>[@<n>]` item; no `from` is the last `limit`.
fn parse_series(query: &str, now: i64) -> Result<(Get, Policy), Reply> {
    let words = Words::new(query);
    for (key, _) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if !matches!(key, "symbols" | "from" | "to" | "limit") {
            return Err(bad_ask(format!(
                "get/series takes symbols, from, to, limit; not {key}"
            )));
        }
    }
    judge(DataProduct::Series, &words)?;
    let names = parse_symbols(words.field("symbols").unwrap_or_default()).map_err(bad_ask)?;
    if let Some(item) = names
        .iter()
        .find(|item| !matches!(item, Subject::Series { .. }))
    {
        return Err(bad_ask(format!(
            "get/series reads series: items, not {item}"
        )));
    }
    let g = Get {
        product: DataProduct::Series,
        provider: None,
        class: None,
        symbols: names,
        timeframe: None,
        adjustment: None,
        session: None,
        words: BTreeMap::new(),
        limit: Some(words.limit(DEFAULT_LIMIT, MAX_LIMIT)?),
        from: words.seconds("from")?,
        to: words.to(now)?,
        at: None,
    };
    Ok((g, Policy::default()))
}

/// `get/economic?from=&to=[&at=][&releases=][&countries=]`: the economic
/// calendar dated in `[from, to)`, a span of at most [`economic::MAX_DAYS`]
/// New York days, as knowable at `at`; `provider` pins one of its sources, no
/// class or symbol, and nothing stored.
fn parse_economic(query: &str, now: i64, state_dir: &Path) -> Result<(Get, Policy), Reply> {
    let takes = DataProduct::Economic.takes();
    for (key, _) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if key != "provider" && !takes.contains(&key) {
            return Err(bad_ask(format!(
                "get/economic takes {}; not {key}",
                takes.join(", ")
            )));
        }
    }
    let words = Words::new(query);
    judge(DataProduct::Economic, &words)?;
    let (from, to) = words.range("economic", now, i64::MAX, "")?;
    if let Some((first, last)) = economic::days(from, to)
        && (last - first).num_days() + 1 > economic::MAX_DAYS
    {
        return Err(bad_ask(format!(
            "get/economic spans at most {} days",
            economic::MAX_DAYS
        )));
    }
    let (releases, countries) = (words.field("releases"), words.field("countries"));
    economic::check(releases, countries).map_err(bad_ask)?;
    let mut g = Get::new(DataProduct::Economic, Vec::new(), to);
    g.from = Some(from);
    g.at = words.seconds("at")?;
    g.provider = words.provider(state_dir)?;
    for (key, list) in [("releases", releases), ("countries", countries)] {
        if let Some(list) = list {
            g.words.insert(key.into(), list.to_string());
        }
    }
    let policy = Policy {
        provider: g.provider,
        ..Policy::default()
    };
    Ok((g, policy))
}

/// The start of `at`'s New York day, UTC seconds.
fn new_york_day(at: i64) -> i64 {
    jiff::tz::TimeZone::get("America/New_York")
        .ok()
        .and_then(|tz| {
            let d = jiff::Timestamp::from_second(at)
                .ok()?
                .to_zoned_datetime(tz.clone())
                .date();
            tz.to_ambiguous_zoned_datetime(d.at(0, 0, 0, 0))
                .earlier()
                .ok()
        })
        .map_or(at, |start| start.timestamp().as_second())
}

/// `held?product=&symbols=`: every held series of the stored products.
fn held(query: &str, hub: &dyn HistoryPlane) -> Reply {
    let words = Words::new(query);
    for (key, _) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if !matches!(key, "product" | "symbols") {
            return bad_ask(format!("held takes product, symbols; not {key}"));
        }
    }
    let Some(word) = words.field("product") else {
        return bad_ask("held takes product: bars or chains");
    };
    let Some(product) =
        DataProduct::of_wire(word).filter(|p| matches!(p, DataProduct::Bars | DataProduct::Chains))
    else {
        return bad_ask(format!("product {word}: bars or chains"));
    };
    let items = match words.field("symbols").map(parse_symbols).transpose() {
        Ok(items) => items.unwrap_or_default(),
        Err(why) => return bad_ask(why),
    };
    Reply::of(200, &Held(hub.held_spans(Some(product), &items)))
}

/// Every series the store holds of one product, one entry each.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Held(pub Vec<taji_brokerage::read::HeldSpan>);

/// A chain fetch's answer: the read's `Answer` whole when any part answered,
/// else [`whole_refusal`]'s, as `get/chains` refuses; a refusal of the whole
/// ask [`read_refusal`]'s.
fn answer_reply(read: Result<Answer, ReadError>) -> Reply {
    match read {
        Ok(answer) => {
            if let Some(refused) = whole_refusal(&answer) {
                return refused;
            }
            match answer_json(&answer) {
                Ok(body) => Reply::of(200, &body),
                Err(why) => unanswered(
                    answer.product,
                    answer.parts.first().and_then(|p| p.class),
                    why,
                ),
            }
        }
        Err(refused) => read_refusal(refused),
    }
}

/// `answer` as JSON, a chain part's batch as `{expiries, rows, spot, feed}`;
/// `Err` naming any other batch's schema.
fn answer_json(answer: &Answer) -> Result<ChainAnswer, String> {
    let rows: Vec<Option<Value>> = answer
        .parts
        .iter()
        .map(|part| part.rows.batch().map(batch_json).transpose())
        .collect::<Result<_, _>>()?;
    let mut plain = answer.clone();
    for (part, rows) in plain.parts.iter_mut().zip(&rows) {
        if rows.is_some() {
            part.rows = Rows::Native(Vec::new());
        }
    }
    let mut body = json!(plain);
    for (i, rows) in rows.into_iter().enumerate() {
        if let Some(rows) = rows {
            body["parts"][i]["rows"] = rows;
        }
    }
    Ok(ChainAnswer(body))
}

/// A `chains` buy's answer: the read's `Answer`, each part's `rows` its chain
/// `{expiries, rows, spot, feed}`.
#[derive(Serialize, JsonSchema)]
pub struct ChainAnswer(#[schemars(with = "serde_json::Map<String, Value>")] Value);

/// A buy of a product but bars, `chains`, `quotes` and `trades`: the vendor's own row, as given.
#[derive(Serialize, JsonSchema)]
pub struct VendorRow(#[schemars(with = "serde_json::Map<String, Value>")] Value);

fn batch_json(batch: &arrow::array::RecordBatch) -> Result<Value, String> {
    let schema = batch.schema();
    let rows = taji_brokerage::read::chain_rows(batch).map_err(|e| {
        let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
        format!("a batch of [{}] has no JSON: {e}", names.join(", "))
    })?;
    let expiries: Value = read_meta::of(batch, read_meta::EXPIRIES)
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_else(|| json!([]));
    let spot = read_meta::of(batch, read_meta::SPOT);
    Ok(json!({"expiries": expiries, "rows": rows, "spot": spot,
           "feed": read_meta::of(batch, read_meta::FEED)}))
}

/// The words a typed item replaced, each with the item that says it.
pub(super) const REPLACED: [(&str, &str); 3] = [
    ("stype", "continuous:ES.c.0 or parent:ES.FUT"),
    ("legs", "spread:buy:1:<occ>,sell:1:<occ>"),
    ("names", "series:<table>"),
];

/// The products `DataProduct::of_wire` leaves out.
pub(super) const UNCLASSED: [DataProduct; 3] = [
    DataProduct::Series,
    DataProduct::Economic,
    DataProduct::Ipos,
];

/// The products a `get` names: `DataProduct::of_wire`'s and the three it
/// leaves out so grants and coverage never name them. The HTTP route and
/// the page socket's `get` both read it.
pub(super) fn asked_product(word: &str) -> Option<DataProduct> {
    UNCLASSED
        .into_iter()
        .find(|p| p.wire() == word)
        .or_else(|| DataProduct::of_wire(word))
}

/// Every `get/<product>`: bars, chains, quotes now, series, the reference
/// and tick products and the `trades` and `quotes` spans Arrow
/// ([`typed_reply`]), a `cursor` the page after its read's; a live read Arrow
/// ([`live`]); a `spread:` quote its net ([`net`]); every other product JSON.
/// `written`: the state dir of a written plugin's product, whose `store_only`
/// read is the rows it last served there ([`served_own`]). A plugin product's
/// answer is screened here, whichever path served it ([`Screen::answer`]).
fn product(
    product: DataProduct,
    query: &str,
    hub: &dyn HistoryPlane,
    now: i64,
    written: Option<&Path>,
) -> Reply {
    if !matches!(product, DataProduct::Registered(_)) {
        return unscreened(product, query, hub, now, written);
    }
    let screen = match Screen::of(&Words::new(query), &Screen::numbers(product), false) {
        Ok(screen) => screen,
        Err(refused) => return refused,
    };
    let reply = unscreened(product, query, hub, now, written);
    if screen.is_empty() || reply.status != 200 || reply.content_type != ARROW {
        return reply;
    }
    screen.answer(reply)
}

/// What [`product`] refuses `query` 400 for its words, `None` where the hub
/// would read it: asked of a hub that links nothing, on a thread of its own, as
/// a read blocks its thread and this is called on a runtime's.
pub(super) fn refusal(asked: DataProduct, query: &str, now: i64) -> Option<Reply> {
    misasked(|hub| product(asked, query, hub, now, None))
}

/// [`refusal`] of any `read` of a hub.
fn misasked(read: impl FnOnce(&dyn HistoryPlane) -> Reply + Send) -> Option<Reply> {
    struct Unlinked;
    impl HistoryPlane for Unlinked {}
    let read = || read(&Unlinked).settled();
    let reply = std::thread::scope(|scope| scope.spawn(read).join()).expect("a read answers");
    (reply.status == 400).then_some(reply)
}

/// Why a view's part can never draw `columns` of `read` with `words`, whoever is
/// linked: what `GET /get/<read>`, or an `options/` read's own `GET /read/`,
/// refuses 400, a sum or a read under one that it refuses
/// ([`super::sums::never`]), else the first column it answers none of.
/// `provider` is not judged: one may be linked later; nor is a plugin's product
/// but in a sum: it is the plugin's to hold, which may not be here yet.
pub(crate) fn never(
    read: &str,
    words: &BTreeMap<String, String>,
    columns: &[&str],
) -> Option<String> {
    let query = |sums: bool| {
        (words.iter())
            .filter(|(word, _)| *word != "provider" && (sums || *word != super::sums::CALC))
            .map(|(word, value)| format!("{word}={}", utf8_percent_encode(value, NON_ALPHANUMERIC)))
            .collect::<Vec<_>>()
            .join("&")
    };
    let now = taji_types::clock::now().as_second();
    let said = |refused: Reply| {
        let body: Value = serde_json::from_slice(&refused.body).unwrap_or_default();
        body["reason"].as_str().map(str::to_owned)
    };
    if read.starts_with("options/") {
        let path = format!("/read/{read}?{}", query(true));
        let ask = super::in_process("GET", path, Vec::new(), taji_plugin::Scope::Agent);
        return misasked(|hub| {
            super::options::intercept(&ask, hub, now).expect("an options route")
        })
        .and_then(said);
    }
    let asked = asked_product(read);
    let core = asked.filter(|_| !read.contains('.'));
    if core.is_none() && !read.contains('.') && read != super::sums::CALC {
        return Some(not_a_product(read));
    }
    if let Some(refused) = core.and_then(|asked| refusal(asked, &query(false), now)) {
        return said(refused);
    }
    if read != super::sums::CALC && !words.get(super::sums::CALC).is_some_and(|w| !w.is_empty()) {
        return unanswered_column(core?, &query(false), columns);
    }
    match super::sums::never(read, &query(true), now) {
        Err(why) => Some(why),
        Ok(schema) => no_column(read, &[schema.filter(|_| !read.contains('.'))?], columns),
    }
}

/// [`no_column`] of a `product` read with no sum.
fn unanswered_column(product: DataProduct, query: &str, columns: &[&str]) -> Option<String> {
    // A listing answers JSON, its rows on no schema.
    if product == DataProduct::Search && Words::new(query).field("search").is_none() {
        return None;
    }
    // What a word or an item answers in instead: a spread's legs, a taped second, a chart style's bricks.
    let other = match product {
        DataProduct::Quotes => Some(taji_brokerage::read::legs_schema()),
        DataProduct::Trades => Some(taji_brokerage::read::trades_tape_schema()),
        DataProduct::Bars => Some(super::ws::bricks_schema()),
        _ => None,
    };
    let held = std::iter::once(taji_trading::hub::answer_schema(product)?).chain(other);
    no_column(product.wire(), &held.collect::<Vec<_>>(), columns)
}

/// The first of `columns` none of `held`, what `get/<read>` may answer in, has,
/// beside those of its first.
fn no_column(read: &str, held: &[arrow::datatypes::SchemaRef], columns: &[&str]) -> Option<String> {
    let column = (columns.iter())
        .find(|column| (held.iter()).all(|schema| schema.column_with_name(column).is_none()))?;
    let names: Vec<&str> = (held.first()?.fields().iter())
        .map(|field| field.name().as_str())
        .collect();
    Some(format!(
        "get/{read} has no column {column}: it has {}",
        names.join(", ")
    ))
}

/// The columns `product` answers `words` in: a spread's legs, a taped second's
/// or a chart style's bricks where they ask one, else its own, a fold's rows
/// saying besides whether they are `forming`.
pub(super) fn answered_schema(
    product: DataProduct,
    words: &Words,
) -> Option<arrow::datatypes::SchemaRef> {
    use arrow::datatypes::{DataType, Field, Schema};
    let own = taji_trading::hub::answer_schema(product)?;
    let word = |name: &str| words.field(name);
    let spread = || {
        let items = word("symbols").and_then(|raw| parse_symbols(raw).ok());
        matches!(items.as_deref(), Some([Subject::Spread(_)]))
    };
    let bricks = || {
        let kind = ChartType::of_words(|name| word(name).map(str::to_string));
        matches!(kind, Ok(Some(kind)) if kind != ChartType::Heikin)
    };
    Some(match product {
        DataProduct::Quotes if spread() => taji_brokerage::read::legs_schema(),
        DataProduct::Trades if word("tape") == Some("1s") => {
            taji_brokerage::read::trades_tape_schema()
        }
        DataProduct::Bars if bricks() => super::ws::bricks_schema(),
        DataProduct::Registered(_)
            if matches!(step_of(product.wire(), &word, false), Ok(Some(_))) =>
        {
            let forming = Field::new("forming", DataType::Boolean, false);
            let fields = own.fields().iter().cloned().chain([forming.into()]);
            Schema::new(fields.collect::<Vec<_>>()).into()
        }
        _ => own,
    })
}

/// `get/<word>` of a word that is none of the products'.
pub(super) fn not_a_product(word: &str) -> String {
    format!("get/{word}: not a data product")
}

/// [`product`]'s answer, a plugin product's not yet screened.
fn unscreened(
    product: DataProduct,
    query: &str,
    hub: &dyn HistoryPlane,
    now: i64,
    written: Option<&Path>,
) -> Reply {
    let words = Words::new(query);
    if let Some((word, item)) = REPLACED
        .iter()
        .find(|(word, _)| words.field(word).is_some())
    {
        return bad_ask(format!("{word} is no word: the item names it, as {item}"));
    }
    let running = match words.field("running") {
        None => false,
        Some("1") => true,
        Some(raw) => return bad_ask(format!("running is 1: not `{raw}`")),
    };
    match step_of(product.wire(), &|word| words.field(word), false) {
        Ok(Some(steps)) => return folded(product, &steps, running, query, hub, now),
        Ok(None) if running => return bad_ask("running needs every, timeframe or grid"),
        Ok(None) => {}
        Err(refused) => return refused,
    }
    // A figure word is the fold's: a read with none ignores it.
    let unfigured: String;
    let query = if let Some((.., Some(figures))) = crate::plugin::fold_of(product.wire()) {
        unfigured = (query.split('&'))
            .filter(|pair| !figures.takes(pair.split_once('=').map_or(*pair, |(k, _)| k)))
            .collect::<Vec<_>>()
            .join("&");
        unfigured.as_str()
    } else {
        query
    };
    let words = Words::new(query);
    if let Some(id) = words.field("cursor") {
        return cursor(product, id, query, hub);
    }
    if let Some(state) = written {
        match words.flag("store_only") {
            Ok(true) => return served_own(product, query, state, now),
            Ok(false) => {}
            Err(refused) => return refused,
        }
    }
    if streamed(product) && words.field("hold").is_some() {
        return live(product, query, hub);
    }
    if product == DataProduct::Depth {
        for word in ["by_order", "composite"] {
            if words.field(word).is_some() {
                return bad_ask(format!("{word}: a live book's word, read with hold"));
            }
        }
    }
    // A search naming no text lists (JSON); with text it finds, each class at once.
    if product == DataProduct::Search && words.field("search").is_none() {
        return match parse_product(product, query, now, &taji_persist::state_dir()) {
            Ok((g, policy)) => served(&g, policy, hub),
            Err(reply) => reply,
        };
    }
    if product == DataProduct::Search && words.field("class").is_none() {
        // An exact lookup asks no vendor, so every class is waited for.
        let within = match (words.field("exact"), words.field("first")) {
            (Some("1" | "true"), _) => EXACT_DEADLINE,
            (_, Some("1" | "true")) => SEARCH_DEADLINE,
            _ => UNION_DEADLINE,
        };
        return search_every_class(query, hub, now, within);
    }
    if product == DataProduct::Bars
        && let Some(reply) = styled_bars(query, hub, now)
    {
        return reply;
    }
    if let Some(reply) = sized(product, query, hub, now) {
        return reply;
    }
    let typed = match product {
        DataProduct::Bars => parse_bars(query, now),
        DataProduct::Chains => parse_chains(query, now),
        DataProduct::Series => parse_series(query, now),
        DataProduct::Economic => parse_economic(query, now, &taji_persist::state_dir()),
        DataProduct::Quotes if words.field("from").is_none() => {
            if words.field("at").is_some() {
                return bad_ask("a quotes get is now: it names no at");
            }
            parse_list(product, query, now, &taji_persist::state_dir())
        }
        DataProduct::Instrument
        | DataProduct::Search
        | DataProduct::Details
        | DataProduct::Fundamentals
        | DataProduct::News
        | DataProduct::CorporateActions
        | DataProduct::Earnings
        | DataProduct::Filings
        | DataProduct::FilingSections
        | DataProduct::InsiderTrades
        | DataProduct::Holdings
        | DataProduct::OwnershipStakes
        | DataProduct::ExecutiveComp
        | DataProduct::PoliticalTrades
        | DataProduct::Estimates
        | DataProduct::Ratings
        | DataProduct::Transcripts
        | DataProduct::Screener
        | DataProduct::Ipos
        | DataProduct::Statistics
        | DataProduct::Imbalance
        | DataProduct::Status
        | DataProduct::Depth
        | DataProduct::IndexDaily
        | DataProduct::Constituents => parse_reference(product, query, now),
        DataProduct::Quotes | DataProduct::Trades | DataProduct::OptionFlow => {
            parse_ticks(product, query, now)
        }
        DataProduct::Registered(_) => parse_own(product, query, now),
    };
    match typed {
        Ok((g, _))
            if g.product == DataProduct::Quotes
                && matches!(g.symbols.as_slice(), [Subject::Spread(_)]) =>
        {
            net(&g, hub)
        }
        Ok((g, policy)) => {
            let screen = match product {
                DataProduct::Screener => Screen::of(&words, &FIGURES, true),
                _ => Ok(Screen::default()),
            };
            let screen = match screen {
                Ok(screen) => screen,
                Err(refused) => return refused,
            };
            let fold = match DepthFold::asked(product, &words) {
                Ok(fold) => fold,
                Err(reply) => return reply,
            };
            let Some(fold) = fold else {
                return typed_reply(&g, &policy, &screen, hub, now);
            };
            // The fold comes before `limit`, which counts the served rows.
            let wide = Get {
                limit: Some(MAX_LIMIT),
                ..g.clone()
            };
            let reply = typed_reply(&wide, &policy, &screen, hub, now);
            match reply.status {
                200 => fold_reply(
                    reply,
                    &g.symbols,
                    DepthFold {
                        limit: g.limit,
                        ..fold
                    },
                ),
                _ => reply,
            }
        }
        Err(reply) => reply,
    }
}

/// `get/<product>?min_size=<n>` on a plugin product with a `size` column: its rows whose `size`
/// is at least `n`, then `limit` of them (the newest without `from`); `None` without the word.
/// `n` under 1 or not an integer, or a product with no `size`, is 400; a page the hub clamped
/// 422, as the rows past it were never filtered.
fn sized(product: DataProduct, query: &str, hub: &dyn HistoryPlane, now: i64) -> Option<Reply> {
    let words = Words::new(query);
    let raw = words.field("min_size")?;
    let read = || -> Result<Reply, Reply> {
        let min = (raw.parse::<u32>().ok())
            .filter(|&n| n >= 1)
            .ok_or_else(|| bad_ask(format!("min_size is an integer of 1 or more: not `{raw}`")))?;
        if !product
            .own()
            .is_some_and(|own| own.schema.column_with_name("size").is_some())
        {
            return Err(bad_ask(format!(
                "min_size keeps rows by size: `{}` has no size column",
                product.wire()
            )));
        }
        let base: Vec<&str> = (query.split('&'))
            .filter(|pair| pair.split_once('=').map_or(*pair, |(key, _)| key) != "min_size")
            .collect();
        let (g, policy) = parse_own(product, &base.join("&"), now)?;
        let wide = Get {
            limit: Some(MAX_LIMIT),
            ..g.clone()
        };
        let reply = typed_reply(&wide, &policy, &Screen::default(), hub, now);
        if reply.status != 200 {
            return Ok(reply);
        }
        fn unread(e: impl std::fmt::Display) -> Reply {
            Reply::refusal(Code::Internal, format!("a sized answer unread: {e}"))
        }
        let rows = taji_brokerage::read::decode_ipc(&reply.body).map_err(unread)?;
        if rows.schema().metadata().contains_key("cursor") {
            return Err(read_refusal(ReadError::TooManyRows {
                reason: "too many rows to keep by size; narrow from/to".into(),
            }));
        }
        let size = arrow::compute::cast(
            rows.column_by_name("size").expect("a declared column"),
            &arrow::datatypes::DataType::Float64,
        )
        .map_err(unread)?;
        let floor = arrow::array::Float64Array::new_scalar(f64::from(min));
        let keep = arrow::compute::kernels::cmp::gt_eq(&size, &floor).map_err(unread)?;
        let kept = arrow::compute::filter_record_batch(&rows, &keep).map_err(unread)?;
        let n = g.limit.unwrap_or(MAX_LIMIT).min(kept.num_rows());
        let kept = match g.from {
            None => kept.slice(kept.num_rows() - n, n),
            Some(_) => kept.slice(0, n),
        };
        Ok(Reply {
            body: taji_brokerage::read::encode_ipc(&kept),
            ..reply
        })
    };
    Some(read().unwrap_or_else(|refused| refused))
}

/// `get/bars` with a style word ([`ChartType::of_words`]): the time bars' read, each symbol's rows its
/// style's series ([`chart_types::transform`]), a bar still forming at `now` unclosed; `None` with no
/// style word.
fn styled_bars(query: &str, hub: &dyn HistoryPlane, now: i64) -> Option<Reply> {
    let styled = |pair: &&str| {
        pair.split_once('=')
            .is_some_and(|(key, _)| chart_types::WORDS.contains(&key))
    };
    if !query.split('&').any(|pair| styled(&pair)) {
        return None;
    }
    let words = Words::new(query);
    let kind = match ChartType::of_words(|word| words.field(word).map(str::to_string)) {
        Ok(Some(kind)) => kind,
        Ok(None) => return None,
        Err(why) => return Some(bad_ask(why)),
    };
    let rest: Vec<&str> = query.split('&').filter(|pair| !styled(pair)).collect();
    let (read, policy) = match parse_bars(&rest.join("&"), now) {
        Ok(parsed) => parsed,
        Err(refused) => return Some(refused),
    };
    let reply = typed_reply(&read, &policy, &Screen::default(), hub, now);
    if reply.status != 200 {
        return Some(reply);
    }
    let timeframe = words
        .field("timeframe")
        .and_then(taji_types::Timeframe::from_word)?;
    Some(match restyle(&reply.body, &read, kind, timeframe, now) {
        Ok(body) => Reply { body, ..reply },
        Err(refused) => refused,
    })
}

/// A bars answer's IPC of `read`'s items as `kind`'s rows, symbol by symbol, its metadata kept: Heikin
/// Ashi in the bars' schema, a brick style in [`super::ws::bricks_schema`]. Past
/// [`chart_types::MAX_ROWS`], or a page clamped at `limit`, is 422.
fn restyle(
    body: &[u8],
    read: &Get,
    kind: ChartType,
    timeframe: Timeframe,
    now: i64,
) -> Result<Vec<u8>, Reply> {
    use arrow::array::{Array, ArrayRef, AsArray, UInt32Array};
    let unreadable =
        |e: String| Reply::refusal(Code::Internal, format!("a bars answer unread: {e}"));
    let batch = taji_brokerage::read::decode_ipc(body).map_err(unreadable)?;
    // A style needs the whole series, so it never pages.
    if batch.schema().metadata().contains_key("cursor") {
        return Err(read_refusal(ReadError::TooManyRows {
            reason: "too many bars to style; narrow from/to".into(),
        }));
    }
    let symbols = batch.column(0).as_string::<i32>();
    let mut order: Vec<(&str, Vec<u32>)> = Vec::new();
    for i in 0..batch.num_rows() {
        let symbol = symbols.value(i);
        let at = u32::try_from(i).expect("a page under 4G rows");
        match order.iter_mut().find(|(held, _)| *held == symbol) {
            Some((_, rows)) => rows.push(at),
            None => order.push((symbol, vec![at])),
        }
    }
    let mut parts = Vec::new();
    for (symbol, rows) in &order {
        // A row names its item's key.
        let item = read.symbols.iter().find(|item| item.key() == *symbol);
        let part = arrow::compute::take_record_batch(&batch, &UInt32Array::from(rows.clone()))
            .map_err(|e| unreadable(e.to_string()))?;
        let bars: Vec<(taji_types::OHLCV, bool)> = taji_brokerage::read::ohlcv(&part)
            .into_iter()
            .map(|bar| {
                let forming = item.is_some_and(|item| {
                    let session = item
                        .class()
                        .map_or(EquitySession::Regular, |class| read.session_for(class));
                    crate::data::forming(item, timeframe, session, bar.time, now)
                });
                (bar, !forming)
            })
            .collect();
        let rows = chart_types::transform(kind, &bars)
            .map_err(|_| read_refusal(chart_types::TooMany::refusal()))?;
        parts.push(if kind == ChartType::Heikin {
            let dec = |f: fn(&chart_types::Brick) -> rust_decimal::Decimal| -> ArrayRef {
                std::sync::Arc::new(taji_brokerage::read::dec_array(
                    rows.iter().map(|r| Some(f(r))),
                ))
            };
            let mut columns = part.columns().to_vec();
            // The optional vendor columns, vwap on, are the source's, not the style's.
            let nulls: Vec<ArrayRef> = columns[9..]
                .iter()
                .map(|c| arrow::array::new_null_array(c.data_type(), rows.len()))
                .collect();
            columns.splice(
                4..,
                [
                    dec(|r| r.open),
                    dec(|r| r.high),
                    dec(|r| r.low),
                    dec(|r| r.close),
                    dec(|r| r.volume),
                ]
                .into_iter()
                .chain(nulls),
            );
            arrow::array::RecordBatch::try_new(part.schema(), columns)
                .map_err(|e| unreadable(e.to_string()))?
        } else {
            super::ws::bricks_batch(symbol, &rows, arrow::datatypes::Metadata::default())
                .map_err(unreadable)?
        });
    }
    let schema = if kind == ChartType::Heikin {
        taji_brokerage::read::bars_schema()
    } else {
        super::ws::bricks_schema()
    };
    let schema = std::sync::Arc::new(
        schema
            .as_ref()
            .clone()
            .with_metadata(batch.schema().metadata().clone()),
    );
    let all =
        arrow::compute::concat_batches(&schema, &parts).map_err(|e| unreadable(e.to_string()))?;
    Ok(taji_brokerage::read::encode_ipc(&all))
}

/// `get/<product>?cursor=<id>`: the page after the one that minted `id`,
/// answered as that read answers; 410 `cursor_expired` for a cursor unknown
/// or idle.
fn cursor(product: DataProduct, id: &str, query: &str, hub: &dyn HistoryPlane) -> Reply {
    if query
        .split('&')
        .any(|pair| !pair.is_empty() && !pair.starts_with("cursor="))
    {
        return bad_ask("cursor takes no other word");
    }
    let Some(page) = crate::block_on(next_page(hub, id)) else {
        return read_refusal(ReadError::CursorExpired {
            reason: "cursor expired".into(),
        });
    };
    if let Ok(Ok(page)) = &page
        && page.answer.product != product
    {
        return bad_ask(format!(
            "cursor {id} pages get/{}",
            page.answer.product.wire()
        ));
    }
    let meta = Meta {
        asked: None,
        basis: products::basis(None),
    };
    arrow_reply(product, page, meta)
}

/// `get/quotes?symbols=spread:<buy|sell>:<ratio>:<contract>,…`: the leg
/// set's net and each leg's row, one Arrow batch on [`legs_schema`]: the net
/// rides every leg's row, as an answer is one stream of one schema.
///
/// [`legs_schema`]: taji_brokerage::read::legs_schema
fn net(g: &Get, hub: &dyn HistoryPlane) -> Reply {
    let read = crate::block_on(hub.fetch(g, &Policy::default(), &Paid::default()));
    match taji_trading::hub::sole_part(read) {
        Ok(Part {
            rows: Rows::Legs(net),
            ..
        }) => match taji_brokerage::read::legs_batch(&net) {
            Ok(rows) => Reply {
                status: 200,
                content_type: ARROW,
                body: taji_brokerage::read::encode_ipc(&rows),
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            },
            Err(why) => unanswered(DataProduct::Quotes, Some(InstrumentClass::Option), why),
        },
        Ok(_) => unanswered(
            DataProduct::Quotes,
            Some(InstrumentClass::Option),
            "a legs read answered no net",
        ),
        Err(e) => read_refusal(e),
    }
}

/// How long a `first` search of every class waits; a later class is left out of the answer.
const SEARCH_DEADLINE: std::time::Duration = std::time::Duration::from_millis(300);

/// [`SEARCH_DEADLINE`] for a search that unions: past the 1 s its candidates
/// get (`hub::join`), else one slow candidate leaves its whole class out.
const UNION_DEADLINE: std::time::Duration = std::time::Duration::from_millis(1300);

/// [`SEARCH_DEADLINE`] for `exact`, whose classes read only the kernel's own tables.
const EXACT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

/// `get/search` with no `class`: each class searched at once (a vendor may be
/// asked for each), their rows in one Arrow answer ranked by
/// [`taji_trading::hub::listings::rank`], each row naming its `class` and
/// `provider`. A class that has not answered in `within` is left out, its
/// read dropped, so a vendor call it has not yet made never is. None
/// answering with a class still out is a 504; else the first refusal that is
/// not `not_served`, else equity's.
fn search_every_class(
    query: &str,
    hub: &dyn HistoryPlane,
    now: i64,
    within: std::time::Duration,
) -> Reply {
    use futures_util::StreamExt;
    let mut slots: Vec<Option<Result<RecordBatch, Reply>>> =
        InstrumentClass::ALL.iter().map(|_| None).collect();
    crate::block_on(async {
        let mut pending: futures_util::stream::FuturesUnordered<_> = InstrumentClass::ALL
            .into_iter()
            .enumerate()
            .map(|(i, class)| async move {
                let query = format!("class={}&{query}", class.wire());
                (i, searched(&query, hub, now).await)
            })
            .collect();
        let _ = tokio::time::timeout(within, async {
            while let Some((i, answer)) = pending.next().await {
                slots[i] = Some(answer);
            }
        })
        .await;
    });
    let timed_out = slots.iter().any(Option::is_none);
    let answers: Vec<Result<RecordBatch, Reply>> = slots.into_iter().flatten().collect();
    let schema = taji_brokerage::reference::search::schema();
    let (found, refusals): (Vec<_>, Vec<_>) = answers.into_iter().partition(Result::is_ok);
    if found.is_empty() {
        if timed_out {
            return Reply::refusal(Code::Timeout, "no class answered the search in time");
        }
        let mut refusals = refusals.into_iter().filter_map(Result::err);
        let first = refusals.next().expect("InstrumentClass::ALL is not empty");
        return if first.status == 501 {
            refusals.find(|reply| reply.status != 501).unwrap_or(first)
        } else {
            first
        };
    }
    let found: Vec<RecordBatch> = found.into_iter().filter_map(Result::ok).collect();
    let rows = arrow::compute::concat_batches(&schema, &found).expect("search batches");
    let rows = match Words::new(query).field("search") {
        Some(search) => taji_trading::hub::listings::rank(&rows, search),
        None => rows,
    };
    Reply {
        status: 200,
        content_type: ARROW,
        body: taji_brokerage::read::encode_ipc(&rows),
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    }
}

/// One class's `get/search` as its rows, else its refusal.
async fn searched(query: &str, hub: &dyn HistoryPlane, now: i64) -> Result<RecordBatch, Reply> {
    let (read, policy) = parse_reference(DataProduct::Search, query, now)?;
    linked_pin(hub, &policy)?;
    let answer = match page(hub, &read, &policy, now).await {
        Err(refused) => return Err(read_refusal(refused)),
        Ok(Err(miss)) => return Err(miss_reply(&miss)),
        Ok(Ok(page)) => page.answer,
    };
    if let Some(refused) = whole_refusal(&answer) {
        return Err(refused);
    }
    match got(DataProduct::Search, Ok(Ok(answer))) {
        Ok(Got::Rows(rows)) => Ok(rows),
        Ok(Got::Miss(miss)) => Err(miss_reply(&miss)),
        Err(refused) => Err(read_refusal(refused)),
    }
}

/// `get/instrument`, `get/search`, `get/details`, `get/fundamentals`,
/// `get/news`, `get/corporate_actions`, `get/screener`, `get/statistics`,
/// `get/imbalance`, `get/status` and `get/depth` through
/// [`HistoryPlane::get`]: each symbol's rows ([`KEYED`]; a search's, a
/// screener's and market-wide news', none) at `at`, else now; `to` defaults
/// to `at`.
fn parse_reference(product: DataProduct, query: &str, now: i64) -> Result<(Get, Policy), Reply> {
    let at = Words::new(query).seconds("at")?;
    let (mut g, policy) = parse_product(
        product,
        query,
        at.unwrap_or(now),
        &taji_persist::state_dir(),
    )?;
    // Details with no `class` are each symbol's own, off every source.
    let classed = !(product == DataProduct::Details && Words::new(query).field("class").is_none());
    let policy = Policy {
        prefer: (g.class.filter(|_| classed)).and_then(|class| preferred(product, class)),
        ..policy
    };
    // An instant is the get's `to`, not a word.
    if g.from.is_none() {
        let to = g.words.remove("to").and_then(|word| word.parse().ok());
        g.to = to.or(at).unwrap_or(now);
    }
    let g = Get {
        class: g.class.filter(|_| classed),
        at,
        ..g
    };
    Ok((g, policy))
}

/// `get/trades` and `get/quotes` over a span through
/// [`HistoryPlane::get`]: each symbol's ticks in `[from, to)`, `to`
/// defaulting to `at`, else through now.
fn parse_ticks(product: DataProduct, query: &str, now: i64) -> Result<(Get, Policy), Reply> {
    let at = Words::new(query).seconds("at")?;
    let (g, policy) = parse_list(
        product,
        query,
        at.unwrap_or(now),
        &taji_persist::state_dir(),
    )?;
    if g.from.is_none() {
        return Err(needs(product.wire(), "from"));
    }
    Ok((Get { at, ..g }, policy))
}

/// `get/<id>.<name>`, a plugin's own product: its rows knowable by `at`,
/// else now; `to` defaulting to `at`.
fn parse_own(product: DataProduct, query: &str, now: i64) -> Result<(Get, Policy), Reply> {
    let at = Words::new(query).seconds("at")?;
    let (g, policy) = parse_list(
        product,
        query,
        at.unwrap_or(now),
        &taji_persist::state_dir(),
    )?;
    Ok((Get { at, ..g }, policy))
}

/// `get/<id>.<name>?store_only=1`: each item's rows as its written plugin
/// last served them under these words ([`crate::written::served`]), stamped
/// when they were served, asking no process: those whose `ts_utc` is within
/// `[from, to)` and, with `at`, whose `knowable_utc` is at or before it; 409
/// `fetch_first` where an item has none kept.
pub(crate) fn served_own(product: DataProduct, query: &str, state: &Path, now: i64) -> Reply {
    let query = (query.split('&'))
        .filter(|pair| pair.split_once('=').map_or(*pair, |(k, _)| k) != "store_only")
        .collect::<Vec<_>>()
        .join("&");
    let (g, policy) = match parse_own(product, &query, now) {
        Ok(parsed) => parsed,
        Err(refused) => return refused,
    };
    let items: Vec<Option<&Subject>> = match g.symbols.as_slice() {
        [] => vec![None],
        symbols => symbols.iter().map(Some).collect(),
    };
    let mut parts = Vec::new();
    for item in items {
        let unit = match taji_trading::hub::unit(&g, item, &policy) {
            Ok(unit) => unit,
            Err(refused) => return read_refusal(refused),
        };
        let read = taji_host::ReadAsk {
            product: product.wire().to_string(),
            class: unit.class.wire().to_string(),
            asked: unit.symbol(),
            words: unit.words.clone(),
        };
        let Some(served) = crate::written::served::held(state, &read.into()) else {
            let of = item.map_or_else(String::new, |item| format!(" of {item}"));
            return Reply::refusal(
                Code::FetchFirst,
                format!(
                    "Taji keeps no rows get/{}{of} served under these words: read it once without store_only",
                    product.wire()
                ),
            );
        };
        let stamp = |row: &Value, column: &str| row.get(column).and_then(Value::as_i64);
        let rows = (served.rows.into_iter())
            .filter(|row| {
                stamp(row, "ts_utc").is_some_and(|ts| {
                    unit.from.is_none_or(|from| ts >= from) && unit.to.is_none_or(|to| ts < to)
                }) && g
                    .at
                    .is_none_or(|at| stamp(row, "knowable_utc").is_some_and(|k| k <= at))
            })
            .collect();
        let batch = match product.batch(&Value::Array(rows)) {
            Ok(batch) => batch,
            Err(why) => return unanswered(product, Some(unit.class), why),
        };
        parts.push(Part {
            tried: Vec::new(),
            symbol: item.cloned(),
            class: Some(unit.class),
            provider: None,
            source: taji_brokerage::Source::Store,
            fetched_at_utc: Some(served.at_utc),
            through_utc: None,
            count: batch.num_rows(),
            clamped: false,
            rows: Rows::Batch(batch),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        });
    }
    let answer = Answer {
        product,
        parts,
        missing: Vec::new(),
    };
    let meta = Meta {
        asked: None,
        basis: products::basis(None),
    };
    arrow_reply(
        product,
        Ok(Ok(Page {
            answer,
            cursor: None,
        })),
        meta,
    )
}

/// `get/<product>?hold=<ms>`: attach to the hub's one upstream and answer at
/// `limit` frames or `ms`, whichever comes first — none before then, market
/// closed included, is no rows. The frames join as one Arrow batch on the
/// product's schema ([`live_arrow`]); a quotes frame is its symbol's
/// [`Quoted`] row with its day figures. Live rows are never stored.
fn live(product: DataProduct, query: &str, hub: &dyn HistoryPlane) -> Reply {
    if let Err(reply) = live_words(product, query) {
        return reply;
    }
    let words = Words::new(query);
    let fold = match DepthFold::asked(product, &words) {
        Ok(fold) => fold,
        Err(reply) => return reply,
    };
    let Some(ms) = words
        .field("hold")
        .and_then(|raw| raw.parse::<u64>().ok())
        .filter(|ms| (MIN_HOLD_MS..=MAX_HOLD_MS).contains(ms))
    else {
        return bad_ask(format!("hold: {MIN_HOLD_MS}..{MAX_HOLD_MS} ms"));
    };
    let (ask, policy, limit) = match live_ask(hub, product, &words, None) {
        Ok(parsed) => parsed,
        Err(reply) => return reply,
    };
    let mut feed = match hub.stream(&ask, &policy) {
        Ok(feed) => feed,
        Err(refused) => return read_refusal(refused),
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let (mut rows, mut frames) = (Vec::new(), Vec::new());
    // On `quotes` a frame is a quote, or a trade no quote of its symbol
    // follows (an index may stream trades alone): a frame's trade, sent first,
    // rides in its quote's row rather than ending a `limit=1` read. `pending`
    // is a trade's row not yet followed.
    let (mut quoted, mut pending) = (Quoted::default(), None::<taji_brokerage::read::QuoteRow>);
    let (mut lapsed, mut refusal) = (BTreeMap::new(), None);
    // One symbol's end is that symbol's alone; the read ends when all have.
    let (mut ended, mut refused) = (BTreeSet::new(), BTreeSet::new());
    loop {
        for update in feed.drain() {
            match update {
                Update::Batch { batch, .. } => frames.push(batch),
                tick @ (Update::Quote(_) | Update::Trade(_)) if product == DataProduct::Quotes => {
                    let Some(row) = quoted.fold(&tick) else {
                        continue;
                    };
                    let trade = matches!(tick, Update::Trade(_));
                    match pending.take() {
                        Some(held) if trade || held.symbol != row.symbol => rows.push(held),
                        _ => {}
                    }
                    if trade {
                        pending = Some(row);
                    } else {
                        rows.push(row);
                    }
                }
                Update::Trade(trade) => {
                    frames.push(taji_brokerage::read::trades_batch(std::slice::from_ref(
                        &trade,
                    )));
                }
                Update::Lapsed { reason, symbol, .. } => {
                    ended.insert(symbol.clone());
                    lapsed.insert(symbol, reason);
                }
                // Not an end: the read waits out its deadline for a resume.
                Update::Shut { reason, symbol, .. } => {
                    lapsed.insert(symbol, reason);
                }
                Update::Refused(missing) => {
                    ended.insert(missing.symbol.clone());
                    refused.insert(missing.symbol.clone());
                    let why = taji_trading::hub::reason(&missing.error).to_string();
                    refusal = Some(missing.error.clone());
                    lapsed.insert(missing.symbol.clone(), why);
                }
                _ => {}
            }
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if rows.len() + frames.len() + usize::from(pending.is_some()) >= limit
            || ended.len() >= ask.symbols.len()
            || left.is_zero()
        {
            break;
        }
        std::thread::sleep(left.min(LIVE_POLL));
    }
    // The ask's own refusal of every symbol before any row is its status,
    // not an empty read.
    if rows.is_empty()
        && pending.is_none()
        && frames.is_empty()
        && refused.len() >= ask.symbols.len()
        && let Some(error) = refusal
    {
        return read_refusal(error);
    }
    rows.extend(pending);
    // A list's lapse names each symbol that lapsed with its own reason.
    let lapsed = (!lapsed.is_empty()).then(|| {
        if ask.symbols.len() == 1 {
            lapsed.into_values().collect::<String>()
        } else {
            lapsed
                .iter()
                .map(|(symbol, why)| format!("{symbol}: {why}"))
                .collect::<Vec<_>>()
                .join("; ")
        }
    });
    if product == DataProduct::Quotes {
        rows.truncate(limit);
        crate::block_on(Days::default().fill(&mut rows, &ask.symbols, hub, hub.now()));
        frames = vec![taji_brokerage::read::quotes_batch(&rows)];
    }
    frames.truncate(limit);
    let scope = (product == DataProduct::Depth)
        .then(|| agreed_scope(&ask.symbols, |_| Some(feed.provider()), &frames))
        .flatten();
    if let Some(fold) = fold {
        frames = match frames
            .iter()
            .map(|frame| fold.books(&ask.symbols, frame))
            .collect()
        {
            Ok(folded) => folded,
            Err(reply) => return reply,
        };
    }
    live_arrow(
        product,
        &ask.symbols,
        feed.provider(),
        frames,
        lapsed,
        scope,
    )
}

/// 400 `bad_ask` naming a live read's words for a key of `query` none of them.
pub(super) fn live_words(product: DataProduct, query: &str) -> Result<(), Reply> {
    let read = product.wire();
    let chains = product == DataProduct::Chains;
    let depth = product == DataProduct::Depth;
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if depth
            && matches!(key, "by_order" | "extended" | "composite")
            && !matches!(value, "0" | "1")
        {
            return Err(bad_ask(format!("{key} is 0 or 1: not {value}")));
        }
        let known = key == "symbols"
            || matches!(key, "provider" | "from" | "limit" | "hold" | "session")
            || (depth
                && matches!(
                    key,
                    "ticks" | "levels" | "by_order" | "extended" | "composite"
                ))
            || (chains && matches!(key, "expiry" | "right" | "strike_min" | "strike_max"));
        if !known {
            return Err(bad_ask(format!(
                "get/{read} with hold takes provider, symbols, from, limit, session{}; not {key}",
                if chains {
                    ", expiry, right, strike_min, strike_max"
                } else if depth {
                    ", ticks, levels, by_order, extended, composite"
                } else {
                    ""
                }
            )));
        }
    }
    let words = Words::new(query);
    if depth && words.field("composite") == Some("1") {
        let one = |word| words.field(word) == Some("1");
        let refusal = if words.field("provider").is_some() {
            Some("composite joins every provider's book: not with provider")
        } else if one("by_order") {
            Some("composite joins books by level: not with by_order")
        } else if one("extended") {
            Some("extended keeps one provider's levels: not with composite")
        } else if words.field("from").is_some() {
            Some("composite: a live book's word; no replay")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            return Err(bad_ask(refusal));
        }
    }
    Ok(())
}

/// A live read's hub ask off `words`, its policy (a pinned provider linked;
/// a delayed feed admitted, last; `by_order=1` a book built order by order, `composite=1` every provider's summed) and its `limit`; `unnamed` is
/// [`live_shape`]'s.
pub(super) fn live_ask(
    hub: &dyn HistoryPlane,
    product: DataProduct,
    words: &Words,
    unnamed: Option<EquitySession>,
) -> Result<(StreamAsk, Policy, usize), Reply> {
    let (ask, limit) = live_shape(product, words, unnamed)?;
    let provider = words.provider(&taji_persist::state_dir())?;
    if let Some(named) = provider
        && !pinnable(hub, named)
    {
        return Err(not_linked(named));
    }
    let policy = Policy {
        provider,
        lagged: true,
        by_order: words.field("by_order") == Some("1"),
        composite: words.field("composite") == Some("1"),
        ..Policy::default()
    };
    Ok((ask, policy, limit))
}

/// A live read's hub ask off `words` and its `limit`, before any provider:
/// its items, its session (`unnamed` as [`super::ws::stream_session`] takes
/// it), `from`, the chain words. Reads no state.
pub(super) fn live_shape(
    product: DataProduct,
    words: &Words,
    unnamed: Option<EquitySession>,
) -> Result<(StreamAsk, usize), Reply> {
    let symbols = words.symbols(product)?;
    // A conflating product's default is one frame per symbol.
    let default = if conflates(product) {
        symbols.len()
    } else {
        100
    };
    let session = super::ws::stream_session(words.field("session"), product, &symbols, unnamed)
        .map_err(read_refusal)?;
    let mut asked = BTreeMap::new();
    if let Some(from) = words.seconds("from")? {
        asked.insert("from".to_string(), from.to_string());
    }
    if let Some(raw) = words.field("expiry") {
        let expiry = raw
            .parse::<jiff::civil::Date>()
            .map_err(|_| bad_ask(format!("expiry is YYYY-MM-DD: {raw}")))?;
        asked.insert("expiry".to_string(), expiry.to_string());
    }
    if let Some(raw) = words.field("right") {
        if !matches!(raw, "call" | "put") {
            return Err(bad_ask(format!("right is call or put: {raw}")));
        }
        asked.insert("right".to_string(), raw.to_string());
    }
    for word in ["strike_min", "strike_max"] {
        if let Some(bound) = strike(words, word)? {
            asked.insert(word.to_string(), bound.to_string());
        }
    }
    let ask = StreamAsk {
        product,
        symbols,
        timeframe: None,
        since_utc: None,
        session,
        words: asked,
    };
    let limit = words.limit(default, MAX_LIVE_LIMIT)?;
    Ok((ask, limit))
}

/// A depth read's fold: `ticks` ticks to a row, `levels` rows a side, and on a stored read the
/// `limit` of folded rows a symbol.
#[derive(Clone, Copy)]
pub(super) struct DepthFold {
    ticks: Option<u16>,
    levels: Option<u16>,
    limit: Option<usize>,
}

impl DepthFold {
    /// `words`' fold on a depth read; `None` on any other product, on a tape read (it folds and
    /// cuts its own frames, pulled rows and peaks kept), or where neither is named.
    /// Else 400 `bad_ask` ([`Self::of`]), and on `extended`: a read keeps no levels past its book.
    fn asked(product: DataProduct, words: &Words) -> Result<Option<Self>, Reply> {
        if product != DataProduct::Depth || words.field("tape").is_some() {
            return Ok(None);
        }
        if words.field("extended").is_some() {
            return Err(bad_ask(
                "extended: a plugin's sliced depth stream's word, with every and ticks",
            ));
        }
        Self::of(words.field("ticks"), words.field("levels")).map_err(bad_ask)
    }

    /// The words `ticks` and `levels`, each a whole number 1 to [`MAX_FOLD`], as the fold they
    /// ask; `None` where neither is. Else the refusal's sentence.
    pub(super) fn of(ticks: Option<&str>, levels: Option<&str>) -> Result<Option<Self>, String> {
        let count = |word: &str, raw: Option<&str>| {
            raw.map(|raw| {
                raw.parse::<u16>()
                    .ok()
                    .filter(|n| (1..=MAX_FOLD).contains(n))
                    .ok_or_else(|| format!("{word} is a whole number 1 to {MAX_FOLD}: not {raw}"))
            })
            .transpose()
        };
        let (ticks, levels) = (count("ticks", ticks)?, count("levels", levels)?);
        Ok((ticks.is_some() || levels.is_some()).then_some(Self {
            ticks,
            levels,
            limit: None,
        }))
    }

    /// `rows` as their books folded, a book a run of adjacent rows of one symbol (an item of
    /// `items`, as its rows name it) and `ts_init`, a repeated (side, level) starting the next:
    /// the records of one packet share a `ts_init`. A row's own `ts_event` does not split a book,
    /// as a provider may stamp each level. A row naming no item, or a missing column, is a 500.
    /// Past `limit` rows a symbol, a book is cut.
    pub(super) fn books(self, items: &[Subject], rows: &RecordBatch) -> Result<RecordBatch, Reply> {
        use arrow::array::{Int64Array, StringArray, UInt32Array};
        let unfolded =
            |why: String| Reply::refusal(Code::Internal, format!("a depth book unfolded: {why}"));
        let col = |name: &str| rows.column_by_name(name).map(|c| c.as_any());
        let (Some(symbols), Some(inits), Some(sides), Some(levels)) = (
            col("symbol").and_then(|c| c.downcast_ref::<StringArray>()),
            col("ts_init").and_then(|c| c.downcast_ref::<Int64Array>()),
            col("side").and_then(|c| c.downcast_ref::<StringArray>()),
            col("level").and_then(|c| c.downcast_ref::<Int64Array>()),
        ) else {
            return Err(unfolded("no symbol, ts_init, side or level column".into()));
        };
        let mut order: Vec<((&str, i64), Vec<u32>)> = Vec::new();
        let mut stated = BTreeSet::new();
        for i in 0..rows.num_rows() {
            let at = u32::try_from(i).expect("a page under 4G rows");
            let (book, level) = (
                (symbols.value(i), inits.value(i)),
                (sides.value(i), levels.value(i)),
            );
            match order.last_mut() {
                Some((held, rows)) if *held == book && stated.insert(level) => rows.push(at),
                _ => {
                    stated = BTreeSet::from([level]);
                    order.push((book, vec![at]));
                }
            }
        }
        let (mut books, mut served) = (Vec::new(), BTreeMap::<&str, usize>::new());
        for ((symbol, _), held) in order {
            let item = items
                .iter()
                .find(|item| item.key() == symbol)
                .ok_or_else(|| unfolded(format!("{symbol} is no asked item")))?;
            let book = arrow::compute::take_record_batch(rows, &UInt32Array::from(held))
                .map_err(|e| unfolded(e.to_string()))?;
            let mut book = match self.ticks {
                Some(ticks) => taji_trading::depth::fold(item, &book, ticks, self.levels),
                None => taji_trading::depth::cut(&book, self.levels),
            };
            let served = served.entry(symbol).or_default();
            if let Some(limit) = self.limit {
                book = book.slice(0, book.num_rows().min(limit.saturating_sub(*served)));
            }
            *served += book.num_rows();
            books.push(book);
        }
        let schema = std::sync::Arc::new(
            arrow::datatypes::Schema::new(rows.schema().fields().clone())
                .with_metadata(rows.schema().metadata().clone()),
        );
        arrow::compute::concat_batches(&schema, &books).map_err(|e| unfolded(e.to_string()))
    }
}

/// A depth answer's body with each book folded ([`DepthFold::books`]), its metadata kept. A
/// page the hub clamped is 422: a fold needs every row, so a folded read never pages.
fn fold_reply(reply: Reply, items: &[Subject], fold: DepthFold) -> Reply {
    let folded = taji_brokerage::read::decode_ipc(&reply.body)
        .map_err(|e| Reply::refusal(Code::Internal, format!("a depth answer unread: {e}")))
        .and_then(|rows| {
            if rows.schema().metadata().contains_key("cursor") {
                return Err(read_refusal(ReadError::TooManyRows {
                    reason: "too many depth rows to fold; narrow from/to".into(),
                }));
            }
            fold.books(items, &rows)
        });
    match folded {
        Ok(rows) => Reply {
            body: taji_brokerage::read::encode_ipc(&rows),
            ..reply
        },
        Err(refused) => refused,
    }
}

/// The least and most `every` takes, ms: the depth stream word's range.
const EVERY_MS: std::ops::RangeInclusive<i64> = 100..=3_600_000;
/// The seconds of base rows each read of a folded read asks.
const FOLD_PIECE_S: i64 = 1_800;

/// The longest `grid=range` read, seconds.
const MAX_RANGE_S: i64 = 7 * 86_400;

/// A folded read's or stream's grid, each item's own ([`Steps::of`]), with its product's fold
/// and, for a `figures` product, the figure words.
#[derive(Clone)]
pub(super) struct Steps {
    on: On,
    pub(super) fold: Fold,
    sum: std::sync::Arc<[String]>,
    figures: Option<(taji_plugin::Figures, FigureWords)>,
}

/// `grid`, a fold's slices of uneven length: `session` one slice a chart session under the
/// read's `session`, `range` one slice over a read's `[from, to)`, 7 days at most, never a
/// stream's.
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum GridWord {
    Session,
    Range,
}

impl GridWord {
    /// Its wire word.
    pub(super) fn wire(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Range => "range",
        }
    }
}

/// What a folded read's slices are.
#[derive(Clone, Copy)]
enum On {
    /// The UTC grid of `every` ms.
    Every(i64),
    /// An intraday chart's bars under the asked session ([`bars_grid`]).
    Bars(Timeframe, Option<EquitySession>),
    /// One slice a chart session under the asked session ([`session_grid`]).
    Session(Option<EquitySession>),
    /// One slice over a read's `[from, to)`, ms, which [`folded`] sets.
    Range(Option<[i64; 2]>),
}

/// A `figures` product's words as its fold takes them ([`taji_trading::fold::Figured`]).
#[derive(Clone, Copy)]
struct FigureWords {
    row: Decimal,
    imbalance: f64,
    imbalance_min: f64,
    stack: usize,
}

impl Steps {
    /// `item`'s step.
    pub(super) fn of(&self, item: &Subject) -> Step {
        let grid = match self.on {
            On::Every(every) => Grid::Every(every),
            On::Bars(tf, session) => bars_grid(item, tf, session),
            On::Session(session) => session_grid(item, session),
            On::Range(span) => {
                let [from, to] = span.expect("a range read sets its span");
                Grid::Spans {
                    bounds: std::sync::Arc::new(move |ms| {
                        (from..to).contains(&ms).then_some((from, to))
                    }),
                }
            }
        };
        let figures = self.figures.map(|(_, f)| {
            let item = item.clone();
            taji_trading::fold::Figured {
                row: f.row,
                tick: std::sync::Arc::new(move |price| {
                    taji_trading::instrument::tick_at(&item, price)
                }),
                imbalance: f.imbalance,
                imbalance_min: f.imbalance_min,
                stack: f.stack,
            }
        });
        Step {
            grid,
            fold: self.fold,
            sum: self.sum.clone(),
            figures,
        }
    }

    /// Whether the fold consumes `word`, so the base read or stream it folds leaves it out:
    /// `every` the UTC grid's, `grid` a range's, `timeframe` and `session` the bars', `grid` and
    /// `session` the sessions', and a `figures` product's own ([`taji_plugin::Figures::takes`]).
    pub(super) fn consumes(&self, word: &str) -> bool {
        let grid = match self.on {
            On::Every(_) => word == "every",
            On::Range(_) => word == "grid",
            On::Bars(..) => matches!(word, "timeframe" | "session"),
            On::Session(_) => matches!(word, "grid" | "session"),
        };
        grid || self.figures.is_some_and(|(figures, _)| figures.takes(word))
    }

    /// How long a slice is, ms; a session's at most a day.
    pub(super) fn span_ms(&self) -> i64 {
        match self.on {
            On::Every(every) => every,
            On::Bars(tf, _) => tf.seconds() * 1000,
            On::Session(_) | On::Range(None) => 86_400_000,
            On::Range(Some([from, to])) => to - from,
        }
    }
}

/// A read's or stream's fold words, `every`, `timeframe`, `grid`, `session` and a `figures`
/// product's figure words ([`taji_plugin::Figures::takes`]), each as `word` names it, as its
/// [`Steps`] on `product`, a feature product with a shape ([`crate::plugin::fold_of`]): `every`
/// seconds to the millisecond in [`EVERY_MS`] on the UTC grid, an intraday `timeframe`'s bars
/// under `session`, `grid=session` one slice a chart session under `session`, or `grid=range`
/// one slice over a read's span (not a `stream`'s). `None` naming none, or `timeframe` on a
/// product with no shape, whose word it is. Else 400 `bad_ask`: `every` or `grid` on a product
/// with no shape, two of the three, a daily or coarser `timeframe`, a `grid` but `session` or
/// `range`, a figure word off its declaration.
pub(super) fn step_of<'a>(
    product: &str,
    word: &dyn Fn(&str) -> Option<&'a str>,
    stream: bool,
) -> Result<Option<Steps>, Reply> {
    let session = word("session");
    let asked: Vec<(&str, &str)> = ["every", "timeframe", "grid"]
        .into_iter()
        .filter_map(|name| Some((name, word(name)?)))
        .collect();
    let Some((fold, sum, figured)) = crate::plugin::fold_of(product) else {
        return match asked.iter().find(|(name, _)| *name != "timeframe") {
            Some((name, _)) => Err(bad_ask(format!(
                "`{name}` folds a feature product's rows: `{product}` has no shape"
            ))),
            None => Ok(None),
        };
    };
    let on = match asked[..] {
        [] => return Ok(None),
        [(one, _), (other, _), ..] => {
            return Err(bad_ask(format!(
                "a fold takes one of `every`, `timeframe` and `grid`: not `{one}` and `{other}`"
            )));
        }
        [("every", raw)] => On::Every(every_ms(raw)?),
        [("grid", raw)] => match grid_word(raw)? {
            GridWord::Session => On::Session(session_word(session, None)?),
            GridWord::Range if stream => {
                return Err(bad_ask(
                    "grid=range folds a read's from and to: a stream takes every, timeframe or grid=session",
                ));
            }
            GridWord::Range => On::Range(None),
        },
        [(_, word)] => {
            let tf = products::timeframe_word(word).map_err(bad_ask)?;
            if !tf.is_intraday() {
                return Err(bad_ask(format!(
                    "timeframe folds to intraday bars: not `{word}`"
                )));
            }
            On::Bars(tf, session_word(session, Some(tf))?)
        }
    };
    let figures = (figured.map(|f| figure_words(product, f, word).map(|w| (f, w)))).transpose()?;
    Ok(Some(Steps {
        on,
        fold,
        sum,
        figures,
    }))
}

/// `figures`' words ([`taji_plugin::Figures::words`]) as `word` names them on `product`, each
/// held to its declaration, an absent one its default; else 400 `bad_ask` naming the word.
fn figure_words<'a>(
    product: &str,
    figures: taji_plugin::Figures,
    word: &dyn Fn(&str) -> Option<&'a str>,
) -> Result<FigureWords, Reply> {
    use rust_decimal::prelude::FromPrimitive;
    let mut held = BTreeMap::new();
    for w in figures.words() {
        let value = match word(&w.name) {
            None => w.default.clone(),
            Some(raw) => word_value(&w, raw)
                .and_then(|v| taji_indicators_host::taken(&w, &v).map(|()| v))
                .map_err(|why| bad_ask(format!("{product} {}={raw}: {why}", w.name)))?,
        };
        held.insert(w.name, value);
    }
    let unheld = |name: &str| {
        bad_ask(format!(
            "{product} {name}={}: not a value the kernel holds",
            held[name]
        ))
    };
    let float = |name: &str| held[name].as_f64().ok_or_else(|| unheld(name));
    Ok(FigureWords {
        row: Decimal::from_f64(float("row")?).ok_or_else(|| unheld("row"))?,
        imbalance: float("imbalance")?,
        imbalance_min: float("imbalance_min")?,
        stack: (held["stack"].as_u64())
            .and_then(|s| usize::try_from(s).ok())
            .ok_or_else(|| unheld("stack"))?,
    })
}

/// `grid`'s word; else 400 `bad_ask`.
fn grid_word(raw: &str) -> Result<GridWord, Reply> {
    [GridWord::Session, GridWord::Range]
        .into_iter()
        .find(|grid| grid.wire() == raw)
        .ok_or_else(|| bad_ask(format!("grid is `session` or `range`: not `{raw}`")))
}

/// `every`, seconds to the millisecond in [`EVERY_MS`], as ms; else 400 `bad_ask`.
fn every_ms(raw: &str) -> Result<i64, Reply> {
    let (whole, part) = raw.split_once('.').unwrap_or((raw, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (!whole.is_empty() && digits(whole) && part.len() <= 3 && digits(part))
        .then(|| format!("{whole}{part:0<3}").parse::<i64>().ok())
        .flatten()
        .filter(|ms| EVERY_MS.contains(ms))
        .ok_or_else(|| {
            bad_ask(format!(
                "every is seconds to the millisecond, 0.1 to 3600: not `{raw}`"
            ))
        })
}

/// `item`'s intraday `tf` bars as a fold's grid, built as its chart's bars are: a row's slice
/// starts at its bar's start ([`crate::data::chart_bar_start`]), and a row those bars leave out
/// (the store's session cut, [`store::cut`], then [`taji_trading::hub::counted`]) is in none.
/// `session` absent is the item's bars default.
pub(super) fn bars_grid(item: &Subject, tf: Timeframe, session: Option<EquitySession>) -> Grid {
    let (item, symbol) = (item.clone(), item.key());
    let session = item.class().map(|class| {
        session.map_or_else(
            || EquitySession::default_for(class, tf),
            |chosen| chosen.for_bars(class, tf),
        )
    });
    let start = move |ms: i64| {
        let time = ms.div_euclid(1000);
        let Some((class, session)) = item.class().zip(session) else {
            return Some(taji_types::bar_start(time, tf) * 1000);
        };
        let cut = || {
            store::cuts(class, session)
                && taji_trading::hub::chart_session(&symbol, class, session, time).is_none()
        };
        (taji_trading::hub::counted(&symbol, class, session, time) && !cut())
            .then(|| crate::data::chart_bar_start(&item, session, time, tf) * 1000)
    };
    Grid::Bars {
        span_ms: tf.seconds() * 1000,
        start: std::sync::Arc::new(start),
    }
}

/// `item`'s chart sessions as a fold's grid ([`taji_trading::hub::chart_session`]), the session
/// chosen as an intraday chart's ([`bars_grid`]): a row no session holds is in none.
fn session_grid(item: &Subject, session: Option<EquitySession>) -> Grid {
    let (class, symbol) = (item.class(), item.key());
    let tf = Timeframe::OneMinute;
    let held = class.map(|class| {
        let session = session.map_or_else(
            || EquitySession::default_for(class, tf),
            |chosen| chosen.for_bars(class, tf),
        );
        (class, session)
    });
    Grid::Spans {
        bounds: std::sync::Arc::new(move |ms: i64| {
            let (class, session) = held?;
            let (open, close) =
                taji_trading::hub::chart_session(&symbol, class, session, ms.div_euclid(1000))?;
            Some((open * 1000, close * 1000))
        }),
    }
}

/// `get/<product>` folded by `steps` ([`step_of`]): each item's base rows folded to a row a
/// slice ([`fold_item`]), the answer's metadata [`arrow_reply`]'s. A `timeframe` or `grid=session`
/// read reads each bar or session whole: `from` back to its start, `to` on to the end of the one
/// holding its last second, never past `at`; a `grid=range` read is one slice over `[from, to)`. More
/// slices in the span than [`MAX_LIMIT`], or a range over [`MAX_RANGE_S`], is 422; a read
/// without `from` is 400. With `running`, each item's summed columns run from its `from`
/// ([`taji_trading::fold::running`]); on a `Sum` fold, or a summed list, 400.
fn folded(
    product: DataProduct,
    steps: &Steps,
    running: bool,
    query: &str,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Reply {
    let whole = matches!(steps.on, On::Bars(..) | On::Session(_));
    if running {
        let own = product.own().expect("a shaped product is registered");
        if steps.fold == Fold::Sum {
            return bad_ask(format!(
                "running totals a series: `{}` folds to marks",
                product.wire()
            ));
        }
        if let Err(why) = taji_trading::fold::runs(&own.schema, &steps.sum) {
            return bad_ask(format!("{}: {why}", product.wire()));
        }
    }
    let at_step = span_at_step(product, steps, query).map(|span| format!("span_ms={span}"));
    let base: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split_once('=').map_or(*pair, |(key, _)| key);
            key != "running" && !steps.consumes(key) && !(at_step.is_some() && key == "span_ms")
        })
        .chain(at_step.as_deref())
        .collect();
    let (g, policy) = match parse_own(product, &base.join("&"), now) {
        Ok(parsed) => parsed,
        Err(refused) => return refused,
    };
    let Some(from) = g.from else {
        return needs(product.wire(), "from");
    };
    let ranged;
    let steps = match steps.on {
        On::Range(_) if g.to - from > MAX_RANGE_S => {
            return read_refusal(ReadError::TooManyRows {
                reason: "grid=range spans 7 days at most: narrow from/to".into(),
            });
        }
        On::Range(_) => {
            ranged = Steps {
                on: On::Range(Some([from * 1000, g.to * 1000])),
                ..steps.clone()
            };
            &ranged
        }
        _ => steps,
    };
    let span = steps.span_ms();
    let slices = (g.to * 1000 + span - 1).div_euclid(span) - (from * 1000).div_euclid(span);
    if usize::try_from(slices).is_ok_and(|n| n > MAX_LIMIT) {
        return read_refusal(ReadError::TooManyRows {
            reason: "narrow from/to or raise every".into(),
        });
    }
    let mut answer = Answer {
        product,
        parts: Vec::new(),
        missing: Vec::new(),
    };
    let mut rows = Vec::new();
    for item in &g.symbols {
        let step = steps.of(item);
        let grid = &step.grid;
        let (from, to) = if whole {
            let to = (grid.start(g.to * 1000 - 1)).map_or(g.to, |s| grid.end(s).div_euclid(1000));
            (
                grid.start(from * 1000).map_or(from, |s| s.div_euclid(1000)),
                to.min(g.at.unwrap_or(i64::MAX)),
            )
        } else {
            (from, g.to)
        };
        let ask = Get {
            symbols: vec![item.clone()],
            to,
            ..g.clone()
        };
        match fold_item(&ask, (from, &step), &policy, hub, now) {
            Ok((part, folded)) => {
                answer.parts.extend(part);
                let folded = match folded {
                    Some(frames) if running => {
                        // From the slice holding `from`, which is stamped at its start.
                        let first = grid.start(from * 1000).map_or(from, |s| s.div_euclid(1000));
                        match taji_trading::fold::running(&frames, &steps.sum, first) {
                            Ok(ran) => Some(ran),
                            Err(why) => return unfolded(why),
                        }
                    }
                    folded => folded,
                };
                rows.extend(folded);
            }
            Err(refused) => return refused,
        }
    }
    let schema = rows.first().map_or_else(
        || {
            let own = product.own().expect("a shaped product is registered");
            let mut fields = own.schema.fields().to_vec();
            fields.push(std::sync::Arc::new(arrow::datatypes::Field::new(
                "forming",
                arrow::datatypes::DataType::Boolean,
                false,
            )));
            std::sync::Arc::new(arrow::datatypes::Schema::new_with_metadata(
                fields,
                own.schema.metadata().clone(),
            ))
        },
        RecordBatch::schema,
    );
    let rows = arrow::compute::concat_batches(&schema, &rows).expect("folded rows of one product");
    let meta = Meta {
        asked: Some((g.timeframe, g.adjustment)),
        basis: products::basis(policy.provider),
    };
    ipc_reply(&with_metadata(
        rows,
        page_metadata(product, &mut answer, None, &meta),
    ))
}

/// The `span_ms` an `every` fold asks `product` at: the step, where `product` folds `cells`, is
/// not stored, declares a `span_ms` word admitting it, and `query` names none finer than the step
/// (the window names its layer's default). Its rows are then one a slice, where a finer width
/// would send many that the fold's max takes back to the same one.
fn span_at_step(product: DataProduct, steps: &Steps, query: &str) -> Option<i64> {
    let On::Every(every) = steps.on else {
        return None;
    };
    let wire = product.wire();
    let named = Words::new(query)
        .field("span_ms")
        .map(|v| v.parse::<i64>().unwrap_or(i64::MAX));
    if steps.fold != Fold::Cells || crate::plugin::stored(wire) || named.is_some_and(|n| n >= every)
    {
        return None;
    }
    let word = (crate::plugin::product_words(wire)?.into_iter()).find(|w| w.name == "span_ms")?;
    taji_indicators_host::taken(&word, &Value::from(every))
        .is_ok()
        .then_some(every)
}

/// An answer the fold could not read: 500.
fn unfolded(why: String) -> Reply {
    Reply::refusal(Code::Internal, format!("an answer unfolded: {why}"))
}

/// `batch`, base rows of one item of `product`, into `slice` of `every` ms: the rows it
/// closed. A `cells` row whose `span_ms` is over a slice's is 400; a row the fold cannot read, 500.
pub(super) fn take_folded(
    slice: &mut Slice,
    product: &str,
    every: i64,
    batch: &RecordBatch,
) -> Result<Option<RecordBatch>, Reply> {
    use arrow::array::AsArray;
    use arrow::datatypes::Int64Type;
    let span = (crate::plugin::fold_of(product).is_some_and(|(fold, ..)| fold == Fold::Cells))
        .then(|| batch.column_by_name("span_ms"))
        .flatten()
        .and_then(|span| arrow::compute::max(span.as_primitive_opt::<Int64Type>()?));
    if let Some(span) = span.filter(|&span| span > every) {
        return Err(bad_ask(format!(
            "a fold's step of {every} ms is under `{product}`'s column span of {span} ms"
        )));
    }
    slice.take(batch).map_err(unfolded)
}

/// `g`'s one item's stored rows in `[from, to)` s, read in pieces of [`FOLD_PIECE_S`] through
/// [`answer`] and taken into `slice` of `every` ms ([`take_folded`]): the rows they closed, and
/// the last piece's part for the answer's metadata. A clamped piece reads on from its
/// `through_utc`. The newest piece is read first: what a plugin first reads of an item is as of
/// now, and an older span of it is refused until then.
pub(super) fn take_stored(
    (slice, every): (&mut Slice, i64),
    g: &Get,
    (from, to): (i64, i64),
    (policy, hub, now): (&Policy, &dyn HistoryPlane, i64),
) -> Result<(Vec<RecordBatch>, Option<Part>), Reply> {
    let product = g.product.wire();
    let read = |mut start: i64, to: i64| {
        let mut parts = Vec::new();
        while start < to {
            let piece = Get {
                from: Some(start),
                to,
                limit: Some(MAX_LIMIT),
                ..g.clone()
            };
            let Some(got) = answer(&piece, policy, hub, now)?.parts.into_iter().next() else {
                break;
            };
            start = match (got.clamped, got.through_utc) {
                (false, _) => to,
                (true, Some(through)) if through > start => through,
                (true, _) => {
                    return Err(unfolded(format!(
                        "a clamped piece of {product} names no through_utc past {start}"
                    )));
                }
            };
            parts.push(got);
        }
        Ok(parts)
    };
    let last = from.max(to - FOLD_PIECE_S);
    let newest = read(last, to)?;
    let older = std::iter::successors(Some(from), |start| Some(start + FOLD_PIECE_S))
        .take_while(|start| *start < last)
        .map(|start| read(start, (start + FOLD_PIECE_S).min(last)));
    let mut closed = Vec::new();
    let mut part = None;
    for parts in older.chain([Ok(newest)]) {
        for got in parts? {
            if let Some(batch) = got.rows.batch() {
                closed.extend(take_folded(slice, product, every, batch)?);
            }
            part = Some(got);
        }
    }
    Ok((closed, part))
}

/// `g`'s one item from `from`: its base rows folded ([`Slice`] by `fold`, [`take_stored`]), at
/// most `limit` folded rows, with the last piece's part for the answer's metadata. A `Last` fold
/// is seeded with the item's newest row before `from` ([`HistoryPlane::newest_before`]), so its
/// first slice is that row's. A slice is final once a row at or past its end exists or it ends
/// by `at`, else by `now`; the slice holding `at` is left out, as is a `Sum` fold's newest slice
/// until it is final. A `cells`
/// row whose `span_ms` is over a slice's is 400.
fn fold_item(
    g: &Get,
    (from, step): (i64, &Step),
    policy: &Policy,
    hub: &dyn HistoryPlane,
    now: i64,
) -> Result<(Option<Part>, Option<RecordBatch>), Reply> {
    let product = g.product.wire();
    let (every, fold) = (step.grid.span_ms(), step.fold);
    let mut slice = Slice::new(step.clone());
    let mut rows = Vec::new();
    let seed = (g.symbols.first())
        .filter(|_| fold == Fold::Last)
        .and_then(|item| hub.newest_before(g, item, from));
    if let Some(ts) = seed {
        let held = Get {
            from: Some(ts),
            to: ts + 1,
            limit: Some(MAX_LIMIT),
            ..g.clone()
        };
        for got in answer(&held, policy, hub, now)?.parts {
            if let Some(batch) = got.rows.batch().filter(|batch| batch.num_rows() > 0) {
                let last = batch.slice(batch.num_rows() - 1, 1);
                rows.extend(take_folded(&mut slice, product, every, &last)?);
            }
        }
    }
    let (closed, part) = take_stored((&mut slice, every), g, (from, g.to), (policy, hub, now))?;
    rows.extend(closed);
    let end = slice.end();
    // A `Sum` slice is never open: its newest is framed closed here and kept only if final.
    let newest = if fold == Fold::Sum {
        slice.close()
    } else {
        slice.open()
    };
    if let Some((newest, end)) = newest.zip(end) {
        // A slice ended by `at`, else by now, takes no more rows: a series' last is final.
        let closed = end <= g.at.unwrap_or(now) * 1000;
        rows.extend(match (closed, fold) {
            (true, Fold::Sum) => Some(newest),
            (true, _) => slice.close(),
            (false, _) if fold == Fold::Sum || g.at.is_some() => None,
            (false, _) => Some(newest),
        });
    }
    let Some(first) = rows.first() else {
        return Ok((part, None));
    };
    let rows = arrow::compute::concat_batches(&first.schema(), &rows)
        .expect("framed columns of one schema");
    let limit = g.limit.unwrap_or(MAX_LIMIT);
    Ok((part, Some(rows.slice(0, rows.num_rows().min(limit)))))
}

/// The `scope` a live depth read or stream states: each of `symbols`', read off
/// its frames (the first symbol row's batch metadata) else its provider's, and
/// only when every symbol's is stated and they agree.
pub(super) fn agreed_scope(
    symbols: &[Subject],
    provider_of: impl Fn(&Subject) -> Option<ProviderId>,
    frames: &[RecordBatch],
) -> Option<String> {
    let mut stated: BTreeMap<String, String> = BTreeMap::new();
    for frame in frames {
        let (Some(scope), Some(symbol)) = (
            frame.schema().metadata().get(read_meta::SCOPE).cloned(),
            frame
                .column_by_name("symbol")
                .and_then(|c| c.as_any().downcast_ref::<arrow::array::StringArray>())
                .filter(|_| frame.num_rows() > 0)
                .map(|c| c.value(0).to_string()),
        ) else {
            continue;
        };
        stated.insert(symbol, scope);
    }
    let mut scopes = symbols.iter().map(|item| {
        stated.remove(&item.key()).or_else(|| {
            let scope = taji_trading::hub::book_scope(provider_of(item)?, item.class()?)?;
            Some(json!(scope).to_string())
        })
    });
    let first = scopes.next()??;
    scopes
        .all(|scope| scope.as_ref() == Some(&first))
        .then_some(first)
}

/// A live read's frames as one Arrow batch on `product`'s schema, its
/// metadata `provider`, `source` (`live` by symbol) and, where any
/// symbol lapsed, `lapsed`.
fn live_arrow(
    product: DataProduct,
    symbols: &[Subject],
    provider: ProviderId,
    frames: Vec<RecordBatch>,
    lapsed: Option<String>,
    scope: Option<String>,
) -> Reply {
    let Some(schema) = frames
        .first()
        .map(RecordBatch::schema)
        .or_else(|| taji_trading::hub::stream_schema(product))
    else {
        return bad_ask(format!("get/{} has no live rows", product.wire()));
    };
    let source: serde_json::Map<String, Value> = symbols
        .iter()
        .map(|s| (s.to_string(), json!("live")))
        .collect();
    let mut metadata = schema.metadata().clone();
    metadata.insert("provider".to_string(), provider.wire().to_string());
    metadata.insert("source".to_string(), Value::Object(source).to_string());
    metadata.extend(lapsed.map(|why| ("lapsed".to_string(), why)));
    metadata.remove(read_meta::SCOPE);
    metadata.extend(scope.map(|scope| (read_meta::SCOPE.to_string(), scope)));
    let schema = std::sync::Arc::new(
        arrow::datatypes::Schema::new(schema.fields().clone()).with_metadata(metadata),
    );
    match arrow::compute::concat_batches(&schema, &frames) {
        Ok(rows) => Reply {
            status: 200,
            content_type: ARROW,
            body: taji_brokerage::read::encode_ipc(&rows),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        },
        Err(why) => read_refusal(ReadError::BadAsk {
            reason: format!("live frames unjoined: {why}"),
        }),
    }
}

/// A live chain's strike bound: a positive decimal.
fn strike(words: &Words, word: &str) -> Result<Option<rust_decimal::Decimal>, Reply> {
    words
        .field(word)
        .map(|raw| {
            raw.parse::<rust_decimal::Decimal>()
                .ok()
                .filter(|s| s.is_sign_positive() && !s.is_zero())
                .ok_or_else(|| bad_ask(format!("{word} is a positive decimal: {raw}")))
        })
        .transpose()
}

/// A stream refusal as one line for a row to carry.
#[must_use]
pub fn stream_refusal_words(refused: &ReadError) -> String {
    match refused {
        ReadError::NotServed { skipped, .. } if skipped.is_empty() => {
            "no linked provider streams quotes".into()
        }
        ReadError::NotServed { skipped, .. } => {
            let first = &skipped[0].reason;
            if skipped.len() > 1
                && let Some(product) = first.strip_prefix("streams no ")
                && skipped.iter().all(|s| s.reason == *first)
            {
                return format!("no linked provider streams {product}");
            }
            let each: Vec<String> = skipped
                .iter()
                .map(|s| format!("{} {}", s.provider.wire(), s.reason))
                .collect();
            each.join("; ")
        }
        ReadError::NotLinked { provider, .. } => format!("{} not linked", provider.wire()),
        ReadError::VaultLocked { provider, .. } => format!("{} vault locked", provider.wire()),
        ReadError::NoReplay { provider, .. } => format!("{} no replay", provider.wire()),
        ReadError::Vendor { reason, .. } => reason.clone(),
        e => taji_trading::hub::reason(e).to_string(),
    }
}

/// A listing through the hub's cache: its body, each row naming its `item`
/// (the ask's class and the row's symbol, a future's continuous one spelled
/// `continuous:`). A named provider is
/// checked against the links as they are now: the hub's provider set is its
/// boot's, and an unlinked provider answers nothing, its cached rows included.
fn served(g: &Get, policy: Policy, hub: &dyn HistoryPlane) -> Reply {
    if let Some(named) = policy.provider
        && !pinnable(hub, named)
    {
        return not_linked(named);
    }
    let policy = Policy {
        prefer: (g.class).and_then(|class| preferred(g.product, class)),
        ..policy
    };
    let g = Get {
        at: Some(taji_types::clock::now().as_second()),
        ..g.clone()
    };
    match sole_body(crate::block_on(hub.fetch(&g, &policy, &Paid::default()))) {
        Ok(mut body) => {
            for row in body["rows"].as_array_mut().into_iter().flatten() {
                let item = g
                    .class
                    .zip(row["symbol"].as_str())
                    .and_then(|(class, symbol)| Subject::of_row(class, symbol).ok());
                row["item"] = item.map(|item| item.to_string()).into();
            }
            Reply::json(200, &body)
        }
        Err(refused) => read_refusal(refused),
    }
}

/// A read's refusal of the whole ask: its own status and body, as a `missing`
/// entry's `error` answers it.
pub(crate) fn read_refusal(refused: ReadError) -> Reply {
    Reply::json(refused.status(), &json!(refused))
}

/// 400 `bad_ask`: a word the ask got wrong.
pub(super) fn bad_ask(reason: impl std::fmt::Display) -> Reply {
    read_refusal(ReadError::BadAsk {
        reason: reason.to_string(),
    })
}

/// A read that answered nothing it can name: 501 `not_served`, no provider
/// passed over.
pub(super) fn unanswered(
    product: DataProduct,
    class: Option<InstrumentClass>,
    reason: impl std::fmt::Display,
) -> Reply {
    read_refusal(ReadError::NotServed {
        tried: Vec::new(),
        product,
        class,
        skipped: Vec::new(),
        reason: reason.to_string(),
    })
}

/// One member of a fetch body: a word's text, flag or number, or `null` for none.
#[derive(Clone, Serialize, serde::Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FetchWord {
    Text(String),
    Flag(bool),
    Number(serde_json::Number),
    Unset(()),
}

/// A fetch body: the buy's `desk_id` and `dry_run` beside the product's own query words
/// (`product`, defaulting to `bars`), each checked against what that product takes after the parse.
#[derive(serde::Deserialize, JsonSchema)]
pub struct Fetching(BTreeMap<String, FetchWord>);

impl Fetching {
    /// The text of `key`, `None` for another kind or none.
    fn text(&self, key: &str) -> Option<&str> {
        match self.0.get(key) {
            Some(FetchWord::Text(text)) => Some(text),
            _ => None,
        }
    }

    /// `key` through [`fetch_instant`].
    fn instant(&self, key: &str, daily: bool) -> Result<Option<i64>, Reply> {
        let word = self.0.get(key).map_or(Value::Null, |word| json!(word));
        fetch_instant(key, &word, daily)
    }

    /// Whether `key` is sent and not `null`.
    fn sent(&self, key: &str) -> bool {
        !matches!(self.0.get(key), None | Some(FetchWord::Unset(())))
    }
}

/// A fetch body as [`Fetching`].
fn fetching(body: &[u8]) -> Result<Fetching, Reply> {
    use serde::Deserialize;
    let Ok(object @ Value::Object(_)) = serde_json::from_slice::<Value>(body) else {
        return Err(bad_ask("fetch takes a JSON object"));
    };
    Fetching::deserialize(object).map_err(bad_ask)
}

/// One `POST /verb/fetch` body, validated.
struct FetchAsk {
    desk_id: String,
    asked: Subject,
    request: DataRequest,
    provider: Option<ProviderId>,
    dry_run: bool,
}

/// A fetch's `symbols`: a list of one item, named once.
fn fetch_symbol(body: &Fetching) -> Result<Subject, Reply> {
    if body.sent("symbol") {
        return Err(bad_ask("fetch takes symbols; not symbol"));
    }
    let raw = body
        .text("symbols")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| bad_ask("fetch needs symbols"))?;
    match parse_symbols(raw).map_err(bad_ask)?.as_slice() {
        [one] => {
            takes(DataProduct::Bars, one).map_err(bad_ask)?;
            Ok(one.clone())
        }
        _ => Err(bad_ask("fetch takes one symbol")),
    }
}

fn parse_fetch(body: &Fetching, now: i64) -> Result<FetchAsk, Reply> {
    let text = |key: &str| body.text(key).filter(|v| !v.is_empty());
    let desk_id = text("desk_id").ok_or_else(|| bad_ask("fetch needs a desk_id"))?;
    let asked = fetch_symbol(body)?;
    let word = text("timeframe").unwrap_or_default();
    let interval = Interval::from_wire(word)
        .ok_or_else(|| bad_ask(format!("timeframe {word:?}: 1m, 5m, 30m, 1h, 4h or D")))?;
    let daily = !interval.is_intraday();
    let from = body
        .instant("from", daily)?
        .ok_or_else(|| bad_ask("fetch needs a from"))?;
    let to = body
        .instant("to", daily)?
        .map_or(open_end(now), |to| to.min(open_end(now)));
    let provider = text("provider")
        .map(|word| provider_word(&taji_persist::state_dir(), word))
        .transpose()?;
    let adjustment = match text("adjustment") {
        // The basis `get/bars` takes off the same provider: a symbology
        // item is read off the source that takes it, on its basis.
        None if taji_plugin::vendor::read::symbology(&asked).is_some() => {
            products::basis(symbology_source(provider))
        }
        None => products::basis(provider),
        Some(word) => taji_brokerage::adjustment_of_word(word).ok_or_else(|| {
            bad_ask(format!(
                "adjustment {word}: one of {}",
                ADJUSTMENTS.map(adjustment_word).join(" ")
            ))
        })?,
    };
    let dry_run = match body.0.get("dry_run") {
        None | Some(FetchWord::Unset(())) => false,
        Some(FetchWord::Flag(flag)) => *flag,
        Some(_) => return Err(bad_ask("dry_run is a bool")),
    };
    let session = session_word(text("session"), Some(interval.timeframe()))?;
    if asked.class().is_none() {
        return Err(bad_ask(format!("{asked} has no class")));
    }
    let request = DataRequest::new(&asked, interval, from, to, adjustment).map_err(bad_ask)?;
    let request = DataRequest {
        session: session.unwrap_or(request.session),
        ..request
    };
    Ok(FetchAsk {
        desk_id: desk_id.to_string(),
        asked,
        request,
        provider,
        dry_run,
    })
}

/// A hub refusal on the FETCH path: a credential that did not read is the
/// recoverable 422 an agent acts on, and anything else a 502 in its own words.
fn unlinked(e: &ReadError, provider: ProviderId, locked: &[ProviderId]) -> Reply {
    match e {
        ReadError::NotLinked { .. } => match source::not_linked(provider, locked) {
            ReadError::NotLinked { provider, .. } => read_refusal(ReadError::NotLinked {
                provider,
                reason: format!(
                    "{}'s credential did not read; unlock the vault with taji-link",
                    provider.wire()
                ),
            }),
            locked => read_refusal(locked),
        },
        e => read_refusal(e.clone()),
    }
}

/// `item`'s part of a read, else its refusal: its `missing` entry, or the
/// whole ask's.
fn answered(read: &Result<Answer, ReadError>, item: &Subject) -> Result<Part, ReadError> {
    let answer = read.as_ref().map_err(Clone::clone)?;
    if let Some(part) = answer
        .parts
        .iter()
        .find(|part| part.symbol.as_ref() == Some(item))
    {
        return Ok(part.clone());
    }
    Err(answer
        .missing
        .iter()
        .find(|missed| missed.symbol == *item)
        .map_or_else(
            || ReadError::BadAsk {
                reason: format!("{item} was not answered"),
            },
            |missed| missed.error.clone(),
        ))
}

/// `POST /verb/fetch` against the vault's providers and the user's desks.
#[must_use]
pub fn fetch(body: &[u8], store: &Store, hub: &dyn HistoryPlane, now: i64) -> Reply {
    fetch_with(
        body,
        store,
        crate::desks_dir::desks_dir().as_deref(),
        &taji_persist::state_dir(),
        now,
        hub,
        None,
    )
}

/// [`fetch`] with the desks dir and the state dir (the device budget's) handed in. The stored
/// span answers first and charges nothing; a miss is priced, held to the device's
/// budget and, on a plugin's buy (`buyer`), to the plugin's, and bought once — the
/// hub, not this, is what writes it, each pull naming the buyer. A plugin's buy
/// enters here, on its call's desk alone: a `desk_id` naming another is 400.
pub fn fetch_with(
    body: &[u8],
    store: &Store,
    desks: Option<&std::path::Path>,
    state: &std::path::Path,
    now: i64,
    hub: &dyn HistoryPlane,
    buyer: Option<&Buyer>,
) -> Reply {
    let words = match fetching(body) {
        Ok(words) => words,
        Err(refused) => return refused,
    };
    let product = match words.text("product") {
        None => DataProduct::Bars,
        Some(word) => match DataProduct::of_wire(word) {
            Some(product) => product,
            None => return bad_ask(format!("product {word}: not a data product")),
        },
    };
    // The desk checked is the desk each pull records: a plugin's call's.
    if let Some(buyer) = buyer
        && let Some(desk_id) = words.text("desk_id")
        && desk_id != buyer.desk
    {
        return bad_ask(format!(
            "fetch: desk_id {desk_id} is not the desk of the plugin's call, {}",
            buyer.desk
        ));
    }
    if product != DataProduct::Bars {
        if !fetch_buys(product) {
            return bad_ask("fetch does not buy option_flow: get/option_flow reads it");
        }
        let Some(desk_id) = words.text("desk_id") else {
            return bad_ask("fetch needs a desk_id");
        };
        if let Err(reason) = crate::desks_dir::path_of(desks, desk_id) {
            return Reply::refusal(Code::Desk, reason);
        }
        return fetch_product(product, &words, store, state, now, hub, buyer);
    }
    let FetchAsk {
        desk_id,
        asked,
        request,
        provider,
        dry_run,
    } = match parse_fetch(&words, now) {
        Ok(ask) => ask,
        Err(reply) => return reply,
    };
    let buy = Buy {
        desk_id,
        interval: request.interval,
        start: request.start,
        end: request.end,
        adjustment: request.adjustment,
        session: request.session,
        provider,
        dry_run,
        buyer: buyer.cloned(),
    };
    let class = asked.class().unwrap_or(InstrumentClass::Equity);
    buy_many(&buy, &[asked], store, desks, state, now, hub)
        .pop()
        .map_or_else(
            || unanswered(DataProduct::Bars, Some(class), "fetch answered nothing"),
            |(_, reply)| reply,
        )
}

/// Whether `fetch` buys `product`: `option_flow` only `get/option_flow` reads,
/// so a metered provider, which sells only through `fetch`, never serves it.
pub(crate) fn fetch_buys(product: DataProduct) -> bool {
    product != DataProduct::OptionFlow
}

/// `fetch {product}` for a product but bars, on a desk [`fetch_with`] found
/// and, for a plugin's buy, held to its call's:
/// the body's fields are the product's query words, and the ask goes through
/// the hub's cache with `buy`. The answering provider's quote, summed over the
/// parts, is priced against the device's budget as a bars buy is (402 over it),
/// and a plugin's buy against the plugin's (`buyer`); `dry_run` answers the
/// quote, and the hub logs a buy's pull at its quote, naming the buyer and
/// taking it off the buy's reservation, which [`Store::spend`] sums. `quotes`
/// and `trades` read their `symbols` and answer the read's `Answer`
/// ([`parse_list`]), as `chains` does; every other product its body.
fn fetch_product(
    product: DataProduct,
    fields: &Fetching,
    store: &Store,
    state: &std::path::Path,
    now: i64,
    hub: &dyn HistoryPlane,
    buyer: Option<&Buyer>,
) -> Reply {
    let query: Vec<String> = fields
        .0
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "desk_id" | "product" | "dry_run"))
        .map(|(key, value)| match value {
            FetchWord::Text(word) => format!("{key}={word}"),
            FetchWord::Flag(flag) => format!("{key}={}", u8::from(*flag)),
            FetchWord::Number(number) => format!("{key}={number}"),
            FetchWord::Unset(()) => format!("{key}=null"),
        })
        .collect();
    let (query, state_dir) = (query.join("&"), taji_persist::state_dir());
    let ceiling = budget::ceiling(state);
    let list = matches!(product, DataProduct::Quotes | DataProduct::Trades);
    let parsed = if list {
        parse_list(product, &query, now, &state_dir)
    } else {
        parse_product(product, &query, now, &state_dir).map(|(g, policy)| {
            let policy = Policy {
                prefer: (g.class).and_then(|class| preferred(product, class)),
                ..policy
            };
            (g, policy)
        })
    };
    let (asked, policy) = match parsed {
        Ok((g, policy)) => (
            g,
            Policy {
                lane: taji_brokerage::Lane::Bulk,
                ..policy
            },
        ),
        Err(reply) => return reply,
    };
    let at_now = || Get {
        at: Some(taji_types::clock::now().as_second()),
        ..asked.clone()
    };
    // A quote prices one symbol's read.
    if asked.symbols.len() > 1
        || Words::new(&query)
            .field("symbols")
            .is_some_and(|list| list.contains(','))
    {
        return bad_ask("fetch takes one symbol");
    }
    let pricing = Policy {
        dry_run: true,
        ..policy
    };
    // A `holdings` quote of SEC's 13F sets carries their bytes as its body.
    let (provider, cost_usd, sets) =
        match crate::block_on(hub.fetch(&at_now(), &pricing, &Paid::default())) {
            Ok(Answer { parts, .. }) if !parts.is_empty() => (
                parts[0].provider,
                parts
                    .iter()
                    .filter_map(|part| part.cost_usd)
                    .sum::<Decimal>(),
                match &parts[0].rows {
                    Rows::Native(bodies) => bodies.first().cloned(),
                    _ => None,
                },
            ),
            read => match sole_part(read) {
                Ok(_) => unreachable!("an answer with no part has no sole part"),
                Err(refused) => return read_refusal(refused),
            },
        };
    let dry_run = matches!(fields.0.get("dry_run"), Some(FetchWord::Flag(true)));
    let plugin = buyer.map(|b| (b.plugin.as_str(), b.ceiling));
    let (spent_usd, held) = match budget::gate(store, ceiling, cost_usd, dry_run, provider, plugin)
    {
        Ok(gated) => gated,
        Err(refused) => return read_refusal(refused),
    };
    if dry_run {
        let class = taji_trading::hub::class_of(&asked);
        let quote = match sets.filter(|_| product == DataProduct::Holdings) {
            None => None,
            Some(quote) => match serde_json::from_value::<SetsQuote>(quote) {
                Ok(quote) => Some(quote),
                Err(e) => return unanswered(product, class, format!("a 13F quote: {e}")),
            },
        };
        let (bytes, sets) = quote.map_or((None, None), |q| (Some(q.bytes), Some(q.sets)));
        return Reply::of(
            200,
            &PricedProduct {
                budget_usd: ceiling,
                bytes,
                class: class.map(InstrumentClass::wire),
                cost_usd,
                product: product.wire(),
                provider: provider.map(ProviderId::wire),
                sets,
                spent_usd,
            },
        );
    }
    let named = provider.or(policy.provider);
    if let Some(named) = named
        && !pinnable(hub, named)
    {
        return not_linked(named);
    }
    let buying = Policy {
        provider: named,
        buy: true,
        ..policy
    };
    let paid = Paid {
        cost_usd,
        reserved: held,
        buyer: buyer.cloned(),
        ..Paid::default()
    };
    let bought = crate::block_on(hub.fetch(&at_now(), &buying, &paid));
    if list {
        let page = bought.map(|answer| {
            Ok(Page {
                answer,
                cursor: None,
            })
        });
        let meta = Meta {
            asked: None,
            basis: products::basis(named),
        };
        return arrow_reply(product, page, meta);
    }
    if product == DataProduct::Chains {
        return answer_reply(bought);
    }
    match sole_body(bought) {
        Ok(body) => Reply::of(200, &VendorRow(body)),
        Err(refused) => read_refusal(refused),
    }
}

/// Every JSON answer of `POST /fetch` at 200, as a schema: the asker knows
/// which from its `product` and `dry_run`. Each is serialized by its own builder.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Fetched {
    /// A dry run of a product but bars.
    PricedProduct(PricedProduct),
    /// A bars dry run of an uncovered item.
    PricedBars(PricedBars),
    /// A bars buy.
    BoughtBars(BoughtBars),
    /// A bars ask a stored series already covers.
    CachedBars(CachedBars),
    /// A `chains` buy.
    ChainAnswer(ChainAnswer),
    /// A buy of any other JSON product.
    VendorRow(VendorRow),
}

/// A bars ask a stored series already covers: it bought nothing and cost nothing.
/// Members in name order.
#[derive(Serialize, JsonSchema)]
pub struct CachedBars {
    /// Always `true`.
    pub cached: bool,
    /// The series that covers the ask.
    pub dataset_id: String,
    /// Where the series' rows came from.
    pub provenance: store::ProvenanceRow,
    /// Always `cache`.
    pub source: &'static str,
}

/// A dry run's price of a product but bars. Members are in name order, as
/// the JSON map it replaced printed them.
#[derive(Serialize, JsonSchema)]
pub struct PricedProduct {
    /// The device's data budget.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub budget_usd: Decimal,
    /// A `holdings` quote's download size in bytes, the sum of its sets'; absent on any other product.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// The instrument class asked, its wire word.
    pub class: Option<&'static str>,
    /// What the provider quotes for the ask.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub cost_usd: Decimal,
    /// The product word.
    pub product: &'static str,
    /// The provider that would answer.
    pub provider: Option<&'static str>,
    /// A `holdings` quote's 13F sets not yet held; absent on any other product.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sets: Option<Vec<SetBytes>>,
    /// What the pull log and the buys held before this one have spent.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub spent_usd: Decimal,
}

/// One 13F set a `holdings` buy would download.
#[derive(Serialize, serde::Deserialize, JsonSchema)]
pub struct SetBytes {
    /// Its `Content-Length`, `null` where SEC states none.
    pub bytes: Option<u64>,
    /// The set's name.
    pub name: String,
}

/// A `holdings` quote as the 13F source answers it in its dry run's rows.
#[derive(serde::Deserialize)]
struct SetsQuote {
    bytes: u64,
    sets: Vec<SetBytes>,
}

/// A bars dry run's price of one uncovered item. Members in name order.
#[derive(Serialize, JsonSchema)]
pub struct PricedBars {
    /// The device's data budget.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub budget_usd: Decimal,
    /// Always `false`: no stored span covers the ask.
    pub cached: bool,
    /// What the provider quotes for this item.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub cost_usd: Decimal,
    /// The series a buy would write.
    pub dataset_id: String,
    /// The provider that would answer.
    pub provider: &'static str,
    /// What the pull log and the buys held before this one have spent.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub spent_usd: Decimal,
}

/// A bars buy of one item, written into the store. Members in name order.
#[derive(Serialize, JsonSchema)]
pub struct BoughtBars {
    /// Always `false`: it was bought, not read off the store.
    pub cached: bool,
    /// What its group's price was.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub cost_usd: Decimal,
    /// The series written.
    pub dataset_id: String,
    /// When it was bought.
    pub fetched_at_utc: i64,
    /// The provider that answered.
    pub provider: &'static str,
    /// Set when the vendor rate limited a later piece of the ask: the rest is askable from then.
    pub rest_after: Option<i64>,
    /// Bars the vendor sent, `0` for a range it holds none of.
    pub rows: usize,
    /// The price tier the written series came off, `plan` or `usage`.
    pub tier: Option<String>,
}

/// One buy: the desk asking, which must exist (spend is the device's, not a
/// desk's), and the one window every name is asked over.
pub struct Buy {
    pub desk_id: String,
    pub interval: Interval,
    pub start: i64,
    pub end: i64,
    pub adjustment: Adjustment,
    pub session: EquitySession,
    pub provider: Option<ProviderId>,
    /// Price it and answer; buy nothing.
    pub dry_run: bool,
    /// The plugin buying inside one of its verb calls; `None` for any other buy.
    pub buyer: Option<Buyer>,
}

/// [`fetch_with`] over MANY items, one answer each in the asked order, each
/// named as shown (`equity:AAPL`).
///
/// A covered name answers 200 `cached` and costs no hub call at all. The rest
/// are ranked once per instrument class by [`HistoryPlane::source`], priced by
/// one `dry_run` read per provider, held together against the device's budget,
/// and the buying plugin's where `buy` names one, once (over either, every
/// uncovered name is 402), and bought by one [`HistoryPlane::fetch`] per
/// provider and price, so a vendor that takes a list is asked in batches.
#[must_use]
pub fn buy_many(
    buy: &Buy,
    items: &[Subject],
    store: &Store,
    desks: Option<&std::path::Path>,
    state: &std::path::Path,
    now: i64,
    hub: &dyn HistoryPlane,
) -> Vec<(String, Reply)> {
    // `fetch_symbol` refuses a series, so every item here is a class's.
    let Some(classes) = items.iter().map(Subject::class).collect::<Option<Vec<_>>>() else {
        let refused = |item: &Subject| Reply::refusal(Code::BadAsk, format!("{item} has no bars"));
        return items
            .iter()
            .map(|item| (item.to_string(), refused(item)))
            .collect();
    };
    let named = |answers: Vec<Option<Reply>>| -> Vec<(String, Reply)> {
        items
            .iter()
            .zip(answers)
            .enumerate()
            .map(|(i, (item, reply))| {
                let reply = reply.unwrap_or_else(|| {
                    unanswered(
                        DataProduct::Bars,
                        Some(classes[i]),
                        format!("{item} was not answered"),
                    )
                });
                (item.to_string(), reply)
            })
            .collect()
    };
    let symbols: Vec<String> = items.iter().map(Subject::key).collect();
    let one = |reply: &Reply| -> Vec<(String, Reply)> {
        named(items.iter().map(|_| Some(reply.clone())).collect())
    };

    if let Err(reason) = crate::desks_dir::path_of(desks, &buy.desk_id) {
        return one(&Reply::refusal(Code::Desk, reason));
    }
    // A buy is a command, not a read: what it reads as held follows a delete
    // a `FetchFirst` refusal queued.
    if let Err(why) = store.settled() {
        log::warn!("fetch: {why}");
    }
    let ceiling = budget::ceiling(state);
    let request = |i: usize| DataRequest {
        item: items[i].clone(),
        interval: buy.interval,
        start: buy.start,
        end: buy.end,
        adjustment: buy.adjustment,
        session: buy.session,
    };

    // A stored span that already covers the ask, through the last bar its
    // provider could have stored by now, charges nothing and buys nothing.
    // Held to the ask's basis and, when it named one, to that provider:
    // another provider's rows are no answer to an ask that named one.
    let mut answers: Vec<Option<Reply>> = symbols.iter().map(|_| None).collect();
    let mut uncovered: Vec<usize> = Vec::new();
    let grants = hub.grants();
    for (i, symbol) in symbols.iter().enumerate() {
        let held = store
            .find(
                symbol,
                buy.interval,
                buy.adjustment,
                buy.provider,
                buy.session,
            )
            .map(|held| {
                let end = match &held.origin {
                    store::Origin::Provider { provider, .. } => buy.end.min(held_through(
                        *provider,
                        (symbol, classes[i], buy.session),
                        buy.interval,
                        &grants,
                        now,
                    )),
                    store::Origin::Custom(_) => buy.end,
                };
                (held, end)
            });
        match held {
            Some((held, end)) if store::covered(&held, buy.start, end) => {
                answers[i] = Some(Reply::of(
                    200,
                    &CachedBars {
                        cached: true,
                        dataset_id: held.id.clone(),
                        provenance: store::provenance_row(&held),
                        source: "cache",
                    },
                ));
            }
            _ => uncovered.push(i),
        }
    }
    if uncovered.is_empty() {
        return named(answers);
    }

    // Ranked once per instrument class: every name of a class asks the same
    // vendor, so a population is one decision rather than one per symbol.
    let mut picked: Vec<(InstrumentClass, Result<ProviderId, Reply>)> = Vec::new();
    let mut pricing: Vec<(ProviderId, Vec<usize>)> = Vec::new();
    for i in uncovered {
        let request = request(i);
        let class = classes[i];
        if !picked.iter().any(|(held, _)| *held == class) {
            let provider = match taji_plugin::vendor::read::symbology(&items[i]) {
                Some(_) => by_symbology(&items[i], &request, class, buy.provider, hub),
                None => bars_source(&items[i], &request, class, buy.provider, hub),
            };
            picked.push((class, provider));
        }
        let provider = match picked.iter().find(|(held, _)| *held == class) {
            Some((_, Ok(provider))) => *provider,
            Some((_, Err(reply))) => {
                answers[i] = Some(reply.clone());
                continue;
            }
            None => unreachable!("the class was just pushed"),
        };
        match pricing.iter_mut().find(|(held, _)| *held == provider) {
            Some((_, rows)) => rows.push(i),
            None => pricing.push((provider, vec![i])),
        }
    }
    // One read per provider over its items, the list as `get/bars` reads it.
    let ask_over = |rows: &[usize]| {
        let mut ask = source::bars_span(&items[rows[0]], &request(rows[0]));
        ask.symbols = rows.iter().map(|i| items[*i].clone()).collect();
        ask
    };
    let mut buying: Vec<(usize, ProviderId, Decimal)> = Vec::new();
    let mut cost_total = Decimal::ZERO;
    for (provider, rows) in pricing {
        let priced = crate::block_on(hub.fetch(
            &Get {
                at: Some(taji_types::clock::now().as_second()),
                ..ask_over(&rows)
            },
            &Policy {
                provider: Some(provider),
                buy: true,
                dry_run: true,
                ..Policy::default()
            },
            &Paid::default(),
        ));
        for i in rows {
            match answered(&priced, &items[i]) {
                Ok(part) => {
                    let cost_usd = part.cost_usd.unwrap_or_default();
                    cost_total += cost_usd;
                    buying.push((i, provider, cost_usd));
                }
                Err(e) => {
                    answers[i] = Some(unlinked(
                        &e,
                        provider,
                        &crate::entitlements::link::locked_providers(),
                    ))
                }
            }
        }
    }

    let dataset_id = |i: usize, provider: ProviderId| {
        store::series_id(&store::Series {
            symbol: symbols[i].clone(),
            class: classes[i],
            interval: buy.interval,
            adjustment: buy.adjustment,
            provider,
            session: buy.session,
        })
    };
    // The whole buy is priced against the budget ONCE: paying for half a
    // population would leave the desk short and the answer ragged.
    let plugin = (buy.buyer.as_ref()).map(|b| (b.plugin.as_str(), b.ceiling));
    let gated = budget::gate(store, ceiling, cost_total, buy.dry_run, None, plugin);
    let (spent_usd, held) = match gated {
        Ok(gated) => gated,
        Err(refused) => {
            for (i, provider, _) in &buying {
                let mut refused = refused.clone();
                if let ReadError::Budget { provider: from, .. } = &mut refused {
                    *from = Some(*provider);
                }
                answers[*i] = Some(read_refusal(refused));
            }
            return named(answers);
        }
    };
    if buy.dry_run {
        for (i, provider, cost_usd) in &buying {
            let priced = PricedBars {
                budget_usd: ceiling,
                cached: false,
                cost_usd: *cost_usd,
                dataset_id: dataset_id(*i, *provider),
                provider: provider.wire(),
                spent_usd,
            };
            answers[*i] = Some(Reply::of(200, &priced));
        }
        return named(answers);
    }

    // One read per (provider, price) group: the price is what the catalog
    // records against the desk, so a group shares the `Paid` row.
    // One group: the provider and its price, then each ask's index and cost.
    type Group = ((ProviderId, Decimal), Vec<(usize, Decimal)>);
    let mut groups: Vec<Group> = Vec::new();
    for (i, provider, cost_usd) in buying {
        let key = (provider, cost_usd);
        match groups.iter_mut().find(|(held, _)| *held == key) {
            Some((_, rows)) => rows.push((i, cost_usd)),
            None => groups.push((key, vec![(i, cost_usd)])),
        }
    }
    for ((provider, _), rows) in groups {
        let cost_usd = rows.first().map_or(Decimal::ZERO, |(_, cost)| *cost);
        let indices: Vec<usize> = rows.iter().map(|(i, _)| *i).collect();
        let bought = crate::block_on(hub.fetch(
            &ask_over(&indices),
            &Policy {
                provider: Some(provider),
                buy: true,
                ..Policy::default()
            },
            &Paid {
                cost_usd,
                reserved: held.clone(),
                landed: None,
                buyer: buy.buyer.clone(),
            },
        ));
        for (i, cost_usd) in rows {
            answers[i] = Some(match answered(&bought, &items[i]) {
                Err(e) => unlinked(&e, provider, &crate::entitlements::link::locked_providers()),
                Ok(part) => {
                    let id = part
                        .rows
                        .batch()
                        .and_then(|batch| {
                            taji_brokerage::read::meta::of(
                                batch,
                                taji_brokerage::read::meta::DATASET_ID,
                            )
                        })
                        .map_or_else(|| dataset_id(i, provider), str::to_string);
                    let rest_after = match &part.error {
                        Some(ReadError::RateLimited { rest_after, .. }) => *rest_after,
                        _ => None,
                    };
                    // A buy is a command, not a read: it replies once its
                    // write landed, the tier the written series'.
                    if let Err(why) = store.settled() {
                        log::warn!("fetch: {id} ({why})");
                    }
                    let tier = store::find_id(&store.root, &id).and_then(|p| match p.origin {
                        store::Origin::Provider { tier, .. } => tier,
                        store::Origin::Custom(_) => None,
                    });
                    Reply::of(
                        200,
                        &BoughtBars {
                            cached: false,
                            cost_usd,
                            dataset_id: id,
                            fetched_at_utc: now,
                            provider: provider.wire(),
                            rest_after,
                            rows: part.count,
                            tier,
                        },
                    )
                }
            });
        }
    }
    named(answers)
}

/// The source a symbology item (`continuous:ES.c.0`) is read off: `named`
/// where it declares the `symbology` word on bars history, else the first in
/// the build's table order that does.
fn symbology_source(named: Option<ProviderId>) -> Option<ProviderId> {
    let takes = |p: ProviderId| {
        products::words(p).contains(&(DataProduct::Bars, Span::History, "symbology"))
    };
    named.filter(|&p| takes(p)).or_else(|| {
        (taji_trading::hub::capped().into_iter())
            .map(|(p, _)| p)
            .find(|&p| takes(p))
    })
}

/// A symbology buy is its [`symbology_source`]'s alone, on that source's
/// basis, since the symbology is its own.
fn by_symbology(
    asked: &Subject,
    request: &DataRequest,
    class: InstrumentClass,
    provider: Option<ProviderId>,
    hub: &dyn HistoryPlane,
) -> Result<ProviderId, Reply> {
    let Some(taker) = symbology_source(provider) else {
        return Err(bad_ask(format!("{asked} is a symbology no source takes")));
    };
    let pin = Policy {
        provider: Some(taker),
        ..Policy::default()
    };
    let unlinked = || {
        matches!(
            hub.source(
                &source::bars_span(asked, request),
                Span::History,
                class,
                &pin
            ),
            Err(ReadError::NotLinked { .. } | ReadError::VaultLocked { .. })
        )
    };
    match provider {
        Some(named) if named != taker => Err(bad_ask(format!(
            "{asked} is {}'s symbology; {} takes none",
            taker.wire(),
            named.wire()
        ))),
        _ if unlinked() => Err(not_linked(taker)),
        _ => match source::equity_basis_why_not(taker, request.adjustment) {
            Some(why) => Err(bad_ask(why)),
            None => Ok(taker),
        },
    }
}

/// Which provider serves `request` as `class`: the one named, else
/// [`HistoryPlane::source`]'s first, else the refusal that says which link is
/// missing.
fn bars_source(
    asked: &Subject,
    request: &DataRequest,
    class: InstrumentClass,
    named: Option<ProviderId>,
    hub: &dyn HistoryPlane,
) -> Result<ProviderId, Reply> {
    let policy = Policy {
        provider: named,
        ..Policy::default()
    };
    match hub.source(
        &source::bars_span(asked, request),
        Span::History,
        class,
        &policy,
    ) {
        Ok(order) => Ok(order[0]),
        Err(e @ ReadError::NotServed { .. }) if named.is_some() => Err(read_refusal(e)),
        Err(ReadError::NotServed { skipped, .. }) => {
            let reasons: Vec<String> = skipped.iter().map(|s| s.reason.clone()).collect();
            let reasons = if !reasons.is_empty() {
                reasons.join("; ")
            } else if crate::entitlements::vault::state()
                == crate::entitlements::vault::VaultState::Locked
            {
                "the vault is locked: unlock in Taji's window".to_string()
            } else {
                "nothing is linked; run taji-link".to_string()
            };
            // Name who WOULD serve the class, so the answer says which link
            // is missing rather than only which one failed. Nobody serving
            // it is the same sentence with nobody in it: `data/coverage` is
            // the whole table.
            let serving: Vec<&str> = source::serving(class).iter().map(|p| p.wire()).collect();
            let serving = if serving.is_empty() {
                format!("no provider serves {} (data/coverage)", class.wire())
            } else {
                format!("{} serves {}", serving.join(" and "), class.wire())
            };
            Err(read_refusal(ReadError::NotServed {
                tried: Vec::new(),
                product: DataProduct::Bars,
                class: Some(class),
                reason: format!(
                    "no linked provider serves {}: {reasons}; {serving}",
                    source::spoken(request)
                ),
                skipped,
            }))
        }
        Err(e) => Err(read_refusal(e)),
    }
}

/// The datasets this device holds, bought and registered alike, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Datasets {
    pub datasets: Vec<Dataset>,
}

/// One dataset off the store's catalog, by where its rows came from.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "origin", rename_all = "lowercase")]
pub enum Dataset {
    /// What the hub bought off a provider.
    Provider {
        /// The catalog id: `bars:<provider>:<SYMBOL>:<1m|D>:<adjustment>` or `chains:<provider>:<UNDERLYING>`.
        dataset_id: String,
        /// The provider's wire word.
        #[serde(with = "taji_brokerage::read::provider_word")]
        #[schemars(schema_with = "taji_brokerage::read::provider_word::schema")]
        provider: ProviderId,
        /// The provider's own name for the dataset, `null` where it has none.
        vendor_dataset: Option<String>,
        /// Which tier the price came off, `plan` or `usage`; `null` where the provider has none or its probe never answered.
        tier: Option<String>,
        /// Each answered pull, with its cost.
        fetches: Vec<store::Fetch>,
        /// The newest pull's UTC second.
        fetched_at_utc: i64,
        /// What the pulls cost, dollars as a decimal string.
        cost_usd: String,
        /// The item as a read spells it.
        symbol: String,
        /// The bar timeframe held, `1m` or `D`.
        #[serde(with = "taji_brokerage::read::timeframe_word")]
        #[schemars(schema_with = "taji_brokerage::read::timeframe_word::schema")]
        timeframe: Timeframe,
        /// The widest span held, `[from_utc, to_utc)`; `null` where none is.
        from_utc: Option<i64>,
        /// The span's exclusive end, UTC seconds; `null` where none is held.
        to_utc: Option<i64>,
        /// The basis the held rows are on.
        #[serde(with = "taji_brokerage::read::adjustment_wire")]
        #[schemars(schema_with = "taji_brokerage::read::adjustment_wire::schema")]
        adjustment: Adjustment,
        /// Rows held.
        rows: usize,
        /// The Desk that ran the read, empty for none.
        desk_id: String,
    },
    /// What `data/register` declared.
    Custom {
        /// `series:<name>@<N>`.
        dataset_id: String,
        /// The name it was registered under, the `<name>` of `series:<name>`.
        name: String,
        /// The registration's version; the same bytes re-declared are the next.
        version: u32,
        /// The input file's own hash.
        sha256: String,
        kind: store::Kind,
        /// The value columns in the input's order; empty for a `file`.
        columns: Vec<String>,
        /// Where the data came from, a word recorded and never executed.
        source: String,
        /// Where it was fetched from, a word recorded and never executed; `null` where not given.
        url: Option<String>,
        /// How it was made, a word recorded and never executed; `null` where not given.
        how: Option<String>,
        /// When a row becomes knowable, `null` for a `file`.
        available: Option<store::Available>,
        /// The UTC second it was registered.
        fetched_at_utc: i64,
        /// Zero: a registration costs nothing, as a decimal string.
        cost_usd: String,
        /// `series:<name>`.
        symbol: String,
        /// The first row's time, UTC seconds; `null` for a `file`.
        from_utc: Option<i64>,
        /// The last row's time, UTC seconds; `null` for a `file`.
        to_utc: Option<i64>,
        /// Rows held; zero for a `file`.
        rows: usize,
        /// The Desk the registration was made against.
        desk_id: String,
    },
}

/// `GET /read/data/datasets`: every committed dataset, newest first — what was
/// bought and what was registered, each with its origin.
#[must_use]
pub fn datasets_read(store: &Store) -> Reply {
    let datasets = store::list(&store.root)
        .iter()
        .map(|p| {
            let (dataset_id, fetched_at_utc, cost_usd, rows, desk_id) = (
                p.id.clone(),
                p.fetched_at_utc,
                usd(p.cost_usd),
                p.rows,
                p.desk_id.clone(),
            );
            match &p.origin {
                store::Origin::Provider {
                    request,
                    provider,
                    vendor_dataset,
                    tier,
                    ..
                } => Dataset::Provider {
                    dataset_id,
                    provider: *provider,
                    vendor_dataset: vendor_dataset.clone(),
                    tier: tier.clone(),
                    fetches: p.fetches().to_vec(),
                    fetched_at_utc,
                    cost_usd,
                    symbol: request.item.key(),
                    timeframe: request.interval.timeframe(),
                    from_utc: p.hull().map(|h| h.0),
                    to_utc: p.hull().map(|h| h.1),
                    adjustment: request.adjustment,
                    rows,
                    desk_id,
                },
                store::Origin::Custom(custom) => Dataset::Custom {
                    dataset_id,
                    name: custom.name.clone(),
                    version: custom.version,
                    sha256: custom.sha256.clone(),
                    kind: custom.kind,
                    columns: custom.columns.clone(),
                    source: custom.source.clone(),
                    url: custom.url.clone(),
                    how: custom.how.clone(),
                    available: custom.available.clone(),
                    fetched_at_utc,
                    cost_usd,
                    symbol: format!("{}{}", store::CUSTOM, custom.name),
                    from_utc: custom.from_utc,
                    to_utc: custom.to_utc,
                    rows,
                    desk_id,
                },
            }
        })
        .collect();
    Reply::of(200, &Datasets { datasets })
}

/// A dataset, named as `data/datasets` lists it.
#[derive(serde::Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum DatasetKey {
    /// A `dataset_id`.
    Id(String),
    /// The integer catalog id.
    Catalog(i64),
}

/// The dataset whose stored rows go.
#[derive(serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dumping {
    /// The dataset to dump.
    pub dataset: DatasetKey,
}

/// A dataset dumped.
#[derive(serde::Serialize, JsonSchema)]
pub struct Dumped {
    /// The dataset, as sent.
    pub dataset: String,
    /// Always `true`.
    pub dumped: bool,
}

/// `POST /verb/data/dump`: a dataset's rows and coverage dumped, its pulls and
/// their cost kept.
#[must_use]
pub fn dump(body: &[u8], store: &Store) -> Reply {
    let Dumping { dataset } = match answers::ask(body) {
        Ok(dumping) => dumping,
        Err(refused) => return refused,
    };
    let (word, id) = match dataset {
        DatasetKey::Id(key) if !key.is_empty() => {
            let id = key
                .parse()
                .unwrap_or_else(|_| store::layout::dataset_id(&key));
            (key, id)
        }
        DatasetKey::Catalog(id) => (id.to_string(), id),
        DatasetKey::Id(_) => {
            return bad_ask("data/dump needs a dataset: a dataset_id off data/datasets");
        }
    };
    match store.dump(id) {
        Ok(()) => Reply::of(
            200,
            &Dumped {
                dataset: word,
                dumped: true,
            },
        ),
        Err(store::Refused::Unknown) => Reply::refusal(
            Code::NoDataset,
            format!("{word}: this device holds no such dataset"),
        ),
        Err(busy @ store::Refused::Busy) => {
            Reply::refusal(Code::Fetching, format!("{word}: {busy}"))
        }
        Err(e) => Reply::refusal(Code::Store, e.to_string()),
    }
}

/// The `data` node itself: what `get/bars` can answer from, the words it takes,
/// the reads under it, and the hub's own open upstreams. Above every Session,
/// like `link` — a key belongs to the device.
///
/// `vendor` is the LINKED venue's own word, so a client reads which venue would
/// answer a bars fetch rather than a venue this node named by habit. `cache` is
/// the dataset cache's directory, and the ONE local store these reads have.
/// `hub` is one row per LIVE upstream, which is state rather than
/// configuration: it is empty until something subscribes.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Data {
    /// The linked venue's own word, `null` when no venue key is linked.
    pub vendor: Option<&'static str>,
    /// The store's directory (`TAJI_STORE_DIR`, else `~/.local/share/taji/store`), the ONE local store these reads have.
    pub cache: String,
    /// The named words of the `timeframe` `get/bars` takes.
    pub timeframes: Vec<&'static str>,
    /// The reads under the node: the data products, then the node's own.
    pub reads: Vec<&'static str>,
    /// The open vendor upstreams (`data/hub`).
    pub hub: Upstreams,
}

/// The open vendor upstreams, one row each, sorted by provider, symbol and timeframe; empty until something subscribes.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Upstreams(pub Vec<Upstream>);

#[must_use]
pub fn node(venue: Option<Venue>, store: &Store, hub: Vec<Upstream>) -> Data {
    Data {
        vendor: venue.map(Venue::wire),
        cache: store.root.display().to_string(),
        timeframes: TIMEFRAMES.to_vec(),
        reads: DataProduct::ALL
            .map(DataProduct::wire)
            .into_iter()
            .chain(NODE_READS)
            .collect(),
        hub: Upstreams(hub),
    }
}

#[must_use]
pub fn line(node: &Data) -> String {
    format!(
        "vendor {} · {} upstream(s)",
        node.vendor.unwrap_or("none"),
        node.hub.0.len(),
    )
}

/// Whether the feed is up, folded off `data/hub`: the worst state any upstream
/// is in, and the newest instant any of them delivered. Staleness is the
/// reader's subtraction, not a classification made here.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Liveness {
    /// The worst state any upstream is in: `lapsed`, else `dialing`, else `live`, and `none` with no upstream.
    pub state: FeedState,
    /// The newest wall second any upstream delivered, `null` for none.
    pub last_tick_utc: Option<i64>,
    pub upstreams: Vec<Fed>,
    /// Each linked provider whose source is down, whatever class it reads.
    pub down: Vec<super::ws::DownProvider>,
}

impl Liveness {
    /// This fold with `down` the hub's down providers ([`taji_trading::hub::Hub::downs`]).
    #[must_use]
    pub fn with_down(mut self, down: &[source::Down]) -> Self {
        self.down = down.iter().map(super::ws::down).collect();
        self
    }
}

/// Whether the feed is up: `live`, `dialing`, `lapsed`, or `none` with no upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FeedState {
    Lapsed,
    Dialing,
    Live,
    /// No upstream is open.
    None,
}

impl FeedState {
    const fn wire(self) -> &'static str {
        match self {
            Self::Lapsed => "lapsed",
            Self::Dialing => "dialing",
            Self::Live => "live",
            Self::None => "none",
        }
    }
}

/// One upstream's share of the feed's liveness.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Fed {
    /// The provider's wire word.
    pub provider: &'static str,
    /// The item as a read spells it, `equity:AAPL`.
    pub symbol: String,
    /// The bar timeframe the upstream feeds.
    #[schemars(schema_with = "taji_brokerage::read::timeframe_word::schema")]
    pub timeframe: String,
    pub state: UpstreamStatus,
    /// The wall second anything last arrived on it, a forming minute included, `null` for none.
    pub last_tick_utc: Option<i64>,
}

#[must_use]
pub fn liveness(hub: &[Upstream]) -> Liveness {
    let has = |status| hub.iter().any(|row| row.status == status);
    let state = if hub.is_empty() {
        FeedState::None
    } else if has(UpstreamStatus::Lapsed) {
        FeedState::Lapsed
    } else if has(UpstreamStatus::Dialing) {
        FeedState::Dialing
    } else {
        FeedState::Live
    };
    Liveness {
        state,
        last_tick_utc: hub.iter().filter_map(|row| row.last_tick_utc).max(),
        upstreams: hub
            .iter()
            .map(|row| Fed {
                provider: row.provider,
                symbol: row.symbol.clone(),
                timeframe: row.timeframe.clone(),
                state: row.status,
                last_tick_utc: row.last_tick_utc,
            })
            .collect(),
        down: Vec::new(),
    }
}

/// `data/liveness` in one line.
#[must_use]
pub fn liveness_line(node: &Liveness) -> String {
    let last = node
        .last_tick_utc
        .and_then(|secs| jiff::Timestamp::from_second(secs).ok())
        .map_or_else(|| "none".to_string(), |at| at.to_string());
    format!(
        "{} · {} upstream(s) · last tick {last}",
        node.state.wire(),
        node.upstreams.len(),
    )
}

/// `data/hub` in one line: each open upstream by provider, symbol and
/// timeframe, with how many consumers hold it and what it has delivered.
#[must_use]
pub fn hub_line(rows: &[Upstream]) -> String {
    if rows.is_empty() {
        return "no upstream".to_string();
    }
    rows.iter()
        .map(|row| {
            let last = row
                .last_bar_utc
                .and_then(|secs| jiff::Timestamp::from_second(secs).ok())
                .map_or_else(|| "none".to_string(), |at| at.to_string());
            format!(
                "{} {} {} · {} consumer(s) · {} bar(s), last {last} · {}",
                row.provider,
                row.symbol,
                row.timeframe,
                row.consumers,
                row.bars,
                row.status.wire(),
            )
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The written plugin seated as the server of a product, `<id>.<name>`: its
/// `<id>@N`, hosts and the hosts its seat added
/// ([`crate::plugin::Registry::written`]).
pub type WrittenOf<'a> = &'a (dyn Fn(&str) -> Option<(String, Vec<String>, Vec<String>)> + Sync);

/// `reply`, a 2xx read of product `word`, names the written version that
/// serves it ([`Reply::served`]) where `written` names one.
fn mark_written(reply: &mut Reply, word: &str, written: WrittenOf<'_>) {
    if matches!(DataProduct::of_wire(word), Some(DataProduct::Registered(_)))
        && (200..300).contains(&reply.status)
        && let Some((name, hosts, added)) = written(word)
    {
        let reach = crate::badge::reach(&name, &hosts, &added);
        reply.served.push(Served::Written { name, reach });
    }
}

/// A `POST /fetch` `body`'s answer `reply` marked as `get/` marks its product:
/// the written version it served, and whose words it carries. A dry run's
/// quote and a bars buy are the kernel's own words.
pub(super) fn fetched(mut reply: Reply, body: &[u8], written: WrittenOf<'_>) -> Reply {
    let Ok(words) = fetching(body) else {
        return reply;
    };
    if let Some(word) = words.text("product") {
        mark_written(&mut reply, word, written);
        let dry_run = matches!(words.0.get("dry_run"), Some(FetchWord::Flag(true)));
        let refused = !(200..300).contains(&reply.status);
        if let Some(asked) =
            asked_product(word).filter(|p| refused || (!dry_run && *p != DataProduct::Bars))
        {
            reply.stamp(origin(asked, &reply));
        }
    }
    reply
}

/// `GET /get/<product>?…`, `GET /held?…`, `GET /read/data/<read>`,
/// `GET /read/link/rate_limits`, `POST /fetch`
/// `POST /verb/data/register` and `POST /verb/data/dump`, answered here on the
/// connection thread.
/// Every other route — the `data` node's own read and describe included —
/// goes through the app, which is what knows whether a venue is linked.
/// A product `written` names, read by `get` or `fetch`, is the version it
/// names served ([`Reply::served`]). `None` is "not this route".
#[must_use]
pub fn intercept(
    request: &Request,
    store: &Store,
    owned: &std::sync::Arc<dyn HistoryPlane>,
    now: i64,
    written: WrittenOf<'_>,
) -> Option<Reply> {
    let hub = owned.as_ref();
    if request.method == "POST" && request.path == "/fetch" {
        let reply = fetch(&request.body, store, hub, now);
        return Some(fetched(reply, &request.body, written));
    }
    if request.method == "POST" && request.path == "/verb/data/register" {
        return Some(super::register::register(&request.body, &store.root, now));
    }
    if request.method == "POST" && request.path == "/verb/data/dump" {
        return Some(dump(&request.body, store));
    }
    if request.method != "GET" {
        return None;
    }
    let (route, query) = request
        .path
        .split_once('?')
        .unwrap_or((request.path.as_str(), ""));
    if route == "/held" {
        return Some(held(query, hub));
    }
    if route == "/read/link/rate_limits" {
        return Some(super::limits::read(hub.hub().as_deref()));
    }
    if let Some(word) = route.strip_prefix("/get/") {
        // A chart's indicator rows are the kernel's (`indicators::Store`).
        if word == "indicators" {
            return None;
        }
        let one = |word: &str, query: &str| {
            let Some(asked) = asked_product(word) else {
                return Reply::refusal(Code::NoProduct, not_a_product(word));
            };
            let state = written(word).map(|_| taji_persist::state_dir());
            let mut reply = product(asked, query, hub, now, state.as_deref());
            mark_written(&mut reply, word, written);
            reply.stamp(origin(asked, &reply));
            reply
        };
        return Some(super::sums::read(word, query, &one).unwrap_or_else(|| one(word, query)));
    }
    let read = route.strip_prefix("/read/data/")?;
    Some(match read {
        "datasets" => datasets_read(store),
        "coverage" => coverage::read(
            &crate::entitlements::link::data_linked(),
            &crate::entitlements::link::linked_venues(),
            &crate::entitlements::link::trusted_rows(&taji_persist::state_dir()),
            &hub.grants(),
            &hub.hub().map(|hub| hub.unseated()).unwrap_or_default(),
        ),
        class if class.starts_with("coverage/") => Reply::of(
            200,
            &coverage::class_coverage(
                InstrumentClass::of_wire(&class["coverage/".len()..])?,
                &crate::entitlements::link::data_providers(),
                &hub.grants(),
                super::settings::Settings::current(),
            ),
        ),
        _ => return None,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use taji_brokerage::Source;
    use taji_trading::hub::{Feed, TickEvent, TickTx};

    use super::*;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    const NOW: i64 = 1_800_000_000;
    /// A state dir holding no account rows.
    fn no_state() -> &'static Path {
        Path::new("/nonexistent")
    }

    /// Items as a read echoes them.
    fn texts(items: &[Subject]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    fn plane_of(hub: impl HistoryPlane + 'static) -> std::sync::Arc<dyn HistoryPlane> {
        std::sync::Arc::new(hub)
    }

    /// `data/liveness` names each down provider with its reason and whether a
    /// reopen starts it again.
    #[test]
    fn liveness_carries_each_down_provider() {
        let _vendors = crate::wire::fixture::composed();
        let down = source::Down {
            provider: taji_yahoo::provider(),
            state: taji_plugin::vendor::DownState::SignIn,
            reason: "Sign in first".into(),
            reopen: true,
            products: None,
        };
        assert_eq!(
            serde_json::to_value(liveness(&[])).unwrap()["down"],
            json!([])
        );
        assert_eq!(
            serde_json::to_value(liveness(&[]).with_down(&[down])).unwrap()["down"],
            json!([{"provider": "yahoo", "state": "sign_in", "reason": "Sign in first", "reopen": true}])
        );
    }

    pub(in crate::wire) fn get(path: &str) -> Request {
        Request {
            method: "GET".into(),
            path: path.into(),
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
        }
    }

    /// A stream's refusal in words a person reads (a ticket's hold, a level
    /// feed's): each provider passed over and why, no wire code before them;
    /// one line where none of several streams the product.
    #[test]
    fn a_stream_refusal_reads_as_words() {
        let refused = |reasons: &[(&'static str, &str)]| ReadError::NotServed {
            tried: Vec::new(),
            product: DataProduct::Quotes,
            class: Some(InstrumentClass::Option),
            skipped: (reasons.iter())
                .map(|(provider, reason)| taji_brokerage::read::Skipped {
                    provider: ProviderId::register(provider).unwrap(),
                    reason: (*reason).into(),
                    continuous: false,
                })
                .collect(),
            reason: String::new(),
        };
        let none = "streams no option quotes";
        assert_eq!(
            stream_refusal_words(&refused(&[("wordsfeed", none)])),
            "wordsfeed streams no option quotes"
        );
        assert_eq!(
            stream_refusal_words(&refused(&[("wordsfeed", none), ("wordsfeed-b", none)])),
            "no linked provider streams option quotes"
        );
        assert_eq!(
            stream_refusal_words(&refused(&[("wordsfeed", none), ("wordsfeed-b", "is off")])),
            "wordsfeed streams no option quotes; wordsfeed-b is off"
        );
    }

    /// A leg set's net on a plane with no provider is 501 `not_served`; a
    /// malformed leg, and `expiry` beside `dte` on a chain, are 400.
    #[test]
    fn a_net_with_no_source_is_501_and_mixed_chain_words_are_400() {
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let read = |path: &str| {
            let reply = intercept(
                &get(path),
                &store,
                &plane_of(taji_trading::hub::Local),
                NOW,
                &|_| None,
            )
            .expect("a data route");
            (reply.status, body(&reply))
        };
        let (status, said) =
            read("/get/quotes?symbols=spread:sell:1:SPY261016P00500000,buy:1:SPY261016P00495000");
        assert_eq!(
            (status, said["error"].clone()),
            (501, json!("not_served")),
            "{said}"
        );
        for spread in [
            "spread:hold:1:SPY261016P00500000,buy:1:SPY261016P00495000",
            "spread:buy:0:SPY261016P00500000,buy:1:SPY261016P00495000",
            "spread:buy:1:SPY,buy:1:SPY261016P00495000",
            "spread:buy",
            "spread:sell:1:SPY261016P00500000,buy:1:SPY261016P00495000,equity:SPY",
        ] {
            let (status, said) = read(&format!("/get/quotes?symbols={spread}"));
            assert_eq!(status, 400, "{spread}: {said}");
        }
        let (status, said) = read("/get/chains?symbols=equity:SPY&dte=0&expiry=2026-10-17");
        assert_eq!(status, 400, "{said}");
        assert!(said.to_string().contains("do not mix"), "{said}");
    }

    fn post(path: &str, body: &str) -> Request {
        Request {
            method: "POST".into(),
            body: body.as_bytes().to_vec(),
            ..get(path)
        }
    }

    /// The reads are `GET /get/<product>`, `GET /held` and `POST /fetch`; the
    /// old `/read/data/<product>` and `/verb/data/` forms are no data route,
    /// an unknown product 404.
    #[test]
    fn the_routes_are_get_held_and_fetch_and_the_old_ones_are_gone() {
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let hub = plane_of(taji_trading::hub::Local);
        for old in [
            get(concat!(
                "/read/data/",
                "bars?symbols=equity:AAPL&timeframe=D&from=1"
            )),
            get(concat!("/read/data/", "quotes?symbols=equity:AAPL")),
            get(concat!(
                "/read/data/option",
                "_chains?class=option&symbol=SPY"
            )),
            get(concat!("/read/data/", "held")),
            get("/read/data/cursor/abc"),
            post(concat!("/verb/data/", "fetch"), "{}"),
        ] {
            assert!(
                intercept(&old, &store, &hub, NOW, &|_| None).is_none(),
                "{}",
                old.path
            );
        }
        let route = |request: Request| {
            let reply = intercept(&request, &store, &hub, NOW, &|_| None).expect("a data route");
            (reply.status, body(&reply))
        };
        let (status, said) = route(get("/get/bogus?symbols=equity:AAPL"));
        assert_eq!(status, 404, "{said}");
        // `Local` holds what any test in this process stored, so only the shape.
        let (status, said) = route(get("/held?product=bars"));
        assert!(status == 200 && said.is_array(), "{status} {said}");
        let (status, said) = route(get("/read/link/rate_limits"));
        assert!(
            status == 200 && said["logins"].is_array(),
            "{status} {said}"
        );
        let (status, said) = route(post("/fetch", "{}"));
        assert_eq!((status, &said["error"]), (400, &json!("bad_ask")));
        assert_eq!(said["reason"], "fetch needs a desk_id");
        let (status, said) = route(get("/get/bars?cursor=abc"));
        assert_eq!((status, &said["error"]), (410, &json!("cursor_expired")));
    }

    /// AAPL's daily closes, any other read unserved.
    struct Dailies;

    #[async_trait::async_trait]
    impl HistoryPlane for Dailies {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let bar = |time, close| taji_types::OHLCV {
                time,
                open: d(close),
                high: d(close),
                low: d(close),
                close: d(close),
                volume: d(1.0),
                vwap: None,
                ..taji_types::OHLCV::default()
            };
            if ask.product != DataProduct::Bars {
                return Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: Some(InstrumentClass::Equity),
                    skipped: Vec::new(),
                    reason: "bars only".into(),
                });
            }
            let bars = [bar(1_799_798_400, 100.0), bar(1_799_884_800, 102.0)];
            Ok(taji_trading::hub::bars_answer(ask, None, &bars))
        }
    }

    /// Friday 2027-01-15 03:00 EST: a `get/quotes` row's figures are
    /// `quotes::figures` over `quotes::day` and its last, Thursday's change
    /// and the move since its close.
    #[test]
    fn a_quote_rows_figures_are_the_quotes_streams() {
        use taji_brokerage::read::{QuoteRow, quotes_batch};
        let row = QuoteRow {
            symbol: "AAPL".into(),
            ts: NOW * 1_000_000,
            provider: Some(taji_alpaca::provider()),
            last: Some(d(105.0)),
            last_ts: Some((NOW - 60) * 1_000_000),
            ..QuoteRow::default()
        };
        let mut answer = Answer {
            product: DataProduct::Quotes,
            parts: vec![Part {
                tried: Vec::new(),
                symbol: Some(crate::it("equity:AAPL")),
                class: Some(InstrumentClass::Equity),
                provider: Some(taji_alpaca::provider()),
                source: Source::Vendor,
                fetched_at_utc: None,
                through_utc: None,
                count: 1,
                clamped: false,
                rows: Rows::Batch(quotes_batch(std::slice::from_ref(&row))),
                error: None,
                cost_usd: None,
                segments: Vec::new(),
            }],
            missing: Vec::new(),
        };
        crate::block_on(with_day(&mut answer, &Dailies, NOW));
        let filled = QuoteRow::of(answer.parts[0].rows.batch().unwrap(), 0).unwrap();

        let now = jiff::Timestamp::from_second(NOW).unwrap();
        let day = crate::block_on(taji_trading::quotes::day(
            &Dailies,
            &crate::it("equity:AAPL"),
            now,
        ))
        .unwrap();
        let figures = taji_trading::quotes::figures(&day, Some((d(105.0), NOW - 60)), now);
        let next = figures.next.unwrap();
        assert_eq!(
            (
                filled.prev_close,
                filled.change,
                filled.change_pct,
                filled.session_close,
                filled.session_change,
                filled.session_change_pct,
                filled.market_session.as_deref(),
                filled.next_session.as_deref(),
                filled.next_at,
            ),
            (
                figures.prev_close,
                figures.change,
                figures.change_pct,
                figures.session_close,
                figures.session_change,
                figures.session_change_pct,
                figures.session,
                Some(next.session),
                Some(next.at * 1_000_000),
            )
        );
        assert_eq!(
            (filled.prev_close, filled.change, filled.session_change),
            (Some(d(100.0)), Some(d(2.0)), Some(d(3.0)))
        );
        assert_eq!(filled.market_session.as_deref(), Some("overnight"));
        assert_eq!(filled.next_at, Some(1_800_003_600 * 1_000_000), "04:00 EST");
        assert_eq!(filled.last, row.last, "the vendor's fields stay");
    }

    /// Friday 03:00 EST again, over a provider that states the day: its three
    /// figures stand, only Taji's extended-hours ones `computed`; a row stating
    /// none, or a previous close alone, has every figure Taji's, each named.
    #[test]
    fn a_providers_stated_day_stands_and_tajis_is_named() {
        let filled = |stated: StatedDay| {
            let mut row = [taji_brokerage::read::QuoteRow {
                symbol: "AAPL".into(),
                ts: NOW * 1_000_000,
                last: Some(d(105.0)),
                last_ts: Some((NOW - 60) * 1_000_000),
                prev_close: stated.prev_close,
                change: stated.change,
                change_pct: stated.change_pct,
                ..taji_brokerage::read::QuoteRow::default()
            }];
            let now = jiff::Timestamp::from_second(NOW).unwrap();
            crate::block_on(Days::default().fill(
                &mut row,
                &[crate::it("equity:AAPL")],
                &Dailies,
                now,
            ));
            let [row] = row;
            row
        };
        let day = StatedDay {
            prev_close: Some(d(99.99)),
            change: Some(d(2.02)),
            change_pct: Some(d(2.02)),
        };
        let row = filled(day);
        assert_eq!(
            (row.prev_close, row.change, row.change_pct),
            (day.prev_close, day.change, day.change_pct)
        );
        assert_eq!(row.session_change, Some(d(3.0)));
        let extended = ["session_close", "session_change", "session_change_pct"];
        assert_eq!(row.computed, extended);

        let row = filled(StatedDay {
            prev_close: day.prev_close,
            ..StatedDay::default()
        });
        let tajis = filled(StatedDay::default());
        assert_eq!(row, tajis, "a base alone may be Thursday's own close");
        assert_eq!(
            (tajis.prev_close, tajis.change),
            (Some(d(100.0)), Some(d(2.0)))
        );
        assert_eq!(tajis.computed, QUOTE_DAY);
        assert_eq!(
            filled(StatedDay {
                prev_close: None,
                ..day
            }),
            tajis,
            "a change off an unnamed base is not served, nor passed off as stated"
        );
    }

    /// A class Taji keeps no day of (a future option) states its provider's,
    /// a tick's change off that base included, and nothing where it states none.
    #[test]
    fn a_class_with_no_day_keeps_its_providers() {
        let filled = |prev_close| {
            let item = crate::it("future_option:NQZ26 C30750");
            let mut row = [taji_brokerage::read::QuoteRow {
                symbol: item.key(),
                last: Some(d(12.5)),
                prev_close,
                ..taji_brokerage::read::QuoteRow::default()
            }];
            let now = jiff::Timestamp::from_second(NOW).unwrap();
            crate::block_on(Days::default().fill(&mut row, &[item], &Dailies, now));
            let [row] = row;
            row
        };
        let row = filled(Some(d(10.0)));
        assert_eq!(
            (row.prev_close, row.change, row.change_pct),
            (Some(d(10.0)), Some(d(2.5)), Some(d(25.0)))
        );
        assert_eq!(row.computed, ["change", "change_pct"]);
        let row = filled(None);
        assert_eq!((row.prev_close, row.change), (None, None));
        assert!(row.computed.is_empty());
    }

    /// Friday 10:00 EST: a tick after a snapshot that stated its day keeps that
    /// base, its change worked out on it; the next stated one is as stated, and
    /// another provider's tick is on no base but Taji's.
    #[test]
    fn a_tick_after_a_stated_snapshot_changes_on_its_base() {
        const OPEN: i64 = NOW + 7 * 3_600;
        let day = StatedDay {
            prev_close: Some(d(101.0)),
            change: Some(d(4.0)),
            change_pct: Some(d(3.96)),
        };
        let stating = |day| {
            Update::Quote(taji_brokerage::QuoteTick {
                day,
                ..quote_tick(OPEN * 1_000_000_000)
            })
        };
        let printed = |price, provider| {
            Update::Trade(taji_brokerage::TradeTick {
                price: d(price),
                provider,
                ..trade_tick(OPEN * 1_000_000_000)
            })
        };
        let (mut quoted, mut days) = (Quoted::default(), Days::default());
        let mut after = |update: &Update| {
            let mut row = quoted.fold(update).expect("a tick");
            let now = jiff::Timestamp::from_second(OPEN).unwrap();
            crate::block_on(days.figure(&mut row, &crate::it("equity:AAPL"), &Dailies, now));
            (row.prev_close, row.change, row.computed)
        };
        let names = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_string()).collect()
        };
        let own = taji_tradestation::provider();
        after(&printed(105.0, own));
        assert_eq!(
            after(&stating(Some(day))),
            (Some(d(101.0)), Some(d(4.0)), Vec::new())
        );
        let worked = (
            Some(d(101.0)),
            Some(d(5.0)),
            names(&["change", "change_pct"]),
        );
        assert_eq!(after(&printed(106.0, own)), worked);
        assert_eq!(after(&stating(None)), worked, "a book alone states no day");
        assert_eq!(
            after(&stating(Some(day))),
            (Some(d(101.0)), Some(d(4.0)), Vec::new())
        );
        assert_eq!(
            after(&printed(106.0, taji_alpaca::provider())),
            (
                Some(d(102.0)),
                Some(d(4.0)),
                names(&["prev_close", "change", "change_pct"])
            )
        );
    }

    /// A base held from an earlier tick is served until its session closes;
    /// from there, stated alone, Taji's is and `computed` names it, and past
    /// the next regular open it is held no more.
    #[test]
    fn a_stated_base_ends_with_its_session() {
        const OPEN: i64 = NOW + 7 * 3_600;
        let day = StatedDay {
            prev_close: Some(d(101.0)),
            ..StatedDay::default()
        };
        let mut quoted = Quoted::default();
        quoted.fold(&Update::Quote(taji_brokerage::QuoteTick {
            day: Some(day),
            ..quote_tick(OPEN * 1_000_000_000)
        }));
        let mut days = Days::default();
        let mut base = |after: i64| {
            let trade = trade_tick((OPEN + after) * 1_000_000_000);
            let mut row = quoted.fold(&Update::Trade(trade)).expect("a tick");
            let now = jiff::Timestamp::from_second(OPEN + after).unwrap();
            crate::block_on(days.figure(&mut row, &crate::it("equity:AAPL"), &Dailies, now));
            let named = row.computed.iter().any(|name| name == "prev_close");
            (row.prev_close, named)
        };
        assert_eq!(base(5 * 3_600), (day.prev_close, false), "Friday 15:00 EST");
        let thursdays = Some(d(102.0));
        assert_eq!(base(9 * 3_600), (thursdays, true), "Friday 19:00 EST");
        assert_eq!(base(22 * 3_600), (thursdays, true), "Saturday 08:00 EST");
        assert_eq!(base(3 * 86_400), (thursdays, true), "the Monday, a holiday");
        assert_eq!(base(4 * 86_400), (None, false), "Tuesday 10:00 EST");
    }

    /// An option's quote row carries its session word and the next, its
    /// root's regular open at 09:30 EST, and its day figures as every class's:
    /// Wednesday's daily close its `prev_close`, Thursday's ended session's
    /// change off it, no extended-hours change.
    #[test]
    fn an_option_quote_row_carries_its_session_and_day() {
        let mut row = [taji_brokerage::read::QuoteRow {
            symbol: "SPY270115C00600000".into(),
            ts: NOW * 1_000_000,
            last: Some(d(5.0)),
            ..taji_brokerage::read::QuoteRow::default()
        }];
        let now = jiff::Timestamp::from_second(NOW).unwrap();
        let item = crate::it("option:SPY270115C00600000");
        crate::block_on(Days::default().fill(&mut row, &[item], &Dailies, now));
        assert_eq!(
            (
                row[0].market_session.as_deref(),
                row[0].next_session.as_deref(),
                row[0].next_at,
                row[0].prev_close,
                row[0].change,
                row[0].change_pct,
                row[0].session_change,
            ),
            (
                Some("closed"),
                Some("regular"),
                Some(1_800_023_400 * 1_000_000),
                Some(d(100.0)),
                Some(d(2.0)),
                Some(d(2.0)),
                None
            )
        );
    }

    /// [`Dailies`] refusing its first `refuse` daily reads, counting each.
    struct Flaky {
        refuse: std::sync::atomic::AtomicU32,
        reads: std::sync::atomic::AtomicU32,
    }

    impl Flaky {
        fn refusing(refuse: u32) -> Self {
            Self {
                refuse: refuse.into(),
                reads: 0.into(),
            }
        }
        fn reads(&self) -> u32 {
            self.reads.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Flaky {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            use std::sync::atomic::Ordering::SeqCst;
            if ask.timeframe == Some(Timeframe::Daily) {
                self.reads.fetch_add(1, SeqCst);
                let left = self.refuse.load(SeqCst);
                if left > 0 {
                    self.refuse.store(left - 1, SeqCst);
                    return Err(ReadError::Vendor {
                        tried: Vec::new(),
                        provider: taji_alpaca::provider(),
                        reason: "down".into(),
                    });
                }
            }
            Dailies.fetch(ask, policy, paid).await
        }
    }

    /// AAPL's `change_pct` after `days` filled a row at `NOW + after`.
    fn change_pct_at(days: &mut Days, plane: &Flaky, after: i64) -> Option<rust_decimal::Decimal> {
        let mut row = [taji_brokerage::read::QuoteRow {
            symbol: "AAPL".into(),
            ts: NOW * 1_000_000,
            provider: Some(taji_alpaca::provider()),
            last: Some(d(105.0)),
            last_ts: Some((NOW - 60) * 1_000_000),
            ..taji_brokerage::read::QuoteRow::default()
        }];
        let now = jiff::Timestamp::from_second(NOW + after).unwrap();
        crate::block_on(days.fill(&mut row, &["equity:AAPL".parse().unwrap()], plane, now));
        row[0].change_pct
    }

    /// A refused day read blanks the row's change only until its retry, 60 s
    /// on, not until the next session.
    #[test]
    fn a_refused_day_is_read_again_after_a_minute() {
        let (plane, mut days) = (Flaky::refusing(1), Days::default());
        assert_eq!(change_pct_at(&mut days, &plane, 0), None);
        assert_eq!(change_pct_at(&mut days, &plane, 30), None);
        assert_eq!(plane.reads(), 1, "no reread inside the minute");
        assert!(change_pct_at(&mut days, &plane, 61).is_some());
        assert_eq!(plane.reads(), 2);
        assert!(change_pct_at(&mut days, &plane, 62).is_some());
        assert_eq!(plane.reads(), 2, "a read day waits for its next session");
    }

    /// A second consecutive refusal waits 120 s.
    #[test]
    fn a_second_refusal_waits_twice_as_long() {
        let (plane, mut days) = (Flaky::refusing(2), Days::default());
        assert_eq!(change_pct_at(&mut days, &plane, 0), None);
        assert_eq!(change_pct_at(&mut days, &plane, 61), None);
        assert_eq!(plane.reads(), 2);
        assert_eq!(change_pct_at(&mut days, &plane, 61 + 61), None);
        assert_eq!(plane.reads(), 2, "120 s not yet up");
        assert!(change_pct_at(&mut days, &plane, 61 + 121).is_some());
        assert_eq!(plane.reads(), 3);
    }

    /// A plane serving bars alone, each read logged by its symbols and
    /// timeframe: no daily bar, and a regular session's last minute on
    /// 2026-10-20 (100) and 2026-10-21 (102).
    struct Counted(std::sync::Mutex<Vec<(String, String)>>);

    #[async_trait::async_trait]
    impl HistoryPlane for Counted {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let read = (
                texts(&ask.symbols).join(","),
                format!("{:?}", ask.timeframe),
            );
            self.0.lock().expect("the log").push(read);
            let bar = |time, close| taji_types::OHLCV {
                time,
                open: d(close),
                high: d(close),
                low: d(close),
                close: d(close),
                volume: d(1.0),
                vwap: None,
                ..taji_types::OHLCV::default()
            };
            let minutes = match ask.timeframe {
                Some(Timeframe::OneMinute) => {
                    vec![bar(1_792_526_340, 100.0), bar(1_792_612_740, 102.0)]
                }
                _ => Vec::new(),
            };
            Ok(taji_trading::hub::bars_answer(ask, None, &minutes))
        }
    }

    /// A two-symbol `get/quotes` after the close, no daily bar served: each
    /// symbol's day is one daily read and one minutes read, never one a
    /// figure; the session's close is its last regular minute, and the
    /// previous close, a daily bar's alone, none.
    #[test]
    fn a_quote_reads_its_day_once_per_symbol_per_column_group() {
        use taji_brokerage::read::{QuoteRow, quotes_batch};
        let part = |symbol: &str| Part {
            tried: Vec::new(),
            symbol: Some(crate::it(&format!("equity:{symbol}"))),
            class: Some(InstrumentClass::Equity),
            provider: Some(taji_alpaca::provider()),
            source: Source::Vendor,
            fetched_at_utc: None,
            through_utc: None,
            count: 1,
            clamped: false,
            rows: Rows::Batch(quotes_batch(&[QuoteRow {
                symbol: symbol.into(),
                ts: 1_792_616_400 * 1_000_000,
                last: Some(d(103.0)),
                ..QuoteRow::default()
            }])),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        };
        let mut answer = Answer {
            product: DataProduct::Quotes,
            parts: vec![part("AAPL"), part("MSFT")],
            missing: Vec::new(),
        };
        let plane = Counted(std::sync::Mutex::default());
        // 2026-10-21 17:00 EDT, its regular session closed.
        crate::block_on(with_day(&mut answer, &plane, 1_792_616_400));
        let mut reads = plane.0.lock().expect("the log").clone();
        reads.sort();
        let each = |symbol: &str| {
            [Timeframe::Daily, Timeframe::OneMinute]
                .map(|tf| (symbol.to_string(), format!("{:?}", Some(tf))))
        };
        let mut want = [each("equity:AAPL"), each("equity:MSFT")].concat();
        want.sort();
        assert_eq!(reads, want);
        let filled = QuoteRow::of(answer.parts[0].rows.batch().unwrap(), 0).unwrap();
        assert_eq!(
            (
                filled.prev_close,
                filled.change,
                filled.session_close,
                filled.session_change
            ),
            (None, None, Some(d(102.0)), Some(d(1.0)))
        );
    }

    /// No previous daily bar served yet: the day is read again 15 min on, not
    /// at the next session.
    #[test]
    fn a_day_with_no_previous_close_is_read_again_in_15_min() {
        let (plane, mut days) = (Counted(std::sync::Mutex::default()), Days::default());
        let item: Subject = "equity:AAPL".parse().unwrap();
        let daily_reads = |after: i64, days: &mut Days| {
            let mut row = [taji_brokerage::read::QuoteRow {
                symbol: "AAPL".into(),
                last: Some(d(103.0)),
                ..taji_brokerage::read::QuoteRow::default()
            }];
            let now = jiff::Timestamp::from_second(1_792_616_400 + after).unwrap();
            crate::block_on(days.fill(&mut row, std::slice::from_ref(&item), &plane, now));
            let reads = plane.0.lock().expect("the log");
            reads.iter().filter(|(_, tf)| tf == "Some(Daily)").count()
        };
        assert_eq!(daily_reads(0, &mut days), 1);
        assert_eq!(daily_reads(60, &mut days), 1, "held inside the 15 min");
        assert_eq!(
            daily_reads(taji_trading::quotes::PREV_REREAD_S, &mut days),
            2
        );
    }

    /// BTC's daily closes, 2026-10-19 at 49,900 and 2026-10-20 at 50,000.
    struct CoinDailies;

    #[async_trait::async_trait]
    impl HistoryPlane for CoinDailies {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let bar = |time, close| taji_types::OHLCV {
                time,
                close: d(close),
                ..taji_types::OHLCV::default()
            };
            let bars: Vec<_> = [bar(1_792_368_000, 49_900.0), bar(1_792_454_400, 50_000.0)]
                .into_iter()
                .filter(|bar| {
                    ask.timeframe == Some(Timeframe::Daily)
                        && ask.from.is_none_or(|from| bar.time >= from)
                        && bar.time < ask.to
                })
                .collect();
            Ok(taji_trading::hub::bars_answer(ask, None, &bars))
        }
    }

    /// A coin's held day rolls at 00:00 UTC: read at 23:00 UTC on 10-20 it is
    /// 10-19's close, past midnight 10-20's.
    #[test]
    fn a_coins_day_rolls_at_utc_midnight() {
        let mut days = Days::default();
        let item: Subject = "crypto:BTC/USD".parse().unwrap();
        let mut prev = |at: i64| {
            let now = jiff::Timestamp::from_second(at).unwrap();
            crate::block_on(days.day(&item, &CoinDailies, now)).and_then(|day| day.prev_close)
        };
        assert_eq!(prev(1_792_537_200), Some(d(49_900.0)), "23:00 UTC");
        assert_eq!(prev(1_792_540_830), Some(d(50_000.0)), "00:00:30 UTC");
    }

    /// A page with no equity part reads `raw`, whatever the ask or the default
    /// basis; one equity part keeps the equity rule.
    #[test]
    fn a_page_with_no_equity_reads_raw() {
        let part = |item: &str, class| Part {
            tried: Vec::new(),
            symbol: Some(crate::it(item)),
            class: Some(class),
            provider: Some(taji_tradestation::provider()),
            source: Source::Vendor,
            fetched_at_utc: None,
            through_utc: None,
            count: 0,
            clamped: false,
            rows: Rows::Batch(RecordBatch::new_empty(taji_brokerage::read::bars_schema())),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        };
        let adjustment = |parts: Vec<Part>| {
            let answer = Answer {
                product: DataProduct::Bars,
                parts,
                missing: Vec::new(),
            };
            let reply = arrow_reply(
                DataProduct::Bars,
                Ok(Ok(Page {
                    answer,
                    cursor: None,
                })),
                Meta {
                    asked: Some((Some(Timeframe::OneMinute), Some(Adjustment::SplitSpinoff))),
                    basis: Adjustment::SplitSpinoff,
                },
            );
            let batch = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
            batch.schema().metadata()["adjustment"].clone()
        };
        let future = || part("future:ESZ26", InstrumentClass::Future);
        let equity = || part("equity:AAPL", InstrumentClass::Equity);
        assert_eq!(adjustment(vec![future()]), "raw");
        assert_eq!(
            adjustment(vec![part("crypto:BTC/USD", InstrumentClass::Crypto)]),
            "raw"
        );
        assert_eq!(adjustment(vec![future(), equity()]), "split-spinoff");
        assert_eq!(adjustment(vec![equity()]), "split-spinoff");
        assert_eq!(adjustment(Vec::new()), "split-spinoff");
    }

    /// An empty page is a zero-row batch of its schema, 200, its cursor and
    /// metadata as any page's.
    #[test]
    fn an_empty_page_is_a_zero_row_batch_with_its_cursor() {
        let answer: Answer =
            serde_json::from_value(json!({"product": "bars", "parts": [], "missing": []})).unwrap();
        let reply = arrow_reply(
            DataProduct::Bars,
            Ok(Ok(Page {
                answer,
                cursor: Some("c1".into()),
            })),
            Meta {
                asked: Some((Some(Timeframe::OneMinute), None)),
                basis: Adjustment::SplitSpinoff,
            },
        );
        assert_eq!((reply.status, reply.content_type), (200, ARROW));
        let batch = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
        assert_eq!(batch.num_rows(), 0);
        assert_eq!(
            batch.schema().fields(),
            taji_brokerage::read::bars_schema().fields()
        );
        let meta = batch.schema().metadata().clone();
        assert_eq!(
            (
                meta.get("cursor").map(String::as_str),
                meta.get("timeframe").map(String::as_str),
                meta.get("adjustment").map(String::as_str)
            ),
            (Some("c1"), Some("1m"), Some("split-spinoff"))
        );
    }

    /// A composed part's `segments` are its page's metadata, keyed by symbol.
    #[test]
    fn a_composed_parts_segments_are_in_its_pages_metadata() {
        let segment = |provider, from_utc, to_utc| taji_brokerage::Segment {
            provider,
            from_utc,
            to_utc,
        };
        let segments = vec![
            segment(taji_tradestation::provider(), 0, 60),
            segment(taji_alpaca::provider(), 60, 120),
        ];
        let part = Part {
            tried: Vec::new(),
            symbol: Some(crate::it("equity:AAPL")),
            class: Some(InstrumentClass::Equity),
            provider: Some(taji_alpaca::provider()),
            source: Source::Store,
            fetched_at_utc: None,
            through_utc: None,
            count: 0,
            clamped: false,
            rows: Rows::Batch(RecordBatch::new_empty(taji_brokerage::read::bars_schema())),
            error: None,
            cost_usd: None,
            segments: segments.clone(),
        };
        let answer = Answer {
            product: DataProduct::Bars,
            parts: vec![part],
            missing: Vec::new(),
        };
        let reply = arrow_reply(
            DataProduct::Bars,
            Ok(Ok(Page {
                answer,
                cursor: None,
            })),
            Meta {
                asked: Some((Some(Timeframe::OneMinute), None)),
                basis: Adjustment::SplitSpinoff,
            },
        );
        assert_eq!(reply.status, 200);
        let batch = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
        let said: Value = serde_json::from_str(&batch.schema().metadata()["segments"]).unwrap();
        assert_eq!(said, json!({ "equity:AAPL": segments }));
    }

    /// Each part's `gaps` are its page's metadata, keyed by symbol; a part
    /// stating none is left out.
    #[test]
    fn each_parts_gaps_are_in_its_pages_metadata() {
        let part = |symbol: &str, gaps: Option<&str>| {
            let stated: std::collections::HashMap<String, String> = (gaps.into_iter())
                .map(|said| ("gaps".to_string(), said.to_string()))
                .collect();
            let schema = taji_brokerage::read::bars_schema().as_ref().clone();
            let schema = schema.with_metadata(stated);
            Part {
                tried: Vec::new(),
                symbol: Some(crate::it(symbol)),
                class: Some(InstrumentClass::Equity),
                provider: Some(taji_alpaca::provider()),
                source: Source::Store,
                fetched_at_utc: None,
                through_utc: None,
                count: 0,
                clamped: false,
                rows: Rows::Batch(RecordBatch::new_empty(std::sync::Arc::new(schema))),
                error: None,
                cost_usd: None,
                segments: Vec::new(),
            }
        };
        let answer = |parts| Answer {
            product: DataProduct::Bars,
            parts,
            missing: Vec::new(),
        };
        let said = |answer: &Answer| -> Option<Value> {
            let meta = Meta {
                asked: Some((Some(Timeframe::OneHour), None)),
                basis: Adjustment::SplitSpinoff,
            };
            (bars_meta(answer, &meta).into_iter())
                .find(|(key, _)| key == "gaps")
                .map(|(_, said)| serde_json::from_str(&said).expect("json"))
        };
        let hour = r#"[{"from_utc":3600,"to_utc":5400}]"#;
        let two = answer(vec![
            part("equity:AAPL", Some(hour)),
            part("equity:MSFT", None),
        ]);
        assert_eq!(
            said(&two),
            Some(json!({ "equity:AAPL": [{ "from_utc": 3_600, "to_utc": 5_400 }] }))
        );
        assert_eq!(said(&answer(vec![part("equity:MSFT", None)])), None);
    }

    /// The span `query` asks of `get/bars`.
    fn span_of(query: &str) -> Result<Get, Reply> {
        let g = parse_bars(query, NOW)?.0;
        assert!(g.from.is_some(), "{query}: a tail, no span");
        Ok(g)
    }

    /// `series:` on `get/bars` is refused: a registered table is read as
    /// `get/series`.
    #[test]
    fn a_custom_symbol_on_get_bars_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let reply = intercept(
            &get("/get/bars?symbols=series:pair&timeframe=D&from=1&to=200"),
            &store,
            &plane_of(taji_trading::hub::Local),
            NOW,
            &|_| None,
        )
        .expect("a data route");
        assert_eq!(reply.status, 400, "{}", body(&reply));
        assert!(
            body(&reply).to_string().contains("get/series"),
            "{}",
            body(&reply)
        );
    }

    /// Every form a typed item replaced is a 400 naming the item that says it.
    #[test]
    fn each_replaced_form_is_refused_naming_its_typed_item() {
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let span = "timeframe=D&from=1&to=200";
        for (query, named) in [
            (format!("bars?symbols=AAPL&{span}"), "equity:AAPL"),
            (
                format!("bars?symbols=continuous:ES.c.0&stype=continuous&{span}"),
                "continuous:ES.c.0",
            ),
            (
                format!("bars?class=equity&symbols=equity:AAPL&{span}"),
                "equity:AAPL",
            ),
            (
                "quotes?legs=buy:1:SPY261016P00500000,sell:1:SPY261016P00495000".to_string(),
                "spread:buy:1:",
            ),
            (format!("bars?symbols=future:@ES&{span}"), "continuous:@ES"),
            (format!("bars?symbols=future:ESZ6&{span}"), "future:ESZ26"),
            ("series?names=vix&from=0".to_string(), "series:"),
        ] {
            let reply = intercept(
                &get(&format!("/get/{query}")),
                &store,
                &plane_of(taji_trading::hub::Local),
                NOW,
                &|_| None,
            )
            .expect("a data route");
            let said = body(&reply).to_string();
            assert_eq!(reply.status, 400, "{query}: {said}");
            assert!(said.contains(named), "{query}: {said}");
        }
    }

    /// Only an absent or unreadable credential says so; anything else carries
    /// its own words, or the refusal hides the real fault.
    #[test]
    fn a_fetch_refusal_names_a_credential_only_when_it_is_one() {
        let body = |e: &ReadError| {
            let reply = unlinked(e, taji_alpaca::provider(), &[]);
            (reply.status, String::from_utf8(reply.body).expect("utf-8"))
        };
        let missed = ReadError::NotLinked {
            provider: taji_alpaca::provider(),
            reason: "alpaca is not linked; run taji-link".into(),
        };
        let (status, text) = body(&missed);
        assert_eq!(status, 422, "{text}");
        assert!(text.contains("credential did not read"), "{text}");

        let reply = unlinked(&missed, taji_alpaca::provider(), &[taji_alpaca::provider()]);
        let text = String::from_utf8(reply.body).expect("utf-8");
        assert_eq!(reply.status, 409, "{text}");
        assert!(
            text.contains("vault locked: unlock in Taji's window"),
            "{text}"
        );

        let (_, text) = body(&ReadError::Vendor {
            tried: Vec::new(),
            provider: taji_alpaca::provider(),
            reason: "the runtime is gone".into(),
        });
        assert!(text.contains("the runtime is gone"), "{text}");
        assert!(!text.contains("credential"), "{text}");
    }

    /// `get/bars` takes a multiple of a unit down to the minute, spelled as
    /// `Display` writes it; a second is refused.
    #[test]
    fn bars_take_any_interval_to_the_minute() {
        for (word, display) in [
            ("7m", "7m"),
            ("3h", "3h"),
            ("2D", "2D"),
            ("2W", "2W"),
            ("3M", "3M"),
        ] {
            let g = span_of(&format!("symbols=equity:SPY&timeframe={word}&from=0&to=60"))
                .expect("the bars ask");
            assert_eq!(
                g.timeframe.map(|tf| tf.to_string()).as_deref(),
                Some(display),
                "{word}"
            );
        }
        let Err(refused) = parse_bars("symbols=equity:SPY&timeframe=30S&from=0&to=60", NOW) else {
            panic!("a second is no interval");
        };
        assert_eq!(refused.status, 400);
    }

    /// The intervals fold hand-built SPY bars as the hub serves them: an intraday multiple from the regular session's
    /// 09:30 ET open, cut short at the close; `2D` by weekdays; `2W` from a
    /// Monday; `3M` by quarters.
    #[test]
    fn intervals_fold_bars_honouring_the_session() {
        use taji_types::{OHLCV, Timeframe, aggregate_from};
        let bar = |time: i64, close: f64| OHLCV {
            time,
            open: d(close),
            high: d(close),
            low: d(close),
            close: d(close),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        };
        let fold = |word: &str, bars: &[OHLCV]| {
            aggregate_from(
                bars,
                taji_types::Timeframe::from_word(word).expect("an interval"),
                taji_trading::hub::session_opens(
                    "SPY",
                    InstrumentClass::Equity,
                    taji_brokerage::EquitySession::Regular,
                ),
            )
            .iter()
            .map(|b| (b.time, b.volume))
            .collect::<Vec<_>>()
        };
        // Tuesday 2024-01-16's regular session, 09:30-16:00 ET: 390 minutes.
        let open = 1_705_415_400;
        let session: Vec<OHLCV> = (0..390).map(|m| bar(open + m * 60, 1.0)).collect();
        let sevens = fold("7m", &session);
        assert_eq!(sevens.len(), 56);
        assert_eq!(sevens[0], (open, d(7.0)));
        assert_eq!(
            sevens[55],
            (open + 385 * 60, d(5.0)),
            "the last bar is cut short at the close"
        );
        assert_eq!(
            fold("3h", &session),
            [
                (open, d(180.0)),
                (open + 3 * 3600, d(180.0)),
                (open + 6 * 3600, d(30.0))
            ]
        );
        // Daily bars at each ET date's UTC midnight, Mon 2024-01-15 to Fri 2024-01-26.
        let day = |n: i64| 1_705_276_800 + n * 86_400;
        let days: Vec<OHLCV> = [0, 1, 2, 3, 4, 7, 8, 9, 10, 11]
            .iter()
            .map(|&n| bar(day(n), 1.0))
            .collect();
        // Weekdays pair across weeks (Fri-Mon, Tue-Wed, Thu-Fri, Mon-Tue): a weekend splits no pair.
        assert_eq!(
            fold("2D", &days),
            [
                (day(-3), d(1.0)),
                (day(1), d(2.0)),
                (day(3), d(2.0)),
                (day(7), d(2.0)),
                (day(9), d(2.0)),
                (day(11), d(1.0))
            ]
        );
        assert_eq!(fold("2W", &days), [(day(-7), d(5.0)), (day(7), d(5.0))]);
        let months: Vec<OHLCV> = (1..=6)
            .map(|m| {
                bar(
                    taji_types::bar_start(day(0) + (m - 1) * 31 * 86_400, Timeframe::Monthly),
                    1.0,
                )
            })
            .collect();
        assert_eq!(
            fold("3M", &months).iter().map(|b| b.1).collect::<Vec<_>>(),
            [d(3.0), d(3.0)]
        );
    }

    /// An instant in is epoch seconds, a date or RFC 3339 (`Z` or an offset, a
    /// fraction floored), on every word and on `/fetch`; a timeframe is the
    /// word `Display` writes, never an alias.
    #[test]
    fn an_instant_is_seconds_a_date_or_rfc_3339_and_a_timeframe_has_one_spelling() {
        let at = |query: &str, key: &str| Words::new(query).seconds(key).expect("an instant");
        assert_eq!(at("to=2026-10-20T13:30:00.000Z", "to"), Some(1_792_503_000));
        assert_eq!(
            at("at=2026-10-20T09:30:00.999-04:00", "at"),
            Some(1_792_503_000)
        );
        assert_eq!(at("from=1792503000", "from"), Some(1_792_503_000));
        assert_eq!(
            at("from=2026-10-20&timeframe=D", "from"),
            Some(1_792_454_400)
        );
        assert!(Words::new("to=yesterday").seconds("to").is_err());
        for word in ["1d", "1D", "5", "1H", "60m", " D"] {
            assert!(taji_types::Timeframe::from_word(word).is_none(), "{word}");
        }
        for word in [
            "1m", "5m", "15m", "30m", "1h", "4h", "D", "W", "M", "Y", "7m",
        ] {
            assert_eq!(
                taji_types::Timeframe::from_word(word)
                    .map(|tf| tf.to_string())
                    .as_deref(),
                Some(word)
            );
        }
        assert_eq!(
            span_of("symbols=equity:AAPL&timeframe=1d&from=0&to=60")
                .err()
                .map(|r| r.status),
            Some(400)
        );
        let fetch = |from: Value| {
            let body =
                json!({"desk_id": "d", "symbols": "equity:AAPL", "timeframe": "D", "from": from});
            parse_fetch(
                &fetching(body.to_string().as_bytes()).expect("an object"),
                NOW,
            )
        };
        assert_eq!(
            fetch(json!("2026-10-20T00:00:00Z"))
                .map(|ask| ask.request.start)
                .ok(),
            fetch(json!(1_792_454_400))
                .map(|ask| ask.request.start)
                .ok()
        );
    }

    /// A client escapes `$` as `%24`; the vendor is asked `$SPX`.
    #[test]
    fn a_query_value_is_percent_decoded() {
        let (ask, _) = parse_list(DataProduct::Quotes, "symbols=index:%24SPX", NOW, no_state())
            .expect("the ask");
        assert_eq!(texts(&ask.symbols), ["index:$SPX"]);
        let g = span_of("symbols=index:%24SPX&timeframe=D&from=0&to=60").expect("the bars ask");
        assert_eq!(texts(&g.symbols), ["index:$SPX"]);
    }

    /// A hotlist is asked by a standard list id or a provider-named one, on
    /// equities, its scan the provider's: an unknown list, another class, a
    /// vendor's scan word beside it, a market without it or beside a named
    /// list is a 400 naming why.
    #[test]
    fn a_hotlist_is_asked_by_its_list() {
        let (ask, policy) = parse_product(
            DataProduct::Screener,
            "class=equity&list=volume_gainers&market=NASDAQ",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(policy.provider, None);
        assert_eq!(ask.words["list"], "volume_gainers");
        assert_eq!(ask.words["market"], "NASDAQ");
        let (ask, _) = parse_product(
            DataProduct::Screener,
            "class=equity&list=acme:top-100",
            NOW,
            no_state(),
        )
        .expect("a provider-named list");
        assert_eq!(ask.words["list"], "acme:top-100");
        for (query, said) in [
            (
                "class=equity&list=acme:top-100&market=NASDAQ",
                "is its provider's; not market",
            ),
            ("class=equity&list=acme:", "or <provider>:<slug>"),
            (
                "class=equity&list=top_movers",
                "list top_movers: one of volume_gainers",
            ),
            (
                "class=crypto&list=volume_gainers",
                "takes list on class equity",
            ),
            (
                "class=equity&list=volume_gainers&scan=HOT_BY_VOLUME",
                "not scan",
            ),
            (
                "class=equity&list=percent_change_gainers&sort=PERCENT_CHANGE_UP",
                "not sort",
            ),
            (
                "class=equity&scan=most_active&market=NYSE",
                "takes market with list",
            ),
        ] {
            let Err(reply) = parse_product(DataProduct::Screener, query, NOW, no_state()) else {
                panic!("{query} is refused");
            };
            assert_eq!(reply.status, 400, "{query}");
            let body = String::from_utf8_lossy(&reply.body).to_string();
            assert!(body.contains(said), "{query}: {body}");
        }
    }

    /// `contracts` lists a future root's contracts, class `future` unnamed,
    /// over `from`/`to` when given; a range without it, or on another class,
    /// is refused.
    #[test]
    fn a_search_of_contracts_is_a_futures_and_takes_a_range() {
        let (ask, _) = parse_product(
            DataProduct::Search,
            "contracts=MNQ&from=2025-10-01&to=2025-12-31",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(ask.class, Some(InstrumentClass::Future));
        assert_eq!(ask.words.get("contracts").map(String::as_str), Some("MNQ"));
        assert!(ask.from.is_some());
        for query in [
            "symbols=equity:PFE&from=2025-10-01",
            "class=equity&contracts=MNQ",
            "limit=5",
        ] {
            let reply =
                parse_product(DataProduct::Search, query, NOW, no_state()).expect_err("a refusal");
            assert_eq!(reply.status, 400, "{query}");
        }
    }

    /// `members` and `lists` list equities alone: neither with text, another
    /// class, another listing word or each other.
    #[test]
    fn a_symbol_list_is_an_equity_listing_of_its_own() {
        let parse = |query| parse_product(DataProduct::Search, query, NOW, no_state());
        for query in ["members=SP500", "lists=all"] {
            let (ask, _) = parse(query).expect("a listing");
            assert_eq!(ask.class, Some(InstrumentClass::Equity), "{query}");
        }
        for query in [
            "class=equity&search=aa&members=SP500",
            "class=index&members=SP500",
            "members=SP500&exchanges=NYSE",
            "members=SP500&lists=all",
            "lists=sem&contracts=ES",
        ] {
            let reply = parse(query).expect_err("a refusal");
            assert_eq!(reply.status, 400, "{query}");
        }
    }

    /// A search with text finds (class unnamed is every class, so a parsed
    /// ask names one) and keeps its own cut; none lists, equity unnamed, and
    /// takes `limit`. The words of the other mode are refused.
    #[test]
    fn a_search_finds_with_text_and_lists_without() {
        let parse = |query| parse_product(DataProduct::Search, query, NOW, no_state());
        let (found, _) = parse("class=equity&search=aa").expect("a find");
        parse("class=index&search=aa&exact=1").expect("an exact find");
        assert_eq!(found.limit, None);
        assert_eq!(
            parse("class=equity&search=aa&limit=3").unwrap().0.limit,
            Some(3)
        );
        let (listing, _) = parse("symbols=equity:KO,equity:PFE").expect("a listing");
        assert_eq!(listing.class, Some(InstrumentClass::Equity));
        assert_eq!(listing.limit, Some(DEFAULT_LIMIT));
        for query in [
            "search=aa&symbols=equity:KO",
            "class=future&search=ES&contracts=ES",
            "symbols=equity:KO&criteria=N%3Da",
            "class=equity",
            "symbols=equity:KO&exact=1",
            "class=equity&search=aa&exact=yes",
        ] {
            let reply = parse(query).expect_err("a refusal");
            assert_eq!(reply.status, 400, "{query}");
        }
        let reply = parse("class=equity&search=aa&exact=1&provider=alpaca").expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
        assert_eq!(body["reason"], "get/search takes exact without provider");
    }

    /// A `news` ask with no `from` never reaches a vendor that needs both ends
    /// and answers 502: a range read names its start.
    #[test]
    fn a_news_read_needs_a_from() {
        let reply = parse_product(
            DataProduct::News,
            "symbols=equity:AAPL&limit=200",
            NOW,
            no_state(),
        )
        .expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
        assert_eq!(
            (reply.status, &body["reason"]),
            (400, &json!("get/news needs from"))
        );
        let (ask, _) = parse_product(
            DataProduct::News,
            "symbols=equity:AAPL&from=2026-10-13&limit=200",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(ask.to, open_end(NOW));
    }

    /// News, earnings and corporate actions without `symbols` are the
    /// market's; `ipos` takes no class.
    #[test]
    fn news_and_earnings_without_symbols_are_the_markets() {
        let _vendors = crate::wire::fixture::composed();
        for product in [
            DataProduct::News,
            DataProduct::Earnings,
            DataProduct::CorporateActions,
        ] {
            let query = "class=equity&from=2026-10-13&to=2026-10-20";
            let (ask, _) = parse_product(product, query, NOW, no_state()).expect("the ask");
            assert!(ask.symbols.is_empty(), "{product:?}");
        }
        let (ask, _) = parse_product(
            DataProduct::Ipos,
            "from=2026-10-26&to=2026-11-02",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(
            (ask.class, ask.symbols.len()),
            (Some(InstrumentClass::Equity), 0)
        );
        let reply = parse_product(
            DataProduct::Ipos,
            "class=equity&from=2026-10-26&to=2026-11-02",
            NOW,
            no_state(),
        )
        .expect_err("a refusal");
        assert_eq!(reply.status, 400);
    }

    /// Yahoo's market calendar rows at their dates' UTC midnight: the IPOs of
    /// Tuesday 2027-01-19 (MSGR) and Wednesday (THCR), the splits of Monday
    /// 2027-01-18 (ABC) and the Monday after (NXT), each get answering those
    /// inside its span.
    struct Dated;

    #[async_trait::async_trait]
    impl HistoryPlane for Dated {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            let empty = tempfile::tempdir().expect("an empty store");
            let empty = Store::new(empty.path().to_path_buf());
            taji_trading::hub::answer(self, &empty, g, policy, now).await
        }

        async fn fetch(
            &self,
            g: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let day = |date: &str| {
                chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
                    .expect("a date")
                    .and_time(chrono::NaiveTime::MIN)
                    .and_utc()
                    .timestamp()
            };
            let rows = match g.product {
                DataProduct::Ipos => [("MSGR", "2027-01-19"), ("THCR", "2027-01-20")]
                    .map(|(symbol, listing)| {
                        json!({"ts_utc": day(listing), "symbol": symbol, "listing": listing})
                    }),
                DataProduct::CorporateActions => [("ABC", "2027-01-18"), ("NXT", "2027-01-25")]
                    .map(|(symbol, date)| {
                        json!({"ts_utc": day(date), "kind": "split", "symbol": symbol,
                            "day": date, "ratio": 2.0})
                    }),
                other => unreachable!("{other:?}"),
            };
            let from = g.from.expect("a span");
            let inside: Vec<Value> = rows
                .into_iter()
                .filter(|row| (from..g.to).contains(&row["ts_utc"].as_i64().expect("a stamp")))
                .collect();
            Ok(taji_trading::hub::native_answer(
                g,
                &json!({"provider": "yahoo", "rows": inside}),
            ))
        }
    }

    /// A date on a calendar read is that whole day, its rows stamped at UTC
    /// midnight: a Tuesday is Tuesday's IPO, not Wednesday's; Monday to
    /// Sunday holds Monday's split and not the next Monday's.
    #[test]
    fn a_calendar_date_is_its_whole_day() {
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let plane = plane_of(Dated);
        let symbols = |path: &str| -> Vec<String> {
            let reply =
                intercept(&get(path), &store, &plane, NOW, &|_| None).expect("a data route");
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
            let column = batch.column_by_name("symbol").expect("symbol");
            let symbols = arrow::array::AsArray::as_string::<i32>(column);
            (0..batch.num_rows())
                .map(|i| symbols.value(i).to_string())
                .collect()
        };
        assert_eq!(symbols("/get/ipos?from=2027-01-19&to=2027-01-19"), ["MSGR"]);
        assert_eq!(
            symbols("/get/corporate_actions?class=equity&from=2027-01-18&to=2027-01-24"),
            ["ABC"]
        );
    }

    /// A market calendar spans 31 days at most, refused before any provider;
    /// a symbol's corporate actions keep their five years.
    #[test]
    fn a_market_calendar_spans_a_month_at_most() {
        let _vendors = crate::wire::fixture::composed();
        let span = "from=2027-01-01&to=2027-02-09";
        for (product, query) in [
            (DataProduct::Earnings, format!("class=equity&{span}")),
            (
                DataProduct::CorporateActions,
                format!("class=equity&{span}"),
            ),
            (DataProduct::Ipos, span.to_string()),
        ] {
            let reply = parse_product(product, &query, NOW, no_state()).expect_err("too long");
            assert_eq!(reply.status, 400, "{product:?}");
            assert!(
                body(&reply)["reason"].as_str().unwrap().contains("31 days"),
                "{product:?}"
            );
        }
        let month = "class=equity&from=2027-01-01&to=2027-01-31";
        assert!(parse_product(DataProduct::Earnings, month, NOW, no_state()).is_ok());
        let symbol = format!("symbols=equity:AAPL&{span}");
        assert!(parse_product(DataProduct::CorporateActions, &symbol, NOW, no_state()).is_ok());
    }

    /// A future option's chain is asked by its dated future; its quote by the
    /// contract, the space percent-decoded.
    #[test]
    fn a_future_option_chain_takes_a_dated_future() {
        for symbol in [
            "future:NQ",
            "continuous:%40NQ",
            "future_option:NQZ26%20C30750",
        ] {
            let reply = parse_product(
                DataProduct::Chains,
                &format!("symbols={symbol}"),
                NOW,
                no_state(),
            )
            .expect_err("a refusal");
            assert_eq!(reply.status, 400, "{symbol}");
        }
        let (ask, _) = parse_product(DataProduct::Chains, "symbols=future:NQZ26", NOW, no_state())
            .expect("the ask");
        assert_eq!(
            taji_brokerage::read::chain_class(&ask.symbols[0]),
            Some(InstrumentClass::FutureOption)
        );
        let (ask, _) = parse_list(
            DataProduct::Quotes,
            "symbols=future_option:NQZ26%20C30750",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(texts(&ask.symbols), ["future_option:NQZ26 C30750"]);
    }

    /// A held chain's page spans `from` to `at`, never to now: a page from the
    /// second after a snapshot of now, at an instant to come, is an ask.
    #[test]
    fn a_chain_page_from_after_now_reads_to_its_at() {
        let (ask, _) = parse_chains(
            &format!("symbols=index:$GEX&from={}&at={}", NOW + 1, NOW + 60),
            NOW,
        )
        .expect("the ask");
        assert_eq!((ask.from, ask.to), (Some(NOW + 1), NOW + 60));
    }

    /// A span with `at` and no `to` reads through `at`'s second, as one
    /// without reads through now's; a named `to` is kept.
    #[test]
    fn an_at_span_with_no_to_reads_through_ats_second() {
        let at = NOW - 3_600;
        let from = at - 3_600;
        let bars = |more: &str| {
            parse_bars(
                &format!("symbols=equity:SPY&timeframe=1m&from={from}{more}"),
                NOW,
            )
            .expect("the ask")
            .0
            .to
        };
        assert_eq!(bars(&format!("&at={at}")), open_end(at));
        assert_eq!(bars(""), open_end(NOW));
        assert_eq!(bars(&format!("&to={}&at={at}", at - 60)), at - 60);
        let (ticks, _) = parse_ticks(
            DataProduct::Trades,
            &format!("symbols=equity:SPY&from={}&at={at}", at - 600),
            NOW,
        )
        .expect("the ask");
        assert_eq!(ticks.to, open_end(at));
    }

    /// A fetch's `to` ends through now's second, as a read's does; a bar
    /// opening in it is forming and never stored (`hub::pull_piece`).
    #[test]
    fn a_fetch_ends_through_nows_second() {
        let end = |to: Option<i64>| {
            let mut body = json!({"desk_id": "d", "symbols": "equity:AAPL", "timeframe": "1m", "from": NOW - 3_600});
            if let Some(to) = to {
                body["to"] = json!(to);
            }
            parse_fetch(&fetching(body.to_string().as_bytes()).unwrap(), NOW)
                .expect("the fetch")
                .request
                .end
        };
        assert_eq!(end(None), open_end(NOW));
        assert_eq!(end(Some(NOW + 3_600)), open_end(NOW));
        assert_eq!(end(Some(NOW - 60)), NOW - 60);
    }

    /// `symbol` is no word of any product, and a fetch takes `symbols` of one.
    #[test]
    fn symbols_is_the_one_symbol_word_on_every_product_and_fetch() {
        let (ask, _) = parse_product(DataProduct::Details, "symbols=equity:aapl", NOW, no_state())
            .expect("the ask");
        assert_eq!(texts(&ask.symbols), ["equity:AAPL"]);
        for product in KEYED {
            let reply = parse_product(
                product,
                "class=equity&symbol=AAPL&from=1&to=2",
                NOW,
                no_state(),
            )
            .expect_err("a refusal");
            assert_eq!(reply.status, 400, "{product:?}");
        }
        let body = |extra: Value| {
            let mut ask = json!({"desk_id": "d", "timeframe": "D", "from": 1_704_153_600});
            ask.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            parse_fetch(
                &fetching(ask.to_string().as_bytes()).expect("an object"),
                NOW,
            )
        };
        assert!(body(json!({"symbols": "equity:AAPL"})).is_ok());
        for refused in [
            json!({"symbol": "equity:AAPL"}),
            json!({"symbols": "equity:AAPL,equity:MSFT"}),
            json!({"symbols": "AAPL"}),
        ] {
            let reply = body(refused).err().expect("a refusal");
            assert_eq!(reply.status, 400);
        }
    }

    /// A filings `text` without `symbols` searches every company, and a
    /// filings page is 100 rows unless `limit` names more.
    #[test]
    fn a_filings_text_needs_no_symbols_and_a_page_is_a_hundred() {
        let read = |query: &str| match parse_reference(DataProduct::Filings, query, NOW) {
            Ok((g, _)) => (g.symbols, g.limit, g.words.get("text").cloned()),
            _ => panic!("a filings get"),
        };
        assert_eq!(
            read("class=equity&text=tariff"),
            (vec![], Some(100), Some("tariff".into()))
        );
        assert_eq!(read("symbols=equity:AAPL&limit=500").1, Some(500));
        assert!(parse_reference(DataProduct::Filings, "class=equity", NOW).is_err());
    }

    /// A stakes page is 100 rows, the market's too: at 5,000 the market feed
    /// read every schedule of weeks of the index (3,261 rows in 284 s).
    #[test]
    fn a_stakes_page_is_a_hundred_rows() {
        let limit = |query: &str| match parse_reference(DataProduct::OwnershipStakes, query, NOW) {
            Ok((g, _)) => g.limit,
            _ => panic!("a stakes get"),
        };
        assert_eq!(limit("class=equity&forms=13D"), Some(100));
        assert_eq!(limit("symbols=equity:AAPL"), Some(100));
        assert_eq!(limit("class=equity&forms=13D&limit=10"), Some(10));
    }

    /// Details of mixed kinds name no class: the hub reads each item as its
    /// own; `class` beside them is a 400.
    #[test]
    fn details_of_mixed_classes_name_no_class() {
        let (g, policy) = parse_reference(
            DataProduct::Details,
            "symbols=equity:AAPL,crypto:BTC/USD",
            NOW,
        )
        .unwrap_or_else(|_| panic!("a details get"));
        assert_eq!(
            (texts(&g.symbols), g.class, policy.prefer),
            (
                vec!["equity:AAPL".to_string(), "crypto:BTC/USD".to_string()],
                None,
                None
            )
        );
        let refused = parse_reference(
            DataProduct::Details,
            "class=equity&symbols=equity:AAPL",
            NOW,
        )
        .expect_err("a refusal");
        assert_eq!(refused.status, 400);
    }

    /// A reader prints a number by its column's `unit`, one symbol asked or two.
    #[test]
    fn details_state_the_unit_of_each_figure_on_its_field() {
        let _vendors = crate::wire::fixture::composed();
        use super::super::fixture::{CHAIN_AT, TypedPlane};
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let plane = plane_of(TypedPlane::new(store.clone()));
        for symbols in ["equity:SPY", "equity:SPY,equity:QQQ"] {
            let route = get(&format!("/get/details?symbols={symbols}"));
            let reply = intercept(&route, &store, &plane, CHAIN_AT, &|_| None).expect("a route");
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
            let schema = batch.schema();
            let mut stated: std::collections::BTreeMap<&str, Vec<&str>> = Default::default();
            for field in schema.fields() {
                if let Some(unit) = field.metadata().get("unit") {
                    stated.entry(unit).or_default().push(field.name());
                }
            }
            let shares = [
                "shares_outstanding",
                "float",
                "avg_volume_10d",
                "avg_volume_30d",
                "avg_volume_2w",
                "avg_volume_3m",
                "avg_volume_1y",
            ];
            let prices = [
                "strike",
                "eps_ttm",
                "high_52w",
                "low_52w",
                "dividend_per_share",
            ];
            assert_eq!(
                stated,
                [
                    ("percent", vec!["dividend_yield"]),
                    ("price", prices.to_vec()),
                    ("ratio", vec!["pe", "pb", "beta"]),
                    ("shares", shares.to_vec()),
                    ("usd", vec!["market_cap"]),
                ]
                .into(),
                "{symbols}"
            );
        }
    }

    /// Every keyed product takes `symbols` as a list: a two-symbol read
    /// answers rows for both, each row naming its own; one symbol refused
    /// leaves the other's rows and a `missing` entry.
    #[test]
    fn every_keyed_product_answers_two_symbols_and_a_refused_one_is_missing() {
        let _vendors = crate::wire::fixture::composed();
        use super::super::fixture::{CHAIN_AT, REFUSED, TypedPlane};
        use arrow::array::{Array, AsArray};
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let plane = plane_of(TypedPlane::new(store.clone()));
        let hour = CHAIN_AT - 3_600;
        let span = format!("from={hour}&to={CHAIN_AT}");
        let read = |tail: &str| {
            intercept(
                &get(&format!("/get/{tail}")),
                &store,
                &plane,
                CHAIN_AT,
                &|_| None,
            )
            .unwrap_or_else(|| panic!("{tail} is no data route"))
        };
        let named = |batch: &RecordBatch| -> Vec<String> {
            match batch.column_by_name("symbol") {
                Some(symbol) => symbol
                    .as_string::<i32>()
                    .iter()
                    .map(|s| s.unwrap_or_default().to_string())
                    .collect(),
                None => {
                    let lists = batch
                        .column_by_name("symbols")
                        .expect("symbols")
                        .as_list::<i32>();
                    (0..lists.len())
                        .map(|i| lists.value(i).as_string::<i32>().value(0).to_string())
                        .collect()
                }
            }
        };
        let every = [
            (
                "corporate_actions",
                "equity",
                format!("from={}&to={CHAIN_AT}", CHAIN_AT - 180 * 86_400),
            ),
            (
                "news",
                "equity",
                format!("from={}&to={CHAIN_AT}&at={CHAIN_AT}", CHAIN_AT - 86_400),
            ),
            (
                "earnings",
                "equity",
                format!("from={}&to={CHAIN_AT}", CHAIN_AT - 180 * 86_400),
            ),
            ("fundamentals", "equity", "kind=income&at=1780272000".into()),
            ("instrument", "equity", String::new()),
            ("details", "equity", String::new()),
            ("statistics", "future", span.clone()),
            ("imbalance", "equity", span.clone()),
            ("status", "future", span.clone()),
            ("depth", "equity", span.clone()),
        ];
        for (product, class, words) in every {
            let (one, two) = if class == "future" {
                ("ESZ26", "NQZ26")
            } else {
                ("SPY", "QQQ")
            };
            let both = read(&format!(
                "{product}?symbols={class}:{one},{class}:{two}&{words}"
            ));
            assert_eq!(
                both.status,
                200,
                "{product}: {}",
                String::from_utf8_lossy(&both.body)
            );
            let batch = taji_brokerage::read::decode_ipc(&both.body).expect("an IPC stream");
            let symbols = named(&batch);
            assert!(
                symbols.iter().any(|s| s == one) && symbols.iter().any(|s| s == two),
                "{product}: {symbols:?}"
            );
            let part = read(&format!(
                "{product}?symbols={class}:{one},{class}:{REFUSED}&{words}"
            ));
            assert_eq!(
                part.status,
                200,
                "{product}: {}",
                String::from_utf8_lossy(&part.body)
            );
            let batch = taji_brokerage::read::decode_ipc(&part.body).expect("an IPC stream");
            assert!(named(&batch).iter().all(|s| s == one), "{product}");
            let missing: Value = batch.schema().metadata()["missing"]
                .parse()
                .expect("a JSON array");
            assert_eq!(
                missing[0]["symbol"],
                format!("{class}:{REFUSED}"),
                "{product}"
            );
        }
    }

    /// `get/earnings` is Arrow over a span, `from` required: a refused symbol
    /// is in `missing`, a past `at` drops the quarters known after it, and a
    /// `filter` is 400.
    #[test]
    fn earnings_is_a_span_read_cut_at_its_instant() {
        let _vendors = crate::wire::fixture::composed();
        use super::super::fixture::{CHAIN_AT, REFUSED, TypedPlane};
        use arrow::array::AsArray;
        const REPORTED: i64 = 1_785_443_400;
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let plane = plane_of(TypedPlane::new(store.clone()));
        let read = |tail: &str| {
            intercept(
                &get(&format!("/get/earnings?{tail}")),
                &store,
                &plane,
                CHAIN_AT,
                &|_| None,
            )
            .expect("a data route")
        };
        let known = |reply: &Reply| -> Vec<(String, i64)> {
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
            let symbols = batch
                .column_by_name("symbol")
                .expect("symbol")
                .as_string::<i32>();
            let at = batch
                .column_by_name("knowable_utc")
                .expect("knowable_utc")
                .as_primitive::<arrow::datatypes::Int64Type>();
            (0..batch.num_rows())
                .map(|i| (symbols.value(i).to_string(), at.value(i)))
                .collect()
        };
        let span = |to: i64| format!("from={}&to={to}", CHAIN_AT - 180 * 86_400);
        let both = read(&format!(
            "symbols=equity:SPY,equity:{REFUSED}&{}",
            span(CHAIN_AT)
        ));
        assert_eq!(
            known(&both),
            [("SPY".to_string(), REPORTED), ("SPY".to_string(), CHAIN_AT)]
        );
        let batch = taji_brokerage::read::decode_ipc(&both.body).expect("an IPC stream");
        let missing: Value = batch.schema().metadata()["missing"]
            .parse()
            .expect("a JSON array");
        assert_eq!(missing[0]["symbol"], format!("equity:{REFUSED}"));
        let past = CHAIN_AT - 86_400;
        let cut = read(&format!("symbols=equity:SPY&{}&at={past}", span(past)));
        assert_eq!(known(&cut), [("SPY".to_string(), REPORTED)]);
        for (query, said) in [
            ("symbols=equity:SPY", "needs from"),
            ("symbols=equity:SPY&from=1&filter=x", "not filter"),
        ] {
            let reply = read(query);
            assert_eq!(reply.status, 400, "{query}");
            let reason = body(&reply)["reason"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            assert!(reason.contains(said), "{query}: {reason}");
        }
    }

    /// The screener's `where` and `sort_by` run in the kernel over the rows
    /// served: a row without the figure fails a test, empty values sort last
    /// either way, and a malformed word is 400 before any provider is asked.
    #[test]
    fn the_screener_filters_and_sorts_in_the_kernel() {
        let _vendors = crate::wire::fixture::composed();
        use super::super::fixture::{CHAIN_AT, TypedPlane};
        use arrow::array::AsArray;
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let plane = plane_of(TypedPlane::new(store.clone()));
        let read = |words: &str| {
            intercept(
                &get(&format!(
                    "/get/screener?class=equity&list=percent_change_gainers{words}"
                )),
                &store,
                &plane,
                CHAIN_AT,
                &|_| None,
            )
            .expect("a data route")
        };
        let symbols = |words: &str| -> Vec<String> {
            let reply = read(words);
            assert_eq!(
                reply.status,
                200,
                "{words}: {}",
                String::from_utf8_lossy(&reply.body)
            );
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("an IPC stream");
            let column = batch.column_by_name("symbol").expect("symbol");
            let symbols = column.as_string::<i32>();
            (0..batch.num_rows())
                .map(|i| symbols.value(i).to_string())
                .collect()
        };
        assert_eq!(symbols(""), ["ABCD", "WXYZ", "QRST", "SPY"]);
        assert_eq!(symbols("&where=change_pct.gt.0"), ["ABCD", "WXYZ"]);
        assert_eq!(
            symbols("&where=change_pct.gt.0,last.lt.10&sort_by=last.asc"),
            ["ABCD"]
        );
        assert_eq!(symbols("&where=volume.gt.1000000"), ["SPY"]);
        assert_eq!(
            symbols("&sort_by=last.desc"),
            ["WXYZ", "ABCD", "QRST", "SPY"]
        );
        assert_eq!(
            symbols("&sort_by=change_pct"),
            ["QRST", "WXYZ", "ABCD", "SPY"]
        );
        assert_eq!(
            symbols("&sort_by=symbol.desc"),
            ["WXYZ", "SPY", "QRST", "ABCD"]
        );
        for (words, said) in [
            ("&where=market_cap.gt.5", "where market_cap.gt.5"),
            ("&where=last.ge.5", "where last.ge.5"),
            ("&where=last.gt.five", "where last.gt.five"),
            ("&sort_by=rank.up", "sort_by rank.up"),
            ("&sort_by=market_cap", "sort_by market_cap"),
        ] {
            let reply = read(words);
            assert_eq!(reply.status, 400, "{words}");
            let reason = body(&reply)["reason"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            assert!(reason.contains(said), "{words}: {reason}");
        }
    }

    /// A plugin product's read takes `where` and `sort_by` over its own number
    /// columns, as the screener's over its figures, and sends neither to the plugin.
    #[test]
    fn a_plugin_products_read_filters_and_sorts_on_its_own_columns() {
        use arrow::array::{AsArray, Float64Array, Int64Array, StringArray};
        use arrow::datatypes::{DataType, Field, Int64Type, Schema};
        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("score", DataType::Float64, false),
            Field::new("rank", DataType::Int64, true),
            Field::new("name", DataType::Utf8, false),
            Field::new("knowable_utc", DataType::Int64, false),
        ]));
        let product =
            DataProduct::register("toy-screen.scores", "Scores.", &[], schema.clone()).unwrap();
        let ts = [T0, T0 + 1, T0 + 2, T0 + 3];
        let rows = RecordBatch::try_new(
            schema,
            vec![
                std::sync::Arc::new(Int64Array::from_iter_values(ts)),
                std::sync::Arc::new(Float64Array::from(vec![2.0, 0.5, 3.0, 1.5])),
                std::sync::Arc::new(Int64Array::from(vec![Some(3), Some(1), None, Some(2)])),
                std::sync::Arc::new(StringArray::from(vec!["a", "b", "c", "d"])),
                std::sync::Arc::new(Int64Array::from_iter_values(ts.map(|t| t + 1))),
            ],
        )
        .unwrap();
        let path = |words: &str| {
            format!(
                "/get/toy-screen.scores?symbols=index:$TOY&from={T0}&to={}{words}",
                T0 + 10
            )
        };
        let served = |words: &str| -> Vec<i64> {
            let reply = heat_read(rows.clone(), &path(words));
            assert_eq!(reply.status, 200, "{words}: {}", body(&reply));
            let got = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
            let ts = got.column_by_name("ts_utc").unwrap();
            ts.as_primitive::<Int64Type>().values().to_vec()
        };
        assert_eq!(served(""), ts);
        assert_eq!(
            served("&where=score.gt.1&sort_by=rank.asc"),
            [T0 + 3, T0, T0 + 2]
        );
        assert_eq!(
            served("&where=score.gt.1,score.lt.2.5&sort_by=rank.desc"),
            [T0, T0 + 3]
        );
        let query = path("&where=score.gt.1&sort_by=rank");
        let (ask, _) = parse_own(product, query.split_once('?').unwrap().1, NOW).unwrap();
        assert!(ask.words.is_empty(), "{:?}", ask.words);
        for (words, said) in [
            (
                "&where=name.gt.1",
                "where name.gt.1: <figure>.gt.<n> or <figure>.lt.<n>, a figure one of ts_utc score rank",
            ),
            (
                "&sort_by=name",
                "sort_by name: a figure (ts_utc score rank)",
            ),
            (
                "&sort_by=symbol",
                "sort_by symbol: a figure (ts_utc score rank)",
            ),
        ] {
            let reply = heat_read(rows.clone(), &path(words));
            assert_eq!(reply.status, 400, "{words}");
            let reason = body(&reply)["reason"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            assert!(reason.contains(said), "{words}: {reason}");
        }
    }

    /// Each answer's `ts_utc`, 200 asserted.
    fn stamps(reply: &Reply) -> Vec<i64> {
        use arrow::array::AsArray;
        use arrow::datatypes::Int64Type;
        assert_eq!(reply.status, 200, "{}", body(reply));
        let got = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
        let ts = got.column_by_name("ts_utc").unwrap();
        ts.as_primitive::<Int64Type>().values().to_vec()
    }

    /// `min_size` keeps rows by size, then `where` and `sort_by` screen what it kept, a
    /// Decimal128 column among them.
    #[test]
    fn a_sized_plugin_read_is_screened() {
        let rows = prints_of(
            "screen-sized",
            &[
                (T0 * 1000, 101 * 10_000_000_000, 3.0, 1),
                ((T0 + 1) * 1000, 99 * 10_000_000_000, 5.0, 1),
                ((T0 + 2) * 1000, 102 * 10_000_000_000, 1.0, 1),
                ((T0 + 3) * 1000, 103 * 10_000_000_000, 2.0, -1),
            ],
        );
        let read = |words: &str| {
            heat_read(
                rows.clone(),
                &format!(
                    "/get/toy-heat.screen-sized?symbols=index:$TOY&from={T0}&min_size=2{words}"
                ),
            )
        };
        assert_eq!(stamps(&read("")), [T0, T0 + 1, T0 + 3]);
        assert_eq!(
            stamps(&read("&where=price.gt.100&sort_by=size.desc")),
            [T0, T0 + 3]
        );
        assert_eq!(stamps(&read("&where=side.gt.0")), [T0, T0 + 1]);
    }

    /// `store_only` serves a written product's kept rows screened.
    #[test]
    fn a_store_only_plugin_read_is_screened() {
        use arrow::datatypes::{DataType, Field, Schema};
        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("score", DataType::Float64, false),
            Field::new("rank", DataType::Int64, true),
            Field::new("knowable_utc", DataType::Int64, false),
        ]));
        let kept = DataProduct::register("toy-screen.kept", "Kept scores.", &[], schema).unwrap();
        let state = tempfile::tempdir().unwrap();
        let (g, policy) = parse_own(kept, "symbols=index:$TOY", NOW).unwrap();
        let unit = taji_trading::hub::unit(&g, g.symbols.first(), &policy).unwrap();
        let read = taji_host::ReadAsk {
            product: kept.wire().to_string(),
            class: unit.class.wire().to_string(),
            asked: unit.symbol(),
            words: unit.words.clone(),
        };
        let row = |ts: i64, score: f64, rank: Option<i64>| json!({"ts_utc": ts, "score": score, "rank": rank, "knowable_utc": ts + 1});
        let rows = [
            row(T0, 2.0, Some(3)),
            row(T0 + 1, 0.5, Some(1)),
            row(T0 + 2, 3.0, None),
            row(T0 + 3, 1.5, Some(2)),
        ];
        crate::written::served::keep(state.path(), &read.into(), &rows);
        let reply = |words: &str| {
            product(
                kept,
                &format!("symbols=index:$TOY&store_only=1{words}"),
                &streaming(unasked()),
                NOW,
                Some(state.path()),
            )
        };
        assert_eq!(stamps(&reply("")), [T0, T0 + 1, T0 + 2, T0 + 3]);
        assert_eq!(
            stamps(&reply("&where=score.gt.1&sort_by=rank.desc")),
            [T0, T0 + 3, T0 + 2]
        );
    }

    /// A fold's rows, on its product's columns, are screened on its folded values.
    #[test]
    fn a_folded_plugin_read_is_screened() {
        let rows = prints_of(
            "screen-fold",
            &[
                (T0 * 1000, 100 * 10_000_000_000, 1.0, 1),
                ((T0 + 1) * 1000, 100 * 10_000_000_000, 2.0, 1),
                ((T0 + 70) * 1000, 100 * 10_000_000_000, 5.0, 1),
                ((T0 + 130) * 1000, 100 * 10_000_000_000, 1.0, 1),
            ],
        );
        let read = |words: &str| {
            heat_read(
                rows.clone(),
                &format!(
                    "/get/toy-heat.screen-fold?symbols=index:$TOY&from={T0}&to={}&every=60{words}",
                    T0 + 180
                ),
            )
        };
        assert_eq!(stamps(&read("")), [T0, T0 + 60, T0 + 120]);
        assert_eq!(stamps(&read("&where=size.gt.2")), [T0, T0 + 60]);
        assert_eq!(stamps(&read("&sort_by=size.desc")), [T0 + 60, T0, T0 + 120]);
    }

    /// A read the hub clamps pages on by a cursor, whose pages take no other word: a
    /// screen over it is 422, never one page screened and the rest not.
    #[test]
    fn a_paged_plugin_read_refuses_a_screen() {
        let rows = deltas_of(
            "screen-paged",
            &[(T0, Some(1.0)), (T0 + 1, Some(2.0)), (T0 + 2, Some(3.0))],
        );
        let path = |words: &str| {
            format!("/get/toy-heat.screen-paged?symbols=index:$TOY&from={T0}&limit=2{words}")
        };
        let paged = heat_read(rows.clone(), &path(""));
        assert_eq!(paged.status, 200, "{}", body(&paged));
        let batch = taji_brokerage::read::decode_ipc(&paged.body).unwrap();
        assert!(batch.schema().metadata().contains_key("cursor"));
        let refused = heat_read(rows, &path("&where=delta.gt.1"));
        assert_eq!(refused.status, 422, "{}", body(&refused));
        assert_eq!(
            body(&refused)["reason"],
            "too many rows to filter or sort; narrow from/to"
        );
    }

    /// The singular word is 400 on every product, `/held` and the options
    /// reads.
    #[test]
    fn symbol_is_refused_on_every_read() {
        let singular = "symbol";
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let said = |path: &str| {
            intercept(
                &get(path),
                &store,
                &plane_of(taji_trading::hub::Local),
                NOW,
                &|_| None,
            )
            .unwrap_or_else(|| panic!("{path} is no data route"))
            .status
        };
        for product in DataProduct::ALL {
            let path = format!(
                "/get/{}?class=equity&{singular}=AAPL&from=1&to=2",
                product.wire()
            );
            assert_eq!(said(&path), 400, "{path}");
        }
        assert_eq!(said(&format!("/held?{singular}=AAPL")), 400);
        for (route, rest) in [
            ("payoff", ""),
            ("presets", "&width=1"),
            ("finder", "&expiry_from=2026-10-08&expiry_to=2026-10-31"),
            ("surface", ""),
        ] {
            let path = format!("/read/options/{route}?{singular}=SPY{rest}");
            let reply = super::super::options::intercept(
                &get(&path),
                &super::super::fixture::ChainPlane,
                super::super::fixture::CHAIN_AT,
            )
            .expect("an options route");
            assert_eq!(reply.status, 400, "{path}");
        }
    }

    /// `data-words.json` lists only words the wire parses back.
    #[test]
    fn every_listed_word_is_one_the_wire_takes() {
        let words = coverage::data_words();
        let list = |key: &str| -> Vec<String> {
            words[key]
                .as_array()
                .expect("a list")
                .iter()
                .map(|word| word.as_str().expect("a word").to_string())
                .collect()
        };
        assert!(
            list("session")
                .iter()
                .all(|w| EquitySession::of_wire(w).is_some())
        );
        assert!(
            list("class")
                .iter()
                .all(|w| InstrumentClass::of_wire(w).is_some())
        );
        assert!(
            list("timeframe")
                .iter()
                .all(|w| taji_types::Timeframe::from_word(w).is_some())
        );
        assert_eq!(list("timeframe").len(), 10);
        assert!(
            list("adjustment")
                .iter()
                .all(|w| { ADJUSTMENTS.iter().any(|a| adjustment_word(*a) == w) })
        );
        assert!(
            list("provider")
                .iter()
                .all(|w| provider_word(no_state(), w).is_ok())
        );
    }

    /// Each item names its kind, `class` is only for a read of no items, and
    /// a word the product does not take is refused; each product keeps
    /// today's range rules.
    #[test]
    fn a_product_query_takes_typed_items_and_only_its_words() {
        let _vendors = crate::wire::fixture::composed();
        let refused = |product, query: &str| {
            let reply = match product {
                DataProduct::Bars | DataProduct::Quotes | DataProduct::Trades => {
                    parse_list(product, query, NOW, no_state()).err()
                }
                _ => parse_product(product, query, NOW, no_state()).err(),
            }
            .expect("a refusal");
            let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
            (
                reply.status,
                body["reason"].as_str().unwrap_or_default().to_string(),
            )
        };
        let (status, said) = refused(DataProduct::Quotes, "symbols=AAPL");
        assert_eq!(status, 400);
        assert!(said.contains("equity:AAPL"), "{said}");
        let (status, said) = refused(DataProduct::Quotes, "class=stock&symbols=equity:AAPL");
        assert_eq!(status, 400);
        assert!(said.contains("class only without symbols"), "{said}");
        let (status, said) = refused(DataProduct::Quotes, "symbols=equity:AAPL&timeframe=D");
        assert_eq!(status, 400);
        assert!(said.contains("not timeframe"), "{said}");
        assert_eq!(
            refused(DataProduct::Quotes, "symbols=equity:AAPL&provider=x").0,
            400
        );
        let (_, said) = refused(DataProduct::Trades, "symbols=equity:AAPL&from=1&to=100000");
        assert!(said.contains("hour"), "{said}");
        assert_eq!(
            refused(DataProduct::Bars, "symbols=equity:AAPL&timeframe=D").0,
            400
        );
        assert_eq!(refused(DataProduct::Search, "class=equity").0, 400);
        for product in [DataProduct::Statistics, DataProduct::Imbalance] {
            let (status, said) = refused(product, "symbols=equity:AAPL");
            assert_eq!(status, 400);
            assert!(said.contains("needs from"), "{said}");
        }

        let (ask, policy) = parse_list(
            DataProduct::Quotes,
            "symbols=equity:aapl&provider=alpaca",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(texts(&ask.symbols), ["equity:AAPL"]);
        assert_eq!((ask.from, ask.limit), (None, None));
        let (tail, _) = parse_list(
            DataProduct::Quotes,
            "symbols=equity:A&limit=3&to=1000",
            NOW,
            no_state(),
        )
        .expect("a tail");
        assert_eq!((tail.from, tail.to, tail.limit), (None, 1000, Some(3)));
        assert!(!tail.words.contains_key("to"));
        assert_eq!(policy.provider, Some(taji_alpaca::provider()));
        assert!(!policy.refresh);
        let (_, policy) = parse_list(
            DataProduct::Quotes,
            "symbols=equity:A&refresh=1",
            NOW,
            no_state(),
        )
        .expect("ask");
        assert!(policy.refresh);
        assert_eq!(
            parse_list(
                DataProduct::Quotes,
                "symbols=equity:A&refresh=2",
                NOW,
                no_state()
            )
            .err()
            .map(|r| r.status),
            Some(400)
        );

        let (ask, _) = parse_product(
            DataProduct::Chains,
            "symbols=equity:SPY&expiry=2026-10-16",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(
            ask.words.get("expiry").map(String::as_str),
            Some("2026-10-16")
        );
        assert_eq!(ask.limit, None);
    }

    /// `parse_list` keeps as the ask's words exactly those of a product's
    /// that the kernel does not read itself ([`taji_plugin::READ_WORDS`]).
    #[test]
    fn a_list_reads_words_ride_unless_the_kernel_reads_them() {
        let value = |word: &str| match word {
            "symbols" => "equity:AAPL",
            "timeframe" => "1m",
            "from" => "1799999000",
            "to" => "1799999900",
            "session" => "regular",
            "adjustment" => "raw",
            "at" => "1799999950",
            _ => "1",
        };
        for product in [DataProduct::Bars, DataProduct::Quotes, DataProduct::Trades] {
            let takes = product.takes();
            let query: Vec<String> = takes.iter().map(|w| format!("{w}={}", value(w))).collect();
            let (ask, _) = parse_list(product, &query.join("&"), NOW, no_state())
                .unwrap_or_else(|r| panic!("{product:?}: {}", String::from_utf8_lossy(&r.body)));
            let own: Vec<&str> = (takes.iter().copied())
                .filter(|w| !taji_plugin::READ_WORDS.contains(w))
                .collect();
            let kept: Vec<&str> = ask.words.keys().map(String::as_str).collect();
            assert_eq!(kept, own, "{product:?}");
        }
    }

    /// Robinhood's words reach the ask the source reads them off.
    #[test]
    fn screener_and_fundamentals_take_robinhoods_words() {
        let (ask, _) = parse_product(
            DataProduct::Screener,
            "class=equity&scan=scan-9",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(ask.words.get("scan").map(String::as_str), Some("scan-9"));
        let (ask, _) = parse_product(
            DataProduct::Fundamentals,
            "symbols=equity:AAPL&kind=balance",
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(ask.words.get("kind").map(String::as_str), Some("balance"));
        assert_eq!(
            parse_product(
                DataProduct::Screener,
                "class=equity&kind=x",
                NOW,
                no_state()
            )
            .err()
            .map(|r| r.status),
            Some(400)
        );
    }

    /// A `fundamentals` get names one `FundamentalKind` word: none, or any
    /// other, is a 400 `bad_ask` before any provider is asked.
    #[test]
    fn fundamentals_need_a_kind_of_the_one_vocabulary() {
        for query in [
            "symbols=equity:AAPL",
            "symbols=equity:AAPL&kind=technicals",
            "symbols=equity:AAPL&kind=fundamentals",
        ] {
            let refused = parse_product(DataProduct::Fundamentals, query, NOW, no_state())
                .expect_err("a refusal");
            assert_eq!(refused.status, 400, "{query}");
            let body: Value = serde_json::from_slice(&refused.body).unwrap();
            assert_eq!(body["error"], "bad_ask", "{query}");
            assert_eq!(
                body["reason"],
                "kind: one of income balance cash_flow ratios analyst short_interest short_volume float"
            );
        }
        assert!(
            parse_product(
                DataProduct::Fundamentals,
                "symbols=equity:AAPL&kind=float",
                NOW,
                no_state()
            )
            .is_ok()
        );
    }

    /// A continuous or parent future is its own kind.
    #[test]
    fn a_continuous_or_parent_item_is_its_own_kind() {
        let _vendors = crate::wire::fixture::composed();
        let span = format!("from={}&to={NOW}", NOW - 60);
        let (ask, policy) = parse_list(
            DataProduct::Trades,
            &format!("provider=databento&symbols=continuous:ES.c.0&{span}"),
            NOW,
            no_state(),
        )
        .expect("the ask");
        assert_eq!(policy.provider, Some(taji_databento::provider()));
        assert_eq!(texts(&ask.symbols), ["continuous:ES.c.0"]);
        assert!(ask.words.is_empty(), "{:?}", ask.words);
        let bars = format!("symbols=continuous:ES.c.0&timeframe=1m&{span}");
        assert!(parse_bars(&bars, NOW).is_ok());
    }

    /// A parent's rows name no contract on bars, trades, quotes and depth (a
    /// parent read buys every contract's prints under the root, or drops
    /// every depth row), so they refuse it; statistics and imbalance name each
    /// contract.
    #[test]
    fn a_parent_is_refused_where_rows_name_no_contract() {
        let query = format!("symbols=parent:ES.FUT&from={}&to={NOW}", NOW - 60);
        for product in [
            DataProduct::Bars,
            DataProduct::Trades,
            DataProduct::Quotes,
            DataProduct::Depth,
        ] {
            let query = match product {
                DataProduct::Bars => format!("{query}&timeframe=1m"),
                _ => query.clone(),
            };
            let refused =
                parse_list(product, &query, NOW, no_state()).expect_err("a parent is refused");
            assert_eq!(refused.status, 400, "{product:?}");
            let body = String::from_utf8_lossy(&refused.body);
            assert!(
                body.contains("bad_ask") && body.contains("parent:ES.FUT"),
                "{body}"
            );
        }
        for product in [DataProduct::Statistics, DataProduct::Imbalance] {
            assert!(
                parse_list(product, &query, NOW, no_state()).is_ok(),
                "{product:?}"
            );
        }
    }

    /// A later rank's `get/instrument` is 400 at the parse, before any
    /// provider is asked: only the front contract trades.
    #[test]
    fn a_later_ranks_instrument_is_refused_unasked() {
        for item in ["continuous:NQ2!", "continuous:NQ.c.1"] {
            let refused = parse_product(
                DataProduct::Instrument,
                &format!("symbols={item}"),
                NOW,
                no_state(),
            )
            .expect_err("a later rank is refused");
            let body: Value = serde_json::from_slice(&refused.body).unwrap();
            assert_eq!(
                (refused.status, &body["error"], &body["reason"]),
                (
                    400,
                    &json!("bad_ask"),
                    &json!(format!(
                        "{item}: only the front contract trades; pick a dated contract"
                    ))
                ),
            );
        }
    }

    /// A continuous future's and a parent's `get/instrument` are asked: the
    /// first says the contract it trades as.
    #[test]
    fn a_continuous_instrument_is_asked() {
        for symbols in ["symbols=continuous:ES.c.0", "symbols=parent:ES.FUT"] {
            assert!(
                parse_product(DataProduct::Instrument, symbols, NOW, no_state()).is_ok(),
                "{symbols}"
            );
        }
    }

    /// A `from`/`to` date is the New York session date, `to` taking the whole
    /// day: a daily bar's stamp is its date's UTC midnight, an intraday one's
    /// day starts at New York's.
    #[test]
    fn a_bars_range_takes_session_dates() {
        const JUN_3_2024_UTC: i64 = 1_717_372_800;
        const JUN_3_2024_ET: i64 = JUN_3_2024_UTC + 4 * 3_600;
        const DAY: i64 = 86_400;
        let query = |tf: &str, from: &str, to: &str| {
            format!("symbols=equity:AAPL&timeframe={tf}&from={from}&to={to}")
        };
        for (tf, start) in [("D", JUN_3_2024_UTC), ("1m", JUN_3_2024_ET)] {
            let (ask, _) = parse_list(
                DataProduct::Bars,
                &query(tf, "2024-06-03", "2024-06-04"),
                NOW,
                no_state(),
            )
            .expect("the ask");
            assert_eq!((ask.from, ask.to), (Some(start), start + 2 * DAY), "{tf}");
            let g = span_of(&query(tf, "2024-06-03", "2024-06-03")).expect("the ask");
            assert_eq!((g.from, g.to), (Some(start), start + DAY), "{tf}");
        }
        let seconds = query("D", &JUN_3_2024_UTC.to_string(), "2024-06-03");
        assert_eq!(
            span_of(&seconds).ok().map(|g| (g.from, g.to)),
            Some((Some(JUN_3_2024_UTC), JUN_3_2024_UTC + DAY))
        );
        let bad = parse_bars(&query("D", "2024-13-01", "2024-06-03"), NOW).expect_err("a refusal");
        assert_eq!(bad.status, 400);
    }

    /// Databento's continuous roll rule is lower case (`ES.c.0`) and its
    /// symbology is case-sensitive: a continuous item keeps its case, on a
    /// read and on a fetch; a dated future is upper-cased.
    #[test]
    fn a_continuous_item_keeps_its_case() {
        let query = |item: &str| format!("symbols={item}&from={}&to={NOW}", NOW - 60);
        for (product, item, shown) in [
            (
                DataProduct::Trades,
                "continuous:ES.c.0",
                "continuous:ES.c.0",
            ),
            (DataProduct::Statistics, "parent:es.fut", "parent:ES.FUT"),
            (DataProduct::Trades, "future:esz26", "future:ESZ26"),
        ] {
            let (ask, _) = parse_list(product, &query(item), NOW, no_state()).expect("the ask");
            assert_eq!(texts(&ask.symbols), [shown]);
        }
        let body = |item: &str| {
            format!(
                r#"{{"desk_id":"d","symbols":"{item}","timeframe":"1m","from":{},"adjustment":"raw"}}"#,
                NOW - 3_600
            )
        };
        let fetch = parse_fetch(
            &fetching(body("continuous:ES.c.0").as_bytes()).unwrap(),
            NOW,
        )
        .expect("the fetch");
        assert_eq!(fetch.request.item.to_string(), "continuous:ES.c.0");
        let fetch = parse_fetch(&fetching(body("future:esz26").as_bytes()).unwrap(), NOW)
            .expect("the fetch");
        assert_eq!(fetch.request.item.to_string(), "future:ESZ26");
    }

    /// A plane whose one feed, or refusal, is handed out once.
    struct Streaming(
        std::sync::Mutex<Option<Result<Feed, ReadError>>>,
        std::sync::Mutex<Option<StreamAsk>>,
        std::sync::Mutex<Option<Policy>>,
    );

    #[async_trait::async_trait]
    impl HistoryPlane for Streaming {
        fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
            *self.1.lock().expect("the ask") = Some(ask.clone());
            *self.2.lock().expect("the policy") = Some(*policy);
            self.0.lock().expect("the hold").take().expect("one ask")
        }
    }

    /// A feed of `product` on AAPL off `provider`, fed by the sender.
    fn fed(product: DataProduct, provider: ProviderId) -> (TickTx, Feed) {
        Feed::fed(
            product,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            provider,
        )
    }

    /// A refusal no live read here reaches the hub for.
    fn unasked() -> Result<Feed, ReadError> {
        Err(ReadError::Vendor {
            tried: Vec::new(),
            provider: taji_tradestation::provider(),
            reason: "unasked".into(),
        })
    }

    fn streaming(held: Result<Feed, ReadError>) -> Streaming {
        Streaming(
            std::sync::Mutex::new(Some(held)),
            std::sync::Mutex::new(None),
            std::sync::Mutex::new(None),
        )
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("JSON")
    }

    fn quote_tick(ts_init: i64) -> taji_brokerage::QuoteTick {
        taji_brokerage::QuoteTick {
            volume: None,
            day: None,
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            provider: taji_tradestation::provider(),
            bid_price: None,
            ask_price: Some(rust_decimal::Decimal::new(2136, 1)),
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init,
            delayed: Some(false),
            halted: None,
            session: None,
        }
    }

    fn trade_tick(ts_event: i64) -> taji_brokerage::TradeTick {
        taji_brokerage::TradeTick {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            provider: taji_tradestation::provider(),
            price: rust_decimal::Decimal::new(2135, 1),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(ts_event),
            ts_init: ts_event,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }
    }

    /// A live quotes answer's rows and its metadata.
    fn quoted(
        reply: &Reply,
    ) -> (
        Vec<taji_brokerage::read::QuoteRow>,
        BTreeMap<String, String>,
    ) {
        assert_eq!(
            (reply.status, reply.content_type),
            (200, ARROW),
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        let rows = (0..batch.num_rows())
            .map(|i| taji_brokerage::read::QuoteRow::of(&batch, i).expect("a quotes row"))
            .collect();
        let said = batch.schema().metadata().clone().into_iter().collect();
        (rows, said)
    }

    /// A frame's trade, sent before its quote, rides in its quote's row along
    /// a `limit=1` quotes read; the next frame's does not.
    #[test]
    fn a_quotes_live_read_keeps_the_frames_trade() {
        let (tx, ticks) = fed(DataProduct::Quotes, taji_tradestation::provider());
        for n in 0..2 {
            tx.send(TickEvent::Trade(trade_tick(n))).expect("held");
            tx.send(TickEvent::Quote(quote_tick(n))).expect("held");
        }
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL&hold=60000&session=24h",
            &streaming(Ok(ticks)),
        );
        let (rows, _) = quoted(&reply);
        let first = taji_brokerage::read::QuoteRow::of_ticks(
            "AAPL",
            Some(taji_tradestation::provider()),
            Some(&quote_tick(0)),
            Some(&trade_tick(0)),
        );
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (
                rows[0].ask,
                rows[0].last,
                rows[0].last_ts,
                &rows[0].last_conditions
            ),
            (first.ask, first.last, first.last_ts, &first.last_conditions)
        );
    }

    /// An index streams trades only: a `limit=1` quotes read answers at its
    /// first trade, not at the bound.
    #[test]
    fn a_trades_only_quotes_read_answers_at_its_first_trade() {
        let (tx, ticks) = fed(DataProduct::Quotes, taji_tradestation::provider());
        for n in 0..2 {
            tx.send(TickEvent::Trade(trade_tick(n))).expect("held");
        }
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL&hold=2000&session=24h",
            &streaming(Ok(ticks)),
        );
        let (rows, _) = quoted(&reply);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (rows[0].ask, rows[0].last, rows[0].last_ts),
            (None, Some(trade_tick(0).price), Some(0))
        );
    }

    /// `live` answers at `limit` frames (1 for a quote) or at `ms` (every
    /// print so far), stamped `source: live`, one Arrow batch on the
    /// product's schema: a quote row on `quotes_schema`, prints on the trades
    /// schema; nothing before the bound is no rows.
    #[test]
    fn a_live_read_answers_at_its_limit_or_its_bound() {
        let (tx, ticks) = fed(DataProduct::Quotes, taji_tradestation::provider());
        for n in 0..3 {
            tx.send(TickEvent::Quote(quote_tick(n))).expect("held");
        }
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:aapl&hold=60000&session=24h",
            &streaming(Ok(ticks)),
        );
        let (rows, said) = quoted(&reply);
        assert_eq!(
            (rows.len(), rows[0].ask, rows[0].ts_init, rows[0].provider),
            (
                1,
                quote_tick(0).ask_price,
                0,
                Some(taji_tradestation::provider())
            )
        );
        assert_eq!(
            (&*said["provider"], &*said["source"]),
            ("tradestation", r#"{"equity:AAPL":"live"}"#)
        );

        let (tx, ticks) = fed(DataProduct::Trades, taji_tradestation::provider());
        for at in [1, 2] {
            tx.send(TickEvent::Trade(trade_tick(at))).expect("held");
        }
        let reply = live(
            DataProduct::Trades,
            "symbols=equity:AAPL&hold=100&session=24h",
            &streaming(Ok(ticks)),
        );
        assert_eq!(reply.content_type, ARROW);
        let prints = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        assert_eq!(
            prints.schema().fields(),
            taji_brokerage::read::trades_schema().fields()
        );
        assert_eq!(
            taji_brokerage::read::trades_batch(&[trade_tick(1), trade_tick(2)]).columns(),
            prints.columns()
        );
        let said = prints.schema().metadata().clone();
        assert_eq!(
            (&*said["provider"], &*said["source"]),
            ("tradestation", r#"{"equity:AAPL":"live"}"#)
        );
        assert!(!said.contains_key("lapsed"), "{said:?}");

        let (_tx, ticks) = fed(DataProduct::Quotes, taji_tradestation::provider());
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL&hold=100&session=24h",
            &streaming(Ok(ticks)),
        );
        assert!(quoted(&reply).0.is_empty());

        let (tx, ticks) = fed(DataProduct::Quotes, taji_tradestation::provider());
        drop(tx);
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL&hold=60000&session=24h",
            &streaming(Ok(ticks)),
        );
        assert_eq!(quoted(&reply).1["lapsed"], "the upstream ended");
    }

    /// One symbol's lapse ends that symbol alone: the list's read goes on to
    /// its limit.
    #[test]
    fn one_symbols_lapse_ends_that_symbol_alone() {
        let (aapl, feed) = fed(DataProduct::Quotes, taji_tradestation::provider());
        let (msft, other) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:MSFT"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        msft.send(TickEvent::Lapsed("tradestation ended MSFT: FAILED".into()))
            .expect("held");
        let later = std::thread::spawn(move || {
            taji_types::testing::until("MSFT's lapse read", || msft.queued() == 0);
            for n in 0..2 {
                // A read that ended at the lapse dropped the feed.
                let _ = aapl.send(TickEvent::Quote(quote_tick(n)));
            }
            aapl
        });
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL,equity:MSFT&hold=5000&limit=2&session=24h",
            &streaming(Ok(feed.and(other))),
        );
        let _aapl = later.join().expect("sent");
        let (rows, said) = quoted(&reply);
        assert_eq!(
            (rows.len(), &*said["lapsed"]),
            (2, "equity:MSFT: tradestation ended MSFT: FAILED")
        );
    }

    /// A conflating product's live read over several symbols is one frame per
    /// symbol by default: it answers both books, not at the first.
    #[test]
    fn a_depth_live_read_over_two_symbols_answers_each_book() {
        use arrow::array::AsArray;
        use taji_brokerage::reference::depth;
        let frame = |symbol: &str| {
            TickEvent::Batch(
                depth::to_batch(&[depth::Row {
                    symbol: symbol.into(),
                    ts_event: 1,
                    ts_init: 1,
                    level: 0,
                    count: None,
                    ..Default::default()
                }])
                .expect("a depth row"),
            )
        };
        let (aapl, feed) = Feed::fed(
            DataProduct::Depth,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        let (msft, other) = Feed::fed(
            DataProduct::Depth,
            &crate::it("equity:MSFT"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        aapl.send(frame("AAPL")).expect("held");
        msft.send(frame("MSFT")).expect("held");
        let reply = live(
            DataProduct::Depth,
            "symbols=equity:AAPL,equity:MSFT&hold=5000&session=24h",
            &streaming(Ok(feed.and(other))),
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let book = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        let mut symbols: Vec<String> = book
            .column_by_name("symbol")
            .expect("symbol")
            .as_string::<i32>()
            .iter()
            .map(|s| s.unwrap_or_default().to_string())
            .collect();
        symbols.sort();
        assert_eq!(symbols, ["AAPL", "MSFT"]);
    }

    /// AAPL's book, each side best first: bids 100.04, 100.01, 99.96 and asks
    /// 100.06, 100.11, 100.12 at sizes 1, 2, 4 and 8, 16, 32.
    fn aapl_book() -> RecordBatch {
        aapl_book_at(1)
    }

    /// [`aapl_book`] as of `ts_init`.
    fn aapl_book_at(ts_init: i64) -> RecordBatch {
        use taji_brokerage::reference::depth;
        let dec = |hundredths| Decimal::new(hundredths, 2);
        let level = |side: &str, level, price, size| depth::Row {
            symbol: "AAPL".into(),
            ts_event: ts_init,
            ts_init,
            side: Some(side.into()),
            level,
            price: Some(dec(price)),
            size: Some(Decimal::from(size)),
            count: None,
            ..Default::default()
        };
        depth::to_batch(&[
            level("bid", 0, 10004, 1),
            level("bid", 1, 10001, 2),
            level("bid", 2, 9996, 4),
            level("ask", 0, 10006, 8),
            level("ask", 1, 10011, 16),
            level("ask", 2, 10012, 32),
        ])
        .expect("a book")
    }

    /// A depth batch's `(side, price, size, step)` rows.
    fn book_rows(book: &RecordBatch) -> Vec<(String, Decimal, Decimal, Option<Decimal>)> {
        use arrow::array::{Decimal128Array, StringArray};
        use taji_brokerage::read::dec_at;
        let col = |name: &str| book.column_by_name(name).expect(name);
        let side = col("side").as_any().downcast_ref::<StringArray>().unwrap();
        let [price, size, step] = ["price", "size", "step"].map(|name| {
            col(name)
                .as_any()
                .downcast_ref::<Decimal128Array>()
                .unwrap()
        });
        (0..book.num_rows())
            .map(|i| {
                (
                    side.value(i).to_string(),
                    dec_at(price, i).unwrap(),
                    dec_at(size, i).unwrap(),
                    dec_at(step, i),
                )
            })
            .collect()
    }

    /// A depth live read with `words`, its book decoded.
    fn depth_read(words: &str) -> Reply {
        let (tx, feed) = fed(DataProduct::Depth, taji_tradestation::provider());
        tx.send(TickEvent::Batch(aapl_book())).expect("held");
        live(
            DataProduct::Depth,
            &format!("symbols=equity:AAPL&hold=5000&session=24h&{words}"),
            &streaming(Ok(feed)),
        )
    }

    /// `ticks=5` sums a book onto rows of five ticks, a row's `step` its width.
    #[test]
    fn a_depth_live_read_with_ticks_folds_the_book() {
        let reply = depth_read("ticks=5");
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = book_rows(&taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow"));
        let (step, dec) = (Some(Decimal::new(5, 2)), |hundredths| {
            Decimal::new(hundredths, 2)
        });
        let row =
            |side: &str, price, size| (side.to_string(), dec(price), Decimal::from(size), step);
        assert_eq!(
            rows,
            [
                row("bid", 10000, 3),
                row("bid", 9995, 4),
                row("ask", 10005, 8),
                row("ask", 10010, 48),
            ]
        );
    }

    /// `levels` with no `ticks` keeps the first rows a side as sent.
    #[test]
    fn a_depth_live_read_with_levels_keeps_that_many_rows_a_side() {
        let reply = depth_read("levels=2");
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = book_rows(&taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow"));
        let prices: Vec<(&str, Decimal)> = rows.iter().map(|r| (r.0.as_str(), r.1)).collect();
        let dec = |hundredths| Decimal::new(hundredths, 2);
        assert_eq!(
            prices,
            [
                ("bid", dec(10004)),
                ("bid", dec(10001)),
                ("ask", dec(10006)),
                ("ask", dec(10011)),
            ]
        );
        assert!(
            rows.iter().all(|r| r.3.is_none()),
            "an unfolded book has no step"
        );
    }

    /// A tape read folds and cuts its own frames, pulled rows and peaks kept: the read's fold stands aside.
    #[test]
    fn a_depth_tape_read_is_not_folded_again() {
        let asked = Words::new("symbols=crypto:BTC/USD&tape=1s&ticks=1&levels=5");
        assert!(
            DepthFold::asked(DataProduct::Depth, &asked)
                .expect("asked")
                .is_none()
        );
    }

    /// A stored depth answer folds by symbol, its metadata kept.
    #[test]
    fn a_depth_answer_folds_by_symbol_and_keeps_its_metadata() {
        let item = crate::it("equity:AAPL");
        let asked = Words::new("symbols=equity:AAPL&ticks=5");
        let fold = DepthFold::asked(DataProduct::Depth, &asked)
            .expect("asked")
            .expect("a fold");
        let schema = std::sync::Arc::new(
            aapl_book()
                .schema()
                .as_ref()
                .clone()
                .with_metadata([("provider".to_string(), "kept".to_string())]),
        );
        let held = aapl_book().with_schema(schema).expect("the same columns");
        let reply = fold_reply(
            Reply {
                status: 200,
                content_type: ARROW,
                body: taji_brokerage::read::encode_ipc(&held),
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            },
            &[item],
            fold,
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let book = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        assert_eq!(book_rows(&book).len(), 4);
        assert_eq!(
            book.schema().metadata().get("provider").map(String::as_str),
            Some("kept")
        );
    }

    /// A stored span's snapshots are books apart: two of one symbol with a level at one price
    /// fold to a row each, not one summed row.
    #[test]
    fn a_stored_span_folds_each_snapshot_apart() {
        let asked = Words::new("symbols=equity:AAPL&ticks=5");
        let fold = DepthFold::asked(DataProduct::Depth, &asked)
            .expect("asked")
            .expect("a fold");
        let (first, second) = (aapl_book_at(1), aapl_book_at(2));
        let span = arrow::compute::concat_batches(&first.schema(), &[first, second]).unwrap();
        let reply = fold_reply(
            Reply {
                status: 200,
                content_type: ARROW,
                body: taji_brokerage::read::encode_ipc(&span),
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            },
            &[crate::it("equity:AAPL")],
            fold,
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = book_rows(&taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow"));
        let sizes: Vec<_> = rows.iter().map(|r| r.2).collect();
        let one = [3, 4, 8, 48].map(Decimal::from);
        assert_eq!(sizes, [one, one].concat());
    }

    /// A stored depth `rows` folded at `ticks=5`, as a reply's book rows.
    fn folded_rows(rows: &[taji_brokerage::reference::depth::Row]) -> Vec<(Decimal, Decimal)> {
        let fold = DepthFold::asked(
            DataProduct::Depth,
            &Words::new("symbols=equity:AAPL&ticks=5"),
        )
        .expect("asked")
        .expect("a fold");
        let reply = fold_reply(
            Reply {
                status: 200,
                content_type: ARROW,
                body: taji_brokerage::read::encode_ipc(
                    &taji_brokerage::reference::depth::to_batch(rows).expect("rows"),
                ),
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            },
            &[crate::it("equity:AAPL")],
            fold,
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let book = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        book_rows(&book).iter().map(|r| (r.1, r.2)).collect()
    }

    /// Two records of one packet share `ts_init` and each states a bid at level 0: a repeated
    /// (side, level) starts a book, so their sizes are not summed.
    #[test]
    fn records_of_one_packet_are_books_apart() {
        use taji_brokerage::reference::depth::Row;
        let bid = |ts_event| Row {
            symbol: "AAPL".into(),
            ts_event,
            ts_init: 7,
            side: Some("bid".into()),
            level: 0,
            price: Some(Decimal::new(500_000, 2)),
            size: Some(Decimal::from(3)),
            count: None,
            ..Default::default()
        };
        let [same, other] = [[bid(5), bid(5)], [bid(5), bid(6)]].map(|rows| folded_rows(&rows));
        let one = (Decimal::new(500_000, 2), Decimal::from(3));
        assert_eq!(same, [one, one]);
        assert_eq!(other, [one, one]);
    }

    /// A book's rows may each carry their own `ts_event`: they stay one book.
    #[test]
    fn rows_of_one_book_with_their_own_event_times_fold_together() {
        use taji_brokerage::reference::depth::Row;
        let bid = |level, ts_event, price| Row {
            symbol: "AAPL".into(),
            ts_event,
            ts_init: 7,
            side: Some("bid".into()),
            level,
            price: Some(Decimal::new(price, 2)),
            size: Some(Decimal::from(3)),
            count: None,
            ..Default::default()
        };
        let rows = folded_rows(&[bid(0, 1, 10004), bid(1, 2, 10001)]);
        assert_eq!(rows, [(Decimal::new(10000, 2), Decimal::from(6))]);
    }

    /// A plane answering depth with `book`, cut at `clamp` rows (the part clamped) or the ask's `limit`.
    struct Books {
        book: RecordBatch,
        clamp: usize,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Books {
        async fn get(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, Miss>, ReadError> {
            let item = ask.symbols[0].clone();
            let cut = self.clamp.min(ask.limit.unwrap_or(usize::MAX));
            let rows = self.book.slice(0, self.book.num_rows().min(cut));
            Ok(Ok(Answer {
                product: DataProduct::Depth,
                parts: vec![Part {
                    tried: Vec::new(),
                    class: item.class(),
                    symbol: Some(item),
                    provider: Some(taji_tradestation::provider()),
                    source: taji_brokerage::Source::Vendor,
                    fetched_at_utc: Some(NOW),
                    through_utc: Some(NOW),
                    count: rows.num_rows(),
                    clamped: rows.num_rows() < self.book.num_rows(),
                    rows: Rows::Batch(rows),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            }))
        }
    }

    /// `limit` counts the folded rows served: the fold sees every raw row first.
    #[test]
    fn a_folded_stored_read_limits_the_folded_rows() {
        let plane = Books {
            book: aapl_book(),
            clamp: usize::MAX,
        };
        let reply = product(
            DataProduct::Depth,
            "symbols=equity:AAPL&from=1799990000&ticks=5&limit=2",
            &plane,
            NOW,
            None,
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = book_rows(&taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow"));
        let sizes: Vec<_> = rows.iter().map(|r| r.2).collect();
        assert_eq!(sizes, [3, 4].map(Decimal::from));
    }

    /// A fold needs every row: a read the hub clamps is refused, never paged unfolded.
    #[test]
    fn a_folded_stored_read_the_hub_clamps_is_refused_not_paged() {
        let plane = Books {
            book: aapl_book(),
            clamp: 3,
        };
        let reply = product(
            DataProduct::Depth,
            "symbols=equity:AAPL&from=1799990000&ticks=5",
            &plane,
            NOW,
            None,
        );
        assert_eq!(
            reply.status,
            422,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        assert_eq!(body(&reply)["error"], "too_many_rows");
    }

    /// A word out of range is refused naming it, its range and what was said, on a held read
    /// and on a stored one, before any provider is asked.
    #[test]
    fn a_depth_read_refuses_ticks_and_levels_out_of_range() {
        for (word, raw) in [
            ("ticks", "0"),
            ("ticks", "1001"),
            ("levels", "0"),
            ("levels", "x"),
        ] {
            let sentence = format!("{word} is a whole number 1 to 1000: not {raw}");
            let held = depth_read(&format!("{word}={raw}"));
            let stored = product(
                DataProduct::Depth,
                &format!("symbols=equity:AAPL&from=1799990000&{word}={raw}"),
                &streaming(unasked()),
                NOW,
                None,
            );
            for reply in [held, stored] {
                assert_eq!(reply.status, 400, "{word}={raw}");
                let said = body(&reply);
                assert_eq!(said["error"], "bad_ask", "{said}");
                assert_eq!(said["reason"], json!(sentence), "{said}");
            }
        }
    }

    /// `by_order=1` on a live book asks the hub for one built order by order; `0` or no word
    /// asks none; another value, or the word on a stored read, is refused before any provider.
    #[test]
    fn a_live_depth_read_carries_by_order_to_the_hub() {
        let asked = |words: &str| {
            let (tx, feed) = fed(DataProduct::Depth, taji_tradestation::provider());
            tx.send(TickEvent::Batch(aapl_book())).expect("held");
            let held = streaming(Ok(feed));
            let query = format!("symbols=equity:AAPL&hold=5000&session=24h{words}");
            assert_eq!(
                live(DataProduct::Depth, &query, &held).status,
                200,
                "{words}"
            );
            let policy = held.2.lock().expect("the policy").expect("asked");
            policy.by_order
        };
        assert!(asked("&by_order=1"));
        assert!(!asked("&by_order=0"));
        assert!(!asked(""));
        let refused = [
            (depth_read("by_order=yes"), "by_order is 0 or 1: not yes"),
            (
                product(
                    DataProduct::Depth,
                    "symbols=equity:AAPL&from=1799990000&by_order=1",
                    &streaming(unasked()),
                    NOW,
                    None,
                ),
                "by_order: a live book's word, read with hold",
            ),
        ];
        for (reply, sentence) in refused {
            assert_eq!(reply.status, 400, "{sentence}");
            assert_eq!(body(&reply)["reason"], json!(sentence));
        }
    }

    /// `extended` is a sliced plugin stream's word: a hold read and a stored read refuse it,
    /// and a value but 0 or 1 is refused as such.
    #[test]
    fn a_hold_read_refuses_extended() {
        let word = "extended: a plugin's sliced depth stream's word, with every and ticks";
        let refused = [
            (depth_read("extended=1&ticks=1"), word),
            (depth_read("extended=0"), word),
            (
                product(
                    DataProduct::Depth,
                    "symbols=equity:AAPL&from=1799990000&extended=1",
                    &streaming(unasked()),
                    NOW,
                    None,
                ),
                "get/depth takes class, provider, refresh, wait, hold (with session on quotes and trades), symbols, from, to, limit, at, ticks, levels, tape; not extended",
            ),
            (depth_read("extended=yes"), "extended is 0 or 1: not yes"),
            (
                depth_read("kept=1"),
                "get/depth with hold takes provider, symbols, from, limit, session, ticks, levels, by_order, extended, composite; not kept",
            ),
        ];
        for (reply, sentence) in refused {
            assert_eq!(reply.status, 400, "{sentence}");
            assert_eq!(body(&reply)["reason"], json!(sentence));
        }
    }

    /// `composite=1` on a live book asks the hub for every provider's book summed, answered as
    /// `composite`'s with no scope; `0` or no word asks none. Each word it cannot join is refused
    /// before any provider.
    #[test]
    fn a_live_depth_read_carries_composite_to_the_hub() {
        let asked = |words: &str| {
            let (tx, feed) = fed(DataProduct::Depth, ProviderId::COMPOSITE);
            tx.send(TickEvent::Batch(aapl_book())).expect("held");
            let held = streaming(Ok(feed));
            let query = format!("symbols=equity:AAPL&hold=5000&session=24h{words}");
            let reply = live(DataProduct::Depth, &query, &held);
            assert_eq!(reply.status, 200, "{words}");
            let rows = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
            let meta = rows.schema().metadata().clone();
            assert_eq!(meta.get("provider").map(String::as_str), Some("composite"));
            assert_eq!(meta.get(read_meta::SCOPE), None);
            let policy = held.2.lock().expect("the policy").expect("asked");
            policy.composite
        };
        assert!(asked("&composite=1"));
        assert!(!asked("&composite=0"));
        assert!(!asked(""));
        let refused = [
            (depth_read("composite=yes"), "composite is 0 or 1: not yes"),
            (
                product(
                    DataProduct::Depth,
                    "symbols=equity:AAPL&from=1799990000&composite=1",
                    &streaming(unasked()),
                    NOW,
                    None,
                ),
                "composite: a live book's word, read with hold",
            ),
            (
                depth_read("composite=1&provider=alpaca"),
                "composite joins every provider's book: not with provider",
            ),
            (
                depth_read("composite=1&by_order=1"),
                "composite joins books by level: not with by_order",
            ),
            (
                depth_read("composite=1&extended=1"),
                "extended keeps one provider's levels: not with composite",
            ),
            (
                depth_read("composite=1&from=1799990000"),
                "composite: a live book's word; no replay",
            ),
        ];
        for (reply, sentence) in refused {
            assert_eq!(reply.status, 400, "{sentence}");
            let said = body(&reply);
            assert_eq!(said["error"], "bad_ask", "{said}");
            assert_eq!(said["reason"], json!(sentence));
        }
    }

    /// A held composite read with `ticks` and `levels` over two venues whose
    /// books carry different `ts_init` folds as one book (at most `2 * levels`
    /// rows) with one `ts_init` across every row.
    #[test]
    fn a_held_composite_depth_read_with_ticks_and_levels_folds_one_book() {
        use arrow::array::{Array, AsArray, Int64Array};
        use taji_brokerage::reference::depth;
        use taji_trading::hub::fake::{FakeStream, hub_over_many, want};
        let _vendors = crate::wire::fixture::composed();
        let (coinbase, kraken) = (taji_coinbase::provider(), taji_kraken::provider());
        let rt = super::super::tests::runtime();
        let hub = rt.block_on(async {
            hub_over_many(vec![
                (coinbase, FakeStream::new()),
                (kraken, FakeStream::new()),
            ])
        });
        want(&hub, vec![coinbase, kraken]);
        let opens = hub.serve_ticks_by_provider();
        let book = |ts_init: i64, levels: &[(&str, i64, i64)]| {
            let rows: Vec<depth::Row> = levels
                .iter()
                .enumerate()
                .map(|(level, &(side, price, size))| depth::Row {
                    symbol: "BTC/USD".into(),
                    ts_event: ts_init,
                    ts_init,
                    side: Some(side.into()),
                    level: level as i64,
                    price: Some(Decimal::from(price)),
                    size: Some(Decimal::from(size)),
                    ..Default::default()
                })
                .collect();
            depth::to_batch(&rows).expect("depth rows")
        };
        let sender = opens.clone();
        let feeder = std::thread::spawn(move || {
            taji_types::testing::until("both parts opened", || {
                sender.lock().expect("opens").len() == 2
            });
            let parts = sender.lock().expect("opens").clone();
            // Interleaved prices and distinct `ts_init` across the two venues.
            let _ = parts[0].1.send(TickEvent::Batch(book(
                100,
                &[
                    ("bid", 1000, 1),
                    ("bid", 998, 1),
                    ("bid", 996, 1),
                    ("bid", 994, 1),
                    ("ask", 1002, 1),
                    ("ask", 1004, 1),
                    ("ask", 1006, 1),
                    ("ask", 1008, 1),
                ],
            )));
            let _ = parts[1].1.send(TickEvent::Batch(book(
                250,
                &[
                    ("bid", 999, 2),
                    ("bid", 997, 2),
                    ("bid", 995, 2),
                    ("bid", 993, 2),
                    ("ask", 1001, 2),
                    ("ask", 1003, 2),
                    ("ask", 1005, 2),
                    ("ask", 1007, 2),
                ],
            )));
        });
        let reply = live(
            DataProduct::Depth,
            "symbols=crypto:BTC/USD&hold=60000&composite=1&ticks=100&levels=5",
            hub.as_ref(),
        );
        feeder.join().expect("feeder");
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
        assert!(
            rows.num_rows() > 0 && rows.num_rows() <= 10,
            "expected one folded book (<= 10 rows), got {}",
            rows.num_rows()
        );
        let inits = rows
            .column_by_name("ts_init")
            .expect("ts_init")
            .as_any()
            .downcast_ref::<Int64Array>()
            .expect("int64");
        assert!(
            (0..rows.num_rows()).all(|i| inits.value(i) == inits.value(0)),
            "all rows in one frame must share one ts_init: {:?}",
            inits.values()
        );
        let venues = rows
            .column_by_name("venues")
            .expect("venues")
            .as_string::<i32>();
        let missing = rows
            .column_by_name("missing")
            .expect("missing")
            .as_string::<i32>();
        assert_eq!(venues.value(0), "coinbase,kraken");
        assert!(missing.is_null(0));
    }

    /// A symbol asked twice is asked once: its one lapse ends the read.
    #[test]
    fn a_symbol_asked_twice_ends_on_its_lapse() {
        let (tx, ticks) = fed(DataProduct::Quotes, taji_tradestation::provider());
        tx.send(TickEvent::Lapsed("tradestation ended AAPL".into()))
            .expect("held");
        let held = streaming(Ok(ticks));
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL,equity:aapl&hold=5000&session=24h",
            &held,
        );
        let asked = held.1.lock().expect("the ask").take().expect("an ask");
        assert_eq!(texts(&asked.symbols), ["equity:AAPL"]);
        assert_eq!(quoted(&reply).1["source"], r#"{"equity:AAPL":"live"}"#);
    }

    /// Each lapsed symbol of a list is named with its own reason.
    #[test]
    fn a_list_lapse_names_each_symbol() {
        let (aapl, feed) = fed(DataProduct::Quotes, taji_tradestation::provider());
        let (msft, other) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:MSFT"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        aapl.send(TickEvent::Lapsed("closed".into())).expect("held");
        msft.send(TickEvent::Lapsed("refused".into()))
            .expect("held");
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL,equity:MSFT&hold=5000&session=24h",
            &streaming(Ok(feed.and(other))),
        );
        assert_eq!(
            quoted(&reply).1["lapsed"],
            "equity:AAPL: closed; equity:MSFT: refused"
        );
    }

    /// One symbol refused and another lapsed, before any row, is a 200 with
    /// `lapsed`: the refusal's status answers only a list refused whole.
    #[test]
    fn a_list_refused_in_part_answers_200() {
        let (aapl, feed) = fed(DataProduct::Quotes, taji_tradestation::provider());
        let (msft, other) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:MSFT"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        aapl.send(TickEvent::Refused {
            status: 400,
            why: "narrow it".into(),
        })
        .expect("held");
        msft.send(TickEvent::Lapsed("tradestation ended MSFT".into()))
            .expect("held");
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:AAPL,equity:MSFT&hold=5000&session=24h",
            &streaming(Ok(feed.and(other))),
        );
        assert!(quoted(&reply).1.contains_key("lapsed"));
    }

    /// A lapse the source marks as the ask's refusal, before any row, answers
    /// its status and words; after a row it stays a 200's `lapsed`.
    #[test]
    fn a_refused_live_ask_answers_its_status() {
        let query = "symbols=equity:AAPL&hold=60000&expiry=2026-12-18";
        let refused = || TickEvent::Refused {
            status: 400,
            why: "ibkr: narrow it".into(),
        };
        let (tx, ticks) = fed(DataProduct::Chains, taji_ibkr::provider());
        tx.send(refused()).expect("held");
        let reply = live(DataProduct::Chains, query, &streaming(Ok(ticks)));
        assert_eq!(reply.status, 400);
        assert!(String::from_utf8_lossy(&reply.body).contains("ibkr: narrow it"));

        let (tx, ticks) = fed(DataProduct::Chains, taji_ibkr::provider());
        tx.send(TickEvent::Batch(RecordBatch::new_empty(
            taji_brokerage::read::chains_schema(),
        )))
        .expect("held");
        tx.send(refused()).expect("held");
        let reply = live(DataProduct::Chains, query, &streaming(Ok(ticks)));
        let frames = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        assert_eq!(
            (
                reply.status,
                frames.schema().metadata().get("lapsed").map(String::as_str)
            ),
            (200, Some("ibkr: narrow it"))
        );
    }

    /// A live chain's `right` and strike bounds reach the hub's ask; a bad
    /// one, or one on quotes, is 400 before it.
    #[test]
    fn a_live_chain_takes_its_filter_words() {
        let chain = |product, query: &str| {
            let held = streaming(unasked());
            let reply = live(product, query, &held);
            let asked = held.1.lock().expect("the ask").take();
            let word = |ask: &StreamAsk, word: &str| ask.words.get(word).cloned();
            (
                reply.status,
                asked.map(|ask| {
                    (
                        word(&ask, "right"),
                        word(&ask, "strike_min"),
                        word(&ask, "strike_max"),
                    )
                }),
            )
        };
        let asked = "symbols=equity:AAPL&hold=500&expiry=2026-12-18";
        assert_eq!(
            chain(
                DataProduct::Chains,
                &format!("{asked}&right=put&strike_min=190&strike_max=210.12345678901234567")
            ),
            (
                502,
                Some((
                    Some("put".to_string()),
                    Some("190".to_string()),
                    // Exact past f64's 17 digits.
                    Some("210.12345678901234567".to_string())
                ))
            )
        );
        for bad in [
            "right=both",
            "strike_min=-1",
            "strike_min=0",
            "strike_max=x",
        ] {
            assert_eq!(
                chain(DataProduct::Chains, &format!("{asked}&{bad}")),
                (400, None),
                "{bad}"
            );
        }
        assert_eq!(
            chain(
                DataProduct::Quotes,
                "symbols=equity:A&hold=500&right=call&session=24h"
            ),
            (400, None)
        );
    }

    /// A live quotes read takes `symbols`, every one reaching the stream's
    /// ask; `symbol` is refused.
    #[test]
    fn quotes_live_takes_symbols() {
        let held = streaming(unasked());
        let reply = live(
            DataProduct::Quotes,
            "symbols=equity:aapl,equity:MSFT&hold=500&session=24h",
            &held,
        );
        assert_eq!(reply.status, 502);
        let asked = held.1.lock().expect("the ask").take().expect("an ask");
        assert_eq!(texts(&asked.symbols), ["equity:AAPL", "equity:MSFT"]);
        let held = streaming(unasked());
        let reply = live(
            DataProduct::Quotes,
            "class=equity&symbol=AAPL&hold=500",
            &held,
        );
        assert_eq!(reply.status, 400);
        assert!(held.1.lock().expect("the ask").is_none());
    }

    /// A live read's `session` is the stream's: the ask's own, required on an
    /// equity's quotes, prints and book; another class's, absent, is every
    /// session it trades.
    #[test]
    fn a_live_read_carries_its_session() {
        let asked = |query: &str| {
            let held = streaming(unasked());
            live(DataProduct::Quotes, query, &held);
            let ask = held.1.lock().expect("the ask").take();
            ask.map(|ask| ask.session)
        };
        assert_eq!(
            asked("symbols=equity:SPY&hold=500&session=regular"),
            Some(Some(EquitySession::Regular))
        );
        assert_eq!(asked("symbols=future:ESZ26&hold=500"), Some(None));
        for product in [DataProduct::Quotes, DataProduct::Trades, DataProduct::Depth] {
            let held = streaming(unasked());
            let reply = live(product, "symbols=equity:SPY&hold=500", &held);
            assert_eq!(reply.status, 400, "{product:?}");
            assert!(
                body(&reply)["reason"]
                    .as_str()
                    .is_some_and(|why| why.starts_with("session: required")),
                "{product:?}: {}",
                body(&reply)
            );
            assert!(held.1.lock().expect("the ask").is_none(), "{product:?}");
        }
    }

    /// A live read refuses a `session` word it does not know; a known one
    /// passes the check (the quiet hub has no feed to answer it, so the read
    /// ends later with a 422, not a 400), as one on another class does, which
    /// streams every session it trades. Which ticks a session keeps is the
    /// hub's own test (`hub/stream.rs`), where a feed can be fed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_live_read_refuses_a_session_as_a_stream_does() {
        let hub = taji_trading::hub::Hub::quiet(tokio::runtime::Handle::current());
        let status = |product: DataProduct, query: &'static str| {
            let hub = hub.clone();
            async move {
                tokio::task::spawn_blocking(move || live(product, query, &*hub).status)
                    .await
                    .expect("the read")
            }
        };
        let quotes = DataProduct::Quotes;
        assert_eq!(
            status(quotes, "symbols=equity:SPY&hold=100&session=lunch").await,
            400
        );
        assert_ne!(
            status(quotes, "symbols=future:ESZ26&hold=100&session=regular").await,
            400
        );
        assert_ne!(
            status(quotes, "symbols=equity:SPY&hold=100&session=regular").await,
            400
        );
    }

    /// A held `option_flow` read answers its prints classed as a span would
    /// class them, with `provider` and `source`.
    #[test]
    fn a_held_option_flow_read_answers_its_classed_prints() {
        let d = |s: &str| s.parse::<rust_decimal::Decimal>().expect("a decimal");
        let print = |price: &str| taji_brokerage::read::OptionPrint {
            symbol: "AAPL".into(),
            contract: "AAPL261218C00200000".into(),
            price: d(price),
            size: Some(d("2")),
            bid: Some(d("10")),
            ask: Some(d("10.10")),
            multiplier: Some(d("100")),
            exchange: None,
            conditions: None,
            ts_event: 1,
            ts_init: 1,
            delayed: None,
        };
        let (tx, feed) = fed(DataProduct::OptionFlow, taji_unusual_whales::provider());
        for price in ["9", "10.05"] {
            tx.send(TickEvent::OptionPrint(print(price))).expect("held");
        }
        let reply = product(
            DataProduct::OptionFlow,
            "symbols=equity:AAPL&hold=500&limit=2",
            &streaming(Ok(feed)),
            0,
            None,
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        let meta = rows.schema().metadata().clone();
        assert_eq!(meta["provider"], "unusual-whales");
        assert_eq!(meta["source"], r#"{"equity:AAPL":"live"}"#);
        let column = |name: &str| {
            arrow::util::display::ArrayFormatter::try_new(
                rows.column_by_name(name).expect(name).as_ref(),
                &Default::default(),
            )
            .map(|f| {
                (0..rows.num_rows())
                    .map(|i| f.value(i).to_string())
                    .collect::<Vec<_>>()
            })
            .expect(name)
        };
        assert_eq!(column("side_by"), ["quote", "tick"]);
        assert_eq!(column("side"), ["-1", "1"]);
        assert_eq!(column("premium"), ["1800.0000000000", "2010.0000000000"]);
        assert_eq!(column("contract"), ["option:AAPL261218C00200000"; 2]);
    }

    /// No provider replays option flow: a held read with `from` is every
    /// streaming provider's `does not take from`.
    #[test]
    fn option_flow_with_hold_and_from_is_not_served() {
        use taji_trading::hub::fake::{FakeStream, hub_over_many, want};
        let _vendors = crate::wire::fixture::composed();
        let uw = taji_unusual_whales::provider();
        let hub = super::super::tests::runtime()
            .block_on(async { hub_over_many(vec![(uw, FakeStream::new())]) });
        want(&hub, vec![uw]);
        let from = taji_types::clock::now().as_second() - 60;
        let reply = product(
            DataProduct::OptionFlow,
            &format!("symbols=equity:SPY&hold=500&from={from}"),
            hub.as_ref(),
            0,
            None,
        );
        let body = body(&reply);
        assert_eq!(
            (reply.status, &body["error"]),
            (501, &json!("not_served")),
            "{body}"
        );
        assert!(body.to_string().contains("does not take from"), "{body}");
    }

    /// `live=` is no word: the read names the ones it takes.
    #[test]
    fn live_is_no_word() {
        let held = streaming(unasked());
        let reply = product(
            DataProduct::Quotes,
            "symbols=equity:A&live=500",
            &held,
            0,
            None,
        );
        assert_eq!(reply.status, 400);
        let body = body(&reply);
        let reason = body["reason"].as_str().expect("a reason");
        assert!(
            reason.contains("hold") && reason.contains("not live"),
            "{body}"
        );
        assert!(held.1.lock().expect("the ask").is_none());
    }

    #[test]
    fn a_live_read_takes_its_bound_and_refuses_in_the_reads_words() {
        let refused = |query: &str, held| live(DataProduct::Quotes, query, &streaming(held));
        let none = unasked;
        assert_eq!(
            refused("symbols=equity:A&hold=99&session=24h", none()).status,
            400
        );
        assert_eq!(
            refused("symbols=equity:A&hold=60001&session=24h", none()).status,
            400
        );
        assert_eq!(
            refused("symbols=equity:A&hold=500&to=9&session=24h", none()).status,
            400
        );
        assert_eq!(
            refused("symbols=equity:A&hold=500&limit=1001&session=24h", none()).status,
            400
        );
        assert_eq!(refused("symbols=A&hold=500", none()).status, 400);
        assert_eq!(
            refused(
                "symbols=equity:A&hold=500&expiry=2026-10-02&session=24h",
                none()
            )
            .status,
            400
        );
        let chain = |query: &str| {
            let held = streaming(unasked());
            let reply = live(DataProduct::Chains, query, &held);
            let asked = held.1.lock().expect("the ask").take();
            (
                reply.status,
                asked.and_then(|ask| ask.words.get("expiry").cloned()),
            )
        };
        assert_eq!(
            chain("symbols=equity:SPY&hold=500&expiry=2026-10-02"),
            (502, Some("2026-10-02".to_string()))
        );
        assert_eq!(
            chain("symbols=equity:SPY&hold=500&expiry=10-02-2026"),
            (400, None)
        );

        let reply = refused(
            "symbols=equity:A&hold=500&from=1&session=24h",
            Err(ReadError::NoReplay {
                provider: taji_databento::provider(),
                reason: "databento replays its last 24 hours alone".into(),
            }),
        );
        assert_eq!(
            (reply.status, body(&reply)),
            (
                422,
                json!({"error": "no_replay", "provider": "databento",
                       "reason": "databento replays its last 24 hours alone"})
            )
        );
        let reply = refused(
            "symbols=equity:A&hold=500&session=24h",
            Err(source::not_served(
                DataProduct::Quotes,
                Some(InstrumentClass::Equity),
                vec![(
                    taji_databento::provider(),
                    "your plan does not stream equity bars".into(),
                )],
            )),
        );
        assert_eq!(reply.status, 501);
        assert_eq!(
            body(&reply)["skipped"],
            json!([{"provider": "databento", "reason": "your plan does not stream equity bars"}])
        );
        assert_eq!(
            body(&reply)["reason"],
            "databento: your plan does not stream equity bars"
        );
        let reply = refused(
            "symbols=equity:A&hold=500&session=24h",
            Err(ReadError::Vendor {
                tried: Vec::new(),
                provider: taji_tradestation::provider(),
                reason: "TradeStation: bad symbol".into(),
            }),
        );
        assert_eq!(reply.status, 502);
    }

    /// Not served is 501 with every provider passed over; a named provider
    /// this device lacks is 422; a metered span is 409 naming it; the client's
    /// own word 400; each body is `{"error": <code>, "reason", …}`.
    #[test]
    fn a_refusal_is_one_body_with_its_code() {
        let reply = read_refusal(source::not_served(
            DataProduct::News,
            Some(InstrumentClass::Equity),
            vec![(taji_alpaca::provider(), "reads no equity news".into())],
        ));
        assert_eq!(reply.status, 501);
        assert_eq!(
            body(&reply),
            json!({"error": "not_served", "product": "news", "class": "equity",
                   "skipped": [{"provider": "alpaca", "reason": "reads no equity news"}],
                   "tried": [{"provider": "alpaca", "why": "reads no equity news"}],
                   "reason": "alpaca: reads no equity news"})
        );
        let reply = bad_ask("right is call or put");
        assert_eq!(
            (reply.status, body(&reply)),
            (
                400,
                json!({"error": "bad_ask", "reason": "right is call or put"})
            )
        );
        let reply = not_linked(taji_databento::provider());
        assert_eq!(
            (reply.status, body(&reply)["error"].clone()),
            (422, json!("not_linked"))
        );
        let fetch_first = |miss: &Miss| body(&miss_reply(miss));
        let miss = Miss {
            gaps: vec![taji_brokerage::read::Gap {
                product: DataProduct::Bars,
                provider: taji_databento::provider(),
                symbol: crate::it("equity:AAPL"),
                timeframe: Some(Timeframe::Daily),
                from: 1,
                to: 2,
                adjustment: None,
                session: EquitySession::Regular,
            }],
            quote_usd: Some(Decimal::new(5, 1)),
            reason: None,
        };
        let miss_keys = |v: Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        let held = fetch_first(&miss);
        assert_eq!(
            (
                &held["error"],
                &held["provider"],
                &held["from"],
                &held["to"]
            ),
            (
                &json!("fetch_first"),
                &json!("databento"),
                &json!(1),
                &json!(2)
            )
        );
        let product = body(&read_refusal(ReadError::FetchFirst {
            provider: taji_databento::provider(),
            from: 1,
            to: 2,
            gaps: Vec::new(),
            quote_usd: None,
            reason: "r".into(),
        }));
        assert_eq!(miss_keys(held), miss_keys(product), "one fetch_first body");
        let cursor = body(&read_refusal(ReadError::CursorExpired {
            reason: "cursor expired".into(),
        }));
        assert_eq!(cursor["error"], "cursor_expired");
    }

    /// `provider` takes an account handle as `link.prefer` does; a word that
    /// is neither a provider nor a row is 400, and so is a row whose venue
    /// serves no data.
    #[test]
    fn a_product_query_names_a_provider_by_its_account_handle() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().expect("tempdir");
        let row = taji_trading::accounts::mint(
            dir.path(),
            None,
            taji_trading::accounts::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA0000",
            "margin",
            "alpaca",
        )
        .expect("a row");
        assert_eq!(row.id, "alpaca_paper_0000");
        let sim = taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
        let query = |provider: &str| {
            format!(
                "symbols=equity:SPY&timeframe=D&from={}&provider={provider}",
                NOW - 86_400
            )
        };
        let (_, policy) =
            parse_list(DataProduct::Bars, &query(&row.id), NOW, dir.path()).expect("the ask");
        assert_eq!(policy.provider, Some(taji_alpaca::provider()));
        for word in ["alpaca_paper_xxxx", sim.id.as_str()] {
            let reply = parse_list(DataProduct::Bars, &query(word), NOW, dir.path())
                .expect_err("a refusal");
            let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
            assert_eq!(reply.status, 400);
            assert!(
                body["reason"]
                    .as_str()
                    .is_some_and(|said| said.contains("or an account handle off link.accounts")),
                "{body}"
            );
        }
    }

    /// An unnamed bars fetch: the ranked order, `link.prefer.data` over it.
    #[test]
    fn a_bars_fetch_is_the_ranked_order_and_a_preference_leads() {
        let _vendors = crate::wire::fixture::composed();
        let spy: Subject = "equity:SPY".parse().unwrap();
        let at = |interval| {
            DataRequest::new(
                &"equity:SPY".parse().unwrap(),
                interval,
                NOW - 30 * 86_400,
                NOW,
                Adjustment::SplitSpinoff,
            )
            .expect("a request")
        };
        struct Linking(source::Held);
        #[async_trait::async_trait]
        impl HistoryPlane for Linking {
            fn source(
                &self,
                ask: &taji_brokerage::Get,
                span: taji_trading::hub::products::Span,
                class: InstrumentClass,
                policy: &Policy,
            ) -> Result<Vec<ProviderId>, ReadError> {
                source::order(ask, span, class, policy, &self.0)
            }
        }
        let picked = |interval, preferred, linked: &[ProviderId]| {
            let plane = Linking(source::Held {
                preferred,
                grants: taji_trading::hub::grants::Grants::tier(taji_alpaca::provider(), "atp"),
                ties: taji_trading::hub::ties::build(),
                ..source::Held::linked(linked.to_vec())
            });
            bars_source(&spy, &at(interval), InstrumentClass::Equity, None, &plane)
                .expect("a provider")
        };
        // The ranked order: free first, then place (Alpaca after its equals),
        // then the higher rate (Robinhood 240/min, TradeStation 100); nothing
        // leads by default.
        let linked = [
            taji_tradestation::provider(),
            taji_alpaca::provider(),
            taji_robinhood::provider(),
        ];
        assert_eq!(
            picked(Interval::Daily, vec![], &linked),
            taji_robinhood::provider()
        );
        assert_eq!(
            picked(Interval::OneMinute, vec![], &linked),
            taji_robinhood::provider()
        );
        // TradeStation's plan is unprobed here, so it ranks behind Alpaca.
        assert_eq!(
            picked(
                Interval::Daily,
                vec![],
                &[taji_alpaca::provider(), taji_tradestation::provider()]
            ),
            taji_alpaca::provider()
        );
        assert_eq!(
            picked(
                Interval::Daily,
                vec![taji_tradestation::provider()],
                &linked
            ),
            taji_tradestation::provider()
        );

        // Its only server held back by the locked vault: 409, never 501.
        let plane = Linking(source::Held {
            locked: vec![taji_alpaca::provider()],
            ..source::Held::linked(Vec::new())
        });
        let reply = bars_source(
            &spy,
            &at(Interval::OneMinute),
            InstrumentClass::Equity,
            None,
            &plane,
        )
        .expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
        assert_eq!(reply.status, 409, "{body}");
        assert_eq!(body["error"], "vault_locked", "{body}");
        assert_eq!(
            body["reason"], "alpaca: vault locked: unlock in Taji's window",
            "{body}"
        );
    }

    /// A plane whose search serves `equity`, `crypto` and `index` alone,
    /// recording each class and symbol it is asked for.
    struct Searching(std::sync::Mutex<Vec<(Option<InstrumentClass>, Option<String>)>>);

    #[async_trait::async_trait]
    impl HistoryPlane for Searching {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            // A store that holds nothing: every span is the plane's to read.
            let empty = tempfile::tempdir().expect("an empty store");
            let empty = Store::new(empty.path().to_path_buf());
            taji_trading::hub::answer(self, &empty, g, policy, now).await
        }

        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let class = taji_trading::hub::class_of(ask);
            self.0
                .lock()
                .expect("the asks")
                .push((class, ask.symbols.first().map(Subject::key)));
            let rows = match class {
                Some(InstrumentClass::Equity) => json!([{"symbol": "AAPL"}]),
                Some(InstrumentClass::Crypto) => json!([{"symbol": "AAVE/USD"}]),
                Some(InstrumentClass::Index) => json!([{"symbol": "$SPX"}, {"symbol": "$VIX"}]),
                Some(InstrumentClass::Future) if ask.words.contains_key("contracts") => {
                    json!([{"symbol": "@ES"}, {"symbol": "ESZ26"}])
                }
                class => return Err(source::not_served(ask.product, class, Vec::new())),
            };
            let mut body = json!({"product": "search", "class": class.map(InstrumentClass::wire),
                "provider": "alpaca", "rows": rows});
            if class == Some(InstrumentClass::Equity) {
                body["held"] = json!(["AAPU"]);
            }
            Ok(taji_trading::hub::native_answer(ask, &body))
        }
    }

    /// An Arrow search answer's `(symbol, class, provider)` rows.
    fn search_rows(reply: &Reply) -> Vec<(String, String, String)> {
        assert_eq!(
            reply.content_type,
            ARROW,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let rows = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        let text = |name: &str| -> Vec<String> {
            arrow::array::AsArray::as_string::<i32>(rows.column_by_name(name).expect(name))
                .iter()
                .map(|v| v.unwrap_or_default().to_string())
                .collect()
        };
        let (symbols, classes, providers) = (text("symbol"), text("class"), text("provider"));
        symbols
            .into_iter()
            .zip(classes)
            .zip(providers)
            .map(|((s, c), p)| (s, c, p))
            .collect()
    }

    /// No `class` asks every class in one read, each row naming its class and
    /// its provider, a row's own over the reply's; a `class` still asks that
    /// one alone.
    #[test]
    fn a_search_without_a_class_asks_every_class() {
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let searching = std::sync::Arc::new(Searching(std::sync::Mutex::new(Vec::new())));
        let hub: std::sync::Arc<dyn HistoryPlane> = searching.clone();
        let reply = intercept(&get("/get/search?search=AA"), &store, &hub, NOW, &|_| None)
            .expect("a data route");
        assert_eq!(reply.status, 200);
        let mut rows = search_rows(&reply);
        rows.sort();
        let row = |symbol: &str, class: &str, provider: &str| {
            (symbol.to_string(), class.to_string(), provider.to_string())
        };
        assert_eq!(
            rows,
            vec![
                row("$SPX", "index", "alpaca"),
                row("$VIX", "index", "alpaca"),
                row("AAPL", "equity", "alpaca"),
                row("AAPU", "equity", "store"),
                row("AAVE/USD", "crypto", "alpaca"),
            ],
            "an index row spells `$`, once"
        );
        assert_eq!(
            searching.0.lock().unwrap().len(),
            InstrumentClass::ALL.len()
        );

        searching.0.lock().unwrap().clear();
        let one = intercept(
            &get("/get/search?class=equity&search=AA"),
            &store,
            &hub,
            NOW,
            &|_| None,
        )
        .expect("a data route");
        assert_eq!(
            search_rows(&one),
            [
                ("AAPU".into(), "equity".into(), "store".into()),
                ("AAPL".into(), "equity".into(), "alpaca".into())
            ]
        );
        assert_eq!(
            *searching.0.lock().unwrap(),
            vec![(Some(InstrumentClass::Equity), None)]
        );

        let none = intercept(
            &get("/get/search?search=AA"),
            &store,
            &plane_of(taji_trading::hub::Local),
            NOW,
            &|_| None,
        )
        .expect("a data route");
        assert_eq!(none.status, 501, "nothing linked is not_served");
    }

    /// `roster` is the hub's own word for Alpaca's whole `/v2/assets` read: a
    /// search carrying it is refused before any provider is asked.
    #[test]
    fn a_search_naming_the_roster_is_refused() {
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let searching = std::sync::Arc::new(Searching(std::sync::Mutex::new(Vec::new())));
        let hub: std::sync::Arc<dyn HistoryPlane> = searching.clone();
        for query in [
            "roster=us_equity",
            "class=equity&roster=us_equity",
            "class=equity&search=AA&roster=us_equity",
            "symbols=equity:AAPL&roster=us_equity",
        ] {
            let reply = intercept(
                &get(&format!("/get/search?{query}")),
                &store,
                &hub,
                NOW,
                &|_| None,
            )
            .expect("a data route");
            let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
            assert_eq!(reply.status, 400, "{query}: {body}");
            assert_eq!(body["error"], "bad_ask", "{query}: {body}");
        }
        assert!(searching.0.lock().unwrap().is_empty(), "no provider asked");
    }

    /// A listing (no text) answers JSON rows, each naming its item off the
    /// ask's class and the row's symbol.
    #[test]
    fn a_listing_row_names_its_item() {
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let hub = plane_of(Searching(std::sync::Mutex::new(Vec::new())));
        for (query, items) in [
            ("symbols=equity:AAPL", vec!["equity:AAPL"]),
            (
                "class=index&exchanges=CBOE",
                vec!["index:$SPX", "index:$VIX"],
            ),
            ("contracts=ES", vec!["continuous:@ES", "future:ESZ26"]),
        ] {
            let reply = intercept(
                &get(&format!("/get/search?{query}")),
                &store,
                &hub,
                NOW,
                &|_| None,
            )
            .expect("a data route");
            let body: Value = serde_json::from_slice(&reply.body).expect("JSON");
            assert_eq!(reply.status, 200, "{query}: {body}");
            let named: Vec<&str> = body["rows"]
                .as_array()
                .expect("rows")
                .iter()
                .filter_map(|row| row["item"].as_str())
                .collect();
            assert_eq!(named, items, "{query}");
        }
    }

    /// `Searching` with one class answering in 2 s, and, when `only`, every
    /// other class refusing 501.
    struct Slow {
        under: Searching,
        class: InstrumentClass,
        only: bool,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Slow {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            let empty = tempfile::tempdir().expect("an empty store");
            let empty = Store::new(empty.path().to_path_buf());
            taji_trading::hub::answer(self, &empty, g, policy, now).await
        }

        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let class = ask.class.expect("a class");
            if class == self.class {
                tokio::time::sleep(SLOW).await;
            } else if self.only {
                return Err(source::not_served(ask.product, Some(class), Vec::new()));
            }
            self.under.fetch(ask, policy, paid).await
        }
    }

    /// Far past the deadline, so a loaded scheduler cannot carry a call that
    /// returns at the deadline past it, and a call that waits for the slow class is red.
    const SLOW: std::time::Duration = std::time::Duration::from_secs(60);

    /// `search=AA` over [`Slow`] with a deadline well inside [`SLOW`] yet
    /// generous for a loaded machine, and how long the call took.
    fn slow_search(class: InstrumentClass, only: bool) -> (Reply, std::time::Duration) {
        let _vendors = crate::wire::fixture::composed();
        let hub = plane_of(Slow {
            under: Searching(std::sync::Mutex::new(Vec::new())),
            class,
            only,
        });
        let started = std::time::Instant::now();
        let reply = search_every_class(
            "search=AA",
            hub.as_ref(),
            NOW,
            std::time::Duration::from_millis(1500),
        );
        (reply, started.elapsed())
    }

    /// A class that answers after the deadline is left out of All's answer,
    /// and the call returns before it answers.
    #[test]
    fn a_slow_class_does_not_delay_the_search() {
        let (reply, took) = slow_search(InstrumentClass::Crypto, false);
        assert!(took < SLOW, "answered in {took:?}");
        assert_eq!(reply.status, 200);
        let mut rows = search_rows(&reply);
        rows.sort();
        let symbols: Vec<&str> = rows.iter().map(|(symbol, _, _)| symbol.as_str()).collect();
        assert_eq!(symbols, ["$SPX", "$VIX", "AAPL", "AAPU"]);
    }

    /// The only class that serves being late is a timeout, not the other
    /// classes' `not_served`.
    #[test]
    fn a_late_only_server_is_a_504_not_a_not_served() {
        let (reply, took) = slow_search(InstrumentClass::Equity, true);
        assert!(took < SLOW, "answered in {took:?}");
        assert_eq!(reply.status, 504, "{}", body(&reply));
    }

    /// `Searching` behind a vendor's interactive permits, which the test holds.
    struct Gated {
        under: Searching,
        permits: std::sync::Arc<tokio::sync::Semaphore>,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Gated {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            let empty = Store::temp();
            taji_trading::hub::answer(self, &empty, g, policy, now).await
        }

        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            let _permit = self.permits.acquire().await.expect("an open semaphore");
            self.under.fetch(ask, policy, paid).await
        }
    }

    /// `first` is a text search's word alone, the policy's, never sent to a vendor.
    #[test]
    fn first_is_a_policy_of_a_text_search() {
        let (read, policy) =
            parse_reference(DataProduct::Search, "class=equity&search=AA&first=1", NOW)
                .expect("a read");
        assert!(policy.first);
        assert!(!read.words.contains_key("first"));
        let refused = parse_reference(DataProduct::Search, "class=equity&first=1", NOW);
        assert_eq!(refused.expect_err("no text").status, 400);
    }

    /// A search past its deadline drops its classes' waits: once the permits
    /// free, the vendor sees none of them.
    #[test]
    fn a_search_past_its_deadline_calls_no_vendor() {
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        let held = permits
            .clone()
            .try_acquire_many_owned(4)
            .expect("the permits");
        let gated = std::sync::Arc::new(Gated {
            under: Searching(std::sync::Mutex::new(Vec::new())),
            permits: permits.clone(),
        });
        let hub: std::sync::Arc<dyn HistoryPlane> = gated.clone();
        let reply = search_every_class(
            "search=AA",
            hub.as_ref(),
            NOW,
            std::time::Duration::from_millis(50),
        );
        assert_eq!(reply.status, 504, "{}", body(&reply));
        drop(held);
        // The semaphore is FIFO: a leaked waiter would fetch before this takes the permits.
        let _all = crate::block_on(permits.acquire_many(4)).expect("the permits");
        assert_eq!(*gated.under.0.lock().unwrap(), Vec::new());
    }

    /// `get/index_daily` over a local Cboe: one GET, each row knowable 28 hours
    /// after its stamp, and a read at `at` holds only the rows known by then.
    #[test]
    fn cboe_daily_reads_over_the_wire_cut_at_at() {
        let _vendors = crate::wire::fixture::composed();
        use arrow::array::AsArray;
        use arrow::datatypes::Int64Type;
        let day = |date: &str| {
            let date: jiff::civil::Date = date.parse().expect("a date");
            date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .expect("in range")
                .timestamp()
                .as_second()
        };
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let server = runtime.block_on(wiremock::MockServer::start());
        let csv = "DATE,OPEN,HIGH,LOW,CLOSE\n10/29/2026,15,17,14,16\n10/30/2026,16,18,15,17\n\
                   11/02/2026,17,19,16,18\n11/03/2026,18,20,17,19\n";
        runtime.block_on(
            wiremock::Mock::given(wiremock::matchers::path(
                "/api/global/us_indices/daily_prices/VIX_History.csv",
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_string(csv))
            .mount(&server),
        );
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let cboe = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(cboe_daily::source::Cboe::at(
                server.uri(),
            ))],
            runtime.handle().clone(),
            store.clone(),
        );
        taji_trading::hub::fake::reseat(&cboe, cboe_daily::provider());
        let hub: std::sync::Arc<dyn HistoryPlane> = cboe;
        // The declared lag: Monday's row is known Tuesday 04:00 UTC.
        let known = day("2026-11-02") + 100_800;
        let from = day("2026-10-26");
        let read = |at: i64| {
            let now = taji_types::clock::now().as_second();
            let reply = intercept(
                &get(&format!(
                    "/get/index_daily?symbols=index:%24VIX&from={from}&at={at}"
                )),
                &store,
                &hub,
                now,
                &|_| None,
            )
            .expect("a data route");
            assert_eq!(reply.status, 200, "{}", body(&reply));
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
            let column = |name: &str| -> Vec<i64> {
                (batch.column_by_name(name).expect(name))
                    .as_primitive::<Int64Type>()
                    .values()
                    .to_vec()
            };
            let (stamps, knowable) = (column("ts_utc"), column("knowable_utc"));
            for (ts, known) in stamps.iter().zip(&knowable) {
                assert_eq!(known - ts, 100_800, "{ts}");
            }
            stamps
        };
        let at_known = read(known);
        assert_eq!(
            at_known,
            [day("2026-10-29"), day("2026-10-30"), day("2026-11-02")]
        );
        // The pull's write is queued; the second read must find it landed.
        store.settled().expect("landed");
        assert_eq!(read(known - 1), [day("2026-10-29"), day("2026-10-30")]);
        let asked = runtime
            .block_on(server.received_requests())
            .expect("recorded");
        assert_eq!(asked.len(), 1, "the second read is the store's");
    }

    /// With nothing linked and no network, once boot loads the bake, All
    /// answers off `listings`: `aapl` AAPL first, `qqq` an ETF,
    /// `btc` BTC/USD, `brk` BRK.B, and a delisted symbol below a listed one.
    #[test]
    fn the_listings_answer_a_search_with_nothing_linked() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        assert_eq!(taji_trading::hub::listings::embed(&store), Ok(true));
        let hub: std::sync::Arc<dyn HistoryPlane> =
            taji_trading::hub::Hub::stored(Vec::new(), runtime.handle().clone(), store.clone());
        let search = |text: &str| {
            let now = taji_types::clock::now().as_second();
            let reply = intercept(
                &get(&format!("/get/search?search={text}")),
                &store,
                &hub,
                now,
                &|_| None,
            )
            .expect("a data route");
            assert_eq!(reply.status, 200, "{text}: {}", body(&reply));
            reply
        };
        let aapl = search("aapl");
        assert_eq!(
            search_rows(&aapl)[0],
            ("AAPL".into(), "equity".into(), "listings".into())
        );
        let qqq = taji_brokerage::read::decode_ipc(&search("qqq").body).expect("Arrow");
        let kind =
            arrow::array::AsArray::as_string::<i32>(qqq.column_by_name("kind").expect("kind"));
        assert_eq!(kind.value(0), "etf");
        let symbols = |text: &str| -> Vec<String> {
            search_rows(&search(text))
                .into_iter()
                .map(|(symbol, _, _)| symbol)
                .collect()
        };
        assert!(symbols("btc").contains(&"BTC/USD".to_string()));
        assert!(symbols("brk").contains(&"BRK.B".to_string()));
        let tw = symbols("tw");
        let at = |symbol: &str| tw.iter().position(|s| s == symbol);
        assert!(at("TWLO").is_some() && at("TWLO") < at("TWTR"), "{tw:?}");
    }

    /// `get/bars` of an index asks for its `$` spelling, however it is asked.
    #[test]
    fn index_bars_ask_the_dollar_spelling() {
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let searching = std::sync::Arc::new(Searching(std::sync::Mutex::new(Vec::new())));
        let hub: std::sync::Arc<dyn HistoryPlane> = searching.clone();
        for symbol in ["SPX", "$SPX"] {
            intercept(
                &get(&format!(
                    "/get/bars?symbols=index:{symbol}&timeframe=1m&from=1767364200"
                )),
                &store,
                &hub,
                NOW,
                &|_| None,
            )
            .expect("a data route");
        }
        let asked = vec![(Some(InstrumentClass::Index), Some("$SPX".to_string())); 2];
        assert_eq!(*searching.0.lock().unwrap(), asked);
    }

    /// A plane that serves nothing and counts every ask that reaches it.
    struct Counting(std::sync::atomic::AtomicUsize);

    impl Counting {
        fn asked(&self) -> usize {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn tick(&self, product: DataProduct) -> ReadError {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            source::not_served(product, Some(InstrumentClass::Equity), Vec::new())
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Counting {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            Err(self.tick(ask.product))
        }

        async fn get(
            &self,
            g: &taji_brokerage::Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            Err(self.tick(g.product))
        }
    }

    /// A value that satisfies `word` in a `get/<product>` ask.
    fn given(product: DataProduct, word: &str) -> &'static str {
        match word {
            "class" => "class=equity",
            "timeframe" => "timeframe=1m",
            // Tick spans are an hour at most.
            "from" if matches!(product, DataProduct::Trades | DataProduct::OptionFlow) => {
                "from=1799999000"
            }
            "from" => "from=2026-10-13",
            "to" => "to=2026-10-14",
            "list" => "list=volume_gainers",
            "scan" => "scan=most_active",
            "search" => "search=apple",
            "symbols" if product == DataProduct::Series => "symbols=series:vix",
            "exchanges" => "exchanges=NYSE",
            "contracts" => "contracts=MNQ",
            "accession" => "accession=0000100000-25-000079",
            _ => "symbols=equity:AAPL",
        }
    }

    /// Every product's `requires`, one word at a time: the ask lacking it is
    /// 400 `bad_ask` in the judge's words and reaches no provider, while the
    /// ask holding every word goes to the plane.
    #[test]
    fn a_read_missing_a_required_word_is_refused_before_any_provider() {
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let read = |plane: &std::sync::Arc<Counting>, product: DataProduct, words: &[&str]| {
            let path = format!("/get/{}?{}", product.wire(), words.join("&"));
            let hub: std::sync::Arc<dyn HistoryPlane> = plane.clone();
            let reply = intercept(&get(&path), &store, &hub, NOW, &|_| None).expect("a data route");
            (reply.status, body(&reply))
        };
        let mut products = DataProduct::ALL.to_vec();
        products.extend([
            DataProduct::Series,
            DataProduct::Economic,
            DataProduct::Ipos,
        ]);
        for product in products {
            let wanted: Vec<&[&str]> = product
                .requires()
                .iter()
                .map(|need| match need {
                    Need::Word(word) => std::slice::from_ref(word),
                    Need::OneOf(any) => *any,
                })
                .collect();
            let mut full: Vec<&str> = wanted.iter().map(|any| given(product, any[0])).collect();
            if product == DataProduct::Bars {
                full.push("limit=5");
            }
            // The kind is the parse's, not a `requires` word.
            if product == DataProduct::Fundamentals {
                full.push("kind=float");
            }
            // A market calendar spans 31 days at most, and `to` defaults through now.
            if matches!(
                product,
                DataProduct::CorporateActions | DataProduct::Earnings
            ) {
                full.push("to=2026-10-14");
            }
            // Without symbols, `class` names the market these read.
            if matches!(
                product,
                DataProduct::News | DataProduct::Earnings | DataProduct::CorporateActions
            ) {
                full.push("class=equity");
            }
            let plane = std::sync::Arc::new(Counting(0.into()));
            read(&plane, product, &full);
            assert!(plane.asked() > 0, "{product:?}: the whole ask reads");
            for (lacking, any) in wanted.iter().enumerate() {
                let rest: Vec<&str> = full
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| *at != lacking)
                    .map(|(_, word)| *word)
                    .collect();
                let plane = std::sync::Arc::new(Counting(0.into()));
                let (status, said) = read(&plane, product, &rest);
                let want = match any {
                    [word] => format!("get/{} needs {word}", product.wire()),
                    any => format!("get/{} needs one of {}", product.wire(), any.join(", ")),
                };
                assert_eq!(
                    (status, &said["error"], &said["reason"]),
                    (400, &json!("bad_ask"), &json!(want)),
                    "{product:?} without {any:?}"
                );
                assert_eq!(
                    plane.asked(),
                    0,
                    "{product:?} without {any:?} asked a provider"
                );
            }
        }
    }

    /// A part's `summary` is lifted keyed by its symbol, `""` for a part with
    /// none; a part without one adds no key, an answer with none no metadata.
    #[test]
    fn a_part_summary_is_lifted_by_symbol() {
        let part = |symbol: Option<&str>, summary: Option<&str>| {
            let batch = taji_brokerage::reference::filings::to_batch(&[]).expect("a batch");
            let schema = batch.schema().as_ref().clone().with_metadata(
                summary
                    .map(|s| (read_meta::SUMMARY.to_string(), s.to_string()))
                    .into_iter()
                    .collect::<std::collections::HashMap<String, String>>(),
            );
            let mut part: taji_brokerage::Part = serde_json::from_value(json!({
                "symbol": symbol, "class": "equity", "provider": "edgar", "source": "vendor",
                "fetched_at_utc": NOW, "through_utc": null, "count": 0, "clamped": false,
                "error": null, "rows": []}))
            .expect("a part");
            part.rows = Rows::Batch(
                batch
                    .with_schema(std::sync::Arc::new(schema))
                    .expect("schema"),
            );
            part
        };
        let answer = |parts| Answer {
            product: DataProduct::Holdings,
            parts,
            missing: Vec::new(),
        };
        assert_eq!(
            summary_meta(&answer(vec![
                part(Some("equity:AAPL"), Some(r#"{"holders":3}"#)),
                part(Some("equity:MSFT"), None),
                part(None, Some(r#"{"total":9}"#)),
            ])),
            Some((
                "summary".to_string(),
                r#"{"":{"total":9},"equity:AAPL":{"holders":3}}"#.to_string()
            ))
        );
        assert_eq!(
            summary_meta(&answer(vec![part(Some("equity:MSFT"), None)])),
            None
        );
        assert_eq!(summary_meta(&answer(Vec::new())), None);
    }

    /// The disclosure products parse (`class` absent is equity, `symbols`
    /// optional on the feeds) and, with no provider serving one, answer 501
    /// `not_served` naming it.
    #[test]
    fn a_disclosure_product_no_provider_serves_is_not_served() {
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        for (product, query) in [
            (
                DataProduct::FilingSections,
                "accession=0000100000-25-000079&section=1a",
            ),
            (
                DataProduct::InsiderTrades,
                "kinds=buy,sell&min_value=100000&limit=5",
            ),
            (
                DataProduct::InsiderTrades,
                "symbols=equity:AAPL&insider=1214156&roles=officer",
            ),
            (
                DataProduct::Holdings,
                "filer=1067983&quarter=2026-06-30&quarters=2",
            ),
            (
                DataProduct::OwnershipStakes,
                "symbols=equity:AAPL&forms=SC%2013D&from=2025-01-01",
            ),
            (
                DataProduct::ExecutiveComp,
                "symbols=equity:AAPL&from=2020-01-01",
            ),
            (
                DataProduct::PoliticalTrades,
                "politician=Jane%20Q.%20Member&kinds=buy&limit=5",
            ),
            (
                DataProduct::PoliticalTrades,
                "symbols=equity:SYNA&from=2026-01-01",
            ),
            (DataProduct::Estimates, "symbols=equity:SYNA&period=annual"),
            (DataProduct::Ratings, "limit=5"),
            (
                DataProduct::Ratings,
                "symbols=equity:SYNA,equity:SYNB&from=2026-01-01",
            ),
            (DataProduct::Transcripts, "symbols=equity:SYNA"),
            (DataProduct::Transcripts, "symbols=equity:SYNA&call=2025Q3"),
        ] {
            let path = format!("/get/{}?{query}", product.wire());
            let reply = intercept(
                &get(&path),
                &store,
                &plane_of(taji_trading::hub::Local),
                NOW,
                &|_| None,
            )
            .expect("a data route");
            let said = body(&reply);
            assert_eq!(
                (
                    reply.status,
                    said["error"].as_str(),
                    said["product"].as_str()
                ),
                (501, Some("not_served"), Some(product.wire())),
                "{path}: {said}"
            );
        }
    }

    /// An `estimates` or `transcripts` ask that names no symbol, a word outside
    /// its vocabulary or more than the one symbol is 400 `bad_ask`, saying what
    /// is taken, before any provider is asked.
    #[test]
    fn an_estimates_or_transcripts_ask_is_refused_before_any_provider() {
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        for (path, why) in [
            ("estimates?period=annual", "get/estimates needs symbols"),
            (
                "estimates?symbols=equity:SYNA&period=ttm",
                "period ttm: annual or quarterly",
            ),
            ("transcripts?call=2025Q3", "get/transcripts needs symbols"),
            (
                "transcripts?symbols=equity:SYNA&call=Q3",
                "call Q3: a fiscal year, Q and its quarter 1 to 4, as 2025Q3",
            ),
            (
                "transcripts?symbols=equity:SYNA,equity:SYNB",
                "get/transcripts reads one symbol",
            ),
        ] {
            let plane = std::sync::Arc::new(Counting(0.into()));
            let hub: std::sync::Arc<dyn HistoryPlane> = plane.clone();
            let reply = intercept(&get(&format!("/get/{path}")), &store, &hub, NOW, &|_| None)
                .expect("a data route");
            let said = body(&reply);
            assert_eq!(
                (
                    reply.status,
                    said["error"].as_str(),
                    said["reason"].as_str()
                ),
                (400, Some("bad_ask"), Some(why)),
                "{path}: {said}"
            );
            assert_eq!(plane.asked(), 0, "{path}");
        }
    }

    /// An `insider_trades` ask without `limit` leaves the count to the
    /// source (the feed's 100 filings); a named one is the ask's.
    #[test]
    fn an_insider_feed_keeps_its_own_count_unless_limit_is_named() {
        let parse = |query| parse_product(DataProduct::InsiderTrades, query, NOW, no_state());
        assert_eq!(parse("kinds=buy").expect("a feed").0.limit, None);
        assert_eq!(parse("limit=7").expect("a feed").0.limit, Some(7));
    }

    /// A fund's `holdings` without `limit` is its whole report, past
    /// [`MAX_LIMIT`] (Citadel's 13,572 lines); a symbol's keeps the default.
    #[test]
    fn a_funds_holdings_are_its_whole_report_unless_limit_is_named() {
        let parse = |query| parse_product(DataProduct::Holdings, query, NOW, no_state());
        assert_eq!(
            parse("class=equity&filer=1423053").expect("a fund").0.limit,
            None
        );
        assert_eq!(
            parse("class=equity&filer=1423053&limit=7")
                .expect("a fund")
                .0
                .limit,
            Some(7)
        );
        assert_eq!(
            parse("symbols=equity:AAPL").expect("a symbol").0.limit,
            Some(DEFAULT_LIMIT)
        );
    }

    #[test]
    fn an_indexs_or_a_funds_members_are_all_of_them_unless_limit_is_named() {
        let parse = |query| parse_product(DataProduct::Constituents, query, NOW, no_state());
        let limit = |query| parse(query).expect("a fund").0.limit;
        assert_eq!(limit("symbols=equity:SIMF"), None);
        assert_eq!(limit("symbols=equity:SIMF&limit=7"), Some(7));
        assert_eq!(
            parse("symbols=equity:SIMF&limit=0").unwrap_err().status,
            400
        );
    }

    /// `get/economic` takes a span of at most 31 New York days, the release
    /// keys and the country codes it names; each refusal is 400 before any
    /// provider is asked.
    #[test]
    fn an_economic_ask_is_a_short_span_of_known_releases_and_countries() {
        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().expect("a cache");
        let store = Store::new(cache.path().to_path_buf());
        let read = |query: &str| {
            let plane = std::sync::Arc::new(Counting(0.into()));
            let hub: std::sync::Arc<dyn HistoryPlane> = plane.clone();
            let path = format!("/get/economic?{query}");
            let reply = intercept(&get(&path), &store, &hub, NOW, &|_| None).expect("a data route");
            (reply.status, body(&reply), plane.asked())
        };
        let (status, said, asked) = read("from=2026-10-01&to=2026-10-31");
        assert_eq!(
            (status, said["error"].as_str(), asked),
            (501, Some("not_served"), 1)
        );
        let (status, _, asked) = read("from=2026-10-01&to=2026-10-31&releases=cpi,fomc");
        assert_eq!(
            (status, asked),
            (501, 1),
            "31 days, two releases: the plane's"
        );
        let (status, _, asked) =
            read("from=2026-10-01&to=2026-10-31&at=2026-10-14T12:00:00Z&countries=us,EU");
        assert_eq!((status, asked), (501, 1), "at beside countries");
        let (g, _) = parse_economic(
            "from=2026-10-01&to=2026-10-31&at=1791979200&countries=US",
            NOW,
            no_state(),
        )
        .expect("an at ask");
        assert_eq!(g.at, Some(1_791_979_200));
        assert_eq!(g.words.get("countries").map(String::as_str), Some("US"));
        assert_eq!(g.provider, None);
        let (g, policy) = parse_economic(
            "from=2026-10-01&to=2026-10-31&provider=yahoo",
            NOW,
            no_state(),
        )
        .expect("a pinned ask");
        assert_eq!(
            (g.provider, policy.provider),
            (Some(taji_yahoo::provider()), Some(taji_yahoo::provider()))
        );
        for (query, why) in [
            ("from=2026-10-01&to=2026-11-01", "at most 31 days"),
            ("from=2026-10-01&to=2026-10-31&releases=cpi,gdpp", "gdpp"),
            ("from=2026-10-01&to=2026-10-31&releases=all", "releases all"),
            ("from=2026-10-01&to=2026-10-31&countries=USA", "two-letter"),
            ("from=2026-10-01&to=2026-10-31&at=soon", "at"),
            (
                "from=2026-10-01&to=2026-10-31&symbols=equity:AAPL",
                "not symbols",
            ),
            ("from=2026-10-01&to=2026-10-31&class=equity", "not class"),
            ("from=2026-10-31&to=2026-10-01", "not before"),
            ("to=2026-10-31", "needs from"),
        ] {
            let (status, said, asked) = read(query);
            assert_eq!((status, asked), (400, 0), "{query}");
            assert!(
                said["reason"].as_str().unwrap().contains(why),
                "{query}: {said}"
            );
        }
        let (_, said, _) = read("from=2026-10-01&to=2026-10-31&releases=cpi,gdpp");
        assert!(said["reason"].as_str().unwrap().contains("nfp"), "{said}");
    }

    /// A date is a New York session date, `to` the next day's start: a
    /// corporate action stamped at its ex-date's New York midnight, and a story
    /// published at 10:00 New York, are in `from=D&to=D`; the neighbouring days'
    /// are not; an instant `to` is exclusive.
    #[test]
    fn a_date_span_holds_that_new_york_day_whole() {
        let ny = |date: &str, hour: i64| {
            let day: jiff::civil::Date = date.parse().unwrap();
            day.in_tz("America/New_York")
                .unwrap()
                .timestamp()
                .as_second()
                + hour * 3600
        };
        let span = |product, other: &str| {
            let (ask, _) = parse_product(
                product,
                &format!("symbols=equity:AAPL&from=2026-03-08&to=2026-03-08{other}"),
                NOW,
                no_state(),
            )
            .expect("the ask");
            ask.from.unwrap()..ask.to
        };
        for product in [DataProduct::CorporateActions, DataProduct::News] {
            let day = span(product, "");
            assert!(
                day.contains(&ny("2026-03-08", 0)),
                "{product:?} ex-date midnight"
            );
            assert!(day.contains(&ny("2026-03-08", 10)), "{product:?} 10:00");
            assert!(
                !day.contains(&ny("2026-03-07", 10)),
                "{product:?} the day before"
            );
            assert!(
                !day.contains(&ny("2026-03-09", 0)),
                "{product:?} the day after"
            );
        }
        let (g, _) = parse_bars(
            "symbols=equity:AAPL&timeframe=1m&from=1800000000&to=1800000600",
            NOW,
        )
        .expect("the ask");
        assert_eq!((g.from, g.to), (Some(1_800_000_000), 1_800_000_600));
    }

    /// A delayed feed's chain states how many seconds late it runs, keyed by underlying beside
    /// its `feed`, its provider's declared delay; a live feed's states none.
    #[test]
    fn a_delayed_chains_page_states_how_late() {
        let _vendors = crate::wire::fixture::composed();
        let chain = |symbol: &str, provider: ProviderId, feed: &str| {
            let meta = taji_brokerage::read::ChainMeta {
                underlying: symbol.into(),
                provider: Some(provider),
                snapshot_dt: 0,
                spot: None,
                expiries: Vec::new(),
                feed: Some(feed.into()),
            };
            Part {
                tried: Vec::new(),
                symbol: Some(crate::it(&format!("equity:{symbol}"))),
                class: Some(InstrumentClass::Equity),
                provider: Some(provider),
                source: taji_brokerage::Source::Vendor,
                fetched_at_utc: None,
                through_utc: None,
                count: 0,
                clamped: false,
                rows: Rows::Batch(taji_brokerage::read::chain_batch(meta, &[]).expect("a chain")),
                error: None,
                cost_usd: None,
                segments: Vec::new(),
            }
        };
        let mut answer = Answer {
            product: DataProduct::Chains,
            parts: vec![
                chain("SPY", taji_yahoo::provider(), "delayed"),
                chain("QQQ", taji_tradestation::provider(), "opra"),
            ],
            missing: Vec::new(),
        };
        late(
            &mut answer,
            DataProduct::Chains,
            &crate::wire::fixture::ChainPlane,
        );
        let meta: std::collections::HashMap<_, _> = chains_meta(&answer).into_iter().collect();
        assert_eq!(
            serde_json::from_str::<Value>(&meta["delay_s"]).unwrap(),
            json!({"equity:SPY": 900})
        );
    }

    #[test]
    fn a_pages_provider_metadata_names_who_answered() {
        use taji_brokerage::Source;
        use taji_brokerage::read::quotes_batch;
        let outsider = ProviderId::register("outsider").unwrap();
        let understudy = ProviderId::register("understudy").unwrap();
        let part = |symbol: Option<&str>, provider: Option<ProviderId>, source: Source| Part {
            tried: Vec::new(),
            symbol: symbol.map(crate::it),
            class: Some(InstrumentClass::Equity),
            provider,
            source,
            fetched_at_utc: None,
            through_utc: None,
            count: 0,
            clamped: false,
            rows: Rows::Batch(quotes_batch(&[])),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        };
        let answer = Answer {
            product: DataProduct::Quotes,
            parts: vec![
                part(Some("equity:AAPL"), Some(outsider), Source::Store),
                part(Some("equity:MSFT"), Some(outsider), Source::Store),
                part(Some("equity:MSFT"), Some(understudy), Source::Vendor),
                part(None, None, Source::Store),
            ],
            missing: Vec::new(),
        };
        let reply = arrow_reply(
            DataProduct::Quotes,
            Ok(Ok(Page {
                answer,
                cursor: None,
            })),
            Meta {
                asked: None,
                basis: Adjustment::SplitSpinoff,
            },
        );
        let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
        let meta = batch.schema().metadata().clone();
        assert_eq!(
            serde_json::from_str::<Value>(&meta["provider"]).unwrap(),
            json!({
                "equity:AAPL": "outsider",
                "equity:MSFT": ["outsider", "understudy"],
                "": null,
            })
        );
        assert_eq!(
            serde_json::from_str::<Value>(&meta["source"]).unwrap(),
            json!({
                "equity:AAPL": "store",
                "equity:MSFT": ["store", "vendor"],
                "": "store",
            })
        );
    }

    #[test]
    fn a_plugin_product_get_answers_arrow_with_computed_by_model_and_field_metadata() {
        use std::collections::HashMap;

        use arrow::array::AsArray;
        use arrow::datatypes::{DataType, Field, Float64Type, Schema};
        use taji_brokerage::{Source, read::DEC};

        let list = |item| DataType::List(std::sync::Arc::new(Field::new("item", item, false)));
        let schema = std::sync::Arc::new(Schema::new_with_metadata(
            vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("price", list(DEC), false)
                    .with_metadata(HashMap::from([("unit".into(), "price".into())])),
                Field::new("value", list(DataType::Float64), false).with_metadata(HashMap::from([
                    ("unit".into(), "usd".into()),
                    ("estimated".into(), "true".into()),
                    ("doc".into(), "Net exposure.".into()),
                ])),
            ],
            HashMap::from([
                (
                    "computed_by".into(),
                    r#"{"plugin":"toy-facts","version":"0.2.0"}"#.into(),
                ),
                ("model".into(), "Black-Scholes over chain iv.".into()),
            ]),
        ));
        let product =
            DataProduct::register("toy-facts.profile", "By-price profile.", &[], schema).unwrap();
        let provider = ProviderId::register("toy-facts").unwrap();
        let batch = product
            .batch(&json!([
                { "ts_utc": 1_704_067_200, "price": ["500.0", "505.0"], "value": [12.5, -7.5] }
            ]))
            .unwrap();

        struct ToyPlane(ProviderId, arrow::array::RecordBatch);

        #[async_trait::async_trait]
        impl HistoryPlane for ToyPlane {
            async fn get(
                &self,
                g: &taji_brokerage::Get,
                _: &Policy,
                _: i64,
            ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
                Ok(Ok(Answer {
                    product: g.product,
                    parts: vec![Part {
                        tried: Vec::new(),
                        symbol: g.symbols.first().cloned(),
                        class: Some(InstrumentClass::Index),
                        provider: Some(self.0),
                        source: Source::Vendor,
                        fetched_at_utc: Some(NOW),
                        through_utc: None,
                        count: self.1.num_rows(),
                        clamped: false,
                        rows: Rows::Batch(self.1.clone()),
                        error: None,
                        cost_usd: None,
                        segments: Vec::new(),
                    }],
                    missing: Vec::new(),
                }))
            }

            async fn fetch(
                &self,
                _: &taji_brokerage::Get,
                _: &Policy,
                _: &taji_trading::hub::store::Paid,
            ) -> Result<Answer, ReadError> {
                unreachable!()
            }
        }

        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let hub: std::sync::Arc<dyn HistoryPlane> = std::sync::Arc::new(ToyPlane(provider, batch));
        let reply = intercept(
            &get("/get/toy-facts.profile?symbols=index:$SPX"),
            &store,
            &hub,
            NOW,
            &|_| None,
        )
        .expect("a data route");
        assert_eq!(reply.status, 200);
        assert_eq!(reply.content_type, ARROW);
        let decoded = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
        assert_eq!(decoded.num_rows(), 1);
        let meta = decoded.schema().metadata().clone();
        assert_eq!(
            meta.get("computed_by").map(String::as_str),
            Some(r#"{"plugin":"toy-facts","version":"0.2.0"}"#)
        );
        assert_eq!(
            meta.get("model").map(String::as_str),
            Some("Black-Scholes over chain iv.")
        );
        assert_eq!(
            serde_json::from_str::<Value>(&meta["provider"]).unwrap(),
            json!({ "index:$SPX": "toy-facts" })
        );
        assert_eq!(
            serde_json::from_str::<Value>(&meta["source"]).unwrap(),
            json!({ "index:$SPX": "vendor" })
        );
        assert!(decoded.schema().field(0).metadata().is_empty());
        assert_eq!(
            decoded
                .schema()
                .field(1)
                .metadata()
                .get("unit")
                .map(String::as_str),
            Some("price")
        );
        assert_eq!(
            decoded
                .schema()
                .field(2)
                .metadata()
                .get("unit")
                .map(String::as_str),
            Some("usd")
        );
        assert_eq!(
            decoded
                .schema()
                .field(2)
                .metadata()
                .get("estimated")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(
            decoded
                .schema()
                .field(2)
                .metadata()
                .get("doc")
                .map(String::as_str),
            Some("Net exposure.")
        );
        let values = decoded.column(2).as_list::<i32>().value(0);
        assert_eq!(values.as_primitive::<Float64Type>().values(), &[12.5, -7.5]);
    }

    /// A plugin product's word is held to its declared type, bounds and
    /// `values`: `bar=2m` beside `1m`, `5m` and `15m` is a 400.
    #[test]
    fn a_plugin_product_word_outside_its_declaration_is_a_400() {
        use arrow::datatypes::{DataType, Field, Schema};

        let word = |name: &str, r#type, default: Value| taji_plugin::Word {
            name: name.into(),
            r#type,
            default,
            min: None,
            max: None,
            values: None,
            doc: None,
        };
        let bar = taji_plugin::Word {
            values: Some(["1m", "5m", "15m"].map(String::from).to_vec()),
            ..word("bar", taji_plugin::WordType::String, json!("1m"))
        };
        let depth = taji_plugin::Word {
            min: Some(1.into()),
            max: Some(5.into()),
            ..word("depth", taji_plugin::WordType::Int, json!(1))
        };
        let flip = word("flip", taji_plugin::WordType::Bool, json!(false));
        crate::plugin::declare_product_words("toy-words.levels", vec![bar, depth, flip]);
        DataProduct::register(
            "toy-words.levels",
            "Levels.",
            &[
                ("bar".into(), "1m".into()),
                ("depth".into(), "1".into()),
                ("flip".into(), "false".into()),
            ],
            std::sync::Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("v", DataType::Float64, false),
            ])),
        )
        .unwrap();
        let product = DataProduct::of_wire("toy-words.levels").unwrap();
        let ask = |query: &str| parse_own(product, query, NOW);
        let refused = |query: &str| {
            let reply = ask(query).expect_err(query);
            assert_eq!(reply.status, 400, "{query}");
            String::from_utf8(reply.body).unwrap()
        };
        let (g, _) = ask("symbols=index:$SPX&bar=5m&depth=3&flip=1").expect("declared values");
        assert_eq!(g.words["bar"], "5m");
        assert!(ask("symbols=index:$SPX").is_ok());
        assert!(refused("symbols=index:$SPX&bar=2m").contains("bar=2m"));
        assert!(refused("symbols=index:$SPX&depth=9").contains("max"));
        assert!(refused("symbols=index:$SPX&depth=two").contains("not an int"));
        assert!(refused("symbols=index:$SPX&flip=maybe").contains("not a bool"));
    }

    /// `at=` on a plugin's product holds only the rows its host stamped
    /// knowable by then, whatever their `ts_utc`.
    #[test]
    fn a_plugin_product_read_at_holds_the_rows_knowable_by_it() {
        use arrow::array::AsArray;
        use arrow::datatypes::{DataType, Field, Int64Type, Schema};
        use taji_brokerage::Source;

        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("v", DataType::Float64, false),
            Field::new("knowable_utc", DataType::Int64, false),
            Field::new("recorded", DataType::Boolean, false),
            Field::new("version", DataType::Utf8, false),
        ]));
        let product = DataProduct::register("toy-at.levels", "Levels.", &[], schema).unwrap();
        let provider = ProviderId::register("toy-at").unwrap();
        const AT: i64 = 1_800_000_000;
        let row = |ts: i64, knowable: i64| json!({ "ts_utc": ts, "v": 1.0, "knowable_utc": knowable, "recorded": false, "version": "0.1.0" });
        // One known before its instant, one revised after `AT`.
        let batch = product
            .batch(&json!([row(AT - 120, AT - 3_600), row(AT - 60, AT + 60)]))
            .unwrap();

        struct Stamped(ProviderId, arrow::array::RecordBatch);

        #[async_trait::async_trait]
        impl HistoryPlane for Stamped {
            async fn get(
                &self,
                g: &taji_brokerage::Get,
                policy: &Policy,
                now: i64,
            ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
                let empty = Store::temp();
                taji_trading::hub::answer(self, &empty, g, policy, now).await
            }

            async fn fetch(
                &self,
                g: &taji_brokerage::Get,
                _: &Policy,
                _: &taji_trading::hub::store::Paid,
            ) -> Result<Answer, ReadError> {
                Ok(Answer {
                    product: g.product,
                    parts: vec![Part {
                        tried: Vec::new(),
                        symbol: g.symbols.first().cloned(),
                        class: Some(InstrumentClass::Index),
                        provider: Some(self.0),
                        source: Source::Vendor,
                        fetched_at_utc: Some(AT + 3_600),
                        through_utc: None,
                        count: self.1.num_rows(),
                        clamped: false,
                        rows: Rows::Batch(self.1.clone()),
                        error: None,
                        cost_usd: None,
                        segments: Vec::new(),
                    }],
                    missing: Vec::new(),
                })
            }
        }

        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let hub: std::sync::Arc<dyn HistoryPlane> = std::sync::Arc::new(Stamped(provider, batch));
        let read = |at: i64| {
            let from = AT - 86_400;
            let reply = intercept(
                &get(&format!(
                    "/get/toy-at.levels?symbols=index:$TOY&from={from}&at={at}"
                )),
                &store,
                &hub,
                AT + 7_200,
                &|_| None,
            )
            .expect("a data route");
            assert_eq!(reply.status, 200, "{}", body(&reply));
            let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
            (batch.column_by_name("ts_utc").expect("ts_utc"))
                .as_primitive::<Int64Type>()
                .values()
                .to_vec()
        };
        assert_eq!(read(AT), [AT - 120]);
        assert_eq!(read(AT + 60), [AT - 120, AT - 60]);
    }

    /// A live depth read states a scope only when every symbol's frames agree.
    #[test]
    fn a_live_depth_read_states_the_scope_its_frames_agree_on() {
        let frame = |symbol: &str, scope: Option<&str>| {
            let batch = taji_brokerage::reference::depth::to_batch(&[
                taji_brokerage::reference::depth::Row {
                    symbol: symbol.into(),
                    ts_event: 1,
                    ts_init: 1,
                    level: 0,
                    ..Default::default()
                },
            ])
            .expect("depth batch");
            let mut metadata = batch.schema().metadata().clone();
            metadata.extend(scope.map(|s| (read_meta::SCOPE.to_string(), s.to_string())));
            let schema = batch.schema().as_ref().clone().with_metadata(metadata);
            batch
                .with_schema(std::sync::Arc::new(schema))
                .expect("same fields")
        };
        let items: Vec<Subject> = ["equity:AAA", "equity:BBB"]
            .iter()
            .map(|s| s.parse().expect("subject"))
            .collect();
        let provider = taji_alpaca::provider();
        let a = r#"{"levels":10,"venues":["XNAS"]}"#;
        let b = r#"{"levels":null,"venues":["XNAS"]}"#;
        let agree = [frame("AAA", Some(a)), frame("BBB", Some(a))];
        let provider = |_: &Subject| Some(provider);
        assert_eq!(agreed_scope(&items, provider, &agree).as_deref(), Some(a));
        let differ = [frame("AAA", Some(a)), frame("BBB", Some(b))];
        assert_eq!(agreed_scope(&items, provider, &differ), None);
        let one_silent = [frame("AAA", Some(a)), frame("BBB", None)];
        assert_eq!(agreed_scope(&items, provider, &one_silent), None);
    }

    /// `store_only` on a product no written plugin serves is the product's
    /// own words' refusal, as before written plugins kept served rows: no
    /// 409 telling the caller to read it once.
    #[test]
    fn store_only_on_a_product_no_written_plugin_serves_is_its_own_words() {
        use arrow::datatypes::{DataType, Field, Schema};

        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("v", DataType::Float64, false),
        ]));
        DataProduct::register("toy-stored.levels", "Levels.", &[], schema).unwrap();
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let hub: std::sync::Arc<dyn HistoryPlane> = std::sync::Arc::new(streaming(unasked()));
        let reply = intercept(
            &get("/get/toy-stored.levels?symbols=index:$TOY&store_only=1"),
            &store,
            &hub,
            1_000,
            &|_| None,
        )
        .expect("a data route");
        assert_eq!(
            (reply.status, body(&reply)),
            (
                400,
                json!({
                    "error": "bad_ask",
                    "reason": "get/toy-stored.levels takes class, provider, refresh, wait, symbols, from, to, limit, at, where, sort_by; not store_only",
                })
            )
        );
    }

    #[test]
    fn a_depth_answer_carries_its_providers_book_scope() {
        use std::sync::Arc;
        use taji_brokerage::Source;
        use taji_brokerage::reference::depth;
        use taji_plugin::vendor::{BookScope, Facts, Plan, Seated, Unit, VendorError};
        use taji_trading::hub::Vendors;

        static SCOPED: Facts = Facts {
            id: "depthscoped",
            book: &[(
                InstrumentClass::Equity,
                BookScope {
                    levels: Some(10),
                    venues: Some(&["XNAS"]),
                },
            )],
            ..Facts::NONE
        };
        static UNSCOPED: Facts = Facts {
            id: "depthunscoped",
            book: &[],
            ..Facts::NONE
        };

        struct Stub(&'static Facts);

        #[taji_plugin::async_trait]
        impl taji_plugin::vendor::Source for Stub {
            fn facts(&self) -> &'static Facts {
                self.0
            }
            fn seat(&self, _: &taji_plugin::Cx) -> Option<Seated> {
                None
            }
            async fn probe(&self, _: &taji_plugin::Cx) -> Option<Plan> {
                None
            }
            async fn read(&self, _: &taji_plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
                Err(VendorError::NoSource(self.0.id.into()))
            }
        }

        let mut vendors = Vendors::default();
        vendors
            .add(
                vec![
                    Arc::new(|| Arc::new(Stub(&SCOPED))),
                    Arc::new(|| Arc::new(Stub(&UNSCOPED))),
                ],
                Vec::new(),
                Vec::new(),
            )
            .expect("admitted");

        let scoped = ProviderId::from_wire("depthscoped").expect("registered");
        let unscoped = ProviderId::from_wire("depthunscoped").expect("registered");

        let ask = |item: &str, provider: ProviderId| {
            let subject: Subject = item.parse().expect("subject");
            let sym = item.split_once(':').expect("kind:sym").1;
            let batch = depth::to_batch(&[depth::Row {
                symbol: sym.into(),
                ts_event: 1,
                ts_init: 1,
                level: 0,
                count: None,
                ..Default::default()
            }])
            .expect("depth batch");
            let answer = Answer {
                product: DataProduct::Depth,
                parts: vec![Part {
                    tried: Vec::new(),
                    symbol: Some(subject.clone()),
                    class: subject.class(),
                    provider: Some(provider),
                    source: Source::Vendor,
                    fetched_at_utc: Some(NOW),
                    through_utc: None,
                    count: 1,
                    clamped: false,
                    rows: Rows::Batch(batch),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            };
            let reply = arrow_reply(
                DataProduct::Depth,
                Ok(Ok(Page {
                    answer,
                    cursor: None,
                })),
                Meta {
                    asked: None,
                    basis: Adjustment::SplitSpinoff,
                },
            );
            assert_eq!(reply.status, 200, "{}", body(&reply));
            taji_brokerage::read::decode_ipc(&reply.body)
                .expect("arrow")
                .schema()
                .metadata()
                .clone()
        };

        let meta = ask("equity:AAPL", scoped);
        assert_eq!(
            serde_json::from_str::<Value>(
                meta.get(read_meta::SCOPE)
                    .expect("scope metadata on scoped provider")
            )
            .expect("scope json"),
            json!({"levels": 10, "venues": ["XNAS"]})
        );

        let other_class = ask("future:ESZ26", scoped);
        assert!(
            !other_class.contains_key(read_meta::SCOPE),
            "no scope for unstated class: {other_class:?}"
        );

        let none = ask("equity:AAPL", unscoped);
        assert!(
            !none.contains_key(read_meta::SCOPE),
            "no scope when provider states none: {none:?}"
        );
    }

    /// A stored `cells` product `toy-heat.<name>`, seated so `every` folds it.
    pub(in crate::wire) fn heat(name: &str) -> DataProduct {
        let word = format!("toy-heat.{name}");
        let product = DataProduct::register(&word, "A heatmap.", &[], heat_schema()).unwrap();
        crate::plugin::declare_fold(&word, Fold::Cells, &[]);
        product
    }

    /// [`heat`]'s columns.
    fn heat_schema() -> arrow::datatypes::SchemaRef {
        use arrow::datatypes::{DataType, Field, Schema};
        use taji_brokerage::read::DEC;
        let list = |item| DataType::List(std::sync::Arc::new(Field::new("item", item, false)));
        std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("span_ms", DataType::Int64, false),
            Field::new("step", DEC, false),
            Field::new("price", list(DEC), false),
            Field::new("value", list(DataType::Float64), false),
            Field::new("knowable_utc", DataType::Int64, false),
            Field::new("recorded", DataType::Boolean, false),
            Field::new("version", DataType::Utf8, false),
        ]))
    }

    /// One base row: `ts_ms`, `span_ms`, `(price, value)` cells.
    pub(in crate::wire) type HeatRow = (i64, i64, Vec<(f64, f64)>);

    /// `rows` of `product` ([`heat`]) on a 0.25 step, each knowable the second after its own.
    pub(in crate::wire) fn heat_rows(product: DataProduct, rows: &[HeatRow]) -> RecordBatch {
        use arrow::array::{
            ArrayRef, BooleanArray, Decimal128Array, Float64Array, Int64Array, ListArray,
            StringArray,
        };
        use arrow::datatypes::DataType;
        use taji_brokerage::read::DEC;
        let schema = product.own().unwrap().schema.clone();
        let item = |i: usize| match schema.field(i).data_type() {
            DataType::List(item) => item.clone(),
            _ => unreachable!("a list column"),
        };
        let dec = |v: f64| (v * 1e10).round() as i128;
        let ints = |f: &dyn Fn(&HeatRow) -> i64| -> ArrayRef {
            std::sync::Arc::new(Int64Array::from_iter_values(rows.iter().map(f)))
        };
        let offsets = arrow::buffer::OffsetBuffer::from_lengths(rows.iter().map(|r| r.2.len()));
        let cells = rows.iter().flat_map(|r| r.2.iter());
        let prices = Decimal128Array::from_iter_values(cells.clone().map(|c| dec(c.0)));
        let values = Float64Array::from_iter_values(cells.map(|c| c.1));
        let n = rows.len();
        let columns: Vec<ArrayRef> = vec![
            ints(&|r| r.0.div_euclid(1000)),
            ints(&|r| r.0),
            ints(&|r| r.1),
            std::sync::Arc::new(Decimal128Array::from(vec![dec(0.25); n]).with_data_type(DEC)),
            std::sync::Arc::new(ListArray::new(
                item(4),
                offsets.clone(),
                std::sync::Arc::new(prices.with_data_type(DEC)),
                None,
            )),
            std::sync::Arc::new(ListArray::new(
                item(5),
                offsets,
                std::sync::Arc::new(values),
                None,
            )),
            ints(&|r| r.0.div_euclid(1000) + 1),
            std::sync::Arc::new(BooleanArray::from(vec![true; n])),
            std::sync::Arc::new(StringArray::from(vec!["0.1.0"; n])),
        ];
        RecordBatch::try_new(schema, columns).unwrap()
    }

    /// `.0`'s rows as a plugin's record serves them: `[from, to)` on `ts_utc`, knowable by `at`,
    /// the first `limit` cut to whole seconds (the first second whole), clamped past it with
    /// `through_utc` the first second left out.
    pub(in crate::wire) struct Heat(pub(in crate::wire) RecordBatch);

    impl Heat {
        fn ts(&self) -> &[i64] {
            use arrow::array::AsArray;
            use arrow::datatypes::Int64Type;
            let ts = self.0.column_by_name("ts_utc").unwrap();
            ts.as_primitive::<Int64Type>().values()
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Heat {
        fn newest_before(&self, _: &taji_brokerage::Get, _: &Subject, before: i64) -> Option<i64> {
            let ts = self.ts();
            ts.partition_point(|&t| t < before)
                .checked_sub(1)
                .map(|i| ts[i])
        }

        async fn get(
            &self,
            g: &taji_brokerage::Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            use arrow::array::AsArray;
            use arrow::datatypes::Int64Type;
            let ts = self.ts();
            let known = (self.0.column_by_name("knowable_utc").unwrap())
                .as_primitive::<Int64Type>()
                .values();
            let from = g.from.unwrap_or(i64::MIN);
            let lo = ts.partition_point(|&t| t < from);
            let mut hi = ts.partition_point(|&t| t < g.to);
            if let Some(at) = g.at {
                hi = lo + known[lo..hi].partition_point(|&k| k <= at);
            }
            let limit = g.limit.unwrap_or(usize::MAX);
            let clamped = hi - lo > limit;
            let mut through_utc = None;
            if clamped {
                let end = ts[lo + limit].max(ts[lo] + 1);
                hi = lo + ts[lo..hi].partition_point(|&t| t < end);
                through_utc = Some(end);
            }
            let rows = self.0.slice(lo, hi - lo);
            Ok(Ok(Answer {
                product: g.product,
                parts: vec![Part {
                    tried: Vec::new(),
                    symbol: g.symbols.first().cloned(),
                    class: Some(InstrumentClass::Index),
                    provider: Some(ProviderId::register("toy-heat").unwrap()),
                    source: Source::Store,
                    fetched_at_utc: Some(NOW),
                    through_utc,
                    count: rows.num_rows(),
                    clamped,
                    rows: Rows::Batch(rows),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            }))
        }

        async fn fetch(
            &self,
            _: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            unreachable!()
        }
    }

    /// `path` read off `rows` at [`NOW`].
    pub(in crate::wire) fn heat_read(rows: RecordBatch, path: &str) -> Reply {
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        intercept(&get(path), &store, &plane_of(Heat(rows)), NOW, &|_| None).expect("a data route")
    }

    /// Folded rows' `ts_utc`, `span_ms`, `value` and `forming`.
    pub(in crate::wire) type HeatAnswer = Vec<(i64, i64, Vec<f64>, bool)>;

    /// Each folded row's `ts_utc`, `span_ms`, `value` and `forming`.
    pub(in crate::wire) fn heat_answer(reply: &Reply) -> HeatAnswer {
        use arrow::array::AsArray;
        use arrow::datatypes::{Float64Type, Int64Type};
        assert_eq!(reply.status, 200, "{}", body(reply));
        let rows = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
        let int = |name: &str, i: usize| {
            (rows.column_by_name(name).unwrap())
                .as_primitive::<Int64Type>()
                .value(i)
        };
        let value = rows.column_by_name("value").unwrap().as_list::<i32>();
        let forming = rows.column_by_name("forming").unwrap().as_boolean();
        (0..rows.num_rows())
            .map(|i| {
                let cells = value.value(i);
                let cells = cells.as_primitive::<Float64Type>().values().to_vec();
                (int("ts_utc", i), int("span_ms", i), cells, forming.value(i))
            })
            .collect()
    }

    /// A UTC minute an hour before [`NOW`].
    const T0: i64 = NOW - 3_600;

    /// Rows at T0, +1, +5 and +6 s.
    fn four_rows() -> Vec<HeatRow> {
        vec![
            (T0 * 1000, 1000, vec![(100.0, 1.0), (100.25, 4.0)]),
            ((T0 + 1) * 1000, 1000, vec![(100.25, 2.0), (100.5, 7.0)]),
            ((T0 + 5) * 1000, 1000, vec![(100.0, 3.0)]),
            ((T0 + 6) * 1000, 1000, vec![(100.0, 1.0)]),
        ]
    }

    #[test]
    fn every_folds_each_slice_to_the_max_per_price() {
        let product = heat("forming");
        let reply = heat_read(
            heat_rows(product, &four_rows()),
            &format!("/get/toy-heat.forming?symbols=index:$TOY&from={T0}&every=5"),
        );
        assert_eq!(
            heat_answer(&reply),
            [
                (T0, 5000, vec![1.0, 4.0, 7.0], false),
                (T0 + 5, 5000, vec![3.0], false),
            ]
        );
    }

    #[test]
    fn every_folds_from_a_tenth_of_a_second() {
        let product = heat("tenth");
        let rows = heat_rows(
            product,
            &[
                (T0 * 1000, 100, vec![(100.0, 1.0)]),
                (T0 * 1000 + 100, 100, vec![(100.25, 2.0)]),
            ],
        );
        let ask = |every| {
            let to = T0 + 1;
            format!("/get/toy-heat.tenth?symbols=index:$TOY&from={T0}&to={to}&every={every}")
        };
        let folded = heat_read(rows.clone(), &ask("0.1"));
        assert_eq!(
            heat_answer(&folded),
            [(T0, 100, vec![1.0], false), (T0, 100, vec![2.0], false),]
        );
        let refused = heat_read(rows, &ask("0.099"));
        assert_eq!(
            (refused.status, body(&refused)["reason"].clone()),
            (
                400,
                json!("every is seconds to the millisecond, 0.1 to 3600: not `0.099`")
            )
        );
    }

    /// A [`heat`] product whose `value` sums.
    fn summed(name: &str) -> DataProduct {
        let product = heat(name);
        crate::plugin::declare_fold(product.wire(), Fold::Cells, &["value"]);
        product
    }

    /// Thursday 2027-01-14 09:30 ET, a regular open.
    const OPEN: i64 = NOW - 63_000;

    #[test]
    fn timeframe_sums_each_bars_rows_per_price_from_the_start_of_the_bar_holding_from() {
        let product = summed("bars-1m");
        let rows = [
            (OPEN * 1000, 1000, vec![(100.0, 1.0), (100.25, 4.0)]),
            ((OPEN + 30) * 1000, 1000, vec![(100.25, 2.0), (100.5, 7.0)]),
            ((OPEN + 65) * 1000, 1000, vec![(100.0, 3.0)]),
            ((OPEN + 66) * 1000, 1000, vec![(100.0, 1.0)]),
        ];
        let reply = heat_read(
            heat_rows(product, &rows),
            &format!(
                "/get/toy-heat.bars-1m?symbols=equity:AAPL&from={}&timeframe=1m&session=regular",
                OPEN + 20
            ),
        );
        assert_eq!(
            heat_answer(&reply),
            [
                (OPEN, 60_000, vec![1.0, 6.0, 7.0], false),
                (OPEN + 60, 60_000, vec![4.0], false),
            ]
        );
    }

    #[test]
    fn an_equity_1h_regular_fold_starts_its_bars_at_the_open_and_drops_premarket_rows() {
        let product = summed("bars-1h");
        // 09:00, 09:45, 10:15 and 10:45 ET.
        let rows = [
            ((OPEN - 1_800) * 1000, 1000, vec![(100.0, 9.0)]),
            ((OPEN + 900) * 1000, 1000, vec![(100.0, 1.0)]),
            ((OPEN + 2_700) * 1000, 1000, vec![(100.0, 2.0)]),
            ((OPEN + 4_500) * 1000, 1000, vec![(100.0, 5.0)]),
        ];
        let reply = heat_read(
            heat_rows(product, &rows),
            &format!(
                "/get/toy-heat.bars-1h?symbols=equity:AAPL&from={}&timeframe=1h&session=regular",
                OPEN - 3_600
            ),
        );
        assert_eq!(
            heat_answer(&reply),
            [
                (OPEN, 3_600_000, vec![3.0], false),
                (OPEN + 3_600, 3_600_000, vec![5.0], false),
            ]
        );
    }

    #[test]
    fn a_fold_takes_one_of_every_an_intraday_timeframe_or_grid() {
        let product = summed("bars-refused");
        let rows = heat_rows(product, &four_rows());
        for (words, why) in [
            (
                "every=5&timeframe=1m",
                "a fold takes one of `every`, `timeframe` and `grid`: not `every` and `timeframe`",
            ),
            (
                "every=5&grid=session",
                "a fold takes one of `every`, `timeframe` and `grid`: not `every` and `grid`",
            ),
            (
                "timeframe=1m&grid=range",
                "a fold takes one of `every`, `timeframe` and `grid`: not `timeframe` and `grid`",
            ),
            ("timeframe=D", "timeframe folds to intraday bars: not `D`"),
            (
                "every=session",
                "every is seconds to the millisecond, 0.1 to 3600: not `session`",
            ),
            ("grid=5", "grid is `session` or `range`: not `5`"),
        ] {
            let path = format!("/get/toy-heat.bars-refused?symbols=equity:AAPL&from={T0}&{words}");
            let reply = heat_read(rows.clone(), &path);
            assert_eq!(reply.status, 400, "{words}");
            assert_eq!(body(&reply)["reason"], why);
        }
    }

    /// A [`heat`] product taking a `span_ms` word of 100 to 60,000, stored or not.
    fn spanned(name: &str, stored: bool) -> DataProduct {
        let word = format!("toy-heat.{name}");
        let words = [("span_ms".to_string(), "1000".to_string())];
        let product = DataProduct::register(&word, "A heatmap.", &words, heat_schema()).unwrap();
        crate::plugin::declare_fold(&word, Fold::Cells, &[]);
        let span: taji_plugin::Word = serde_json::from_value(json!({
            "name": "span_ms", "type": "int", "default": 1000, "min": 100, "max": 60000,
        }))
        .unwrap();
        crate::plugin::declare_product_words(&word, vec![span]);
        crate::plugin::declare_stored(&word, stored);
        product
    }

    /// A plugin's history of a [`spanned`] product: a row a column of the asked `span_ms`
    /// (1,000 unasked), its one cell's value that span; each ask's `span_ms` kept.
    struct Sliced(
        DataProduct,
        std::sync::Arc<std::sync::Mutex<Vec<Option<String>>>>,
    );

    #[async_trait::async_trait]
    impl HistoryPlane for Sliced {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            let asked = g.words.get("span_ms").cloned();
            self.1.lock().unwrap().push(asked.clone());
            let span: i64 = asked.map_or(1000, |s| s.parse().unwrap());
            let from = g.from.unwrap() * 1000;
            let rows: Vec<HeatRow> = (from.div_euclid(span)..(g.to * 1000).div_euclid(span))
                .map(|i| (i * span, span, vec![(100.0, span as f64)]))
                .collect();
            Heat(heat_rows(self.0, &rows)).get(g, policy, now).await
        }

        async fn fetch(
            &self,
            _: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            unreachable!()
        }
    }

    /// `query` on [`spanned`] `name`: the folded rows and each ask's `span_ms`.
    fn sliced_read(name: &str, stored: bool, query: &str) -> (HeatAnswer, Vec<Option<String>>) {
        let product = spanned(name, stored);
        let asked = std::sync::Arc::default();
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let path = format!(
            "/get/toy-heat.{name}?symbols=index:$TOY&from={T0}&to={}&{query}",
            T0 + 120
        );
        let plane = plane_of(Sliced(product, std::sync::Arc::clone(&asked)));
        let reply = intercept(&get(&path), &store, &plane, NOW, &|_| None).expect("a data route");
        let asked = asked.lock().unwrap().clone();
        (heat_answer(&reply), asked)
    }

    #[test]
    fn every_asks_an_unstored_cells_product_at_its_step_where_span_ms_admits_it() {
        let (rows, asked) = sliced_read("at-step", false, "every=60");
        assert_eq!(
            rows,
            [
                (T0, 60_000, vec![60_000.0], false),
                (T0 + 60, 60_000, vec![60_000.0], false),
            ]
        );
        assert!(
            asked.iter().all(|a| a.as_deref() == Some("60000")),
            "{asked:?}"
        );
        let (rows, asked) = sliced_read("over-max", false, "every=120");
        assert_eq!(rows, [(T0, 120_000, vec![1000.0], false)]);
        assert!(asked.iter().all(Option::is_none), "{asked:?}");
    }

    #[test]
    fn every_asks_a_stored_product_or_a_named_span_ms_at_its_step_as_before() {
        let (rows, asked) = sliced_read("stored", true, "every=60");
        assert_eq!(
            rows,
            [
                (T0, 60_000, vec![1000.0], false),
                (T0 + 60, 60_000, vec![1000.0], false),
            ]
        );
        assert!(asked.iter().all(Option::is_none), "{asked:?}");
        let (_, asked) = sliced_read("named", false, "every=60&span_ms=60000");
        assert!(
            asked.iter().all(|a| a.as_deref() == Some("60000")),
            "{asked:?}"
        );
    }

    /// The window names its heatmap's default `span_ms`, 1000: a read at a minute's step then
    /// asked 60 one-second columns a slice, ~1,000 tape calls for a zoomed-out view.
    #[test]
    fn every_asks_a_named_span_ms_finer_than_its_step_at_the_step() {
        let (rows, asked) = sliced_read("finer", false, "every=60&span_ms=1000");
        assert_eq!(
            rows,
            [
                (T0, 60_000, vec![60_000.0], false),
                (T0 + 60, 60_000, vec![60_000.0], false),
            ]
        );
        assert!(
            asked.iter().all(|a| a.as_deref() == Some("60000")),
            "{asked:?}"
        );
    }

    /// A `values` product `toy-heat.<name>` of a `bid`, seated so `every` folds it.
    pub(in crate::wire) fn quotes_of(
        name: &str,
        rows: &[(i64, f64)],
    ) -> (DataProduct, RecordBatch) {
        use arrow::array::{Float64Array, Int64Array};
        use arrow::datatypes::{DataType, Field, Schema};
        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("bid", DataType::Float64, false),
            Field::new("knowable_utc", DataType::Int64, false),
        ]));
        let word = format!("toy-heat.{name}");
        let product = DataProduct::register(&word, "A quote.", &[], schema.clone()).unwrap();
        crate::plugin::declare_fold(&word, Fold::Last, &[]);
        let ints = |f: fn(i64) -> i64| Int64Array::from_iter_values(rows.iter().map(|r| f(r.0)));
        let batch = RecordBatch::try_new(
            schema,
            vec![
                std::sync::Arc::new(ints(|s| s)),
                std::sync::Arc::new(ints(|s| s * 1000)),
                std::sync::Arc::new(Float64Array::from_iter_values(rows.iter().map(|r| r.1))),
                std::sync::Arc::new(ints(|s| s + 1)),
            ],
        )
        .unwrap();
        (product, batch)
    }

    #[test]
    fn every_folds_values_to_each_slices_last_row_seeded_by_the_newest_before_from() {
        use arrow::array::AsArray;
        use arrow::datatypes::{Float64Type, Int64Type};
        let from = NOW - 7_200;
        let ticks: Vec<(i64, f64)> = (0..7_200).map(|s| (from + s, s as f64)).collect();
        let read = |name: &str, rows: &[(i64, f64)]| {
            let (_, batch) = quotes_of(name, rows);
            let path = format!("/get/toy-heat.{name}?symbols=index:$TOY&from={from}&every=5");
            let reply = heat_read(batch, &path);
            assert_eq!(reply.status, 200, "{}", body(&reply));
            let rows = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
            let col = |name: &str| rows.column_by_name(name).unwrap().clone();
            let (ts, bid, forming) = (col("ts_utc"), col("bid"), col("forming"));
            (0..rows.num_rows())
                .map(|i| {
                    (
                        ts.as_primitive::<Int64Type>().value(i),
                        bid.as_primitive::<Float64Type>().value(i),
                        forming.as_boolean().value(i),
                    )
                })
                .collect::<Vec<_>>()
        };
        let want: Vec<(i64, f64, bool)> = (0..1_440)
            .map(|k| (from + k * 5, (k * 5 + 4) as f64, false))
            .collect();
        assert_eq!(read("bbo", &ticks), want);
        let old = from - 3 * 86_400;
        let seeded = [vec![(old, -1.0)], ticks].concat();
        assert_eq!(
            read("bbo-seeded", &seeded),
            [vec![(old, -1.0, false)], want].concat()
        );
    }

    /// A `values` product `toy-heat.<name>` of a summed `delta`, of `(second, delta)` rows.
    fn deltas_of(name: &str, rows: &[(i64, Option<f64>)]) -> RecordBatch {
        use arrow::array::{Float64Array, Int64Array};
        use arrow::datatypes::{DataType, Field, Schema};
        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("delta", DataType::Float64, true),
            Field::new("knowable_utc", DataType::Int64, false),
        ]));
        let word = format!("toy-heat.{name}");
        DataProduct::register(&word, "A delta.", &[], schema.clone()).unwrap();
        crate::plugin::declare_fold(&word, Fold::Last, &["delta"]);
        RecordBatch::try_new(
            schema,
            vec![
                std::sync::Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0))),
                std::sync::Arc::new(Float64Array::from_iter(rows.iter().map(|r| r.1))),
                std::sync::Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0 + 1))),
            ],
        )
        .unwrap()
    }

    #[test]
    fn running_serves_each_summed_column_as_its_total_from_from_restarting_at_a_later_from() {
        use arrow::array::AsArray;
        use arrow::datatypes::{Float64Type, Int64Type};
        let rows = deltas_of(
            "running",
            &[
                (T0, Some(1.0)),
                (T0 + 30, Some(2.0)),
                (T0 + 60, None),
                (T0 + 120, Some(-1.0)),
            ],
        );
        let read = |from: i64| {
            let path = format!(
                "/get/toy-heat.running?symbols=index:$TOY&from={from}&to={}&every=60&running=1",
                T0 + 180
            );
            let reply = heat_read(rows.clone(), &path);
            assert_eq!(reply.status, 200, "{}", body(&reply));
            let got = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
            let ts = got
                .column_by_name("ts_utc")
                .unwrap()
                .as_primitive::<Int64Type>();
            let delta = got
                .column_by_name("delta")
                .unwrap()
                .as_primitive::<Float64Type>();
            ts.values()
                .iter()
                .copied()
                .zip(delta.iter())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read(T0 + 20),
            [(T0, Some(3.0)), (T0 + 60, Some(3.0)), (T0 + 120, Some(2.0))]
        );
        // The newest row before `from` seeds the first slice, which keeps its own.
        assert_eq!(
            read(T0 + 60),
            [(T0, Some(2.0)), (T0 + 60, None), (T0 + 120, Some(-1.0))]
        );
    }

    #[test]
    fn running_needs_a_fold_step_and_is_1() {
        let rows = deltas_of("running-refused", &[(T0, Some(1.0))]);
        for (words, why) in [
            ("running=1", "running needs every, timeframe or grid"),
            ("every=60&running=yes", "running is 1: not `yes`"),
        ] {
            let path =
                format!("/get/toy-heat.running-refused?symbols=index:$TOY&from={T0}&{words}");
            let reply = heat_read(rows.clone(), &path);
            assert_eq!(reply.status, 400, "{words}");
            assert_eq!(body(&reply)["reason"], why);
        }
        let prints = prints_of(
            "running-marks",
            &[(T0 * 1000, 100 * 10_000_000_000, 1.0, 1)],
        );
        let path =
            format!("/get/toy-heat.running-marks?symbols=index:$TOY&from={T0}&every=60&running=1");
        let reply = heat_read(prints, &path);
        assert_eq!(reply.status, 400);
        assert_eq!(
            body(&reply)["reason"],
            "running totals a series: `toy-heat.running-marks` folds to marks"
        );
    }

    #[test]
    fn min_size_keeps_the_large_rows_then_the_limit() {
        use arrow::array::AsArray;
        use arrow::datatypes::Float64Type;
        let price = 100 * 10_000_000_000;
        let prints: Vec<(i64, i128, f64, i64)> = [1.0, 7.0, 3.0, 9.0, 5.0, 8.0]
            .into_iter()
            .zip(0..)
            .map(|(size, i)| ((T0 + i) * 1000, price, size, 1))
            .collect();
        let rows = prints_of("min-size", &prints);
        let sizes = |words: &str| {
            let path = format!("/get/toy-heat.min-size?symbols=index:$TOY&{words}");
            let reply = heat_read(rows.clone(), &path);
            assert_eq!(reply.status, 200, "{}", body(&reply));
            let got = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
            let size = got
                .column_by_name("size")
                .unwrap()
                .as_primitive::<Float64Type>();
            size.values().to_vec()
        };
        assert_eq!(sizes("min_size=5&limit=2"), [5.0, 8.0]);
        assert_eq!(sizes(&format!("min_size=5&limit=2&from={T0}")), [7.0, 9.0]);
        assert_eq!(sizes("min_size=10"), Vec::<f64>::new());
    }

    #[test]
    fn min_size_is_an_integer_on_a_product_with_a_size() {
        let heat = heat_rows(heat("min-size-unsized"), &four_rows());
        let reply = heat_read(
            heat,
            "/get/toy-heat.min-size-unsized?symbols=index:$TOY&min_size=5",
        );
        assert_eq!(reply.status, 400);
        assert_eq!(
            body(&reply)["reason"],
            "min_size keeps rows by size: `toy-heat.min-size-unsized` has no size column"
        );
        let prints = prints_of(
            "min-size-zero",
            &[(T0 * 1000, 100 * 10_000_000_000, 1.0, 1)],
        );
        let reply = heat_read(
            prints,
            "/get/toy-heat.min-size-zero?symbols=index:$TOY&min_size=0",
        );
        assert_eq!(reply.status, 400);
        assert_eq!(
            body(&reply)["reason"],
            "min_size is an integer of 1 or more: not `0`"
        );
    }

    /// A `marks` product `toy-heat.<name>`, seated so `every` folds it, of `(ms, price at 10
    /// places, size, side)` prints.
    pub(in crate::wire) fn prints_of(name: &str, prints: &[(i64, i128, f64, i64)]) -> RecordBatch {
        use arrow::array::{Decimal128Array, Float64Array, Int64Array};
        use arrow::datatypes::{DataType, Field, Schema};
        use taji_brokerage::read::DEC;
        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("price", DEC, false),
            Field::new("size", DataType::Float64, false),
            Field::new("side", DataType::Int64, false),
            Field::new("knowable_utc", DataType::Int64, false),
        ]));
        let word = format!("toy-heat.{name}");
        DataProduct::register(&word, "A print.", &[], schema.clone()).unwrap();
        crate::plugin::declare_fold(&word, Fold::Sum, &[]);
        RecordBatch::try_new(
            schema,
            vec![
                std::sync::Arc::new(Int64Array::from_iter_values(
                    prints.iter().map(|p| p.0.div_euclid(1000)),
                )),
                std::sync::Arc::new(Int64Array::from_iter_values(prints.iter().map(|p| p.0))),
                std::sync::Arc::new(
                    Decimal128Array::from_iter_values(prints.iter().map(|p| p.1))
                        .with_data_type(DEC),
                ),
                std::sync::Arc::new(Float64Array::from_iter_values(prints.iter().map(|p| p.2))),
                std::sync::Arc::new(Int64Array::from_iter_values(prints.iter().map(|p| p.3))),
                std::sync::Arc::new(Int64Array::from_iter_values(
                    prints.iter().map(|p| p.0.div_euclid(1000) + 1),
                )),
            ],
        )
        .unwrap()
    }

    /// Each folded mark's `(ts_utc, price, side)` and its `size`; none `forming`.
    fn sums(reply: &Reply) -> BTreeMap<(i64, i128, i64), f64> {
        use arrow::array::AsArray;
        use arrow::datatypes::{Decimal128Type, Float64Type, Int64Type};
        assert_eq!(reply.status, 200, "{}", body(reply));
        let rows = taji_brokerage::read::decode_ipc(&reply.body).unwrap();
        let col = |name: &str| rows.column_by_name(name).unwrap().clone();
        let (ts, price, side, size) = (col("ts_utc"), col("price"), col("side"), col("size"));
        assert!(!col("forming").as_boolean().iter().any(|f| f == Some(true)));
        (0..rows.num_rows())
            .map(|i| {
                let key = (
                    ts.as_primitive::<Int64Type>().value(i),
                    price.as_primitive::<Decimal128Type>().value(i),
                    side.as_primitive::<Int64Type>().value(i),
                );
                (key, size.as_primitive::<Float64Type>().value(i))
            })
            .collect()
    }

    #[test]
    fn every_sums_marks_per_price_and_side_a_closed_slice_past_a_clamped_piece() {
        // 12,000 prints in 10 minutes at 4 prices, the last half minute in the minute holding now.
        let start = NOW - 570;
        let prints: Vec<(i64, i128, f64, i64)> = (0..12_000_i64)
            .map(|i| {
                let side = if (i / 4) % 2 == 0 { 1 } else { -1 };
                let price = i128::from(100 + i % 4) * 10_000_000_000;
                (start * 1000 + i * 50, price, (i % 7 + 1) as f64, side)
            })
            .collect();
        let mut want: BTreeMap<(i64, i128, i64), f64> = BTreeMap::new();
        for &(ms, price, size, side) in &prints {
            let minute = ms.div_euclid(60_000) * 60;
            if minute < NOW {
                *want.entry((minute, price, side)).or_default() += size;
            }
        }
        let reply = heat_read(
            prints_of("prints", &prints),
            &format!(
                "/get/toy-heat.prints?symbols=index:$TOY&from={start}&to={}&every=60",
                NOW + 60
            ),
        );
        let got = sums(&reply);
        assert_eq!(got.len(), 10 * 4 * 2);
        assert_eq!(got, want);
    }

    #[test]
    fn a_marks_slice_ended_by_now_is_final_with_no_row_after_it() {
        let price = 100 * 10_000_000_000;
        let prints = [(T0 * 1000 + 30_000, price, 2.0, 1)];
        let reply = heat_read(
            prints_of("last-minute", &prints),
            &format!("/get/toy-heat.last-minute?symbols=index:$TOY&from={T0}&every=60"),
        );
        assert_eq!(sums(&reply), BTreeMap::from([((T0, price, 1), 2.0)]));
    }

    #[test]
    fn the_newest_slice_is_final_once_a_row_at_its_end_is_recorded() {
        let product = heat("final");
        let mut rows = four_rows();
        rows.push(((T0 + 10) * 1000, 1000, vec![(100.0, 9.0)]));
        let reply = heat_read(
            heat_rows(product, &rows),
            &format!(
                "/get/toy-heat.final?symbols=index:$TOY&from={T0}&to={}&every=5",
                T0 + 10
            ),
        );
        let forming: Vec<bool> = heat_answer(&reply).into_iter().map(|r| r.3).collect();
        assert_eq!(forming, [false, false]);
    }

    #[test]
    fn at_leaves_out_the_slice_holding_it_and_finalises_those_ending_by_it() {
        let product = heat("at");
        let mut rows = four_rows();
        rows.push(((T0 + 10) * 1000, 1000, vec![(100.0, 9.0)]));
        let rows = heat_rows(product, &rows);
        let read = |at: i64| {
            let path = format!("/get/toy-heat.at?symbols=index:$TOY&from={T0}&at={at}&every=5");
            let folded = heat_answer(&heat_read(rows.clone(), &path));
            folded.into_iter().map(|r| (r.0, r.3)).collect::<Vec<_>>()
        };
        assert_eq!(read(T0 + 8), [(T0, false)]);
        assert_eq!(read(T0 + 11), [(T0, false), (T0 + 5, false)]);
    }

    #[test]
    fn a_folded_slice_with_no_row_after_it_is_final_once_now_passes_its_end() {
        let (minute, future) = (OPEN, NOW - 600);
        let cases = [
            ("equity:AAPL", minute, "timeframe=1m&session=regular"),
            ("future:ESZ26", future, "timeframe=1m&session=extended"),
            ("index:$TOY", minute, "every=60"),
        ];
        for (n, (item, minute, fold)) in cases.into_iter().enumerate() {
            let name = format!("closed-{n}");
            let rows = [
                ((minute + 10) * 1000, 1000, vec![(100.0, 1.0)]),
                ((minute + 20) * 1000, 1000, vec![(100.25, 2.0)]),
            ];
            let rows = heat_rows(heat(&name), &rows);
            let read = |to: i64, now: i64| {
                let path =
                    format!("/get/toy-heat.{name}?symbols={item}&from={minute}&to={to}&{fold}");
                let cache = tempfile::tempdir().unwrap();
                let store = Store::new(cache.path().to_path_buf());
                let reply = intercept(
                    &get(&path),
                    &store,
                    &plane_of(Heat(rows.clone())),
                    now,
                    &|_| None,
                );
                let folded = heat_answer(&reply.expect("a data route"));
                folded.into_iter().map(|r| (r.0, r.3)).collect::<Vec<_>>()
            };
            for to in [minute + 60, minute + 120] {
                assert_eq!(read(to, minute + 60), [(minute, false)], "{fold} to {to}");
                assert_eq!(read(to, minute + 61), [(minute, false)], "{fold} to {to}");
            }
            assert_eq!(read(minute + 30, minute + 30), [(minute, true)], "{fold}");
            assert_eq!(read(minute + 60, minute + 59), [(minute, true)], "{fold}");
        }
    }

    #[test]
    fn every_is_refused_off_a_shapeless_product_out_of_range_under_the_span_or_over_the_rows() {
        let product = heat("refused");
        let rows = heat_rows(product, &four_rows());
        let refused = |path: &str| {
            let reply = heat_read(rows.clone(), path);
            let body = body(&reply);
            (reply.status, body["error"].clone(), body["reason"].clone())
        };
        let ask = |words: &str| format!("/get/toy-heat.refused?symbols=index:$TOY&{words}");
        assert_eq!(
            refused("/get/bars?symbols=equity:AAPL&from=1&every=5"),
            (
                400,
                json!("bad_ask"),
                json!("`every` folds a feature product's rows: `bars` has no shape")
            )
        );
        assert_eq!(
            refused("/get/bars?symbols=equity:AAPL&from=1&grid=session").2,
            json!("`grid` folds a feature product's rows: `bars` has no shape")
        );
        for every in ["0.099", "3601", "1.0005", "x", ".5"] {
            let (status, _, reason) = refused(&ask(&format!("from={T0}&every={every}")));
            assert_eq!(status, 400, "{every}");
            assert!(reason.as_str().unwrap().contains("0.1 to 3600"), "{reason}");
        }
        assert_eq!(
            refused(&ask(&format!("from={T0}&every=0.5"))),
            (
                400,
                json!("bad_ask"),
                json!(
                    "a fold's step of 500 ms is under `toy-heat.refused`'s column span of 1000 ms"
                )
            )
        );
        assert_eq!(refused(&ask("every=5")).0, 400);
        let (status, error, reason) = refused(&ask(&format!("from={}&every=1", NOW - 86_400)));
        assert_eq!((status, error), (422, json!("too_many_rows")));
        assert!(
            (reason.as_str().unwrap()).contains("narrow from/to or raise every"),
            "{reason}"
        );
    }

    #[test]
    fn a_fold_whose_piece_is_clamped_reads_on_from_its_through_and_folds_it_whole() {
        let product = heat("dense");
        let n = i64::try_from(MAX_LIMIT).unwrap();
        let rows: Vec<HeatRow> = (0..=n)
            .map(|i| (T0 * 1000 + i * 100, 100, vec![(100.0, i as f64)]))
            .collect();
        let reply = heat_read(
            heat_rows(product, &rows),
            &format!("/get/toy-heat.dense?symbols=index:$TOY&from={T0}&every=1"),
        );
        let mut want: Vec<_> = (0..n / 10)
            .map(|s| (T0 + s, 1000, vec![(s * 10 + 9) as f64], false))
            .collect();
        want.push((T0 + n / 10, 1000, vec![n as f64], false));
        assert_eq!(heat_answer(&reply), want);
    }

    /// A plugin that holds nothing until a read reaching [`NOW`] reads its source, and refuses a
    /// span of earlier hours until then.
    struct FirstRead(Heat, std::sync::atomic::AtomicBool);

    #[async_trait::async_trait]
    impl HistoryPlane for FirstRead {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<Answer, taji_brokerage::Miss>, ReadError> {
            use std::sync::atomic::Ordering::SeqCst;
            if g.to < NOW && !self.1.load(SeqCst) {
                return Err(ReadError::Vendor {
                    tried: Vec::new(),
                    provider: ProviderId::register("toy-heat").unwrap(),
                    reason: "nothing read yet".into(),
                });
            }
            self.1.store(true, SeqCst);
            self.0.get(g, policy, now).await
        }

        async fn fetch(
            &self,
            _: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<Answer, ReadError> {
            unreachable!()
        }
    }

    #[test]
    fn a_fold_to_now_reads_its_newest_piece_first_and_folds_its_rows_in_order() {
        let product = heat("first-read");
        let from = NOW - 2 * 86_400;
        let rows = [(from, 1.0), (T0, 2.0), (NOW - 5, 3.0)]
            .map(|(ts, value)| (ts * 1000, 1000, vec![(100.0, value)]));
        let read = |to: i64| {
            let cache = tempfile::tempdir().expect("a temp cache");
            let store = Store::new(cache.path().to_path_buf());
            let plane = plane_of(FirstRead(
                Heat(heat_rows(product, &rows)),
                std::sync::atomic::AtomicBool::default(),
            ));
            let path =
                format!("/get/toy-heat.first-read?symbols=index:$TOY&from={from}&to={to}&every=60");
            intercept(&get(&path), &store, &plane, NOW, &|_| None).expect("a data route")
        };
        let reply = read(NOW);
        let values: Vec<_> = heat_answer(&reply).into_iter().map(|row| row.2).collect();
        assert_eq!(values, [[1.0], [2.0], [3.0]]);
        assert_eq!(read(NOW - 60).status, 502);
    }

    /// A 23-hour day of one row a second, 80 prices a row, read at `every=60`: the time printed.
    #[test]
    #[ignore = "a timing: run by name"]
    fn a_day_read_at_every_60_is_timed() {
        let product = heat("day");
        let from = T0 - 23 * 3_600;
        let rows: Vec<HeatRow> = (0..23 * 3_600)
            .map(|s: i64| {
                let mid = 5_000.0 + f64::from(i32::try_from(s % 400).unwrap()) * 0.25;
                let cells = (0..80)
                    .map(|i| (mid + f64::from(i - 40) * 0.25, f64::from(i * 7 % 50)))
                    .collect();
                ((from + s) * 1000, 1000, cells)
            })
            .collect();
        let rows = heat_rows(product, &rows);
        let path = format!(
            "/get/toy-heat.day?symbols=index:$TOY&from={from}&to={T0}&every=60&limit=10000"
        );
        let started = std::time::Instant::now();
        let reply = heat_read(rows, &path);
        let took = started.elapsed();
        let folded = heat_answer(&reply);
        println!(
            "a 23-hour day, 82,800 rows of 80 prices, at every=60: {} rows in {} ms",
            folded.len(),
            took.as_millis()
        );
        assert_eq!(folded.len(), 23 * 60);
    }

    /// An open `to` reads through now: a story stamped in now's own second
    /// is read by a span with no `to`, as a read at now reaches it.
    #[test]
    fn a_span_with_no_to_reads_a_row_stamped_now() {
        use taji_trading::hub::fake::{FakeStream, hold_product, stories};
        let _vendors = crate::wire::fixture::composed();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let from = NOW - 3_600;
        hold_product(
            &store,
            (DataProduct::News, InstrumentClass::Equity, Some("AAPL")),
            taji_alpaca::provider(),
            (from, NOW + 1),
            &stories(&[NOW], &["AAPL"]),
            NOW,
        );
        let alpaca: std::sync::Arc<dyn taji_brokerage::traits::LiveStream> = FakeStream::new();
        let hub = taji_trading::hub::Hub::stored(
            vec![(taji_alpaca::provider(), alpaca)],
            runtime.handle().clone(),
            store,
        );
        let reply = product(
            DataProduct::News,
            &format!("symbols=equity:AAPL&from={from}"),
            &*hub,
            NOW,
            None,
        );
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let batch = taji_brokerage::read::decode_ipc(&reply.body).expect("Arrow");
        assert_eq!(batch.num_rows(), 1);
    }

    /// A stored footprint `toy-fp-<name>.footprint`, seated off its manifest as a plugin's is:
    /// `figures = "footprint"`, registered with some of the figure columns.
    pub(in crate::wire) fn footprint(name: &str) -> DataProduct {
        use arrow::datatypes::{DataType, Field, Schema};
        use taji_brokerage::read::DEC;
        let id = format!("toy-fp-{name}");
        let manifest = taji_plugin::Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"F\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"f\"]\n\n[[products]]\nname = \"footprint\"\ndescription = \"F.\"\nshape = \"cells\"\nfigures = \"footprint\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"ts_ms\", type = \"int\" }}, {{ name = \"span_ms\", type = \"int\" }}, {{ name = \"price\", type = \"list<decimal>\" }}, {{ name = \"value\", type = \"list<float>\", fold = \"sum\" }}, {{ name = \"buy\", type = \"list<float>\", fold = \"sum\" }}, {{ name = \"sell\", type = \"list<float>\", fold = \"sum\" }}]\n"
        ));
        crate::plugin::set_product_words(&id, Some(&manifest));
        let list = |item| DataType::List(std::sync::Arc::new(Field::new("item", item, false)));
        let schema = std::sync::Arc::new(Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("span_ms", DataType::Int64, false),
            Field::new("price", list(DEC), false),
            Field::new("value", list(DataType::Float64), false),
            Field::new("buy", list(DataType::Float64), false),
            Field::new("sell", list(DataType::Float64), false),
            Field::new("row", DEC, true),
            Field::new("poc", DEC, true),
            Field::new("val", DEC, true),
            Field::new("vah", DEC, true),
            Field::new("volume", DataType::Float64, true),
            Field::new("delta", DataType::Float64, true),
            Field::new("max_delta", DataType::Float64, true),
            Field::new("min_delta", DataType::Float64, true),
            Field::new("knowable_utc", DataType::Int64, false),
        ]));
        DataProduct::register(&format!("{id}.footprint"), "F.", &[], schema).unwrap()
    }

    /// One footprint base row: `ts_ms` and `(price, buy, sell)` cells, a second long.
    type FootRow = (i64, Vec<(f64, f64, f64)>);

    /// `rows` of `product` ([`footprint`]), `value` each cell's `buy + sell`, figures null, each
    /// knowable the second after its own.
    fn foot_rows(product: DataProduct, rows: &[FootRow]) -> RecordBatch {
        use arrow::array::{ArrayRef, Decimal128Array, Float64Array, Int64Array, ListArray};
        use arrow::datatypes::DataType;
        use taji_brokerage::read::DEC;
        let schema = product.own().unwrap().schema.clone();
        let dec = |v: f64| (v * 1e10).round() as i128;
        let n = rows.len();
        let ints = |f: &dyn Fn(&FootRow) -> i64| -> ArrayRef {
            std::sync::Arc::new(Int64Array::from_iter_values(rows.iter().map(f)))
        };
        let offsets = arrow::buffer::OffsetBuffer::from_lengths(rows.iter().map(|r| r.1.len()));
        let cells = || rows.iter().flat_map(|r| r.1.iter());
        let listed = |i: usize, values: ArrayRef| -> ArrayRef {
            let DataType::List(item) = schema.field(i).data_type() else {
                unreachable!("a list column")
            };
            std::sync::Arc::new(ListArray::new(item.clone(), offsets.clone(), values, None))
        };
        let floats = |f: fn(&(f64, f64, f64)) -> f64| -> ArrayRef {
            std::sync::Arc::new(Float64Array::from_iter_values(cells().map(f)))
        };
        let null_dec: ArrayRef =
            std::sync::Arc::new(Decimal128Array::from(vec![None; n]).with_data_type(DEC));
        let null_float: ArrayRef = std::sync::Arc::new(Float64Array::from(vec![None; n]));
        let columns: Vec<ArrayRef> = vec![
            ints(&|r| r.0.div_euclid(1000)),
            ints(&|r| r.0),
            ints(&|_| 1000),
            listed(
                3,
                std::sync::Arc::new(
                    Decimal128Array::from_iter_values(cells().map(|c| dec(c.0)))
                        .with_data_type(DEC),
                ),
            ),
            listed(4, floats(|c| c.1 + c.2)),
            listed(5, floats(|c| c.1)),
            listed(6, floats(|c| c.2)),
            null_dec.clone(),
            null_dec.clone(),
            null_dec.clone(),
            null_dec,
            null_float.clone(),
            null_float.clone(),
            null_float.clone(),
            null_float,
            ints(&|r| r.0.div_euclid(1000) + 1),
        ];
        RecordBatch::try_new(schema, columns).unwrap()
    }

    /// A footprint's served row: `ts_utc`, `span_ms`, `price`, `value`, `row`, `poc`, `val`,
    /// `vah`, `volume`, `delta`, `max_delta`, `min_delta`; a decimal as its f64.
    type Figured = (
        i64,
        i64,
        Vec<f64>,
        Vec<f64>,
        [Option<f64>; 4],
        [Option<f64>; 4],
    );

    /// Each row `reply` serves, as [`Figured`].
    fn figured(reply: &Reply) -> Vec<Figured> {
        use arrow::array::{Array, AsArray};
        use arrow::datatypes::{Decimal128Type, Float64Type, Int64Type};
        assert_eq!(reply.status, 200, "{}", body(reply));
        let rows = taji_brokerage::read::decode_ipc(&reply.body).expect("arrow");
        let col = |name: &str| rows.column_by_name(name).unwrap().clone();
        let int = |name: &str, i: usize| col(name).as_primitive::<Int64Type>().value(i);
        let dec = |name: &str, i: usize| {
            let c = col(name);
            let c = c.as_primitive::<Decimal128Type>();
            c.is_valid(i).then(|| c.value(i) as f64 / 1e10)
        };
        let float = |name: &str, i: usize| {
            let c = col(name);
            let c = c.as_primitive::<Float64Type>();
            c.is_valid(i).then(|| c.value(i))
        };
        let prices = |i: usize| {
            let c = col("price");
            let held = c.as_list::<i32>().value(i);
            (held.as_primitive::<Decimal128Type>().values().iter())
                .map(|&p| p as f64 / 1e10)
                .collect()
        };
        let values = |i: usize| {
            let c = col("value");
            let held = c.as_list::<i32>().value(i);
            held.as_primitive::<Float64Type>().values().to_vec()
        };
        (0..rows.num_rows())
            .map(|i| {
                (
                    int("ts_utc", i),
                    int("span_ms", i),
                    prices(i),
                    values(i),
                    [dec("row", i), dec("poc", i), dec("val", i), dec("vah", i)],
                    [
                        float("volume", i),
                        float("delta", i),
                        float("max_delta", i),
                        float("min_delta", i),
                    ],
                )
            })
            .collect()
    }

    /// Two seconds of AAPL trading in the 09:30 minute and one in the 09:31.
    fn two_minutes() -> Vec<FootRow> {
        vec![
            (OPEN * 1000, vec![(100.0, 5.0, 1.0), (100.01, 2.0, 2.0)]),
            (
                (OPEN + 30) * 1000,
                vec![(100.01, 1.0, 0.0), (100.02, 0.0, 3.0)],
            ),
            ((OPEN + 65) * 1000, vec![(100.05, 1.0, 0.0)]),
        ]
    }

    #[test]
    fn a_timeframe_read_of_a_figures_product_serves_its_bars_figures() {
        let product = footprint("bars");
        let reply = heat_read(
            foot_rows(product, &two_minutes()),
            &format!(
                "/get/{}?symbols=equity:AAPL&from={OPEN}&timeframe=1m&session=regular",
                product.wire()
            ),
        );
        let (poc, [val, vah]) =
            taji_indicators::drawings::value_area(&[6.0, 5.0, 3.0], 0.7).unwrap();
        let label = |k: usize| Some(100.0 + 0.01 * k as f64);
        let rounded = |rows: Vec<Figured>| -> Vec<Figured> {
            let r = |v: Option<f64>| v.map(|v| (v * 1e6).round() / 1e6);
            (rows.into_iter())
                .map(|(t, s, p, v, d, f)| {
                    let p = p.into_iter().map(|p| (p * 1e6).round() / 1e6).collect();
                    (t, s, p, v, d.map(r), f)
                })
                .collect()
        };
        assert_eq!(
            rounded(figured(&reply)),
            [
                (
                    OPEN,
                    60_000,
                    vec![100.0, 100.01, 100.02],
                    vec![6.0, 5.0, 3.0],
                    [Some(0.01), label(poc), label(val), label(vah)],
                    [Some(14.0), Some(2.0), Some(4.0), Some(0.0)],
                ),
                (
                    OPEN + 60,
                    60_000,
                    vec![100.05],
                    vec![1.0],
                    [Some(0.01), Some(100.05), Some(100.05), Some(100.05)],
                    [Some(1.0), Some(1.0), Some(1.0), Some(0.0)],
                ),
            ]
        );
    }

    #[test]
    fn the_same_stored_rows_answer_two_row_sizes() {
        let product = footprint("rows");
        let rows = foot_rows(product, &two_minutes());
        let read = |row: &str| {
            let path = format!(
                "/get/{}?symbols=equity:AAPL&from={OPEN}&to={}&timeframe=1m&session=regular&row={row}",
                product.wire(),
                OPEN + 60
            );
            (figured(&heat_read(rows.clone(), &path)).into_iter())
                .map(|(_, _, prices, values, [row, ..], _)| {
                    let p = prices
                        .into_iter()
                        .map(|p| (p * 1e6).round() / 1e6)
                        .collect();
                    (p, values, row.map(|r| (r * 1e6).round() / 1e6))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read("0"),
            [(vec![100.0, 100.01, 100.02], vec![6.0, 5.0, 3.0], Some(0.01))]
        );
        assert_eq!(
            read("0.02"),
            [(vec![100.0, 100.02], vec![11.0, 3.0], Some(0.02))]
        );
        let refused = heat_read(
            rows,
            &format!(
                "/get/{}?symbols=equity:AAPL&from={OPEN}&timeframe=1m&session=regular&stack=1",
                product.wire()
            ),
        );
        assert_eq!(refused.status, 400, "{}", body(&refused));
    }

    #[test]
    fn a_figure_word_the_kernel_cannot_hold_is_a_bad_ask() {
        let product = footprint("held");
        let rows = foot_rows(product, &two_minutes());
        for word in ["row=1e30", "stack=1", "imbalance_min=1e300"] {
            let path = format!(
                "/get/{}?symbols=equity:AAPL&from={OPEN}&timeframe=1m&session=regular&{word}",
                product.wire()
            );
            let reply = heat_read(rows.clone(), &path);
            assert_eq!(reply.status, 400, "{word}: {}", body(&reply));
        }
    }

    #[test]
    fn a_figure_word_on_an_unfolded_read_changes_nothing() {
        let product = footprint("unfolded");
        let rows = foot_rows(product, &two_minutes());
        let path = format!("/get/{}?symbols=equity:AAPL&from={OPEN}", product.wire());
        let plain = heat_read(rows.clone(), &path);
        let worded = heat_read(rows, &format!("{path}&row=0.5&stack=4"));
        assert_eq!(plain.status, 200, "{}", body(&plain));
        assert_eq!(worded.status, 200, "{}", body(&worded));
        let batch = |reply: &Reply| taji_brokerage::read::decode_ipc(&reply.body).unwrap();
        assert_eq!(batch(&worded), batch(&plain));
        assert_eq!(batch(&plain).num_rows(), 3);
    }

    #[test]
    fn grid_session_is_one_row_a_session_with_its_poc() {
        let product = footprint("session");
        let rows = [
            // 09:20 ET: before the regular session, in none.
            ((OPEN - 600) * 1000, vec![(99.0, 50.0, 0.0)]),
            (OPEN * 1000, vec![(100.0, 1.0, 1.0), (100.01, 2.0, 0.0)]),
            ((OPEN + 3_600) * 1000, vec![(100.01, 4.0, 0.0)]),
        ];
        let reply = heat_read(
            foot_rows(product, &rows),
            &format!(
                "/get/{}?symbols=equity:AAPL&from={}&grid=session&session=regular",
                product.wire(),
                OPEN + 60
            ),
        );
        let served: Vec<_> = (figured(&reply).into_iter())
            .map(|(t, s, _, v, [_, poc, ..], [volume, ..])| {
                (t, s, v, poc.map(|p| (p * 1e6).round() / 1e6), volume)
            })
            .collect();
        assert_eq!(
            served,
            [(OPEN, 23_400_000, vec![2.0, 6.0], Some(100.01), Some(8.0))]
        );
    }

    #[test]
    fn grid_range_is_one_row_over_the_span() {
        let product = footprint("range");
        let (from, to) = (OPEN - 600, OPEN + 65);
        let reply = heat_read(
            foot_rows(product, &two_minutes()),
            &format!(
                "/get/{}?symbols=equity:AAPL&from={from}&to={to}&grid=range",
                product.wire()
            ),
        );
        let served: Vec<_> = (figured(&reply).into_iter())
            .map(|(t, s, _, v, _, [volume, ..])| (t, s, v, volume))
            .collect();
        assert_eq!(served, [(from, 665_000, vec![6.0, 5.0, 3.0], Some(14.0))]);
    }

    #[test]
    fn a_range_over_seven_days_is_refused() {
        let product = footprint("range-long");
        let rows = foot_rows(product, &two_minutes());
        let ask = |words: &str| {
            heat_read(
                rows.clone(),
                &format!(
                    "/get/{}?symbols=equity:AAPL&{words}&grid=range",
                    product.wire()
                ),
            )
        };
        let long = ask(&format!("from={}&to={OPEN}", OPEN - 7 * 86_400 - 1));
        assert_eq!(long.status, 422, "{}", body(&long));
        assert_eq!(
            body(&long)["reason"],
            "grid=range spans 7 days at most: narrow from/to"
        );
        let week = ask(&format!("from={}&to={OPEN}", OPEN - 7 * 86_400));
        assert_eq!(week.status, 200, "{}", body(&week));
        let fromless = ask(&format!("to={OPEN}"));
        assert_eq!(fromless.status, 400, "{}", body(&fromless));
    }

    #[test]
    fn a_stream_refuses_range() {
        let product = footprint("range-stream");
        let words = |grid: &'static str| move |word: &str| (word == "grid").then_some(grid);
        let refused = step_of(product.wire(), &words("range"), true)
            .err()
            .expect("a stream's range is refused");
        assert_eq!(
            (refused.status, body(&refused)["reason"].clone()),
            (
                400,
                json!(
                    "grid=range folds a read's from and to: a stream takes every, timeframe or grid=session"
                )
            )
        );
        assert!(step_of(product.wire(), &words("range"), false).is_ok_and(|s| s.is_some()));
        assert!(step_of(product.wire(), &words("session"), true).is_ok_and(|s| s.is_some()));
    }

    /// A core read is its vendor's where a text column other than the
    /// kernel's own `symbol`, `provider` and `version` carries its words; a
    /// plugin's product is its plugin's whatever it holds; numeric bars and a
    /// refusal are nobody's.
    #[test]
    fn a_get_is_stamped_off_its_columns_or_its_plugin() {
        use super::super::DataOrigin;
        use arrow::datatypes::{DataType, Field, Schema};
        let answered = |fields: Vec<Field>| {
            ipc_reply(&RecordBatch::new_empty(std::sync::Arc::new(Schema::new(
                fields,
            ))))
        };
        let bars = ipc_reply(&RecordBatch::new_empty(taji_brokerage::read::bars_schema()));
        assert_eq!(origin(DataProduct::Bars, &bars), None);
        let news = answered(vec![
            Field::new("symbol", DataType::Utf8, false),
            Field::new("provider", DataType::Utf8, true),
            Field::new("headline", DataType::Utf8, true),
        ]);
        let vendor = |product: &str| {
            Some(DataOrigin::Vendor {
                product: product.into(),
            })
        };
        assert_eq!(origin(DataProduct::News, &news), vendor("news"));
        let words = DataType::List(std::sync::Arc::new(Field::new(
            "item",
            DataType::Utf8,
            true,
        )));
        let trades = answered(vec![Field::new("conditions", words, true)]);
        assert_eq!(origin(DataProduct::Trades, &trades), vendor("trades"));
        let refused = Reply::refusal(Code::NotServed, "no provider");
        assert_eq!(origin(DataProduct::News, &refused), None);
        let levels = DataProduct::register(
            "toy-stamp.levels",
            "Levels.",
            &[],
            std::sync::Arc::new(Schema::new(vec![Field::new(
                "ts_utc",
                DataType::Int64,
                false,
            )])),
        )
        .unwrap();
        assert_eq!(
            origin(levels, &bars),
            Some(DataOrigin::Plugin {
                id: "toy-stamp".into()
            })
        );

        let _vendors = crate::wire::fixture::composed();
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let hub: std::sync::Arc<dyn HistoryPlane> =
            std::sync::Arc::new(Searching(std::sync::Mutex::new(Vec::new())));
        let found = intercept(&get("/get/search?search=AA"), &store, &hub, NOW, &|_| None)
            .expect("a data route");
        assert_eq!(
            (found.status, found.data_origin),
            (200, vendor("search").into_iter().collect())
        );
    }

    /// Text nested in a `Struct`, a `Dictionary`, a `Map` or a JSON row's
    /// depths is a vendor's, and a `lapsed` answer is whatever its columns.
    #[test]
    fn nested_text_and_a_lapsed_answer_are_a_vendors() {
        use super::super::DataOrigin;
        use arrow::datatypes::{DataType, Field, Fields, Schema};
        let vendor = || {
            Some(DataOrigin::Vendor {
                product: "news".into(),
            })
        };
        let answered = |fields: Vec<Field>| {
            ipc_reply(&RecordBatch::new_empty(std::sync::Arc::new(Schema::new(
                fields,
            ))))
        };
        let text = || Field::new("t", DataType::Utf8, true);
        let number = || Field::new("n", DataType::Int64, true);
        let dictionary = DataType::Dictionary(Box::new(DataType::Int32), Box::new(DataType::Utf8));
        let entries = Field::new(
            "entries",
            DataType::Struct(Fields::from(vec![
                Field::new("key", DataType::Utf8, false),
                number(),
            ])),
            false,
        );
        for (what, kind) in [
            ("struct", DataType::Struct(Fields::from(vec![text()]))),
            ("dictionary", dictionary),
            ("map", DataType::Map(std::sync::Arc::new(entries), false)),
            (
                "fixed list",
                DataType::FixedSizeList(std::sync::Arc::new(text()), 2),
            ),
        ] {
            let reply = answered(vec![Field::new("body", kind, true)]);
            assert_eq!(origin(DataProduct::News, &reply), vendor(), "{what}");
        }
        let numbers = answered(vec![Field::new(
            "body",
            DataType::Struct(Fields::from(vec![number()])),
            true,
        )]);
        assert_eq!(origin(DataProduct::News, &numbers), None);

        let mut lapsed = RecordBatch::new_empty(taji_brokerage::read::bars_schema());
        lapsed = with_metadata(lapsed, [("lapsed".to_string(), "ended".to_string())].into());
        assert_eq!(
            origin(DataProduct::Quotes, &ipc_reply(&lapsed)),
            Some(DataOrigin::Vendor {
                product: "quotes".into()
            })
        );

        let json = |body: Value| Reply::json(200, &body);
        assert_eq!(
            origin(DataProduct::News, &json(json!([{"item": "a", "n": 1}]))),
            None
        );
        for body in [
            json!([{"n": 1, "more": {"line": "words"}}]),
            json!({"rows": [{"n": [1, {"deep": ["words"]}]}]}),
        ] {
            assert_eq!(
                origin(DataProduct::News, &json(body.clone())),
                vendor(),
                "{body}"
            );
        }
    }

    /// A refusal is a vendor's where it is code `vendor` (its `reason` the
    /// vendor's message), a plugin product's whatever its code, and nobody's else.
    #[test]
    fn a_vendor_refusal_is_a_vendors_and_a_kernel_one_nobodys() {
        use super::super::DataOrigin;
        let refused = Reply::refusal(Code::Vendor, "upstream said no");
        assert_eq!(refused.status, 502);
        assert_eq!(
            origin(DataProduct::News, &refused),
            Some(DataOrigin::Vendor {
                product: "news".into()
            })
        );
        let kernels = Reply::refusal(Code::NotServed, "no provider");
        assert_eq!(origin(DataProduct::News, &kernels), None);
    }
}
