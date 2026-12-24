//! Robinhood's bodies decoded into rows, every row stamped `ts_utc` (UTC
//! seconds): the same body whether agentic's tool or web's REST `GET` read it.

use bytes::Bytes;
use serde_json::{Map, Value, json};
use taji_plugin::vendor::brokerage::facts::{Facts, Rung, Ticks};
use taji_plugin::vendor::brokerage::traits::Raw;

use crate::frame::{McpError, data_of, rows_of, text};

/// [`Raw::format`] of each non-bars read: the tool's frames, one per call,
/// `robinhood.<product>.v1`.
pub const SCREENER_FORMAT: &str = "robinhood.screener.v1";
pub const SEARCH_FORMAT: &str = "robinhood.search.v1";
pub const FUNDAMENTALS_FORMAT: &str = "robinhood.fundamentals.v1";
pub const EARNINGS_FORMAT: &str = "robinhood.earnings.v1";
pub const INSTRUMENT_FORMAT: &str = "robinhood.instrument.v1";
/// A chain's is `<pull provider>.chains.v1`, which `catalog::apply_on_open` names.
pub const CHAINS_FORMAT: &str = "robinhood-agentic.chains.v1";

/// What a chain's frames ([`CHAINS_FORMAT`]) hold, each decoded in frame order.
#[derive(Debug, Default)]
pub struct ChainFrames {
    /// The spot's row: an equity quote's or an index quote's.
    pub spot: Option<Value>,
    /// [`decode_option_chains`]' rows.
    pub listed: Vec<Value>,
    /// [`decode_option_instruments`]' rows, every page.
    pub contracts: Vec<Value>,
    /// [`decode_option_quotes`]' rows.
    pub quotes: Vec<Value>,
}

/// An answer in `format` for calls to fill by [`keep`].
#[must_use]
pub fn raw_of(format: &'static str) -> Raw {
    Raw {
        format,
        request: Vec::new(),
        pages: Vec::new(),
    }
}

/// Every frame of `pages`: a stored body holds its pages back to back, so an
/// entry may be several.
///
/// # Errors
/// [`McpError::Shape`] for bytes that are not JSON.
pub fn frames(pages: &[Bytes]) -> Result<Vec<Value>, McpError> {
    let mut frames = Vec::new();
    for page in pages {
        for frame in serde_json::Deserializer::from_slice(page).into_iter::<Value>() {
            frames.push(frame.map_err(|e| shape("frame", e))?);
        }
    }
    Ok(frames)
}

/// `symbol` as the venue spells an index: `$SPX` and `$SPX.X` are `SPX`.
#[must_use]
pub fn index_word(symbol: &str) -> String {
    let bare = symbol.trim().trim_start_matches('$');
    bare.strip_suffix(".X").unwrap_or(bare).to_uppercase()
}

/// An OCC option symbol: root, `YYMMDD`, `C`/`P`, strike × 1000 in 8 digits.
#[derive(Debug, PartialEq)]
pub struct Occ {
    pub root: String,
    /// `YYYY-MM-DD`.
    pub expiry: String,
    /// `call` or `put`.
    pub kind: &'static str,
    pub strike: f64,
}

impl Occ {
    #[must_use]
    pub fn parse(symbol: &str) -> Option<Self> {
        let symbol = symbol.trim();
        let tail = symbol.get(symbol.len().checked_sub(15)?..)?;
        let root = symbol[..symbol.len() - 15].trim();
        if root.is_empty() || !tail.is_ascii() {
            return None;
        }
        let (date, rest) = tail.split_at(6);
        let (kind, strike) = rest.split_at(1);
        if !date
            .chars()
            .chain(strike.chars())
            .all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let kind = match kind {
            "C" | "c" => "call",
            "P" | "p" => "put",
            _ => return None,
        };
        Some(Self {
            root: root.to_uppercase(),
            expiry: format!("20{}-{}-{}", &date[..2], &date[2..4], &date[4..]),
            kind,
            strike: strike.parse::<u32>().ok()? as f64 / 1000.0,
        })
    }
}

pub fn shape(tool: &str, what: impl std::fmt::Display) -> McpError {
    McpError::Shape(format!("{tool}: {what}"))
}

/// An RFC 3339 instant or a `YYYY-MM-DD` date (its UTC midnight) as UTC
/// seconds.
fn seconds(raw: &str) -> Option<i64> {
    if let Ok(at) = raw.parse::<jiff::Timestamp>() {
        return Some(at.as_second());
    }
    let date: jiff::civil::Date = raw.parse().ok()?;
    date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .ok()
        .map(|at| at.timestamp().as_second())
}

/// A required time key, as UTC seconds.
fn at(tool: &str, row: &Value, key: &str) -> Result<i64, McpError> {
    let raw = text(tool, row, key)?;
    seconds(&raw).ok_or_else(|| shape(tool, format!("{key} {raw:?} is not a time")))
}

/// An optional time key: absent or null is `null`.
fn at_or_null(tool: &str, row: &Value, key: &str) -> Result<Value, McpError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(_) => at(tool, row, key).map(Value::from),
    }
}

pub fn stamp(secs: i64) -> Result<jiff::Timestamp, McpError> {
    jiff::Timestamp::from_second(secs)
        .map_err(|_| McpError::Vendor(format!("{secs} is not UTC seconds")))
}

/// How one vendor field reads.
#[derive(Clone, Copy)]
enum F {
    /// Decimal text, as a number.
    Num,
    /// An integer, as sent.
    Int,
    /// Text, a bool or an object, as sent.
    Raw,
    /// A time, as UTC seconds.
    At,
}

/// `(our key, the vendor's key, how it reads)` off `row`, each absent or null
/// field `null`, each mistyped one [`McpError::Shape`] naming it.
fn pick(
    tool: &str,
    row: &Value,
    fields: &[(&str, &str, F)],
) -> Result<Map<String, Value>, McpError> {
    let mut out = Map::new();
    for &(ours, theirs, how) in fields {
        let value = match (row.get(theirs), how) {
            (None | Some(Value::Null), _) => Value::Null,
            (Some(Value::String(raw)), F::Num) => raw
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .map(Value::from)
                .ok_or_else(|| shape(tool, format!("{theirs} {raw:?} is not decimal text")))?,
            (Some(n @ Value::Number(_)), F::Int) if n.is_i64() || n.is_u64() => n.clone(),
            (Some(_), F::At) => at_or_null(tool, row, theirs)?,
            (Some(other), F::Raw) => other.clone(),
            (Some(other), _) => {
                return Err(shape(
                    tool,
                    format!("{theirs} is not the schema's type: {other}"),
                ));
            }
        };
        out.insert(ours.to_string(), value);
    }
    Ok(out)
}

fn row_of(ts: i64, mut fields: Map<String, Value>) -> Value {
    fields.insert("ts_utc".into(), ts.into());
    Value::Object(fields)
}

fn next_cursor(data: &Value, key: &str) -> Option<String> {
    data.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// One `get_equity_quotes` row (its `quote` half), stamped by the latest of
/// its trade, bid and ask times.
pub fn equity_quote_row(quote: &Value) -> Result<Value, McpError> {
    const TOOL: &str = "get_equity_quotes";
    let symbol = text(TOOL, quote, "symbol")?;
    let fields = pick(
        TOOL,
        quote,
        &[
            ("symbol", "symbol", F::Raw),
            ("last_trade_price", "last_trade_price", F::Num),
            ("last_trade_at_utc", "venue_last_trade_time", F::At),
            ("last_extended_price", "last_non_reg_trade_price", F::Num),
            (
                "last_extended_at_utc",
                "venue_last_non_reg_trade_time",
                F::At,
            ),
            ("bid", "bid_price", F::Num),
            ("bid_at_utc", "venue_bid_time", F::At),
            ("ask", "ask_price", F::Num),
            ("ask_at_utc", "venue_ask_time", F::At),
            ("previous_close", "previous_close", F::Num),
            ("adjusted_previous_close", "adjusted_previous_close", F::Num),
            ("previous_close_date", "previous_close_date", F::Raw),
            ("has_traded", "has_traded", F::Raw),
            ("state", "state", F::Raw),
        ],
    )?;
    let ts = ["last_trade_at_utc", "bid_at_utc", "ask_at_utc"]
        .iter()
        .filter_map(|key| fields[*key].as_i64())
        .max()
        .ok_or_else(|| shape(TOOL, format!("{symbol} carries no venue time")))?;
    Ok(row_of(ts, fields))
}

/// `get_option_quotes` → one row per contract, stamped `updated_at`.
///
/// # Errors
/// [`McpError::Shape`] naming the absent or mistyped key.
pub fn decode_option_quotes(frame: &Value) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_option_quotes";
    let data = data_of(TOOL, frame)?;
    rows_of(TOOL, &data, "results")?
        .iter()
        .map(|result| {
            let quote = result.get("quote").ok_or_else(|| shape(TOOL, "no quote"))?;
            text(TOOL, quote, "instrument_id")?;
            let mut fields = pick(
                TOOL,
                quote,
                &[
                    ("instrument_id", "instrument_id", F::Raw),
                    ("bid", "bid_price", F::Num),
                    ("bid_size", "bid_size", F::Int),
                    ("ask", "ask_price", F::Num),
                    ("ask_size", "ask_size", F::Int),
                    ("mark", "mark_price", F::Num),
                    ("adjusted_mark", "adjusted_mark_price", F::Num),
                    ("break_even", "break_even_price", F::Num),
                    ("chance_of_profit_long", "chance_of_profit_long", F::Num),
                    ("chance_of_profit_short", "chance_of_profit_short", F::Num),
                    ("previous_close", "previous_close_price", F::Num),
                    ("previous_close_date", "previous_close_date", F::Raw),
                    ("implied_volatility", "implied_volatility", F::Num),
                    ("delta", "delta", F::Num),
                    ("gamma", "gamma", F::Num),
                    ("theta", "theta", F::Num),
                    ("vega", "vega", F::Num),
                    ("rho", "rho", F::Num),
                    ("open_interest", "open_interest", F::Int),
                    ("volume", "volume", F::Int),
                ],
            )?;
            // The guide: prefer `close.price`, the official settled close, over
            // `quote.previous_close_price`; `close` is absent above 20 ids.
            let close = pick(
                TOOL,
                result.get("close").unwrap_or(&Value::Null),
                &[
                    ("previous_close", "price", F::Num),
                    ("previous_close_date", "date", F::Raw),
                    ("previous_close_interpolated", "interpolated", F::Raw),
                ],
            )?;
            if close["previous_close"].is_null() {
                fields.insert("previous_close_interpolated".into(), Value::Null);
            } else {
                fields.extend(close);
            }
            fields.insert(
                "symbol".into(),
                result
                    .pointer("/close/symbol")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            Ok(row_of(at(TOOL, quote, "updated_at")?, fields))
        })
        .collect()
}

/// `get_indexes` → the UUID of `symbol`, or the venue's restriction message.
///
/// # Errors
/// An index restricted or not listed, or [`McpError::Shape`].
pub fn decode_index_id(frame: &Value, symbol: &str) -> Result<String, McpError> {
    const TOOL: &str = "get_indexes";
    let data = data_of(TOOL, frame)?;
    if let Some(restricted) = data
        .get("restricted")
        .and_then(Value::as_array)
        .and_then(|rows| rows.iter().find(|row| row["symbol"] == symbol))
    {
        return Err(McpError::Vendor(format!(
            "{symbol} is restricted: {}",
            restricted["message"].as_str().unwrap_or("no message")
        )));
    }
    let rows = rows_of(TOOL, &data, "indexes")?;
    let row = rows
        .iter()
        .find(|row| row["symbol"] == symbol)
        .ok_or_else(|| McpError::Vendor(format!("robinhood-agentic lists no index {symbol}")))?;
    text(TOOL, row, "id")
}

/// `get_index_quotes` → one row per index, stamped `venue_timestamp`.
///
/// # Errors
/// A restricted index, or [`McpError::Shape`].
pub fn decode_index_quotes(frame: &Value) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_index_quotes";
    let data = data_of(TOOL, frame)?;
    if let Some(row) = data
        .get("restricted")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
    {
        return Err(McpError::Vendor(format!("restricted: {row}")));
    }
    rows_of(TOOL, &data, "quotes")?
        .iter()
        .map(|quote| {
            let fields = pick(
                TOOL,
                quote,
                &[
                    ("instrument_id", "instrument_id", F::Raw),
                    ("symbol", "symbol", F::Raw),
                    ("value", "value", F::Num),
                    ("state", "state", F::Raw),
                ],
            )?;
            Ok(row_of(at(TOOL, quote, "venue_timestamp")?, fields))
        })
        .collect()
}

/// `get_crypto_quotes` → the row for `pair`, stamped `updated_at`. The venue
/// answers `BTCUSD` to `BTC-USD`, so the match ignores hyphens. It is not
/// trusted to answer every pair asked, so a missing one is named.
///
/// # Errors
/// No row for `pair`, or [`McpError::Shape`].
pub fn decode_crypto_quotes(frame: &Value, pair: &str) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_crypto_quotes";
    let bare = |word: &str| word.replace('-', "");
    let data = data_of(TOOL, frame)?;
    let rows = rows_of(TOOL, &data, "results")?;
    let quote = rows
        .iter()
        .find(|row| {
            row["symbol"]
                .as_str()
                .is_some_and(|s| bare(s).eq_ignore_ascii_case(&bare(pair)))
        })
        .ok_or_else(|| shape(TOOL, format!("the venue answered no row for {pair}")))?;
    Ok(vec![crypto_quote_row(quote)?])
}

/// One `get_crypto_quotes` row, stamped `updated_at`.
///
/// # Errors
/// [`McpError::Shape`] naming the absent or mistyped key.
pub fn crypto_quote_row(quote: &Value) -> Result<Value, McpError> {
    const TOOL: &str = "get_crypto_quotes";
    let mut fields = pick(
        TOOL,
        quote,
        &[
            ("symbol", "symbol", F::Raw),
            ("id", "id", F::Raw),
            ("bid", "bid_price", F::Num),
            ("bid_at_utc", "bid_time", F::At),
            ("ask", "ask_price", F::Num),
            ("ask_at_utc", "ask_time", F::At),
            ("mark", "mark_price", F::Num),
            ("open", "open_price", F::Num),
        ],
    )?;
    // The guide: "Drop bid or ask when zero — the book is unavailable on that side."
    for side in ["bid", "ask"] {
        if fields[side].as_f64() == Some(0.0) {
            fields.insert(side.into(), Value::Null);
        }
    }
    Ok(row_of(at(TOOL, quote, "updated_at")?, fields))
}

/// `get_equity_price_book` → the book for `symbol`, one row stamped
/// `updated_at`, each level `{price, size}`.
///
/// # Errors
/// The venue's per-symbol error, or [`McpError::Shape`].
pub fn decode_price_book(frame: &Value, symbol: &str) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_equity_price_book";
    let data = data_of(TOOL, frame)?;
    if let Some(error) = data
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|rows| rows.iter().find(|row| row["symbol"] == symbol))
    {
        return Err(McpError::Vendor(format!(
            "{symbol}: {}",
            error["error"].as_str().unwrap_or("no message")
        )));
    }
    let books = rows_of(TOOL, &data, "books")?;
    let book = books
        .iter()
        .find(|row| row["symbol"] == symbol)
        .ok_or_else(|| shape(TOOL, format!("the venue answered no book for {symbol}")))?;
    let side = |key: &str| -> Result<Value, McpError> {
        rows_of(TOOL, book, key)?
            .iter()
            .map(|level| {
                let price = pick(
                    TOOL,
                    level,
                    &[("price", "price", F::Num), ("size", "quantity", F::Int)],
                )?;
                if price["price"].is_null() {
                    return Err(shape(TOOL, format!("a {key} level has no price")));
                }
                Ok(Value::Object(price))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    };
    Ok(vec![json!({
        "ts_utc": at(TOOL, book, "updated_at")?,
        "symbol": symbol,
        "bids": side("bids")?,
        "asks": side("asks")?,
    })])
}

/// `get_option_chains` → one row per (chain, expiration date), stamped the
/// date's UTC midnight.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_option_chains(frame: &Value) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_option_chains";
    let data = data_of(TOOL, frame)?;
    let mut rows = Vec::new();
    for chain in rows_of(TOOL, &data, "chains")? {
        let fields = pick(
            TOOL,
            &chain,
            &[
                ("chain_id", "id", F::Raw),
                ("chain_symbol", "symbol", F::Raw),
                ("multiplier", "trade_value_multiplier", F::Num),
                ("can_open_position", "can_open_position", F::Raw),
                ("settle_on_open", "settle_on_open", F::Raw),
                ("min_ticks_multileg", "min_ticks_multileg", F::Raw),
            ],
        )?;
        text(TOOL, &chain, "id")?;
        for date in rows_of(TOOL, &chain, "expiration_dates")? {
            let raw = date
                .as_str()
                .ok_or_else(|| shape(TOOL, "an expiration date is not text"))?;
            let ts = seconds(raw)
                .ok_or_else(|| shape(TOOL, format!("expiration date {raw:?} is not a date")))?;
            let mut row = fields.clone();
            row.insert("expiration_date".into(), raw.into());
            rows.push(row_of(ts, row));
        }
    }
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    Ok(rows)
}

/// `get_option_instruments` → one page of contracts (stamped their expiry's
/// UTC midnight) and the cursor to the next.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_option_instruments(frame: &Value) -> Result<(Vec<Value>, Option<String>), McpError> {
    const TOOL: &str = "get_option_instruments";
    let data = data_of(TOOL, frame)?;
    let rows = rows_of(TOOL, &data, "instruments")?
        .iter()
        .map(|row| {
            text(TOOL, row, "id")?;
            let fields = pick(
                TOOL,
                row,
                &[
                    ("instrument_id", "id", F::Raw),
                    ("chain_id", "chain_id", F::Raw),
                    ("chain_symbol", "chain_symbol", F::Raw),
                    ("expiration_date", "expiration_date", F::Raw),
                    ("strike", "strike_price", F::Num),
                    ("type", "type", F::Raw),
                    ("state", "state", F::Raw),
                    ("tradability", "tradability", F::Raw),
                    ("multiplier", "trade_value_multiplier", F::Num),
                    ("min_ticks", "min_ticks", F::Raw),
                ],
            )?;
            Ok(row_of(at(TOOL, row, "expiration_date")?, fields))
        })
        .collect::<Result<Vec<_>, McpError>>()?;
    Ok((rows, next_cursor(&data, "next")))
}

/// Each contract with its chain's `min_ticks_multileg` and `settle_on_open` beside it, off the
/// [`decode_option_chains`] row of its `chain_id`.
pub fn join_listing(contracts: Vec<Value>, listed: &[Value]) -> Vec<Value> {
    contracts
        .into_iter()
        .map(|mut contract| {
            if let Some(chain) = listed
                .iter()
                .find(|row| row["chain_id"] == contract["chain_id"])
            {
                contract["min_ticks_multileg"] = chain["min_ticks_multileg"].clone();
                contract["settle_on_open"] = chain["settle_on_open"].clone();
            }
            contract
        })
        .collect()
}

/// A `min_ticks` or `min_ticks_multileg` object as its ladder: `below_tick`
/// from 0, `above_tick` from `cutoff_price`; `below_tick` alone where no cutoff
/// is stated, one rung where the two ticks are equal, and `above_tick` alone
/// where the cutoff is at or under 0.
pub fn min_ticks(ticks: &Value) -> Option<Ticks> {
    let figure = |key: &str| {
        ticks[key]
            .as_str()?
            .parse::<rust_decimal::Decimal>()
            .ok()
            .map(|d| d.normalize())
    };
    let below = figure("below_tick")?;
    let Some(from) = figure("cutoff_price") else {
        return Some(Ticks::one(below));
    };
    let increment = figure("above_tick")?;
    Some(if from <= rust_decimal::Decimal::ZERO {
        Ticks::one(increment)
    } else if increment == below {
        Ticks::one(below)
    } else {
        Ticks(vec![
            Rung {
                from: rust_decimal::Decimal::ZERO,
                increment: below,
            },
            Rung { from, increment },
        ])
    })
}

/// Each contract with its quote's fields beside it, stamped the quote's time
/// (`now` where the venue quoted none).
pub fn join_chain(contracts: Vec<Value>, quotes: &[Value], now: i64) -> Vec<Value> {
    contracts
        .into_iter()
        .map(|mut contract| {
            let quote = quotes
                .iter()
                .find(|quote| quote["instrument_id"] == contract["instrument_id"]);
            let (Some(row), Some(quote)) = (contract.as_object_mut(), quote) else {
                contract["ts_utc"] = now.into();
                return contract;
            };
            for (key, value) in quote.as_object().into_iter().flatten() {
                if key != "instrument_id" && key != "symbol" {
                    row.insert(key.clone(), value.clone());
                }
            }
            contract
        })
        .collect()
}

/// `get_equity_fundamentals` → one row, stamped its `market_date` (else `now`).
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_fundamentals(frame: &Value, now: i64) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_equity_fundamentals";
    let data = data_of(TOOL, frame)?;
    // The guide: a symbol that did not resolve is in `not_found`, to surface "rather
    // than ignoring" it; like a quote the venue dropped, it is an error naming it.
    let missing: Vec<String> = data
        .get("not_found")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_string))
        .collect();
    if !missing.is_empty() {
        return Err(McpError::NotFoundAlone {
            missing,
            inactive: Vec::new(),
        });
    }
    rows_of(TOOL, &data, "results")?
        .iter()
        .map(|row| {
            text(TOOL, row, "symbol")?;
            let fields = pick(
                TOOL,
                row,
                &[
                    ("symbol", "symbol", F::Raw),
                    ("bounds", "bounds", F::Raw),
                    ("market_date", "market_date", F::Raw),
                    ("open", "open", F::Num),
                    ("high", "high", F::Num),
                    ("low", "low", F::Num),
                    ("volume", "volume", F::Num),
                    ("overnight_volume", "overnight_volume", F::Num),
                    ("average_volume", "average_volume", F::Num),
                    ("average_volume_2_weeks", "average_volume_2_weeks", F::Num),
                    ("average_volume_30_days", "average_volume_30_days", F::Num),
                    ("high_52_weeks", "high_52_weeks", F::Num),
                    ("high_52_weeks_date", "high_52_weeks_date", F::Raw),
                    ("low_52_weeks", "low_52_weeks", F::Num),
                    ("low_52_weeks_date", "low_52_weeks_date", F::Raw),
                    ("float", "float", F::Num),
                    ("market_cap", "market_cap", F::Num),
                    ("pb_ratio", "pb_ratio", F::Num),
                    ("pe_ratio", "pe_ratio", F::Num),
                    ("shares_outstanding", "shares_outstanding", F::Num),
                    ("dividend_yield", "dividend_yield", F::Num),
                    ("dividend_per_share", "dividend_per_share", F::Num),
                    ("thirty_day_sec_yield", "thirty_day_sec_yield", F::Num),
                    ("distribution_frequency", "distribution_frequency", F::Raw),
                    ("ex_dividend_date", "ex_dividend_date", F::Raw),
                    ("record_date", "record_date", F::Raw),
                    ("payable_date", "payable_date", F::Raw),
                    ("sector", "sector", F::Raw),
                    ("industry", "industry", F::Raw),
                    ("description", "description", F::Raw),
                    ("ceo", "ceo", F::Raw),
                    ("headquarters_city", "headquarters_city", F::Raw),
                    ("headquarters_state", "headquarters_state", F::Raw),
                    ("num_employees", "num_employees", F::Int),
                    ("year_founded", "year_founded", F::Int),
                    // Read as a pair: the code alone says nothing.
                    (
                        "financial_status_indicator",
                        "financial_status_indicator",
                        F::Raw,
                    ),
                    (
                        "financial_status_description",
                        "financial_status_description",
                        F::Raw,
                    ),
                ],
            )?;
            let ts = fields["market_date"]
                .as_str()
                .and_then(seconds)
                .unwrap_or(now);
            Ok(row_of(ts, fields))
        })
        .collect()
}

/// `get_equity_analyst_ratings` → one row per symbol, stamped `updated_at`
/// (else `now`).
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_ratings(frame: &Value, now: i64) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_equity_analyst_ratings";
    let data = data_of(TOOL, frame)?;
    rows_of(TOOL, &data, "results")?
        .iter()
        .map(|result| {
            let symbol = text(TOOL, result, "symbol")?;
            let ratings = result.get("ratings").unwrap_or(&Value::Null);
            let mut fields = pick(
                TOOL,
                ratings,
                &[
                    ("buy", "num_buy_ratings", F::Int),
                    ("hold", "num_hold_ratings", F::Int),
                    ("sell", "num_sell_ratings", F::Int),
                    ("high_target", "high_price_target", F::Num),
                    ("low_target", "low_price_target", F::Num),
                    ("mean_target", "mean_price_target", F::Num),
                    ("updated_at_utc", "updated_at", F::At),
                ],
            )?;
            fields.insert("symbol".into(), symbol.into());
            let ts = fields["updated_at_utc"].as_i64().unwrap_or(now);
            Ok(row_of(ts, fields))
        })
        .collect()
}

/// `get_financials` → one row per symbol and fiscal period, as the tool lists
/// them (most recent first), stamped `now`: it states no filing date. The
/// tool's `net_margin` is left out; the kernel derives it.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_financials(frame: &Value, now: i64) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_financials";
    let data = data_of(TOOL, frame)?;
    let mut out = Vec::new();
    for result in rows_of(TOOL, &data, "results")? {
        let symbol = text(TOOL, &result, "symbol")?;
        let period = text(TOOL, &result, "period")?;
        for fin in rows_of(TOOL, &result, "financials")? {
            text(TOOL, &fin, "period_end_date")?;
            let mut fields = pick(
                TOOL,
                &fin,
                &[
                    ("period_end_date", "period_end_date", F::Raw),
                    ("fiscal_year", "fiscal_year", F::Int),
                    ("fiscal_quarter", "fiscal_quarter", F::Int),
                    ("revenue", "revenue", F::Num),
                    ("gross_profit", "gross_profit", F::Num),
                    ("net_income", "net_income", F::Num),
                ],
            )?;
            fields.insert("symbol".into(), symbol.clone().into());
            fields.insert("period".into(), period.clone().into());
            out.push(row_of(now, fields));
        }
    }
    Ok(out)
}

/// `get_scans` → every saved scan's id.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_scans(frame: &Value) -> Result<Vec<String>, McpError> {
    const TOOL: &str = "get_scans";
    let data = data_of(TOOL, frame)?;
    rows_of(TOOL, &data, "scans")?
        .iter()
        .map(|scan| text(TOOL, scan, "scan_id"))
        .collect()
}

/// `run_scan`'s frame holds a scan's `results`, each with its `ticker` or,
/// the guide says, an empty one "when the scan does not have a Symbol/Ticker
/// column visible", then its `instrument_id`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn check_run_scan(frame: &Value) -> Result<(), McpError> {
    const TOOL: &str = "run_scan";
    let data = data_of(TOOL, frame)?;
    let result = data.get("result").ok_or_else(|| shape(TOOL, "no result"))?;
    text(TOOL, result, "scan_id")?;
    for row in &rows_of(TOOL, result, "results")? {
        if text(TOOL, row, "ticker")?.is_empty() {
            text(TOOL, row, "instrument_id")?;
        }
    }
    Ok(())
}

/// `search` → one row per result across its three lists, each tagged
/// `asset_type`, stamped `now`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_search(frame: &Value, now: i64) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "search";
    let data = data_of(TOOL, frame)?;
    let mut rows = Vec::new();
    for (list, asset_type, id) in [
        ("results", "instrument", "instrument_id"),
        ("currency_pairs", "currency_pair", "id"),
        ("market_indexes", "market_index", "id"),
    ] {
        let Some(found) = data.get(list).and_then(Value::as_array) else {
            continue;
        };
        for row in found {
            text(TOOL, row, "symbol")?;
            let mut fields = pick(
                TOOL,
                row,
                &[
                    ("symbol", "symbol", F::Raw),
                    ("id", id, F::Raw),
                    ("name", "name", F::Raw),
                    ("simple_name", "simple_name", F::Raw),
                    ("description", "description", F::Raw),
                ],
            )?;
            fields.insert("asset_type".into(), asset_type.into());
            rows.push(row_of(now, fields));
        }
    }
    Ok(rows)
}

/// Whether a currency pair is halted: its `halted`, or `"ALL"` in
/// `halted_regions` (the guide: "`ALL` = a global halt"; no read exposes the
/// user's region, so a region list without `"ALL"` leaves the pair tradable
/// with `halted_regions` kept in properties). `None` where it states neither.
#[must_use]
pub fn pair_halted(pair: &Value) -> Option<bool> {
    let regions = pair.get("halted_regions").and_then(Value::as_array);
    match (pair.get("halted").and_then(Value::as_bool), regions) {
        (None, None) => None,
        (flag, regions) => Some(
            flag == Some(true)
                || regions.is_some_and(|r| r.iter().any(|v| v.as_str() == Some("ALL"))),
        ),
    }
}

/// One `get_currency_pairs` page → the `instrument` row of the pair whose
/// symbol is `symbol` less its hyphen or slash, and the page's `next`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_currency_pairs(
    frame: &Value,
    symbol: &str,
    now: i64,
) -> Result<(Option<Value>, Option<String>), McpError> {
    const TOOL: &str = "get_currency_pairs";
    let bare = |word: &str| word.replace(['-', '/'], "").to_uppercase();
    let data = data_of(TOOL, frame)?;
    // `results` is `null | array` in the schema: null is an empty page.
    let pairs = match data.get("results") {
        Some(Value::Null) => Vec::new(),
        _ => rows_of(TOOL, &data, "results")?,
    };
    let row = pairs
        .iter()
        .find(|pair| {
            pair["symbol"]
                .as_str()
                .is_some_and(|s| bare(s) == bare(symbol))
        })
        .map(|pair| {
            let decimal = |key: &str| {
                pair[key]
                    .as_str()
                    .and_then(|raw| raw.parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                    .map_or(Value::Null, Value::from)
            };
            let figure = |key: &str| {
                pair[key]
                    .as_str()
                    .and_then(|raw| raw.parse::<rust_decimal::Decimal>().ok())
                    .map(|d| d.normalize())
            };
            let facts = Facts {
                ticks: figure("min_order_price_increment").map(Ticks::one),
                qty_step: figure("min_order_quantity_increment"),
                min_qty: figure("min_order_size"),
                ..Facts::default()
            };
            let halted = pair_halted(pair);
            json!({
                "ts_utc": now,
                "symbol": pair["symbol"],
                "facts": facts,
                "max_qty": decimal("max_order_size"),
                "min_notional": decimal("min_order_quote_amount"),
                // `market_orders_only` has no Taji field: it rides in `raw`.
                "tradable": pair["tradability"]
                    .as_str()
                    .map_or(Value::Null, |word| (word == "tradable" && halted != Some(true)).into()),
                "halted": halted.map_or(Value::Null, Value::from),
                "shortable": null,
                "easy_to_borrow": null,
                "fractionable": null,
                "raw": pair,
            })
        });
    Ok((row, next_cursor(&data, "next")))
}

/// Whether an equity row is tradable: its `tradeable`, else its `tradability`
/// (web's rows carry both), and no more than the guide's overrides allow: a
/// `state` not `active`, or an `account_type_tradabilities` entry not
/// `tradable` (the row names no account, so every entry must be), is not
/// tradable. `None` where the row states neither word.
#[must_use]
pub fn equity_tradable(row: &Value) -> Option<bool> {
    let base = row.get("tradeable").and_then(Value::as_bool).or_else(|| {
        let word = row.get("tradability")?.as_str()?;
        Some(word == "tradable")
    })?;
    let active = row
        .get("state")
        .and_then(Value::as_str)
        .is_none_or(|s| s == "active");
    let by_account = row
        .get("account_type_tradabilities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .all(|entry| entry["account_type_tradability"].as_str() == Some("tradable"));
    Some(base && active && by_account)
}

/// `get_equity_tradability`, or web's `instruments/` → one `instrument` row
/// per resolved symbol, `tradable` its [`equity_tradable`], `halted` its
/// [`halt_stated`]. The row carries no account number, so `raw` is the
/// vendor's row.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_equity_tradability(frame: &Value, now: i64) -> Result<Vec<Value>, McpError> {
    const TOOL: &str = "get_equity_tradability";
    let data = data_of(TOOL, frame)?;
    let results = match data.get("results") {
        Some(Value::Null) => Vec::new(),
        _ => rows_of(TOOL, &data, "results")?,
    };
    let tradable = |row: &Value, key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .map_or(Value::Null, |word| (word == "tradable").into())
    };
    Ok(results
        .into_iter()
        .map(|row| {
            json!({
                "ts_utc": now,
                "symbol": row["symbol"],
                "facts": {},
                "max_qty": null,
                "min_notional": null,
                "tradable": equity_tradable(&row).map_or(Value::Null, Value::from),
                "halted": halt_stated(&row),
                "shortable": tradable(&row, "short_selling_tradability"),
                "easy_to_borrow": null,
                "fractionable": tradable(&row, "fractional_tradability"),
                "raw": row,
            })
        })
        .collect())
}

/// Whether an equity row states a halt: a non-empty `internal_halt_reason`
/// (web states none as `""`, agentic as null or no key).
#[must_use]
pub fn halt_stated(row: &Value) -> bool {
    row.get("internal_halt_reason")
        .and_then(Value::as_str)
        .is_some_and(|why| !why.is_empty())
}

/// `get_equity_tradability` → whether `symbol` resolved: `Some(true)` in
/// `results`, `Some(false)` in `not_found`, `None` in neither.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_equity_listed(frame: &Value, symbol: &str) -> Result<Option<bool>, McpError> {
    const TOOL: &str = "get_equity_tradability";
    let data = data_of(TOOL, frame)?;
    let named = |key: &str| {
        data.get(key).and_then(Value::as_array).is_some_and(|rows| {
            rows.iter().any(|row| {
                row.get("symbol")
                    .unwrap_or(row)
                    .as_str()
                    .is_some_and(|word| word.eq_ignore_ascii_case(symbol))
            })
        })
    };
    Ok(if named("results") {
        Some(true)
    } else if named("not_found") {
        Some(false)
    } else {
        None
    })
}

/// `get_indexes` for the one `symbol` asked → `Some(true)` if listed,
/// `Some(false)` if the `indexes` list is there without it and no restriction
/// names it, else `None`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_index_listed(frame: &Value, symbol: &str) -> Result<Option<bool>, McpError> {
    const TOOL: &str = "get_indexes";
    let data = data_of(TOOL, frame)?;
    let has = |key: &str| {
        data.get(key)
            .and_then(Value::as_array)
            .is_some_and(|rows| rows.iter().any(|row| row["symbol"] == symbol))
    };
    Ok(if has("indexes") {
        Some(true)
    } else if has("restricted") || !data.get("indexes").is_some_and(|rows| rows.is_array()) {
        None
    } else {
        Some(false)
    })
}

/// OHLC bars under `data.results[].bars`, with the value keys `prefix_*`
/// (`open_price` on options, `open_value` on indexes).
fn decode_bars(tool: &str, frame: &Value, suffix: &str) -> Result<Vec<Value>, McpError> {
    let data = data_of(tool, frame)?;
    let key = |side: &str| format!("{side}_{suffix}");
    let (open, high, low, close) = (key("open"), key("high"), key("low"), key("close"));
    let mut rows = Vec::new();
    for series in rows_of(tool, &data, "results")? {
        let symbol = series.get("symbol").cloned().unwrap_or(Value::Null);
        for bar in rows_of(tool, &series, "bars")? {
            let mut fields = pick(
                tool,
                &bar,
                &[
                    ("open", &open, F::Num),
                    ("high", &high, F::Num),
                    ("low", &low, F::Num),
                    ("close", &close, F::Num),
                    ("volume", "volume", F::Int),
                    ("session", "session", F::Raw),
                    ("interpolated", "interpolated", F::Raw),
                ],
            )?;
            for side in ["open", "high", "low", "close"] {
                if fields[side].is_null() {
                    return Err(shape(tool, format!("a bar has no {}", key(side))));
                }
            }
            fields.insert("symbol".into(), symbol.clone());
            fields.insert(
                "instrument_id".into(),
                series.get("instrument_id").cloned().unwrap_or(Value::Null),
            );
            rows.push(row_of(at(tool, &bar, "begins_at")?, fields));
        }
    }
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    Ok(rows)
}

/// `get_option_historicals` → one row per bar, stamped `begins_at`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_option_historicals(frame: &Value) -> Result<Vec<Value>, McpError> {
    decode_bars("get_option_historicals", frame, "price")
}

/// `get_index_historicals` → one row per bar, stamped `begins_at`.
///
/// # Errors
/// [`McpError::Shape`].
pub fn decode_index_historicals(frame: &Value) -> Result<Vec<Value>, McpError> {
    decode_bars("get_index_historicals", frame, "value")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_791_469_800;

    fn option_result(close: Value) -> Value {
        let mut result = json!({"quote": {
            "instrument_id": "opt-1",
            "updated_at": "2026-11-19T18:36:22Z",
            "previous_close_price": "4.000000",
            "previous_close_date": "2026-11-18",
        }});
        if !close.is_null() {
            result["close"] = close;
        }
        json!({ "results": [result] })
    }

    /// A contract's quote sizes and its chain's `settle_on_open` ride its listing into the row: true is AM, false PM,
    /// absent none.
    #[test]
    fn a_chain_row_takes_the_quotes_sizes_and_the_listings_settlement() {
        use taji_plugin::vendor::brokerage::facts::Settlement;
        let contract = || {
            let frame = json!({"instruments": [{
                "id": "opt-1", "chain_id": "c-1", "chain_symbol": "SPX",
                "expiration_date": "2026-12-18", "strike_price": "6800.0000", "type": "call",
                "state": "active", "tradability": "tradable", "trade_value_multiplier": "100.0000"}]});
            decode_option_instruments(&frame).unwrap().0
        };
        let chain = |on_open: Value| {
            let mut chain =
                json!({"id": "c-1", "symbol": "SPX", "expiration_dates": ["2026-12-18"]});
            chain["settle_on_open"] = on_open;
            decode_option_chains(&json!({"chains": [chain]})).unwrap()
        };
        let quotes = decode_option_quotes(&json!({"results": [{"quote": {
            "instrument_id": "opt-1", "updated_at": "2026-11-19T18:36:22Z",
            "bid_price": "4.10", "bid_size": 12, "ask_price": "4.25", "ask_size": 7}}]}))
        .unwrap();
        let row = |on_open: Value, quotes: &[Value]| {
            let joined = join_chain(join_listing(contract(), &chain(on_open)), quotes, 1);
            crate::chain::contract_row("SPX", &joined[0]).expect("a contract")
        };
        let monthly = row(json!(true), &quotes);
        assert_eq!((monthly.bid_size, monthly.ask_size), (Some(12), Some(7)));
        assert_eq!(monthly.facts.settlement, Some(Settlement::Am));
        let weekly = row(json!(false), &[]);
        assert_eq!((weekly.bid_size, weekly.ask_size), (None, None));
        assert_eq!(weekly.facts.settlement, Some(Settlement::Pm));
        assert_eq!(row(Value::Null, &[]).facts.settlement, None);
    }

    /// The quote's breakeven and chances of profit decode to numbers; null or absent stay null.
    /// Its previous close is the official one where the result holds it, else the quote's own.
    #[test]
    fn an_option_quote_decodes_its_chances_of_profit_and_the_official_previous_close() {
        let frame = |quote: Value| {
            let mut q = json!({"instrument_id": "opt-1", "updated_at": "2026-11-19T18:36:22Z"});
            q.as_object_mut()
                .unwrap()
                .extend(quote.as_object().unwrap().clone());
            decode_option_quotes(&json!({"results": [{"quote": q}]}))
                .unwrap()
                .remove(0)
        };
        let row = frame(
            json!({"break_even_price": "101.5", "chance_of_profit_long": "0.42",
            "chance_of_profit_short": "0.58"}),
        );
        assert_eq!(row["break_even"], 101.5);
        assert_eq!(row["chance_of_profit_long"], 0.42);
        assert_eq!(row["chance_of_profit_short"], 0.58);
        let row = frame(json!({"chance_of_profit_long": null}));
        for k in [
            "break_even",
            "chance_of_profit_long",
            "chance_of_profit_short",
        ] {
            assert_eq!(row[k], Value::Null, "{k}");
        }

        for (case, close, want) in [
            (
                "an official close",
                json!({"symbol": "AAPL", "date": "2026-11-17", "price": "4.68", "interpolated": true}),
                json!([4.68, "2026-11-17", true, "AAPL"]),
            ),
            ("none", Value::Null, json!([4.0, "2026-11-18", null, null])),
        ] {
            let row = &decode_option_quotes(&option_result(close)).unwrap()[0];
            let read = json!([
                row["previous_close"],
                row["previous_close_date"],
                row["previous_close_interpolated"],
                row["symbol"],
            ]);
            assert_eq!(read, want, "{case}");
        }
    }

    /// `min_ticks`: `below_tick` from 0, `above_tick` from `cutoff_price`; one rung where no
    /// cutoff is stated or the ticks are equal. A cutoff at or under 0 is `above_tick` at every
    /// price: one rung, never a second from 0.
    #[test]
    fn min_ticks_is_a_ladder_of_one_or_two_rungs() {
        let one = |increment: &str| json!([{"from": "0", "increment": increment}]);
        for (case, ticks, want) in [
            (
                "a cutoff",
                json!({"above_tick": "0.10", "below_tick": "0.0500", "cutoff_price": "3.00"}),
                json!([{"from": "0", "increment": "0.05"}, {"from": "3", "increment": "0.1"}]),
            ),
            (
                "equal ticks",
                json!({"above_tick": "0.01", "below_tick": "0.01", "cutoff_price": "3.00"}),
                one("0.01"),
            ),
            (
                "no cutoff",
                json!({"above_tick": "0.05", "below_tick": "0.01", "cutoff_price": null}),
                one("0.01"),
            ),
            ("no below_tick", json!({"above_tick": "0.05"}), Value::Null),
            ("no min_ticks", Value::Null, Value::Null),
            (
                "a cutoff at 0",
                json!({"above_tick": "0.05", "below_tick": "0.01", "cutoff_price": "0.00"}),
                one("0.05"),
            ),
            (
                "a cutoff under 0",
                json!({"above_tick": "0.05", "below_tick": "0.01", "cutoff_price": "-1.00"}),
                one("0.05"),
            ),
        ] {
            let ladder = serde_json::to_value(min_ticks(&ticks)).unwrap();
            assert_eq!(ladder, want, "{case}");
        }
    }

    #[test]
    fn a_crypto_side_of_zero_is_no_quote() {
        let quote = json!({
            "symbol": "BTCUSD", "bid_price": "0.00000000", "ask_price": "100100",
            "mark_price": "100000", "open_price": "99900", "updated_at": "2026-11-19T18:35:10Z",
        });
        let row = crypto_quote_row(&quote).unwrap();
        assert_eq!(row["bid"], Value::Null);
        assert_eq!(row["ask"], 100100.0);
    }

    fn pair(extra: Value) -> Value {
        let mut pair = json!({
            "symbol": "XDC-USD", "asset_currency": {"code": "XDC"},
            "quote_currency": {"code": "USD"}, "tradability": "tradable", "min_order_size": "1",
            "max_order_size": "1000000", "min_order_quantity_increment": "0.1",
            "min_order_price_increment": "0.000001", "market_orders_only": true,
        });
        pair.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({ "results": [pair] })
    }

    /// As the venue's instrument row and as the reference one alike.
    #[test]
    fn a_pair_is_halted_and_untradable_by_its_own_flag_or_all_regions_never_by_one() {
        for (case, flag, regions, halted, tradable) in [
            ("one region", false, json!(["NY"]), false, true),
            ("all regions", false, json!(["ALL"]), true, false),
            (
                "one region and all",
                false,
                json!(["NY", "ALL"]),
                true,
                false,
            ),
            ("its own flag", true, json!([]), true, false),
            ("no halt", false, json!([]), false, true),
        ] {
            let frame = pair(json!({"halted": flag, "halted_regions": regions}));
            let (row, _) = decode_currency_pairs(&frame, "XDC-USD", NOW).unwrap();
            let row = row.unwrap();
            assert_eq!(row["halted"], halted, "{case}");
            assert_eq!(row["tradable"], tradable, "{case}");
            assert_eq!(row["raw"]["market_orders_only"], true, "{case}");
            assert_eq!(row["raw"]["halted_regions"], regions, "{case}");

            let row = &crate::reference_rows::instrument_rows(&frame, NOW)[0];
            assert_eq!(
                (row.halted, row.tradable),
                (Some(halted), Some(tradable)),
                "{case}: reference"
            );
        }
    }

    #[test]
    fn fundamentals_keep_the_vendors_fields_and_a_symbol_not_found_is_an_error_naming_it() {
        let frame = json!({"results": [{
            "symbol": "AAPL", "bounds": "regular", "market_date": "2026-11-19",
            "thirty_day_sec_yield": "4.25", "financial_status_indicator": "CC0",
            "financial_status_description": "No issues",
        }]});
        let row = &decode_fundamentals(&frame, NOW).unwrap()[0];
        assert_eq!(row["bounds"], "regular");
        assert_eq!(row["thirty_day_sec_yield"], 4.25);
        assert_eq!(row["financial_status_indicator"], "CC0");
        assert_eq!(row["financial_status_description"], "No issues");

        let frame = json!({"results": [{"symbol": "AAPL"}], "not_found": ["ZZZZ"]});
        let error = decode_fundamentals(&frame, NOW).unwrap_err();
        assert!(error.to_string().contains("ZZZZ"), "{error}");
    }

    fn tradable_of(row: Value) -> Value {
        decode_equity_tradability(&json!({ "results": [row] }), NOW).unwrap()[0]["tradable"].clone()
    }

    #[test]
    fn an_equity_is_tradable_only_when_state_and_account_type_say_so() {
        let active = json!({"symbol": "AAPL", "tradeable": true, "state": "active",
            "account_type_tradabilities": [
                {"account_type": "individual", "account_type_tradability": "tradable"}]});
        assert_eq!(tradable_of(active.clone()), true);
        let mut inactive = active.clone();
        inactive["state"] = "inactive".into();
        assert_eq!(tradable_of(inactive), false);
        let mut untradable = active.clone();
        untradable["account_type_tradabilities"][0]["account_type_tradability"] =
            "untradable".into();
        assert_eq!(tradable_of(untradable), false);
        let mut none_listed = active;
        none_listed["account_type_tradabilities"] = json!([]);
        assert_eq!(tradable_of(none_listed), true);
    }

    #[test]
    fn a_book_keeps_every_level_the_venue_sent() {
        let levels: Vec<Value> = (0..4000)
            .map(|i| json!({"price": format!("{}.00", 300 + i), "quantity": 1}))
            .collect();
        let frame = json!({"books": [{
            "symbol": "AAPL", "updated_at": "2026-11-19T18:35:10Z",
            "bids": levels, "asks": levels,
        }]});
        let row = &decode_price_book(&frame, "AAPL").unwrap()[0];
        assert_eq!(row["bids"].as_array().unwrap().len(), 4000);
        assert_eq!(row["asks"].as_array().unwrap().len(), 4000);
    }

    #[test]
    fn an_empty_scan_ticker_passes_the_check_only_with_an_instrument_id() {
        let scan = |row: Value| {
            json!({"result": {"structuredContent": {"data": {"result": {
                "scan_id": "s", "results": [row]}}}}})
        };
        let nameless = json!({"ticker": "", "instrument_id": "i-1"});
        assert!(check_run_scan(&scan(nameless)).is_ok());
        assert!(check_run_scan(&scan(json!({"ticker": ""}))).is_err());
    }
}
