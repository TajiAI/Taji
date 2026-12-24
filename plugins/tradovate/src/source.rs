//! Tradovate's reference data on the session a bound row's arm holds:
//! a future's `get/search` off `contract/suggest` and its `get/instrument`
//! off the contract, its maturity, product, sessions, margins and fees, and a
//! dated future's option `chains` off `contract/getoptionschain`: the listed
//! strikes alone, with no quote or greek. No bars, quotes, depth or trades:
//! the md socket needs a CME sub-vendor agreement Taji has not signed.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use crate::{Session, symbol};
use bytes::Bytes;
use chrono::NaiveDate;
use futures_util::FutureExt;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::facts::{Facts, Ticks};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::reference::{self, knowable};
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw};
use taji_plugin::vendor::brokerage::{
    DataProduct, InstrumentClass, OptionRight, Subject, dated_future_parts,
};
use taji_plugin::vendor::chain;
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{
    Env, Plan, Rows, SOCKETS, Seated, Source, Span, Unit, VendorError, read,
};

const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Details, Span::History),
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        Span::History,
    ),
];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]).
/// `tradable` is never filled: `Product.status` is a listing state.
const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (
        InstrumentClass::Future,
        DataProduct::Search,
        &[
            "provider",
            "name",
            "class",
            "kind",
            "exchange",
            "underlying",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "multiplier",
            "expiry_date",
            "first_notice_date",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Details,
        &[
            "kind",
            "exchange",
            "currency",
            "session_hours",
            "session_time_zone", // a constant: no page states the zone of `TradeTime`
            "expiry_date",
        ],
    ),
    // The product's `valuePerPoint`; the contract names no tick, quote or greek.
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        &["multiplier"],
    ),
];

/// The reads its `details_rows` maps.
const DETAILS_FROM: &[DataProduct] = &[DataProduct::Instrument];

/// [`Raw::format`] of a `search` answer: the `contract/suggest` page, then a
/// `product/find` and an `exchange/item` per root.
pub const SEARCH_FORMAT: &str = "tradovate.search.v1";
/// Of an `instrument` answer: the contract's, maturity's, product's, session's,
/// margins', fees', exchange's and currency's calls, in the order made.
pub const INSTRUMENT_FORMAT: &str = "tradovate.instrument.v1";

/// Of a `chains` answer: the dated future's `contract/find` and its
/// `contract/getoptionschain`, then what no answer states, `{"chain_read": ...}`.
pub const CHAINS_FORMAT: &str = "tradovate.chains.v1";

const NO_SPOT: &str = "no spot: tradovate quotes nothing without its md socket";

/// One vendor call as a page keeps it: `body` null for a GET.
#[derive(serde::Deserialize)]
struct Call {
    path: String,
    #[serde(default)]
    body: Value,
    answer: Value,
}

fn format_of(ask: &Unit) -> Option<&'static str> {
    match (ask.class, ask.product) {
        (InstrumentClass::Future, DataProduct::Search) => Some(SEARCH_FORMAT),
        (InstrumentClass::Future, DataProduct::Instrument) => Some(INSTRUMENT_FORMAT),
        (InstrumentClass::FutureOption, DataProduct::Chains) => Some(CHAINS_FORMAT),
        _ => None,
    }
}

/// The formats [`parse`] reads.
const FORMATS: [&str; 3] = [SEARCH_FORMAT, INSTRUMENT_FORMAT, CHAINS_FORMAT];

/// Tradovate's bars row.
static CAP: ProviderCap = ProviderCap {
    // No bars: reference data alone (`plugins/tradovate/README.md`).
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Plan,
    // Unmeasured; it ranks no bars ask.
    rate_per_min: 0,
    // None: its demo serves no chart.
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

pub static FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
    id: "tradovate",
    seat: taji_plugin::vendor::Seat::Session,
    reads: READS,
    fills: FILLS,
    details_from: DETAILS_FROM,
    formats: &FORMATS,
    permits: SOCKETS,
    now_only: &[
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Instrument),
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
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..taji_plugin::vendor::Facts::NONE
};

/// `raw`'s typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Instrument => Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Search => Rows::Search(search_rows(raw, seen)),
        DataProduct::Details => Rows::Details(details_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// Tradovate as a [`Source`]: its reads ride the session a bound row's venue
/// arm holds, the paper login's first, so it seats, plans and builds nothing
/// of its own and never signs in: the user holds two sessions.
pub struct Tradovate;

#[taji_plugin::async_trait]
impl Source for Tradovate {
    fn facts(&self) -> &'static taji_plugin::vendor::Facts {
        &FACTS
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::rate_limits()
    }

    /// The kernel's seat is the arm's session.
    fn seat(&self, _cx: &Cx) -> Option<Seated> {
        None
    }

    fn in_session(&self, cx: &Cx) -> bool {
        [Env::Paper, Env::Live].into_iter().any(|env| {
            cx.login(Some(env))
                .is_some_and(|l| Session::of(&l).is_some())
        })
    }

    /// No plan: what the session reads is the venue's own.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    fn history(&self, _cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Err(VendorError::NoSource("tradovate serves no bars".into()))
    }

    /// Every ask is [`Source::raw_read`]'s: none is answered without its raw
    /// pages.
    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(ask.product.wire().to_string()))
    }

    /// A future's `search` and `instrument` and a dated future's option
    /// `chains` answered raw: each call's answer under its path, [`parse`] the
    /// other half.
    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        let format = format_of(ask)?;
        Some(record(cx, ask, format).await)
    }
}

/// The text a `search` ask names, and how many contracts it takes.
fn search_of(ask: &Unit) -> (&str, usize) {
    let text = ask.words.get("search").map_or("", |s| s.trim());
    (text, ask.limit.unwrap_or(25))
}

/// [`suggest`], [`instrument`] or the chain's two calls run against the vendor,
/// each call kept: the rows they build are [`parse`]'s to make again, and a
/// contract the vendor lists none of is refused before the pull keeps it.
async fn record(cx: &Cx, ask: &Unit, format: &'static str) -> Result<Raw, VendorError> {
    let session = &[Env::Paper, Env::Live]
        .into_iter()
        .find_map(|env| Session::of(&cx.login(Some(env))?))
        .ok_or(VendorError::NoStoredCredentials)?;
    let kept = Mutex::new(Raw {
        format,
        request: Vec::new(),
        pages: Vec::new(),
    });
    let note = |request: Value, call: Value| {
        let mut raw = kept.lock().expect("the calls");
        raw.request.push(request);
        raw.pages.push(Bytes::from(call.to_string()));
    };
    let note = &note;
    let get = move |path: String| async move {
        let answer = cx
            .call(async {
                session
                    .get(&path)
                    .await
                    .map_err(|e| VendorError::Vendor(format!("tradovate: {e}")))
            })
            .await?;
        note(
            json!({ "method": "GET", "url": path }),
            json!({ "path": path, "answer": answer }),
        );
        Ok(answer)
    };
    let post = move |path: String, body: Value| async move {
        let answer = cx
            .call(async {
                session
                    .post(&path, &body)
                    .await
                    .map_err(|e| VendorError::Vendor(format!("tradovate: {e}")))
            })
            .await?;
        note(
            json!({ "method": "POST", "url": path, "body": body }),
            json!({ "path": path, "body": body, "answer": answer }),
        );
        Ok(answer)
    };
    if ask.product == DataProduct::Chains {
        let item = asked(ask)?;
        let (name, symbol) = (spelled(item)?, item.key());
        let contract = get(format!("/contract/find?name={name}")).await?;
        let id = contract["id"]
            .as_i64()
            .ok_or_else(|| VendorError::Vendor(format!("tradovate lists no contract {symbol}")))?;
        post(
            "/contract/getoptionschain".into(),
            json!({ "contractId": id }),
        )
        .await?;
        // Without the md socket the vendor quotes nothing, so no spot is read.
        let told = json!({"chain_read": {
            "pages": [
                {"answers": "contract", "contract_id": id},
                {"answers": "option_chain", "contract_id": id},
            ],
            "spot": null,
            "warnings": [NO_SPOT],
            "answered_us": taji_plugin::clock::now().as_microsecond(),
        }});
        kept.lock()
            .expect("the calls")
            .pages
            .push(Bytes::from(told.to_string()));
    } else if ask.product == DataProduct::Search {
        let (text, limit) = search_of(ask);
        if !text.is_empty() {
            suggest(&get, text, limit).await?;
        }
    } else {
        instrument(&get, &post, asked(ask)?, 0).await?;
    }
    Ok(kept.into_inner().expect("the calls"))
}

fn asked(ask: &Unit) -> Result<&Subject, VendorError> {
    (ask.asked.as_ref()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()))
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live
/// read's and a replay's one parse, the builder that made the calls run over
/// their kept answers.
///
/// # Errors
/// A format this does not read, a call the pages hold no answer of, or a
/// body that is not its answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    if format == CHAINS_FORMAT {
        return chain_answer(pages, ask);
    }
    let calls = calls_of(pages)?;
    let held = |path: &str, body: &Value| {
        (calls.iter().find(|c| c.path == path && c.body == *body))
            .map(|c| c.answer.clone())
            .ok_or_else(|| VendorError::Vendor(format!("tradovate: no answer kept of {path}")))
    };
    let get = |path: String| std::future::ready(held(&path, &Value::Null));
    let post = |path: String, body: Value| std::future::ready(held(&path, &body));
    // Every call's answer is in hand: the builder never waits.
    let done = |built: Option<Result<Value, VendorError>>| {
        built
            .ok_or_else(|| "tradovate: a kept answer waited".to_string())?
            .map_err(|e| e.to_string())
    };
    match format {
        SEARCH_FORMAT => {
            let (text, limit) = search_of(ask);
            if text.is_empty() {
                return Ok(json!({ "rows": [] }));
            }
            let rows = done(
                suggest(&get, text, limit)
                    .now_or_never()
                    .map(|rows| rows.map(Value::from)),
            )?;
            Ok(json!({ "rows": rows }))
        }
        INSTRUMENT_FORMAT => {
            let item = asked(ask).map_err(|e| e.to_string())?;
            let row = done(instrument(&get, &post, item, at_utc).now_or_never())?;
            Ok(json!({ "rows": [row] }))
        }
        _ => Err(format!("no parser for {format}")),
    }
}

/// The calls a body's pages keep, in the order made.
fn calls_of(pages: &[Bytes]) -> Result<Vec<Call>, String> {
    pages
        .iter()
        .flat_map(|page| serde_json::Deserializer::from_slice(page).into_iter::<Call>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("tradovate answer: {e}"))
}

/// `item` as `contract/find` names it: a dated future's own name; `None` for
/// any other item.
fn spell(item: &Subject) -> Option<String> {
    match item {
        Subject::Instrument(i) if i.class() == InstrumentClass::Future => symbol::spell(i).ok(),
        _ => None,
    }
}

/// [`spell`], or why Tradovate names no such contract.
fn spelled(item: &Subject) -> Result<String, VendorError> {
    spell(item).ok_or_else(|| VendorError::Vendor(format!("tradovate: {item} is no dated future")))
}

/// The chain [`record`]'s `pages` answer, stamped when its last call answered,
/// so nothing reads it knowable before it was. The trailer names the page that
/// answered the chain; no pairing is computed here.
///
/// # Errors
/// A body without its `chain_read`, or one naming a page it lacks.
fn chain_answer(pages: &[Bytes], ask: &Unit) -> Result<Value, String> {
    let documents: Vec<Value> = pages
        .iter()
        .flat_map(|page| serde_json::Deserializer::from_slice(page).into_iter::<Value>())
        .collect::<Result<_, _>>()
        .map_err(|e| format!("tradovate answer: {e}"))?;
    let (told, answers) = documents
        .split_last()
        .ok_or("no chain_read in the answer")?;
    let told = told
        .get("chain_read")
        .ok_or("no chain_read in the answer")?;
    let answered_us = told["answered_us"]
        .as_i64()
        .ok_or("no answered_us in the answer")?;
    let at = jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?;
    let warnings: Vec<String> =
        serde_json::from_value(told["warnings"].clone()).map_err(|e| e.to_string())?;
    let page = told["pages"]
        .as_array()
        .ok_or("no pages in the answer")?
        .iter()
        .position(|page| page["answers"] == "option_chain")
        .ok_or("no option_chain page in the answer")?;
    let call: Call = serde_json::from_value(
        answers
            .get(page)
            .ok_or("the option chain's answer is missing")?
            .clone(),
    )
    .map_err(|e| format!("tradovate answer: {e}"))?;
    let symbol = asked(ask).map_err(|e| e.to_string())?.key();
    let window = read::chain_window(ask, at.as_second()).map_err(|e| e.to_string())?;
    let rows = chain_rows(&symbol, &call.answer);
    let provider = crate::provider();
    let mut body = chain::chain_body(&symbol, provider, None, rows, &window, warnings);
    body["ts"] = json!(at);
    Ok(body)
}

/// A `getoptionschain` answer's contracts as chain rows, each named off the
/// asked future (the vendor's `name` is the option product's: `OESZ6 C6200`),
/// its expiry its maturity's New York date. A contract with no `strikePrice`,
/// `isPut` or maturity is dropped; nothing claims the chain is whole.
fn chain_rows(symbol: &str, answer: &Value) -> Vec<ChainRow> {
    let listed = |key: &str| answer[key].as_array().into_iter().flatten();
    listed("contracts")
        .filter_map(|c| {
            let strike = px::from_json(&c["strikePrice"])?.normalize();
            let (right, letter) = match c["isPut"].as_bool()? {
                true => (OptionRight::Put, 'P'),
                false => (OptionRight::Call, 'C'),
            };
            let maturity =
                listed("contractMaturities").find(|m| m["id"] == c["contractMaturityId"])?;
            let product = listed("products").find(|p| p["id"] == maturity["productId"]);
            let expiry = maturity["expirationDate"]
                .as_str()?
                .parse::<jiff::Timestamp>()
                .ok()?
                .in_tz("America/New_York")
                .ok()?
                .date();
            let mut row = ChainRow::new(
                format!("{symbol} {letter}{strike}"),
                symbol,
                symbol.to_string(),
                expiry,
                strike,
                right,
            );
            row.facts.multiplier =
                product.and_then(|p| px::from_json(&p["valuePerPoint"]).map(|d| d.normalize()));
            Some(row)
        })
        .collect()
}

/// Up to `limit` dated futures `contract/suggest` matched, each with its
/// product's description and exchange: one `product/find` and one
/// `exchange/item` per distinct root.
async fn suggest<G: Future<Output = Result<Value, VendorError>>>(
    get: &impl Fn(String) -> G,
    search: &str,
    limit: usize,
) -> Result<Vec<Value>, VendorError> {
    let mut query = reqwest::Url::parse("https://query").expect("a fixed URL");
    (query.query_pairs_mut())
        .append_pair("t", search)
        .append_pair("l", &limit.to_string());
    let found = get(format!(
        "/contract/suggest?{}",
        query.query().unwrap_or_default()
    ))
    .await?;
    let mut products: HashMap<String, (Value, Value)> = HashMap::new();
    let mut rows = Vec::new();
    for contract in found.as_array().into_iter().flatten() {
        let Some(word) = contract["name"].as_str().and_then(symbol::inbound) else {
            continue;
        };
        let Some((root, ..)) = dated_future_parts(&word) else {
            continue;
        };
        let root = root.to_string();
        if !products.contains_key(&root) {
            let product = get(format!("/product/find?name={root}")).await?;
            let exchange = match product["exchangeId"].as_i64() {
                Some(id) => get(format!("/exchange/item?id={id}")).await?,
                None => Value::Null,
            };
            products.insert(root.clone(), (product, exchange));
        }
        let (product, exchange) = &products[&root];
        rows.push(json!({
            "symbol": word,
            "class": InstrumentClass::Future.wire(),
            "exchange": exchange["name"],
            "description": product["description"],
            "product": root,
        }));
        if rows.len() == limit {
            break;
        }
    }
    Ok(rows)
}

/// The contract's row in `ibkr.rs`'s instrument keys where they overlap, its
/// `facts` the product's `valuePerPoint` and `tickSize` and the maturity's
/// `firstIntentDate`, plus the venue's currency, front flag, margins and fees.
async fn instrument<G, P>(
    get: &impl Fn(String) -> G,
    post: &impl Fn(String, Value) -> P,
    asked: &Subject,
    now: i64,
) -> Result<Value, VendorError>
where
    G: Future<Output = Result<Value, VendorError>>,
    P: Future<Output = Result<Value, VendorError>>,
{
    let (name, symbol) = (spelled(asked)?, &asked.key());
    let contract = get(format!("/contract/find?name={name}")).await?;
    let unlisted = || VendorError::Vendor(format!("tradovate lists no contract {symbol}"));
    let contract_id = contract["id"].as_i64().ok_or_else(unlisted)?;
    let maturity_id = contract["contractMaturityId"]
        .as_i64()
        .ok_or_else(unlisted)?;
    let maturity = get(format!("/contractMaturity/item?id={maturity_id}")).await?;
    let product_id = maturity["productId"].as_i64().ok_or_else(unlisted)?;
    let product = get(format!("/product/item?id={product_id}")).await?;
    let sessions = get(format!("/productSession/deps?masterid={product_id}")).await?;
    let session = sessions.as_array().and_then(|s| s.first());
    let contract_margins = get(format!("/contractMargin/deps?masterid={contract_id}")).await?;
    let product_margins;
    let margin = match newest(&contract_margins) {
        Some(margin) => Some(margin),
        None => {
            product_margins = get(format!("/productMargin/ldeps?masterids={product_id}")).await?;
            newest(&product_margins)
        }
    };
    let fees = post(
        "/contract/getproductfeeparams".into(),
        json!({ "productIds": [product_id] }),
    )
    .await?;
    let fee = fees["params"].as_array().and_then(|p| p.first());
    let exchange = match product["exchangeId"].as_i64() {
        Some(id) => get(format!("/exchange/item?id={id}")).await?,
        None => Value::Null,
    };
    let currency = match product["currencyId"].as_i64() {
        Some(id) => get(format!("/currency/item?id={id}")).await?,
        None => Value::Null,
    };
    let at = |key: &str| session.map_or(Value::Null, |s| clock(&s[key]));
    let span = |open: &str, close: &str| match (at(open), at(close)) {
        (Value::String(open), Value::String(close)) => json!(format!("{open}-{close}")),
        _ => Value::Null,
    };
    let fee_of = |key: &str| fee.map_or(Value::Null, |f| f[key].clone());
    Ok(json!({
        "ts_utc": now,
        "symbol": symbol,
        "exchange": exchange["name"],
        "currency": currency["name"],
        "expiry": date(&maturity["expirationDate"]),
        "contract_month": maturity["expirationMonth"].as_i64().map(|m| m.to_string()),
        "facts": Facts {
            multiplier: px::from_json(&product["valuePerPoint"]),
            ticks: px::from_json(&product["tickSize"]).map(Ticks::one),
            first_notice: date(&maturity["firstIntentDate"])
                .as_str()
                .and_then(|d| d.parse().ok()),
            ..Facts::default()
        },
        "is_front": maturity["isFront"],
        // `Product.status` is a listing state, not tradability: MNQ trades
        // on demo while it reads otherwise.
        "tradable": null,
        // The venue's clock words, Central Time. `startTime`-`stopTime` is the
        // session (MNQ 17:00-16:00 on demo); no field is a regular-hours span.
        "trading_hours": span("startTime", "stopTime"),
        "sunday_open": at("sundayOpenTime"),
        "liquid_hours": null,
        "time_zone": "America/Chicago",
        "initial_margin": margin.map_or(Value::Null, |m| m["initialMargin"].clone()),
        "maintenance_margin": margin.map_or(Value::Null, |m| m["maintenanceMargin"].clone()),
        "day_margin": fee_of("dayMargin"),
        "night_margin": fee_of("nightMargin"),
        "fees": {
            "clearing": fee_of("clearingFee"),
            "exchange": fee_of("exchangeFee"),
            "nfa": fee_of("nfaFee"),
            "brokerage": fee_of("brokerageFee"),
            "ip": fee_of("ipFee"),
            "commission": fee_of("commission"),
            "order_routing": fee_of("orderRoutingFee"),
        },
    }))
}

fn day(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.parse().ok()
}

fn rows_of(raw: &Value) -> impl Iterator<Item = &Value> {
    raw["rows"].as_array().into_iter().flatten()
}

/// The `instrument` rows of a `get/instrument` answer; the venue states one
/// tick increment, so `tick_schedule` is empty.
fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let symbol = read::text(&row["symbol"])?;
            let facts: Facts = serde_json::from_value(row["facts"].clone()).unwrap_or_default();
            Some(reference::instrument::Row {
                symbol,
                knowable_utc: knowable(None, None, first_seen),
                class: Some(InstrumentClass::Future.wire().to_string()),
                kind: Some("future".into()),
                exchange: read::text(&row["exchange"]),
                currency: read::text(&row["currency"]),
                tick_size: facts.ticks.and_then(|t| t.0.first().map(|r| r.increment)),
                tick_schedule: Vec::new(),
                multiplier: facts.multiplier,
                expiry_date: day(&row["expiry"]),
                first_notice_date: day(&row["facts"]["first_notice"]),
                tradable: row["tradable"].as_bool(),
                ..Default::default()
            })
        })
        .collect()
}

/// The `search` rows of a `get/search` answer: `name` is the product's
/// description, `underlying` its root.
fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
    rows_of(raw)
        .filter_map(|row| {
            Some(reference::search::Row {
                symbol: read::text(&row["symbol"])?,
                knowable_utc: knowable(None, None, first_seen),
                provider: Some("tradovate".into()),
                name: read::text(&row["description"]),
                class: read::text(&row["class"]),
                kind: Some("future".into()),
                exchange: read::text(&row["exchange"]),
                underlying: read::text(&row["product"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The `details` rows off the instrument rows.
fn details_rows(raw: &Value, first_seen: i64) -> Vec<reference::details::Row> {
    rows_of(raw)
        .filter_map(|row| {
            Some(reference::details::Row {
                symbol: read::text(&row["symbol"])?,
                knowable_utc: knowable(None, None, first_seen),
                kind: Some("future".into()),
                exchange: read::text(&row["exchange"]),
                currency: read::text(&row["currency"]),
                session_hours: read::text(&row["trading_hours"]),
                session_liquid_hours: read::text(&row["liquid_hours"]),
                session_time_zone: read::text(&row["time_zone"]),
                expiry_date: day(&row["expiry"]),
                tradable: row["tradable"].as_bool(),
                ..Default::default()
            })
        })
        .collect()
}

/// The row with the latest `timestamp`.
fn newest(rows: &Value) -> Option<&Value> {
    rows.as_array()?.iter().max_by_key(|r| {
        r["timestamp"]
            .as_str()
            .and_then(|at| at.parse::<jiff::Timestamp>().ok())
    })
}

/// A `TradeTime` as `HH:MM`.
fn clock(time: &Value) -> Value {
    match (time["hour"].as_i64(), time["minute"].as_i64()) {
        (Some(hour), Some(minute)) => json!(format!("{hour:02}:{minute:02}")),
        _ => Value::Null,
    }
}

/// A date-time's UTC date, `YYYY-MM-DD`.
fn date(at: &Value) -> Value {
    at.as_str()
        .and_then(|at| at.parse::<jiff::Timestamp>().ok())
        .map_or(Value::Null, |at| {
            json!(
                at.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                    .date()
                    .to_string()
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::read::Filled;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    fn instrument_answer() -> Value {
        json!({"rows": [{"symbol": "MNQZ26", "exchange": "CME", "currency": "USD",
            "expiry": "2026-12-18", "contract_month": "202612",
            "facts": {"multiplier": "2", "first_notice": "2026-12-14",
                "ticks": [{"from": "0", "increment": "0.25"}]},
            "is_front": true, "tradable": null, "trading_hours": "17:00-16:00",
            "liquid_hours": null, "time_zone": "America/Chicago",
            "sunday_open": "17:00", "initial_margin": 1500, "maintenance_margin": 1400,
            "day_margin": 100, "night_margin": 1500,
            "fees": {"clearing": 0.1, "exchange": 0.2, "nfa": 0.02, "brokerage": 0.3,
                "ip": 0.05, "commission": 0.5, "order_routing": 0.04}},
            {"exchange": "CME"}]})
    }

    /// One answer fills both products. The venue states no instant, so `knowable_utc` is the
    /// first fetch.
    #[test]
    fn an_instrument_answer_maps_every_field_of_its_instrument_and_details_rows() {
        let answer = instrument_answer();
        let rows = instrument_rows(&answer, 1_700_000_000);
        assert_eq!(rows.len(), 1, "the symbol-less row is dropped");
        let r = &rows[0];
        assert_eq!(r.symbol, "MNQZ26");
        assert_eq!(r.knowable_utc, 1_700_000_000);
        assert_eq!(r.class.as_deref(), Some("future"));
        assert_eq!(r.kind.as_deref(), Some("future"));
        assert_eq!(r.exchange.as_deref(), Some("CME"));
        assert_eq!(r.currency.as_deref(), Some("USD"));
        assert_eq!(r.tick_size, Some("0.25".parse().unwrap()));
        assert!(r.tick_schedule.is_empty());
        assert_eq!(r.multiplier, Some(rust_decimal::Decimal::TWO));
        assert_eq!(r.expiry_date, NaiveDate::from_ymd_opt(2026, 12, 18));
        assert_eq!(r.first_notice_date, NaiveDate::from_ymd_opt(2026, 12, 14));
        assert_eq!(r.tradable, None);
        reference::instrument::to_batch(&rows).unwrap();
        holds(InstrumentClass::Future, DataProduct::Instrument, &rows);

        let rows = details_rows(&answer, 1_700_000_000);
        assert_eq!(rows.len(), 1, "the symbol-less row is dropped");
        let r = &rows[0];
        assert_eq!(r.symbol, "MNQZ26");
        assert_eq!(r.knowable_utc, 1_700_000_000);
        assert_eq!(r.kind.as_deref(), Some("future"));
        assert_eq!(r.exchange.as_deref(), Some("CME"));
        assert_eq!(r.currency.as_deref(), Some("USD"));
        assert_eq!(r.session_hours.as_deref(), Some("17:00-16:00"));
        assert_eq!(r.session_liquid_hours, None);
        assert_eq!(r.session_time_zone.as_deref(), Some("America/Chicago"));
        assert_eq!(r.expiry_date, NaiveDate::from_ymd_opt(2026, 12, 18));
        assert_eq!(r.tradable, None);
        reference::details::to_batch(&rows).unwrap();
        holds(InstrumentClass::Future, DataProduct::Details, &rows);
    }

    #[test]
    fn a_search_row_maps_every_field() {
        let raw = json!({"rows": [
            {"symbol": "MNQZ26", "class": "future", "exchange": "CME",
             "description": "Micro E-mini Nasdaq-100", "product": "MNQ"},
            {"class": "future"}]});
        let rows = search_rows(&raw, 1_700_000_000);
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(r.symbol, "MNQZ26");
        assert_eq!(r.knowable_utc, 1_700_000_000);
        assert_eq!(r.provider.as_deref(), Some("tradovate"));
        assert_eq!(r.name.as_deref(), Some("Micro E-mini Nasdaq-100"));
        assert_eq!(r.class.as_deref(), Some("future"));
        assert_eq!(r.kind.as_deref(), Some("future"));
        assert_eq!(r.exchange.as_deref(), Some("CME"));
        assert_eq!(r.underlying.as_deref(), Some("MNQ"));
        reference::search::to_batch(&rows).unwrap();
        holds(InstrumentClass::Future, DataProduct::Search, &rows);
    }

    /// A `contract/getoptionschain` answer as its schema lays it out (`OptionsChainResponse`:
    /// `products`, `contractMaturities`, `contracts`), the contract's `strikePrice` and `isPut`
    /// as measured on demo 2026-10-26: the spec's `Contract` names neither.
    #[test]
    fn a_chain_row_fills_what_facts_declares() {
        let answer = json!({
            "products": [{"id": 7, "name": "OES", "valuePerPoint": 50.0, "tickSize": 0.05}],
            "contractMaturities": [{"id": 9, "productId": 7, "isFront": true,
                "expirationDate": "2026-12-18T21:30:00.000Z"}],
            "contracts": [{"id": 1, "name": "OESZ6 C6200", "contractMaturityId": 9,
                "strikePrice": 6200.0, "isPut": false, "providerTickSize": 0.05}],
        });
        let rows = chain_rows("ESZ6", &answer);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].contract, "ESZ6 C6200");
        holds(InstrumentClass::FutureOption, DataProduct::Chains, &rows);
    }

    /// The search text is one query value, whatever it holds.
    #[tokio::test]
    async fn a_search_is_encoded_into_its_query() {
        let asked = Mutex::new(Vec::new());
        let get = |path: String| {
            asked.lock().unwrap().push(path);
            std::future::ready(Ok(json!([])))
        };
        suggest(&get, "ES&l=999 #1%", 5).await.unwrap();
        let path = asked.lock().unwrap().remove(0);
        let url = reqwest::Url::parse(&format!("https://host{path}")).unwrap();
        assert_eq!(url.path(), "/contract/suggest");
        let query: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert_eq!(
            query,
            [
                ("t".into(), "ES&l=999 #1%".into()),
                ("l".into(), "5".into())
            ]
        );
    }
}
