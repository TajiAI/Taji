//! Massive's REST products past bars: trades, quotes (history and point),
//! the option chain snapshot, search, one instrument and
//! a future's market status. Each row is the vendor's own object plus `ts_utc`
//! where it carries an instant; every path and parameter is
//! `api.massive.com/openapi`'s.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::Bytes;
use chrono::{DateTime, NaiveDate, Utc};
use futures_util::TryStreamExt as _;
use futures_util::stream::{self, StreamExt as _};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{BrokerageError, Instrument, InstrumentClass, Subject};

use crate::{
    CHAINS_FORMAT, INSTRUMENT_FORMAT, LIMIT, MassiveClient, SEARCH_FORMAT, STATISTICS_FORMAT,
    STATUS_FORMAT, docs, raw_of, request_entry, results, spell, take,
};

/// The options chain snapshot's page maximum.
const CHAIN_LIMIT: u32 = 250;
/// Maximum pages fetched in one tick history call before returning `clamped = true`
/// so the hub's cursor continuation advances from `last_utc + 1` instead of
/// buffering up to 64 pages in memory.
const TICK_PAGES: usize = 4;
/// Most `option_flow` calls in flight at once; each is still admitted on its class's budget.
const FLOW_CALLS: usize = 16;

/// What [`MassiveClient::option_flow`] read of one underlying's contracts.
#[derive(Debug, Clone, Default)]
pub struct FlowPages {
    /// Each listed contract's row as sent (`ticker`, `expiration_date`, `shares_per_contract`, ...).
    pub contracts: Vec<Value>,
    /// Each contract that printed in the span: ticker, prints ascending, clamped.
    pub trades: Vec<(String, Vec<Value>, bool)>,
    /// Each printed contract's quotes ascending and clamped, led by the last quote before
    /// `from` when its first print precedes its first quote in the span; `None` when the
    /// key's plan refuses option quotes (a 403 plan refusal on any quotes call).
    pub quotes: Option<BTreeMap<String, (Vec<Value>, bool)>>,
}

/// One contract's prints and, unless the plan refused them, its quotes.
struct Printed {
    ticker: String,
    prints: Vec<Value>,
    clamped: bool,
    quotes: Option<(Vec<Value>, bool)>,
}

/// A `chains` ask's narrowing in Taji's words, each checked by the
/// caller: dates `YYYY-MM-DD`, `right` `call|put`, strikes decimals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChainFilter {
    pub expiry: Option<String>,
    pub expiry_from: Option<String>,
    pub expiry_to: Option<String>,
    pub right: Option<String>,
    pub strike_min: Option<String>,
    pub strike_max: Option<String>,
}

impl ChainFilter {
    /// The snapshot's own query words for each narrowing given.
    fn words(&self) -> Vec<(&'static str, String)> {
        [
            ("expiration_date", &self.expiry),
            ("expiration_date.gte", &self.expiry_from),
            ("expiration_date.lte", &self.expiry_to),
            ("contract_type", &self.right),
            ("strike_price.gte", &self.strike_min),
            ("strike_price.lte", &self.strike_max),
        ]
        .into_iter()
        .filter_map(|(word, value)| Some((word, value.clone()?)))
        .collect()
    }
}

impl MassiveClient {
    /// Prints of `item` in `[from, to)`, ascending, plus whether the ask was
    /// clamped at [`TICK_PAGES`] pages for hub cursor continuation.
    ///
    /// # Errors
    /// An index (no trades), or the vendor's refusal.
    pub async fn trades(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Value>, bool), BrokerageError> {
        let class = class_of(item)?;
        let t = path_ticker(item)?;
        let path = match class {
            InstrumentClass::Future => format!("/futures/v1/trades/{t}"),
            InstrumentClass::Equity | InstrumentClass::Option | InstrumentClass::Crypto => {
                format!("/v3/trades/{t}")
            }
            _ => return Err(unserved("trades", class)),
        };
        let stamp = stamp_key(class, true);
        let (rows, clamped) = self
            .tick_pages(&self.url(&path, &ranged(class, from, to))?)
            .await?;
        Ok((stamped(rows, |row| ns(&row[stamp])), clamped))
    }

    /// Quotes of `item` in `[from, to)`, ascending: the NBBO for an equity, the
    /// contract's for an option, the top of book for a future, plus whether the
    /// ask was clamped at [`TICK_PAGES`] pages for hub cursor continuation.
    ///
    /// # Errors
    /// An index or a pair (no quote history here), or the vendor's refusal.
    pub async fn quotes(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Value>, bool), BrokerageError> {
        let (class, path) = quotes_path(item)?;
        let stamp = stamp_key(class, false);
        let (rows, clamped) = self
            .tick_pages(&self.url(&path, &ranged(class, from, to))?)
            .await?;
        Ok((stamped(rows, |row| ns(&row[stamp])), clamped))
    }

    /// The newest `n` quotes of `item` at or before `to`, newest first: one request, no pages.
    ///
    /// # Errors
    /// As [`quotes`](Self::quotes).
    pub async fn quote_tail(
        &self,
        item: &Subject,
        to: i64,
        n: usize,
    ) -> Result<Vec<Value>, BrokerageError> {
        let (class, path) = quotes_path(item)?;
        let stamp = stamp_key(class, false);
        let sort = if class == InstrumentClass::Future {
            ("sort", "timestamp.desc".to_string())
        } else {
            ("sort", "timestamp".to_string())
        };
        let mut query = vec![
            (
                "timestamp.lte",
                (i128::from(to) * 1_000_000_000).to_string(),
            ),
            ("limit", n.min(LIMIT as usize).to_string()),
            sort,
        ];
        if class != InstrumentClass::Future {
            query.push(("order", "desc".to_string()));
        }
        let mut body = self.get(&self.url(&path, &query)?).await?;
        let rows = match body["results"].take() {
            Value::Array(rows) => rows,
            _ => Vec::new(),
        };
        Ok(stamped(rows, |row| ns(&row[stamp])))
    }

    /// `underlying`'s prints and quotes over `[from, to)`.
    /// - Contracts: `/v3/reference/options/contracts?underlying_ticker=&as_of=<New York date of from>&limit=1000`,
    ///   every page. When that date is before today in New York, also with `expired=true`;
    ///   the two lists are unioned by `ticker`, keeping `expiration_date >= as_of`.
    /// - Trades: [`trades`](Self::trades) per contract, at most [`FLOW_CALLS`] in flight.
    /// - Quotes: for printed contracts only, [`quotes`](Self::quotes) per contract, plus the seed
    ///   `/v3/quotes/{t}?timestamp.lt=<from ns>&order=desc&sort=timestamp&limit=1` where needed.
    ///
    /// A listed ticker that is no OCC contract is dropped, logged at warn with the count.
    ///
    /// # Errors
    /// Any trades or contracts error, including a 429 `RateLimited` (never swallowed). A quotes
    /// error other than a 403 plan refusal.
    pub async fn option_flow(
        &self,
        underlying: &str,
        from: i64,
        to: i64,
    ) -> Result<FlowPages, BrokerageError> {
        let new_york = |secs: i64| {
            jiff::Timestamp::from_second(secs)
                .ok()
                .and_then(|at| at.in_tz("America/New_York").ok())
                .map(|at| at.date().to_string())
                .ok_or_else(|| BrokerageError::Provider(format!("{secs} is not UTC seconds")))
        };
        let as_of = new_york(from)?;
        let mut lists = vec![false];
        if as_of
            < new_york(
                chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).timestamp(),
            )?
        {
            lists.push(true);
        }
        let mut contracts: Vec<Value> = Vec::new();
        for expired in lists {
            let mut query = vec![
                ("underlying_ticker", underlying.to_string()),
                ("as_of", as_of.clone()),
                ("limit", "1000".to_string()),
            ];
            if expired {
                query.push(("expired", "true".to_string()));
            }
            self.walk(
                &self.url("/v3/reference/options/contracts", &query)?,
                |_, _, body| {
                    if let Value::Array(page) = body["results"].take() {
                        contracts.extend(page);
                    }
                },
            )
            .await?;
        }
        let mut seen = HashSet::new();
        contracts.retain(|c| {
            c["expiration_date"]
                .as_str()
                .is_some_and(|d| d >= as_of.as_str())
                && c["ticker"]
                    .as_str()
                    .is_some_and(|t| seen.insert(t.to_string()))
        });

        let mut dropped = 0;
        let mut calls = Vec::new();
        for contract in &contracts {
            let ticker = contract["ticker"].as_str().unwrap_or_default();
            match format!("option:{}", ticker.trim_start_matches("O:")).parse::<Subject>() {
                Ok(item) => calls.push((ticker.to_string(), item)),
                Err(_) => dropped += 1,
            }
        }
        if dropped > 0 {
            log::warn!(
                "massive: option_flow dropped {dropped} listed tickers that are no OCC contract"
            );
        }
        let refused = AtomicBool::new(false);
        let mut printed: Vec<Printed> = stream::iter(calls)
            .map(|(ticker, item)| self.flow_of(ticker, item, from, to, &refused))
            .buffer_unordered(FLOW_CALLS)
            .try_filter_map(|printed| async move { Ok(printed) })
            .try_collect()
            .await?;
        printed.sort_by(|a, b| a.ticker.cmp(&b.ticker));

        let mut pages = FlowPages {
            contracts,
            trades: Vec::new(),
            quotes: (!refused.load(Ordering::Relaxed)).then(BTreeMap::new),
        };
        for p in printed {
            if let (Some(held), Some(quotes)) = (pages.quotes.as_mut(), p.quotes) {
                held.insert(p.ticker.clone(), quotes);
            }
            pages.trades.push((p.ticker, p.prints, p.clamped));
        }
        Ok(pages)
    }

    /// One contract's [`Printed`], `None` where it did not print in `[from, to)`. Quotes are
    /// skipped once any call has been refused them (`refused`).
    async fn flow_of(
        &self,
        ticker: String,
        item: Subject,
        from: i64,
        to: i64,
        refused: &AtomicBool,
    ) -> Result<Option<Printed>, BrokerageError> {
        let (prints, clamped) = self.trades(&item, from, to).await?;
        if prints.is_empty() {
            return Ok(None);
        }
        let quotes = if refused.load(Ordering::Relaxed) {
            None
        } else {
            match self.flow_quotes(&item, &prints, from, to).await {
                Err(e) if crate::plan(&e).is_some() => {
                    refused.store(true, Ordering::Relaxed);
                    None
                }
                quotes => Some(quotes?),
            }
        };
        Ok(Some(Printed {
            ticker,
            prints,
            clamped,
            quotes,
        }))
    }

    /// `item`'s quotes in `[from, to)`, led by the last quote before `from` when its first
    /// print precedes its first quote.
    async fn flow_quotes(
        &self,
        item: &Subject,
        prints: &[Value],
        from: i64,
        to: i64,
    ) -> Result<(Vec<Value>, bool), BrokerageError> {
        let (mut quotes, clamped) = self.quotes(item, from, to).await?;
        let stamp = stamp_key(InstrumentClass::Option, false);
        let first = |rows: &[Value]| rows.first().and_then(|row| row[stamp].as_i64());
        if first(&quotes).is_none_or(|q| first(prints).is_none_or(|p| p < q)) {
            let query = [
                (
                    "timestamp.lt",
                    (i128::from(from) * 1_000_000_000).to_string(),
                ),
                ("order", "desc".to_string()),
                ("sort", "timestamp".to_string()),
                ("limit", "1".to_string()),
            ];
            let url = self.url(&format!("/v3/quotes/{}", path_ticker(item)?), &query)?;
            let mut body = self.get(&url).await?;
            if let Value::Array(seed) = body["results"].take() {
                quotes.splice(0..0, stamped(seed, |row| ns(&row[stamp])));
            }
        }
        Ok((quotes, clamped))
    }

    /// Walk at most [`TICK_PAGES`] tick pages (`trades` / `quotes`), returning
    /// `clamped = true` if the vendor still has a `next_url` so the hub's
    /// continuation seam can advance without buffering 64 pages in memory.
    async fn tick_pages(&self, url: &str) -> Result<(Vec<Value>, bool), BrokerageError> {
        let mut next_url = url.to_string();
        let mut rows = Vec::new();
        for page_idx in 0..TICK_PAGES {
            let mut body = self.get(&next_url).await?;
            if let Value::Array(page) = body["results"].take() {
                rows.extend(page);
            }
            match body["next_url"].as_str() {
                Some(next) => {
                    let next = self.rebase(next)?;
                    if next == next_url {
                        return Ok((rows, false));
                    }
                    if page_idx + 1 == TICK_PAGES {
                        return Ok((rows, true));
                    }
                    next_url = next;
                }
                None => return Ok((rows, false)),
            }
        }
        Ok((rows, false))
    }

    /// The latest quote of `item` as the vendor states it, plus `symbol` (its key) and
    /// `ts_utc`: `/v2/last/nbbo` for an equity, the contract snapshot for an
    /// option, the futures snapshot for a future, the unified snapshot for a
    /// crypto or forex pair and the indices snapshot for an index (its
    /// `value`, no bid or ask).
    ///
    /// # Errors
    /// `NotFound` where the vendor holds no quote, else its refusal.
    pub async fn quote(&self, item: &Subject) -> Result<Value, BrokerageError> {
        quote_of(self.get(&self.quote_url(item)?).await?, item)
    }

    /// The snapshot [`quote`](Self::quote) reads `item`'s quote off.
    fn quote_url(&self, item: &Subject) -> Result<String, BrokerageError> {
        let class = class_of(item)?;
        let t = path_ticker(item)?;
        match class {
            InstrumentClass::Equity => self.url(&format!("/v2/last/nbbo/{t}"), &[]),
            InstrumentClass::Option => {
                let underlying = occ_root(&t);
                self.url(&format!("/v3/snapshot/options/{underlying}/{t}"), &[])
            }
            InstrumentClass::Future => self.url("/futures/v1/snapshot", &[("ticker", t)]),
            InstrumentClass::Crypto | InstrumentClass::Forex => {
                self.url("/v3/snapshot", &[("ticker.any_of", t)])
            }
            InstrumentClass::Index => self.url("/v3/snapshot/indices", &[("ticker.any_of", t)]),
            InstrumentClass::FutureOption => Err(unserved("quotes", class)),
        }
    }

    /// The stock `item`'s single-ticker snapshot (`day`, `lastTrade`,
    /// `updated`, ...) as the vendor states it, plus `symbol` (its key) and
    /// `ts_utc` off `updated`.
    ///
    /// # Errors
    /// Any class but an equity, `NotFound` where the vendor holds nothing, else
    /// its refusal.
    pub async fn day_snapshot(&self, item: &Subject) -> Result<Value, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Equity {
            return Err(unserved("day snapshot", class));
        }
        let t = path_ticker(item)?;
        let url = self.url(
            &format!("/v2/snapshot/locale/us/markets/stocks/tickers/{t}"),
            &[],
        )?;
        let mut snapshot = self.get(&url).await?["ticker"].take();
        let stamp = ns(&snapshot["updated"]);
        let Some(fields) = snapshot.as_object_mut() else {
            return Err(BrokerageError::NotFound(format!(
                "massive holds no snapshot for {item}"
            )));
        };
        fields.insert("symbol".into(), item.key().into());
        fields.insert("ts_utc".into(), stamp.into());
        Ok(snapshot)
    }

    /// Every contract of `underlying`'s chain snapshot the filter admits
    /// as the vendor sent it ([`chain_snapshots`] reads it): greeks, IV, open
    /// interest, the day and the last quote.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn option_chain_raw(
        &self,
        underlying: &Subject,
        filter: &ChainFilter,
    ) -> Result<Raw, BrokerageError> {
        // The options snapshot names its underlying bare: `SPX`, never `I:SPX`.
        let t = match underlying {
            Subject::Instrument(Instrument::Equity { symbol }) => symbol.clone(),
            Subject::Instrument(Instrument::Index { symbol }) => symbol.replace('$', ""),
            _ => {
                return Err(BrokerageError::Unsupported(format!(
                    "massive lists no options on {underlying}"
                )));
            }
        };
        let mut query = vec![("limit", CHAIN_LIMIT.to_string())];
        query.extend(filter.words());
        let mut raw = raw_of(CHAINS_FORMAT);
        self.walk(
            &self.url(&format!("/v3/snapshot/options/{t}"), &query)?,
            |url, text, _| {
                raw.request.push(request_entry(url));
                raw.pages.push(Bytes::from(text));
            },
        )
        .await?;
        Ok(raw)
    }

    /// Up to `limit` listings matching `search` as the vendor sent them
    /// ([`search_rows`] reads them): tickers by name or symbol in the class's
    /// market, an option underlying's contracts, a future's contracts by product
    /// code, else its products by name.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn search_raw(
        &self,
        class: InstrumentClass,
        search: &str,
        limit: usize,
    ) -> Result<Raw, BrokerageError> {
        let limit = limit.clamp(1, 1000).to_string();
        let mut raw = raw_of(SEARCH_FORMAT);
        let url = match class {
            InstrumentClass::Equity | InstrumentClass::Index | InstrumentClass::Crypto => {
                let market = match class {
                    InstrumentClass::Equity => "stocks",
                    InstrumentClass::Index => "indices",
                    _ => "crypto",
                };
                let query = [
                    ("search", search.trim().to_string()),
                    ("market", market.to_string()),
                    ("active", "true".to_string()),
                    ("limit", limit),
                ];
                self.url("/v3/reference/tickers", &query)?
            }
            InstrumentClass::Option => {
                let query = [
                    ("underlying_ticker", search.trim().to_uppercase()),
                    ("limit", limit),
                ];
                self.url("/v3/reference/options/contracts", &query)?
            }
            InstrumentClass::Future => {
                let query = [
                    ("product_code", search.trim().to_uppercase()),
                    ("active", "true".to_string()),
                    ("limit", limit.clone()),
                ];
                let contracts = self
                    .fetch(&mut raw, &self.url("/futures/v1/contracts", &query)?)
                    .await?;
                if contracts["results"]
                    .as_array()
                    .is_some_and(|r| !r.is_empty())
                {
                    return Ok(raw);
                }
                let query = [("name", search.trim().to_string()), ("limit", limit)];
                self.url("/futures/v1/products", &query)?
            }
            InstrumentClass::FutureOption | InstrumentClass::Forex => {
                return Err(unserved("search", class));
            }
        };
        self.fetch(&mut raw, &url).await?;
        Ok(raw)
    }

    /// What `item` allows an order, as the vendor sent it
    /// ([`instrument_row`] reads it): a ticker's `active` and round lot, a
    /// contract's shares per contract (read as of its expiry, so a past one
    /// resolves), a future's tick and order quantities.
    ///
    /// # Errors
    /// `NotFound` for a symbol the vendor answers no record of, `Refused` 404
    /// ([`crate::unlisted`]) for one it does not list, else its refusal.
    pub async fn instrument_raw(&self, item: &Subject) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        let t = path_ticker(item)?;
        let url = match class {
            InstrumentClass::Option => {
                let expiry = occ_expiry(&t).ok_or_else(|| {
                    BrokerageError::Unsupported(format!("{item} is not an OCC contract"))
                })?;
                self.url(
                    &format!("/v3/reference/options/contracts/{t}"),
                    &[("as_of", expiry)],
                )?
            }
            InstrumentClass::Future => self.url("/futures/v1/contracts", &[("ticker", t)])?,
            InstrumentClass::FutureOption => return Err(unserved("instrument", class)),
            _ => self.url(&format!("/v3/reference/tickers/{t}"), &[])?,
        };
        let mut raw = raw_of(INSTRUMENT_FORMAT);
        self.reference_into(&mut raw, &url).await?;
        // A record the vendor answers nowhere is refused here, as it always was.
        instrument_object(&raw.pages, item)?;
        Ok(raw)
    }

    /// A dated future's product's market status now
    /// (`/futures/v1/market-status`) as the vendor sent it ([`status_rows`] reads
    /// it): one row per venue, its `market_event` (open, pause, close).
    ///
    /// # Errors
    /// A symbol that is not a dated future, else the vendor's refusal.
    pub async fn status_raw(&self, item: &Subject) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Future {
            return Err(unserved("status", class));
        }
        let t = path_ticker(item)?;
        let query = [
            ("product_code", future_root(&t)),
            ("limit", "100".to_string()),
        ];
        let mut raw = raw_of(STATUS_FORMAT);
        self.fetch(&mut raw, &self.url("/futures/v1/market-status", &query)?)
            .await?;
        Ok(raw)
    }

    /// A dated future's or an option contract's snapshot now as the vendor sent
    /// it ([`statistics_row`] reads it).
    ///
    /// # Errors
    /// Any other class, else the vendor's refusal.
    pub async fn statistics_raw(&self, item: &Subject) -> Result<Raw, BrokerageError> {
        match class_of(item)? {
            InstrumentClass::Future | InstrumentClass::Option => {}
            class => return Err(unserved("statistics", class)),
        }
        let mut raw = raw_of(STATISTICS_FORMAT);
        self.fetch(&mut raw, &self.quote_url(item)?).await?;
        Ok(raw)
    }

    pub(crate) fn url(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<String, BrokerageError> {
        let base = format!("{}{path}", self.base_url);
        let url = if query.is_empty() {
            reqwest::Url::parse(&base)
        } else {
            reqwest::Url::parse_with_params(&base, query)
        };
        url.map(String::from)
            .map_err(|e| BrokerageError::Provider(format!("massive url unread: {e}")))
    }
}

/// A range in the vendor's nanoseconds, ascending, one page as full as it goes.
fn ranged(class: InstrumentClass, from: i64, to: i64) -> Vec<(&'static str, String)> {
    let ns = |secs: i64| (i128::from(secs) * 1_000_000_000).to_string();
    let sort = if class == InstrumentClass::Future {
        vec![("sort", "timestamp.asc".to_string())]
    } else {
        vec![
            ("order", "asc".to_string()),
            ("sort", "timestamp".to_string()),
        ]
    };
    let mut query = vec![
        ("timestamp.gte", ns(from)),
        ("timestamp.lt", ns(to)),
        ("limit", LIMIT.to_string()),
    ];
    query.extend(sort);
    query
}

/// `item`'s class and its quote history endpoint.
fn quotes_path(item: &Subject) -> Result<(InstrumentClass, String), BrokerageError> {
    let class = class_of(item)?;
    let t = path_ticker(item)?;
    let path = match class {
        InstrumentClass::Future => format!("/futures/v1/quotes/{t}"),
        InstrumentClass::Equity | InstrumentClass::Option => format!("/v3/quotes/{t}"),
        _ => return Err(unserved("quote history", class)),
    };
    Ok((class, path))
}

/// `item` as the vendor's path spells it, refused where it could leave the
/// path segment.
pub(crate) fn path_ticker(item: &Subject) -> Result<String, BrokerageError> {
    spell(item)
        .filter(|t| {
            !t.is_empty()
                && t.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '.' | '-'))
        })
        .ok_or_else(|| BrokerageError::Unsupported(format!("massive has no ticker for {item}")))
}

/// `item`'s class; a continuous future, a parent, a spread or a series has none here.
pub(crate) fn class_of(item: &Subject) -> Result<InstrumentClass, BrokerageError> {
    match item {
        Subject::Instrument(_) => item
            .class()
            .ok_or_else(|| BrokerageError::Unsupported(format!("massive serves no {item}"))),
        _ => Err(BrokerageError::Unsupported(format!(
            "massive serves no {item}"
        ))),
    }
}

pub(crate) fn unserved(what: &str, class: InstrumentClass) -> BrokerageError {
    BrokerageError::Unsupported(format!("massive serves no {} {what}", class.wire()))
}

/// The rows of a search's last page, which is the one that answered.
///
/// # Errors
/// A body that is not JSON.
pub fn search_rows(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    Ok(
        match docs(pages)?.pop().map(|mut doc| take(&mut doc, "results")) {
            Some(Value::Array(rows)) => rows,
            _ => Vec::new(),
        },
    )
}

/// A chain's snapshot rows in `pages`, each with `ts_utc`, and the hub's
/// `chain_read` value (null where the body has none).
///
/// # Errors
/// A body that is not JSON.
pub fn chain_snapshots(pages: &[Bytes]) -> Result<(Vec<Value>, Value), BrokerageError> {
    let (mut rows, mut told) = (Vec::new(), Value::Null);
    for mut doc in docs(pages)? {
        if doc.get("chain_read").is_some() {
            told = take(&mut doc, "chain_read");
        } else if let Value::Array(page) = take(&mut doc, "results") {
            rows.extend(page);
        }
    }
    let rows = stamped(rows, |row| {
        ns(&row["last_quote"]["last_updated"]).or_else(|| ns(&row["day"]["last_updated"]))
    });
    Ok((rows, told))
}

/// The vendor's record of `item` in `pages`: an object.
///
/// # Errors
/// `NotFound` for a symbol the vendor answers no record of.
fn instrument_object(pages: &[Bytes], item: &Subject) -> Result<Value, BrokerageError> {
    let mut body = docs(pages)?.into_iter().next().unwrap_or_default();
    let raw = match class_of(item)? {
        InstrumentClass::Future => first(body, item)?,
        _ => take(&mut body, "results"),
    };
    if !raw.is_object() {
        return Err(BrokerageError::NotFound(format!(
            "massive does not list {item}"
        )));
    }
    Ok(raw)
}

/// `item`'s `instrument` row in `pages` ([`MassiveClient::instrument_raw`]'s), read at `now`.
///
/// # Errors
/// As [`MassiveClient::instrument_raw`].
pub fn instrument_row(pages: &[Bytes], item: &Subject, now: i64) -> Result<Value, BrokerageError> {
    let class = class_of(item)?;
    let raw = instrument_object(pages, item)?;
    let future = class == InstrumentClass::Future;
    let figure = |key: &str| raw[key].as_f64().map(|n| n.to_string());
    let mut facts = serde_json::Map::new();
    if let Some(tick) = figure("trade_tick_size").filter(|_| future) {
        facts.insert("ticks".into(), json!([{"from": "0", "increment": tick}]));
    }
    if let Some(n) = figure("shares_per_contract").filter(|_| class == InstrumentClass::Option) {
        facts.insert("multiplier".into(), n.into());
    }
    if let Some(n) = figure("min_order_quantity").filter(|_| future) {
        facts.insert("min_qty".into(), n.into());
    }
    Ok(json!({
        "ts_utc": now,
        "symbol": item.key(),
        "facts": facts,
        "max_qty": if future { raw["max_order_quantity"].clone() } else { Value::Null },
        "min_notional": null,
        "tradable": raw["active"].clone(),
        "halted": null,
        "shortable": null,
        "easy_to_borrow": null,
        "fractionable": null,
        "raw": raw,
    }))
}

/// The market status rows of `pages` ([`MassiveClient::status_raw`]'s).
///
/// # Errors
/// A body that is not JSON.
pub fn status_rows(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    Ok(stamped(results(pages)?, |row| rfc3339(&row["timestamp"])))
}

/// `item`'s snapshot in `pages` ([`MassiveClient::statistics_raw`]'s) as its row.
///
/// # Errors
/// `NotFound` where the vendor holds no quote.
pub fn statistics_row(pages: &[Bytes], item: &Subject) -> Result<Value, BrokerageError> {
    let body = docs(pages)?.into_iter().next().unwrap_or_default();
    quote_of(body, item)
}

/// `body`, the answer of [`MassiveClient::quote_url`], as `item`'s quote: its row
/// plus `symbol` and `ts_utc`.
///
/// # Errors
/// `NotFound` where the vendor holds no quote.
fn quote_of(mut body: Value, item: &Subject) -> Result<Value, BrokerageError> {
    let (mut quote, stamp) = match class_of(item)? {
        InstrumentClass::Equity => {
            let stamp = ns(&body["results"]["t"]);
            (take(&mut body, "results"), stamp)
        }
        InstrumentClass::Option => {
            let stamp = ns(&body["results"]["last_quote"]["last_updated"]);
            (take(&mut body, "results"), stamp)
        }
        InstrumentClass::Future | InstrumentClass::Crypto | InstrumentClass::Forex => {
            let first = first(body, item)?;
            let stamp = ns(&first["last_quote"]["last_updated"]);
            (first, stamp)
        }
        InstrumentClass::Index => {
            let first = first(body, item)?;
            let stamp = ns(&first["last_updated"]);
            (first, stamp)
        }
        class => return Err(unserved("quotes", class)),
    };
    let Some(fields) = quote.as_object_mut() else {
        return Err(BrokerageError::NotFound(format!(
            "massive holds no quote for {item}"
        )));
    };
    fields.insert("symbol".into(), item.key().into());
    fields.insert("ts_utc".into(), stamp.into());
    Ok(quote)
}

/// The first row of a snapshot list; a row carrying the vendor's `error` is
/// its refusal of that ticker.
fn first(mut body: Value, item: &Subject) -> Result<Value, BrokerageError> {
    let row = body["results"]
        .as_array_mut()
        .and_then(|rows| rows.drain(..).next())
        .ok_or_else(|| BrokerageError::NotFound(format!("massive holds nothing for {item}")))?;
    match row["error"].as_str() {
        Some(error) => Err(BrokerageError::NotFound(format!(
            "massive: {item} {error}: {}",
            row["message"].as_str().unwrap_or("")
        ))),
        None => Ok(row),
    }
}

/// The key a `class` trade (`trades`) or quote row states its instant in ns
/// under, as each path's schema names it: a pair's print the exchange's, a
/// stock's or contract's the SIP's, a future's its one `timestamp`.
#[must_use]
pub fn stamp_key(class: InstrumentClass, trades: bool) -> &'static str {
    match class {
        InstrumentClass::Future => "timestamp",
        InstrumentClass::Crypto if trades => "participant_timestamp",
        _ => "sip_timestamp",
    }
}

/// `rows`, each with `ts_utc` off `at` (null where the row states no instant).
pub(crate) fn stamped(rows: Vec<Value>, at: impl Fn(&Value) -> Option<i64>) -> Vec<Value> {
    rows.into_iter()
        .map(|mut row| {
            let ts = at(&row);
            if let Some(fields) = row.as_object_mut() {
                fields.insert("ts_utc".into(), ts.into());
            }
            row
        })
        .collect()
}

/// Epoch nanoseconds as seconds.
pub(crate) fn ns(v: &Value) -> Option<i64> {
    v.as_i64().map(|ns| ns.div_euclid(1_000_000_000))
}

pub(crate) fn rfc3339(v: &Value) -> Option<i64> {
    DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|at| at.timestamp())
}

/// A `YYYY-MM-DD` at its UTC midnight.
pub(crate) fn day(v: &Value) -> Option<i64> {
    let day = NaiveDate::parse_from_str(v.as_str()?, "%Y-%m-%d").ok()?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

pub(crate) fn date(secs: i64) -> Result<String, BrokerageError> {
    DateTime::<Utc>::from_timestamp(secs, 0)
        .map(|at| at.format("%Y-%m-%d").to_string())
        .ok_or_else(|| BrokerageError::Provider(format!("{secs} is not UTC seconds")))
}

/// `O:SPY251219C00650000`'s root, `SPY`: the snapshot's underlying.
fn occ_root(t: &str) -> String {
    let occ = t.trim_start_matches("O:");
    occ[..occ.len().saturating_sub(15)].to_string()
}

/// An OCC contract's expiry as `YYYY-MM-DD`.
pub(crate) fn occ_expiry(t: &str) -> Option<String> {
    let occ = t.trim_start_matches("O:");
    let yymmdd = occ.get(occ.len().checked_sub(15)?..occ.len() - 9)?;
    let day = NaiveDate::parse_from_str(&format!("20{yymmdd}"), "%Y%m%d").ok()?;
    Some(day.format("%Y-%m-%d").to_string())
}

/// `MNQZ6`'s product code, `MNQ`: the ticker less its month and year.
fn future_root(t: &str) -> String {
    let head = t.trim_end_matches(|c: char| c.is_ascii_digit());
    head[..head.len().saturating_sub(1)].to_string()
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// 2024-01-02 14:30 UTC.
    const OPEN: i64 = 1_704_205_800;
    const NS: i64 = 1_000_000_000;

    use crate::tests::client;

    fn ok(body: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(body)
    }

    async fn search(
        client: &MassiveClient,
        class: InstrumentClass,
        text: &str,
        limit: usize,
    ) -> Result<Vec<Value>, BrokerageError> {
        search_rows(&client.search_raw(class, text, limit).await?.pages)
    }

    async fn instrument(
        client: &MassiveClient,
        item: &Subject,
        now: i64,
    ) -> Result<Value, BrokerageError> {
        instrument_row(&client.instrument_raw(item).await?.pages, item, now)
    }

    #[test]
    fn a_symbol_splits_into_the_vendors_parts() {
        assert_eq!(occ_root("O:SPY251219C00650000"), "SPY");
        assert_eq!(
            occ_expiry("O:SPY251219C00650000").as_deref(),
            Some("2025-12-19")
        );
        assert_eq!(future_root("MNQZ6"), "MNQ");
        assert_eq!(future_root("GCJ5"), "GC");
        assert_eq!(
            path_ticker(&it("crypto:BTC/USD")).ok().as_deref(),
            Some("X:BTCUSD")
        );
    }

    #[tokio::test]
    async fn trades_read_each_class_off_its_own_path_and_stamp() {
        let server = MockServer::start().await;
        let (from, to) = ((OPEN * NS).to_string(), ((OPEN + 60) * NS).to_string());
        for (at, stamp) in [
            ("/v3/trades/AAPL", "sip_timestamp"),
            ("/v3/trades/O:SPY251219C00650000", "sip_timestamp"),
            ("/v3/trades/X:BTCUSD", "participant_timestamp"),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .and(query_param("timestamp.gte", from.as_str()))
                .and(query_param("timestamp.lt", to.as_str()))
                .and(query_param("order", "asc"))
                .and(query_param("limit", "50000"))
                .respond_with(ok(
                    json!({"results": [{stamp: (OPEN + 1) * NS, "price": 1.5, "size": 2}]}),
                ))
                .mount(&server)
                .await;
        }
        Mock::given(path("/futures/v1/trades/MNQZ6"))
            .and(query_param("sort", "timestamp.asc"))
            .respond_with(ok(
                json!({"results": [{"timestamp": (OPEN + 2) * NS, "price": 20_000.25, "size": 1}]}),
            ))
            .mount(&server)
            .await;
        let client = client(&server);
        for (symbol, ts) in [
            ("equity:AAPL", OPEN + 1),
            ("option:SPY251219C00650000", OPEN + 1),
            ("crypto:BTC/USD", OPEN + 1),
            ("future:MNQZ26", OPEN + 2),
        ] {
            let (rows, clamped) = client
                .trades(&it(symbol), OPEN, OPEN + 60)
                .await
                .expect(symbol);
            assert!(!clamped, "{symbol}");
            assert_eq!(rows.len(), 1, "{symbol}");
            assert_eq!(rows[0]["ts_utc"], ts, "{symbol}");
            assert!(
                rows[0]["price"].is_number(),
                "the vendor's own fields: {symbol}"
            );
        }
        assert!(matches!(
            client.trades(&it("index:$SPX.X"), OPEN, OPEN + 60).await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    #[tokio::test]
    async fn quote_history_is_the_nbbo_the_contracts_or_the_top_of_book() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/quotes/AAPL"))
            .and(query_param("sort", "timestamp"))
            .respond_with(ok(json!({"results": [{"sip_timestamp": OPEN * NS, "bid_price": 1.0, "ask_price": 1.1}]})))
            .mount(&server)
            .await;
        Mock::given(path("/v3/quotes/O:SPY251219C00650000"))
            .respond_with(ok(
                json!({"results": [{"sip_timestamp": OPEN * NS, "bid_price": 2.0}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/quotes/MNQZ6"))
            .and(query_param("sort", "timestamp.asc"))
            .respond_with(ok(
                json!({"results": [{"timestamp": OPEN * NS, "bid_price": 3.0}]}),
            ))
            .mount(&server)
            .await;
        let client = client(&server);
        for symbol in ["equity:AAPL", "option:SPY251219C00650000", "future:MNQZ26"] {
            let (rows, clamped) = client
                .quotes(&it(symbol), OPEN, OPEN + 60)
                .await
                .expect(symbol);
            assert!(!clamped, "{symbol}");
            assert_eq!(rows[0]["ts_utc"], OPEN, "{symbol}");
        }
        assert!(
            client
                .quotes(&it("crypto:BTC/USD"), OPEN, OPEN + 60)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_quote_tail_is_one_newest_first_request_and_a_span_is_unchanged() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/quotes/AAPL"))
            .respond_with(ok(json!({
                "results": [{"sip_timestamp": OPEN * NS, "bid_price": 1.0, "ask_price": 1.1}],
                "next_url": format!("{}/v3/quotes/AAPL?cursor=p1", server.uri()),
            })))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/quotes/MNQZ6"))
            .respond_with(ok(json!({"results": [{"timestamp": OPEN * NS}]})))
            .mount(&server)
            .await;
        let c = client(&server);
        let rows = c
            .quote_tail(&it("equity:AAPL"), OPEN, 1)
            .await
            .expect("a tail");
        assert_eq!(rows[0]["ts_utc"], OPEN);
        c.quote_tail(&it("future:MNQZ26"), OPEN, 1)
            .await
            .expect("a tail");
        c.quotes(&it("equity:AAPL"), OPEN - 10, OPEN)
            .await
            .expect("a span");

        let queries: Vec<(String, String)> = server
            .received_requests()
            .await
            .expect("recorded")
            .iter()
            .map(|r| {
                (
                    r.url.path().to_string(),
                    r.url.query().unwrap_or("").to_string(),
                )
            })
            .collect();
        let at = OPEN * NS;
        assert_eq!(
            queries[0],
            (
                "/v3/quotes/AAPL".into(),
                format!("timestamp.lte={at}&limit=1&sort=timestamp&order=desc")
            ),
            "a tail is one page: the next_url is not followed"
        );
        assert_eq!(
            queries[1],
            (
                "/futures/v1/quotes/MNQZ6".into(),
                format!("timestamp.lte={at}&limit=1&sort=timestamp.desc")
            )
        );
        let span = format!(
            "timestamp.gte={}&timestamp.lt={at}&limit=50000&order=asc&sort=timestamp",
            (OPEN - 10) * NS
        );
        assert_eq!(queries[2], ("/v3/quotes/AAPL".into(), span));
    }

    #[tokio::test]
    async fn a_point_quote_reads_each_class_off_its_snapshot() {
        let server = MockServer::start().await;
        Mock::given(path("/v2/last/nbbo/AAPL"))
            .respond_with(ok(json!({"results": {"t": OPEN * NS, "p": 1.0, "P": 1.1}})))
            .mount(&server)
            .await;
        Mock::given(path("/v3/snapshot/options/SPY/O:SPY251219C00650000"))
            .respond_with(ok(
                json!({"results": {"last_quote": {"last_updated": OPEN * NS, "bid": 2.0}}}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/snapshot"))
            .and(query_param("ticker", "MNQZ6"))
            .respond_with(ok(
                json!({"results": [{"last_quote": {"last_updated": OPEN * NS, "bid": 3.0}}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/v3/snapshot"))
            .and(query_param("ticker.any_of", "X:BTCUSD"))
            .respond_with(ok(
                json!({"results": [{"last_quote": {"last_updated": OPEN * NS, "bid": 4.0}}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/v3/snapshot"))
            .and(query_param("ticker.any_of", "C:EURUSD"))
            .respond_with(ok(
                json!({"results": [{"last_quote": {"last_updated": OPEN * NS, "bid": 1.1}}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/v3/snapshot/indices"))
            .and(query_param("ticker.any_of", "I:SPX"))
            .respond_with(ok(
                json!({"results": [{"last_updated": OPEN * NS, "value": 5000.0}]}),
            ))
            .mount(&server)
            .await;
        let client = client(&server);
        for symbol in [
            "equity:AAPL",
            "option:SPY251219C00650000",
            "future:MNQZ26",
            "crypto:BTC/USD",
            "forex:EUR/USD",
            "index:SPX",
        ] {
            let quote = client.quote(&it(symbol)).await.expect(symbol);
            assert_eq!(quote["ts_utc"], OPEN, "{symbol}: {quote}");
            assert_eq!(quote["symbol"], it(symbol).key());
        }
    }

    #[tokio::test]
    async fn a_snapshot_rows_error_is_its_refusal() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/snapshot/indices"))
            .respond_with(ok(json!({"results": [{"ticker": "I:NOPE", "error": "NOT_FOUND", "message": "Ticker not found."}]})))
            .mount(&server)
            .await;
        assert!(matches!(
            client(&server).quote(&it("index:$NOPE")).await,
            Err(BrokerageError::NotFound(words)) if words.contains("NOT_FOUND")
        ));
    }

    #[tokio::test]
    async fn the_chain_filters_are_the_snapshots_query_words() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/snapshot/options/SPY"))
            .and(query_param("limit", "250"))
            .and(query_param("expiration_date.gte", "2025-12-01"))
            .and(query_param("expiration_date.lte", "2025-12-31"))
            .and(query_param("contract_type", "put"))
            .and(query_param("strike_price.gte", "600"))
            .and(query_param("strike_price.lte", "650.5"))
            .respond_with(ok(json!({"results": [{"details": {"ticker": "O:SPY251219P00650000"}, "open_interest": 7, "last_quote": {"last_updated": OPEN * NS}}]})))
            .mount(&server)
            .await;
        let filter = ChainFilter {
            expiry_from: Some("2025-12-01".into()),
            expiry_to: Some("2025-12-31".into()),
            right: Some("put".into()),
            strike_min: Some("600".into()),
            strike_max: Some("650.5".into()),
            ..ChainFilter::default()
        };
        let raw = client(&server)
            .option_chain_raw(&it("equity:SPY"), &filter)
            .await
            .expect("the chain");
        let rows = chain_snapshots(&raw.pages).expect("the chain").0;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["open_interest"], 7);
        assert_eq!(rows[0]["ts_utc"], OPEN);
        assert_eq!(
            ChainFilter {
                expiry: Some("2025-12-19".into()),
                ..ChainFilter::default()
            }
            .words(),
            [("expiration_date", "2025-12-19".to_string())]
        );
    }

    #[tokio::test]
    async fn search_asks_each_class_in_its_own_words() {
        let server = MockServer::start().await;
        for market in ["stocks", "indices", "crypto"] {
            Mock::given(path("/v3/reference/tickers"))
                .and(query_param("market", market))
                .and(query_param("search", "apple inc"))
                .respond_with(ok(json!({"results": [{"ticker": market}]})))
                .mount(&server)
                .await;
        }
        Mock::given(path("/v3/reference/options/contracts"))
            .and(query_param("underlying_ticker", "SPY"))
            .respond_with(ok(json!({"results": [{"ticker": "O:SPY251219C00650000"}]})))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/contracts"))
            .and(query_param("product_code", "ES"))
            .respond_with(ok(json!({"results": []})))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/products"))
            .and(query_param("name", "es"))
            .respond_with(ok(json!({"results": [{"product_code": "ES"}]})))
            .mount(&server)
            .await;
        let client = client(&server);
        for (class, market) in [
            (InstrumentClass::Equity, "stocks"),
            (InstrumentClass::Index, "indices"),
            (InstrumentClass::Crypto, "crypto"),
        ] {
            let rows = search(&client, class, "apple inc", 5).await.expect(market);
            assert_eq!(rows[0]["ticker"], market);
        }
        let rows = search(&client, InstrumentClass::Option, "spy", 5)
            .await
            .expect("contracts");
        assert_eq!(rows.len(), 1);
        let rows = search(&client, InstrumentClass::Future, "es", 5)
            .await
            .expect("products");
        assert_eq!(
            rows[0]["product_code"], "ES",
            "no contract code falls to the product name"
        );
    }

    #[tokio::test]
    async fn an_instrument_is_its_row_per_class() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/reference/tickers/AAPL"))
            .respond_with(ok(
                json!({"results": {"ticker": "AAPL", "active": true, "round_lot": 100}}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/options/contracts/O:SPY201218C00300000"))
            .and(query_param("as_of", "2020-12-18"))
            .respond_with(ok(json!({"results": {"ticker": "O:SPY201218C00300000", "shares_per_contract": 100, "exercise_style": "american"}})))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/contracts"))
            .and(query_param("ticker", "MNQZ6"))
            .respond_with(ok(json!({"results": [{"ticker": "MNQZ6", "active": true, "trade_tick_size": 0.25, "min_order_quantity": 1, "max_order_quantity": 500}]})))
            .mount(&server)
            .await;
        let client = client(&server);
        let equity = instrument(&client, &it("equity:AAPL"), OPEN)
            .await
            .expect("a ticker");
        assert_eq!(
            (
                equity["tradable"].clone(),
                equity["raw"]["round_lot"].clone()
            ),
            (json!(true), json!(100))
        );
        let option = instrument(&client, &it("option:SPY201218C00300000"), OPEN)
            .await
            .expect("an expired contract");
        assert_eq!(option["facts"], json!({"multiplier": "100"}));
        let future = instrument(&client, &it("future:MNQZ26"), OPEN)
            .await
            .expect("a contract");
        assert_eq!(
            (future["facts"].clone(), future["max_qty"].clone()),
            (
                json!({"ticks": [{"from": "0", "increment": "0.25"}], "min_qty": "1"}),
                json!(500)
            )
        );
        assert_eq!(future["ts_utc"], OPEN);
    }

    #[tokio::test]
    async fn an_instrument_the_vendor_does_not_list_is_unlisted_and_no_other_404_is() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/reference/tickers/ZZZZZ"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "status": "NOT_FOUND", "request_id": "r", "message": "Ticker not found."
            })))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/options/contracts/O:SPY201218C00300000"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "status": "NOT_FOUND", "request_id": "r", "message": "Contract not found."
            })))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/GONE"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "status": "ERROR", "message": "no route"
            })))
            .mount(&server)
            .await;
        Mock::given(path("/v3/reference/tickers/PLAIN"))
            .respond_with(ResponseTemplate::new(404).set_body_string("404 page not found"))
            .mount(&server)
            .await;
        let client = client(&server);
        for symbol in ["equity:ZZZZZ", "option:SPY201218C00300000"] {
            let e = instrument(&client, &it(symbol), OPEN)
                .await
                .expect_err(symbol);
            assert!(crate::unlisted(&e), "{symbol}: {e:?}");
        }
        for symbol in ["equity:GONE", "equity:PLAIN"] {
            let e = instrument(&client, &it(symbol), OPEN)
                .await
                .expect_err(symbol);
            assert!(
                !crate::unlisted(&e) && matches!(e, BrokerageError::Provider(_)),
                "{symbol}: {e:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_futures_status_is_its_products_market_status() {
        let server = MockServer::start().await;
        Mock::given(path("/futures/v1/market-status"))
            .and(query_param("product_code", "MNQ"))
            .respond_with(ok(json!({"results": [{"market_event": "open", "product_code": "MNQ", "timestamp": "2024-01-02T14:30:00Z"}]})))
            .mount(&server)
            .await;
        let raw = client(&server)
            .status_raw(&it("future:MNQZ26"))
            .await
            .expect("a status");
        let rows = status_rows(&raw.pages).expect("a status");
        assert_eq!(rows[0]["market_event"], "open");
        assert_eq!(rows[0]["ts_utc"], OPEN);
    }

    #[tokio::test]
    async fn wide_trades_and_quotes_clamp_at_tick_pages() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let uri = server.uri();
        for endpoint in ["/v3/trades/AAPL", "/v3/quotes/AAPL"] {
            let calls = Arc::new(AtomicUsize::new(0));
            let base = uri.clone();
            Mock::given(path(endpoint))
                .respond_with(move |_req: &wiremock::Request| {
                    let n = calls.fetch_add(1, Ordering::Relaxed);
                    ok(json!({
                        "results": [
                            {"sip_timestamp": (OPEN + n as i64) * NS, "price": 1.0},
                        ],
                        "next_url": format!("{base}{endpoint}?cursor=p{}", n + 1),
                    }))
                })
                .mount(&server)
                .await;
        }
        let c = client(&server);
        let (trades, trade_clamped) = c
            .trades(&it("equity:AAPL"), OPEN, OPEN + 3_600)
            .await
            .expect("wide trades span must clamp, not refuse");
        assert!(trade_clamped, "expected clamped trades");
        assert_eq!(trades.len(), TICK_PAGES);

        let (quotes, quote_clamped) = c
            .quotes(&it("equity:AAPL"), OPEN, OPEN + 3_600)
            .await
            .expect("wide quotes span must clamp, not refuse");
        assert!(quote_clamped, "expected clamped quotes");
        assert_eq!(quotes.len(), TICK_PAGES);

        let reqs = server.received_requests().await.expect("recorded");
        let trade_reqs = reqs
            .iter()
            .filter(|r| r.url.path() == "/v3/trades/AAPL")
            .count();
        let quote_reqs = reqs
            .iter()
            .filter(|r| r.url.path() == "/v3/quotes/AAPL")
            .count();
        assert_eq!(
            trade_reqs, TICK_PAGES,
            "must stop at TICK_PAGES instead of walking 64"
        );
        assert_eq!(
            quote_reqs, TICK_PAGES,
            "must stop at TICK_PAGES instead of walking 64"
        );
    }
    const CALL_A: &str = "O:SPY240119C00470000";
    const CALL_B: &str = "O:SPY240119C00480000";
    const CALL_C: &str = "O:SPY240119C00490000";

    fn listed(ticker: &str, expires: &str) -> Value {
        json!({"ticker": ticker, "expiration_date": expires, "shares_per_contract": 100})
    }

    /// Mounts the contracts A, B and C for any `as_of`, with or without `expired`.
    async fn contracts_abc(server: &MockServer) {
        Mock::given(path("/v3/reference/options/contracts"))
            .respond_with(ok(json!({"results": [
                listed(CALL_A, "2024-01-19"),
                listed(CALL_B, "2024-01-19"),
                listed(CALL_C, "2024-01-19"),
            ]})))
            .mount(server)
            .await;
    }

    async fn calls_to(server: &MockServer, at: &str) -> Vec<wiremock::Request> {
        let sent = server.received_requests().await.expect("recorded");
        sent.into_iter().filter(|r| r.url.path() == at).collect()
    }

    #[tokio::test]
    async fn a_past_date_lists_live_and_expired_contracts_unioned_from_its_day() {
        use wiremock::matchers::query_param_is_missing;

        let server = MockServer::start().await;
        let contracts = "/v3/reference/options/contracts";
        Mock::given(path(contracts))
            .and(query_param("underlying_ticker", "SPY"))
            .and(query_param("as_of", "2024-01-02"))
            .and(query_param("limit", "1000"))
            .and(query_param_is_missing("expired"))
            .and(query_param_is_missing("cursor"))
            .respond_with(ok(json!({
                "results": [listed(CALL_A, "2024-01-19"), listed(CALL_C, "2024-01-02")],
                "next_url": format!("{}{contracts}?cursor=p2", server.uri()),
            })))
            .mount(&server)
            .await;
        Mock::given(path(contracts))
            .and(query_param("cursor", "p2"))
            .respond_with(ok(
                json!({"results": [listed("O:SPY240216C00500000", "2024-02-16")]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path(contracts))
            .and(query_param("as_of", "2024-01-02"))
            .and(query_param("expired", "true"))
            .respond_with(ok(json!({"results": [
                listed(CALL_C, "2024-01-02"),
                listed(CALL_B, "2024-01-02"),
                listed("O:SPY231229C00470000", "2023-12-29"),
            ]})))
            .mount(&server)
            .await;
        Mock::given(wiremock::matchers::path_regex("^/v3/trades/"))
            .respond_with(ok(json!({"results": []})))
            .mount(&server)
            .await;
        let pages = client(&server)
            .option_flow("SPY", OPEN, OPEN + 60)
            .await
            .expect("a past hour");
        let tickers: Vec<_> = pages
            .contracts
            .iter()
            .map(|c| c["ticker"].clone())
            .collect();
        assert_eq!(
            tickers,
            [
                json!(CALL_A),
                json!(CALL_C),
                json!("O:SPY240216C00500000"),
                json!(CALL_B)
            ],
            "live pages, then expired, each once; the contract expired before the day is cut"
        );
        assert!(pages.trades.is_empty() && pages.quotes.as_ref().is_some_and(BTreeMap::is_empty));
        let listing = calls_to(&server, contracts).await;
        assert_eq!(listing.len(), 3, "two live pages and one expired");
        assert_eq!(
            listing
                .iter()
                .filter(|r| r.url.query().is_some_and(|q| q.contains("expired=true")))
                .count(),
            1
        );

        let today = MockServer::start().await;
        Mock::given(path(contracts))
            .respond_with(ok(json!({"results": []})))
            .mount(&today)
            .await;
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).timestamp();
        client(&today)
            .option_flow("SPY", now - 60, now)
            .await
            .expect("today");
        let listing = calls_to(&today, contracts).await;
        assert_eq!(listing.len(), 1);
        assert!(!listing[0].url.query().unwrap_or("").contains("expired"));
    }

    #[tokio::test]
    async fn every_contract_is_asked_its_trades_and_only_printed_ones_their_quotes() {
        let server = MockServer::start().await;
        contracts_abc(&server).await;
        let print =
            json!({"results": [{"sip_timestamp": (OPEN + 1) * NS, "price": 1.5, "size": 2}]});
        for at in [CALL_A, CALL_B] {
            Mock::given(path(format!("/v3/trades/{at}")))
                .respond_with(ok(print.clone()))
                .mount(&server)
                .await;
        }
        Mock::given(path(format!("/v3/trades/{CALL_C}")))
            .respond_with(ok(json!({"results": []})))
            .mount(&server)
            .await;
        // A quoted before its print, so it needs no seed; B first quotes after its print.
        Mock::given(path(format!("/v3/quotes/{CALL_A}")))
            .and(query_param("limit", "50000"))
            .respond_with(ok(
                json!({"results": [{"sip_timestamp": OPEN * NS, "bid_price": 1.0}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path(format!("/v3/quotes/{CALL_B}")))
            .and(query_param("limit", "50000"))
            .respond_with(ok(
                json!({"results": [{"sip_timestamp": (OPEN + 5) * NS, "bid_price": 2.0}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path(format!("/v3/quotes/{CALL_B}")))
            .and(query_param("limit", "1"))
            .and(query_param("order", "desc"))
            .and(query_param("timestamp.lt", (OPEN * NS).to_string()))
            .respond_with(ok(
                json!({"results": [{"sip_timestamp": (OPEN - 100) * NS, "bid_price": 0.5}]}),
            ))
            .mount(&server)
            .await;

        let pages = client(&server)
            .option_flow("SPY", OPEN, OPEN + 60)
            .await
            .expect("a flow");
        for at in [CALL_A, CALL_B, CALL_C] {
            assert_eq!(
                calls_to(&server, &format!("/v3/trades/{at}")).await.len(),
                1,
                "{at}"
            );
        }
        assert_eq!(
            calls_to(&server, &format!("/v3/quotes/{CALL_A}"))
                .await
                .len(),
            1
        );
        assert_eq!(
            calls_to(&server, &format!("/v3/quotes/{CALL_B}"))
                .await
                .len(),
            2,
            "the span and the seed"
        );
        assert!(
            calls_to(&server, &format!("/v3/quotes/{CALL_C}"))
                .await
                .is_empty()
        );

        let printed: Vec<_> = pages.trades.iter().map(|(t, _, _)| t.as_str()).collect();
        assert_eq!(printed, [CALL_A, CALL_B]);
        let quotes = pages.quotes.expect("quotes");
        assert_eq!(
            quotes.keys().map(String::as_str).collect::<Vec<_>>(),
            printed
        );
        let stamps = |at: &str| -> Vec<i64> {
            quotes[at.to_string().as_str()]
                .0
                .iter()
                .filter_map(|q| q["ts_utc"].as_i64())
                .collect()
        };
        assert_eq!(stamps(CALL_A), [OPEN]);
        assert_eq!(stamps(CALL_B), [OPEN - 100, OPEN + 5], "the seed leads");
    }

    #[tokio::test]
    async fn a_quotes_plan_refusal_is_a_quoteless_read() {
        let server = MockServer::start().await;
        contracts_abc(&server).await;
        Mock::given(wiremock::matchers::path_regex("^/v3/trades/"))
            .respond_with(ok(
                json!({"results": [{"sip_timestamp": (OPEN + 1) * NS, "price": 1.5}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(wiremock::matchers::path_regex("^/v3/quotes/"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "status": "NOT_AUTHORIZED", "message": "You are not entitled to this data."
            })))
            .mount(&server)
            .await;
        let pages = client(&server)
            .option_flow("SPY", OPEN, OPEN + 60)
            .await
            .expect("the read stands without quotes");
        assert!(pages.quotes.is_none());
        assert_eq!(pages.trades.len(), 3);
    }

    #[tokio::test]
    async fn a_429_on_one_trades_call_fails_the_read() {
        let server = MockServer::start().await;
        contracts_abc(&server).await;
        for at in [CALL_A, CALL_C] {
            Mock::given(path(format!("/v3/trades/{at}")))
                .respond_with(ok(json!({"results": []})))
                .mount(&server)
                .await;
        }
        Mock::given(path(format!("/v3/trades/{CALL_B}")))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7"))
            .mount(&server)
            .await;
        assert!(matches!(
            client(&server).option_flow("SPY", OPEN, OPEN + 60).await,
            Err(BrokerageError::RateLimited { .. })
        ));
    }

    #[tokio::test]
    async fn any_other_quotes_error_fails_the_read() {
        let server = MockServer::start().await;
        contracts_abc(&server).await;
        Mock::given(wiremock::matchers::path_regex("^/v3/trades/"))
            .respond_with(ok(
                json!({"results": [{"sip_timestamp": (OPEN + 1) * NS, "price": 1.5}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(wiremock::matchers::path_regex("^/v3/quotes/"))
            .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
            .mount(&server)
            .await;
        assert!(matches!(
            client(&server).option_flow("SPY", OPEN, OPEN + 60).await,
            Err(BrokerageError::Provider(_))
        ));
    }
}
