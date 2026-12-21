//! The market-data reads behind `data/<product>`: quotes, the book, option
//! chains, fundamentals, scans, search, and option and index bars — each
//! tool's answer decoded into ROWS, every row stamped `ts_utc` (UTC seconds),
//! never the vendor's envelope.
//!
//! Every decoder reads the tool's own `outputSchema`
//! (the vendor's `tools/list`); the frames are keys
//! measured or assumed. So each decoder fails
//! CLOSED on the keys a row is named and stamped by, and reads every other
//! field as the value or `null`, never a default. Decimal text becomes a
//! number; text that is not decimal is a [`McpError::Shape`] naming the key.

use bytes::Bytes;
use serde_json::Value;
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::traits::Raw;

use taji_robinhood_reads::market::{
    CHAINS_FORMAT, ChainFrames, FUNDAMENTALS_FORMAT, INSTRUMENT_FORMAT, Occ, SCREENER_FORMAT,
    check_run_scan, decode_crypto_quotes, decode_currency_pairs, decode_equity_listed,
    decode_index_id, decode_index_listed, decode_index_quotes, decode_option_chains,
    decode_option_instruments, decode_option_quotes, decode_price_book, decode_scans,
    equity_quote_row, index_word, raw_of, shape, stamp,
};

use crate::mcp::calls::{
    Bounds, CryptoQuotes, CurrencyPairs, DataCall, EquityTradability, Financials, FinancialsPeriod,
    IndexHistoricals, Indexes, InstrumentIds, Interval, McpError, One, OptionChains,
    OptionHistoricals, OptionInstruments, QuoteRequest, SymbolsRequest, data_of, decode_quotes,
};
use crate::mcp::session::McpSession;

/// Pages a cursor-paged read follows before it refuses.
const MAX_PAGES: usize = 10;

/// A walk that ends on [`MAX_PAGES`] with a cursor left answers nothing, never a part read as the whole.
fn truncated(tool: &str) -> McpError {
    McpError::Shape(format!("{tool}: more than {MAX_PAGES} pages"))
}

/// Contracts per `get_option_quotes` call: above 20 the tool still answers but
/// omits `close` and sets `closes_error`.
const QUOTES_PER_CALL: usize = 20;

// ── The reads ───────────────────────────────────────────────────────────────

/// `get_equity_quotes` for one symbol, as one row.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn equity_quote(session: &McpSession, symbol: &str) -> Result<Vec<Value>, McpError> {
    let request = QuoteRequest::new(&[symbol.to_string()]).map_err(McpError::Vendor)?;
    session
        .quotes(request)
        .await?
        .iter()
        .map(equity_quote_row)
        .collect()
}

/// `get_option_quotes` for one contract: an instrument UUID, or an OCC symbol
/// resolved through `get_option_instruments`.
///
/// # Errors
/// A symbol that is neither, a contract the venue does not list, the venue's
/// refusal, or [`McpError::Shape`].
pub async fn option_quote(session: &McpSession, symbol: &str) -> Result<Vec<Value>, McpError> {
    let ids = InstrumentIds::new(&[option_id(session, symbol).await?]).map_err(McpError::Vendor)?;
    let frame = session.read(DataCall::OptionQuotes(ids.clone())).await?;
    decode_option_quotes(&frame)
}

/// `get_indexes` for the symbol's UUID, then `get_index_quotes`.
///
/// # Errors
/// An index the venue does not list or restricts, the venue's refusal, or
/// [`McpError::Shape`].
pub async fn index_quote(session: &McpSession, symbol: &str) -> Result<Vec<Value>, McpError> {
    let ids = InstrumentIds::new(&[index_id(session, symbol).await?]).map_err(McpError::Vendor)?;
    let frame = session.read(DataCall::IndexQuotes(ids.clone())).await?;
    decode_index_quotes(&frame)
}

/// `symbol`'s point quote rows by its class: equity, index, option or crypto
/// pair; `None` for a class the venue quotes none of.
///
/// # Errors
/// The class's call's.
pub async fn point_quote(
    session: &McpSession,
    class: InstrumentClass,
    symbol: &str,
) -> Option<Result<Vec<Value>, McpError>> {
    Some(match class {
        InstrumentClass::Option => option_quote(session, symbol).await,
        InstrumentClass::Index => index_quote(session, symbol).await,
        InstrumentClass::Crypto => crypto_quote(session, symbol).await,
        InstrumentClass::Equity => equity_quote(session, symbol).await,
        _ => return None,
    })
}

/// `get_crypto_quotes` for one pair (`BTC-USD`).
///
/// # Errors
/// A pair the venue answered no row for, the venue's refusal, or
/// [`McpError::Shape`].
pub async fn crypto_quote(session: &McpSession, symbol: &str) -> Result<Vec<Value>, McpError> {
    let call = CryptoQuotes::new(&[symbol.to_string()]).map_err(McpError::Vendor)?;
    let frame = session.read(DataCall::CryptoQuotes(call.clone())).await?;
    decode_crypto_quotes(&frame, symbol)
}

/// `get_equity_price_book` for one symbol: the current book, one row, and
/// the tool frame it came in, whose decimal text the typed rows read.
///
/// # Errors
/// The venue's per-symbol error, its refusal, or [`McpError::Shape`].
pub async fn price_book(
    session: &McpSession,
    symbol: &str,
) -> Result<(Vec<Value>, Value), McpError> {
    let request = SymbolsRequest::new(&[symbol.to_string()], crate::mcp::MAX_SYMBOLS_PER_BOOK)
        .map_err(McpError::Vendor)?;
    let frame = session.price_book(request).await?;
    decode_price_book(&frame, &symbol.to_uppercase()).map(|rows| (rows, frame))
}

/// One row per (chain, expiration date) off `get_option_chains`, and the call
/// kept. An index lists its weeklies and dailies as a second chain under the one
/// underlying (`SPX` and `SPXW`, `NDX` and `NDXP`, `RUT` and `RUTW`); each row keeps
/// its chain's `chain_symbol`.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn option_chain_raw(
    session: &McpSession,
    underlying: &str,
) -> Result<(Vec<Value>, Raw), McpError> {
    let mut raw = raw_of(CHAINS_FORMAT);
    let call = DataCall::OptionChains(OptionChains {
        ids: None,
        underlying_symbol: Some(underlying.to_uppercase()),
    });
    let rows = decode_option_chains(&keep(session, &mut raw, call).await?)?;
    Ok((rows, raw))
}

/// The underlying's spot calls, kept: an equity's `get_equity_quotes`, an
/// index's `get_indexes` then `get_index_quotes`. A frame [`decode_chain_frames`]
/// cannot read is the error, so what is kept is a spot.
///
/// # Errors
/// An index the venue does not list or restricts, a symbol it drops, the
/// venue's refusal, or [`McpError::Shape`].
pub async fn chain_spot_raw(
    session: &McpSession,
    symbol: &str,
    index: bool,
) -> Result<Raw, McpError> {
    let mut raw = raw_of(CHAINS_FORMAT);
    if index {
        let word = index_word(symbol);
        let call = DataCall::Indexes(Indexes {
            symbols: Some(word.clone()),
        });
        let id = decode_index_id(&keep(session, &mut raw, call).await?, &word)?;
        let ids = InstrumentIds::new(&[id]).map_err(McpError::Vendor)?;
        let frame = keep(session, &mut raw, DataCall::IndexQuotes(ids)).await?;
        decode_index_quotes(&frame)?;
    } else {
        let request = QuoteRequest::new(&[symbol.to_string()]).map_err(McpError::Vendor)?;
        let requested = request.symbols().to_vec();
        let frame = keep(session, &mut raw, DataCall::EquityQuotes(request)).await?;
        decode_quotes(&frame, &requested)?;
    }
    Ok(raw)
}

/// The active contracts of `chains` on `expiry`, quote fields absent: their
/// calls and puts paged as concurrent cursor walks, since the page chain is what
/// first paint waits on; the walks' calls kept in walk order.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn option_instruments_raw(
    session: &McpSession,
    chains: &[String],
    expiry: &str,
) -> Result<(Vec<Value>, Raw), McpError> {
    let walks = chains.iter().flat_map(|chain| {
        ["call", "put"].map(|kind| instruments(session, chain.as_str(), expiry, Some(kind)))
    });
    let mut raw = raw_of(CHAINS_FORMAT);
    let mut rows = Vec::new();
    for (walked, part) in futures_util::future::try_join_all(walks).await? {
        rows.extend(walked);
        raw.request.extend(part.request);
        raw.pages.extend(part.pages);
    }
    Ok((rows, raw))
}

/// The chain symbols of decoded `get_option_chains` rows whose
/// `expiration_date` is `expiry`, in the venue's order.
#[must_use]
pub(crate) fn chains_on(rows: &[Value], expiry: &str) -> Vec<String> {
    let mut chains: Vec<String> = Vec::new();
    for row in rows {
        if row["expiration_date"] == expiry {
            let symbol = row["chain_symbol"].as_str().map(str::to_string);
            if let Some(symbol) = symbol.filter(|s| !chains.contains(s)) {
                chains.push(symbol);
            }
        }
    }
    chains
}

/// `get_option_quotes` for each of `contracts` (rows of [`option_instruments_raw`])
/// by instrument id, [`QUOTES_PER_CALL`] a call, concurrently; the calls kept in
/// order, their frames read so a frame that is not a quote is the error.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn option_quotes_raw(session: &McpSession, contracts: &[Value]) -> Result<Raw, McpError> {
    let ids: Vec<String> = contracts
        .iter()
        .filter_map(|row| row["instrument_id"].as_str().map(str::to_string))
        .collect();
    let calls = ids.chunks(QUOTES_PER_CALL).map(|chunk| async move {
        let chunk = InstrumentIds::new(chunk).map_err(McpError::Vendor)?;
        let mut raw = raw_of(CHAINS_FORMAT);
        let frame = keep(session, &mut raw, DataCall::OptionQuotes(chunk)).await?;
        decode_option_quotes(&frame)?;
        Ok::<_, McpError>(raw)
    });
    let mut raw = raw_of(CHAINS_FORMAT);
    for part in futures_util::future::try_join_all(calls).await? {
        raw.request.extend(part.request);
        raw.pages.extend(part.pages);
    }
    Ok(raw)
}

/// `frames` (a chain's raw answer, `symbol` its underlying) each read by the
/// tool it answers: a frame names no tool, so by the key its `data` holds.
///
/// # Errors
/// [`McpError::Shape`] for a frame none of the chain's tools sent.
pub fn decode_chain_frames(frames: &[Value], symbol: &str) -> Result<ChainFrames, McpError> {
    let mut out = ChainFrames::default();
    for frame in frames {
        let data = data_of("chain", frame)?;
        if data.get("chains").is_some() {
            out.listed.extend(decode_option_chains(frame)?);
        } else if data.get("instruments").is_some() {
            out.contracts.extend(decode_option_instruments(frame)?.0);
        } else if data.get("indexes").is_some() {
            // The id the index quote was asked by.
        } else if data.get("quotes").is_some() {
            out.spot = decode_index_quotes(frame)?.into_iter().next();
        } else if let Some(first) = data["results"].as_array().and_then(|rows| rows.first()) {
            if first.pointer("/quote/instrument_id").is_some() {
                out.quotes.extend(decode_option_quotes(frame)?);
            } else {
                let rows = decode_quotes(frame, &[symbol.to_uppercase()])?;
                out.spot = rows.first().map(equity_quote_row).transpose()?;
            }
        } else if data.get("results").is_none() {
            return Err(shape("chain", "a frame of no chain tool"));
        }
    }
    Ok(out)
}

/// `get_currency_pairs` at 700 a page until one lists `symbol`
/// (`BTC/USD` and `BTCUSD` ask `BTC-USD`) or the listing ends, optionally
/// keeping the raw frames.
async fn walk_currency_pairs(
    session: &McpSession,
    symbol: &str,
    mut raw: Option<&mut Raw>,
) -> Result<Option<Value>, McpError> {
    let mut cursor = None;
    for _ in 0..MAX_PAGES {
        let call = DataCall::CurrencyPairs(CurrencyPairs {
            cursor: cursor.clone(),
            limit: Some(700),
        });
        let frame = match raw.as_deref_mut() {
            Some(raw) => keep(session, raw, call).await?,
            None => session.read(call).await?,
        };
        // The stamp is the parse's.
        let (row, next) = decode_currency_pairs(&frame, symbol, 0)?;
        if row.is_some() {
            return Ok(row);
        }
        match next {
            Some(next) => cursor = Some(next),
            None => return Ok(None),
        }
    }
    Err(truncated("get_currency_pairs"))
}

/// The decoded `get_currency_pairs` row for `symbol`, if listed.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn currency_pair(session: &McpSession, symbol: &str) -> Result<Option<Value>, McpError> {
    walk_currency_pairs(session, symbol, None).await
}

/// `get_currency_pairs` at 700 a page, pages kept until one lists `symbol`
/// (`BTC/USD` and `BTCUSD` ask `BTC-USD`) or the listing ends; the `instrument`
/// row is [`decode_currency_pairs`] of them.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn currency_pair_raw(session: &McpSession, symbol: &str) -> Result<Raw, McpError> {
    let mut raw = raw_of(INSTRUMENT_FORMAT);
    walk_currency_pairs(session, symbol, Some(&mut raw)).await?;
    Ok(raw)
}

/// `get_equity_tradability` for one symbol on the grant's one `agentic_allowed`
/// account, kept as the `instrument` row's frame ([`decode_equity_tradability`]);
/// the call's `account_number` is masked to its last four.
///
/// # Errors
/// No agentic account, the venue's refusal, or [`McpError::Shape`].
pub async fn equity_tradability_raw(session: &McpSession, symbol: &str) -> Result<Raw, McpError> {
    let account = session.agentic_account().await?;
    let number = account.as_str();
    let masked = format!("****{}", &number[number.len().saturating_sub(4)..]);
    let call = EquityTradability::new(account.clone(), &[symbol.to_uppercase()])
        .map_err(McpError::Vendor)?;
    let mut raw = raw_of(INSTRUMENT_FORMAT);
    keep(session, &mut raw, DataCall::EquityTradability(call)).await?;
    for entry in &mut raw.request {
        if let Some(sent) = entry.pointer_mut("/params/arguments/account_number") {
            *sent = masked.clone().into();
        }
    }
    Ok(raw)
}

/// Whether the venue lists the equity `symbol`: the same `get_equity_tradability`
/// ask, read for its `not_found`.
///
/// # Errors
/// No agentic account, the venue's refusal, or [`McpError::Shape`].
pub async fn equity_listed(session: &McpSession, symbol: &str) -> Result<Option<bool>, McpError> {
    let account = session.agentic_account().await?;
    let call =
        EquityTradability::new(account, &[symbol.to_uppercase()]).map_err(McpError::Vendor)?;
    let frame = session.read(DataCall::EquityTradability(call)).await?;
    decode_equity_listed(&frame, symbol)
}

/// Whether the venue lists the index `symbol` (`$SPX`, `$SPX.X` or `SPX`).
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn index_listed(session: &McpSession, symbol: &str) -> Result<Option<bool>, McpError> {
    let word = index_word(symbol);
    let frame = session
        .read(DataCall::Indexes(Indexes {
            symbols: Some(word.clone()),
        }))
        .await?;
    decode_index_listed(&frame, &word)
}

/// `run_scan`'s frame on `scan`, else on every saved scan `get_scans` lists
/// (the venue evaluates a scan at request time), the listing's frame kept
/// first; each `run_scan` frame's shape is [`check_run_scan`]'s.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn scans_raw(session: &McpSession, scan: Option<&str>) -> Result<Raw, McpError> {
    let mut raw = raw_of(SCREENER_FORMAT);
    let ids = match scan {
        Some(scan) => vec![scan.to_string()],
        None => decode_scans(&keep(session, &mut raw, DataCall::Scans).await?)?,
    };
    for id in ids {
        let frame = keep(session, &mut raw, DataCall::RunScan(One::scan(&id))).await?;
        check_run_scan(&frame)?;
    }
    Ok(raw)
}

/// The most periods `get_financials` serves per symbol (the server's cap).
const FINANCIALS_PERIODS: u32 = 40;

/// `get_financials` for `symbol`, annual then quarterly: the tool serves one
/// period type a call.
///
/// # Errors
/// [`McpError::Vendor`] for a symbol the call refuses.
pub fn income_calls(symbol: &str) -> Result<Vec<DataCall>, McpError> {
    [FinancialsPeriod::Annual, FinancialsPeriod::Quarterly]
        .into_iter()
        .map(|period| {
            let mut call = Financials::new(&[symbol.to_uppercase()]).map_err(McpError::Vendor)?;
            call.period = Some(period);
            call.limit = Some(FINANCIALS_PERIODS);
            Ok(DataCall::Financials(call))
        })
        .collect()
}

/// `symbol`'s income statements, both frames kept.
///
/// # Errors
/// The venue's refusal.
pub async fn financials_raw(session: &McpSession, symbol: &str) -> Result<Raw, McpError> {
    let mut raw = raw_of(FUNDAMENTALS_FORMAT);
    for call in income_calls(symbol)? {
        keep(session, &mut raw, call).await?;
    }
    Ok(raw)
}

/// `call`'s one frame, kept in `format`.
///
/// # Errors
/// The venue's refusal.
pub async fn call_raw(
    session: &McpSession,
    format: &'static str,
    call: DataCall,
) -> Result<Raw, McpError> {
    let mut raw = raw_of(format);
    keep(session, &mut raw, call).await?;
    Ok(raw)
}

/// `call` read into `raw`: the frame as it came, and the call as a pull logs it.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`] for a frame that is not JSON.
pub async fn keep(session: &McpSession, raw: &mut Raw, call: DataCall) -> Result<Value, McpError> {
    let (frame, request) = session.read_logged(call).await?;
    let page = serde_json::to_vec(&frame).map_err(|e| shape("frame", e))?;
    raw.pages.push(Bytes::from(page));
    raw.request.push(request);
    Ok(frame)
}

/// `get_option_historicals` for one contract (UUID or OCC) over `[from, to)`
/// at `interval`: the venue's frame and the call as a pull logs it.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn option_frame(
    session: &McpSession,
    symbol: &str,
    interval: Interval,
    from: i64,
    to: i64,
    bounds: Option<Bounds>,
) -> Result<(Value, Value), McpError> {
    let id = option_id(session, symbol).await?;
    let mut call = OptionHistoricals::new(&[id], stamp(from)?).map_err(McpError::Vendor)?;
    if let Some(bounds) = bounds {
        call = call.with_bounds(bounds).map_err(McpError::Vendor)?;
    }
    call.end_time = Some(stamp(to)?);
    call.interval = Some(interval);
    session.read_logged(DataCall::OptionHistoricals(call)).await
}

/// `get_index_historicals` for one index over `[from, to)`, by the id
/// [`index_id`] resolved: the venue's frame and the call as a pull logs it.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`].
pub async fn index_frame(
    session: &McpSession,
    id: &str,
    interval: Interval,
    from: i64,
    to: i64,
) -> Result<(Value, Value), McpError> {
    let mut call = IndexHistoricals::new(&[id.to_string()], stamp(from)?, interval)
        .map_err(McpError::Vendor)?;
    call.end_time = Some(stamp(to)?);
    session.read_logged(DataCall::IndexHistoricals(call)).await
}

// ── Resolution ──────────────────────────────────────────────────────────────

/// A contract's instrument UUID: the symbol itself when it is one, else the
/// OCC symbol's contract off `get_option_instruments`.
///
/// # Errors
/// A symbol that is neither, a contract the venue does not list, or the
/// venue's refusal.
pub async fn option_id(session: &McpSession, symbol: &str) -> Result<String, McpError> {
    if is_uuid(symbol) {
        return Ok(symbol.to_lowercase());
    }
    let occ = Occ::parse(symbol)
        .ok_or_else(|| McpError::Vendor(format!("{symbol} is neither an OCC symbol nor a UUID")))?;
    instruments(session, &occ.root, &occ.expiry, Some(occ.kind))
        .await?
        .0
        .into_iter()
        .find(|row| row["strike"].as_f64() == Some(occ.strike))
        .and_then(|row| row["instrument_id"].as_str().map(str::to_string))
        .ok_or_else(|| McpError::Vendor(format!("robinhood-agentic lists no contract {symbol}")))
}

/// The active contracts on one chain and date, every page, and the calls kept.
async fn instruments(
    session: &McpSession,
    underlying: &str,
    expiry: &str,
    kind: Option<&str>,
) -> Result<(Vec<Value>, Raw), McpError> {
    let mut rows = Vec::new();
    let mut raw = raw_of(CHAINS_FORMAT);
    let mut cursor = None;
    for _ in 0..MAX_PAGES {
        let call = DataCall::OptionInstruments(Box::new(OptionInstruments {
            chain_symbol: Some(underlying.to_uppercase()),
            expiration_dates: Some(expiry.to_string()),
            kind: kind.map(str::to_string),
            state: Some("active".into()),
            cursor: cursor.clone(),
            ..OptionInstruments::default()
        }));
        let frame = keep(session, &mut raw, call).await?;
        let (page, next) = decode_option_instruments(&frame)?;
        rows.extend(page);
        match next {
            Some(next) => cursor = Some(next),
            None => return Ok((rows, raw)),
        }
    }
    Err(truncated("get_option_instruments"))
}

/// An index's UUID. Taji spells an index `$SPX` or TradeStation's `$SPX.X`;
/// the venue, `SPX`.
///
/// # Errors
/// An index the venue does not list or restricts, the venue's refusal, or
/// [`McpError::Shape`].
pub async fn index_id(session: &McpSession, symbol: &str) -> Result<String, McpError> {
    let word = index_word(symbol);
    let frame = session
        .read(DataCall::Indexes(Indexes {
            symbols: Some(word.clone()),
        }))
        .await?;
    decode_index_id(&frame, &word)
}

/// `8-4-4-4-12` hex, the venue's instrument ids.
fn is_uuid(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12])
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
}

// ── Decoders ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_robinhood_reads::market::*;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    async fn endless(tool: &str, data: Value) -> (wiremock::MockServer, McpSession) {
        use wiremock::matchers::{body_partial_json, method};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(
                json!({"method": "tools/call", "params": {"name": tool}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "jsonrpc": "2.0", "id": 1,
                "result": {"structuredContent": {"data": data}},
            })))
            .mount(&server)
            .await;
        let session = crate::mcp::session::tests::session_primed(
            server.uri(),
            std::time::Duration::from_secs(5),
        );
        (server, session)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_listing_with_a_cursor_left_at_the_page_cap_is_refused() {
        let (_server, session) = endless(
            "get_option_instruments",
            json!({"instruments": [], "next": "more"}),
        )
        .await;
        let refused = instruments(&session, "SPY", "2026-12-18", Some("call")).await;
        assert!(
            matches!(&refused, Err(McpError::Shape(why)) if why.contains("get_option_instruments")),
            "{refused:?}"
        );
        let (_server, session) =
            endless("get_currency_pairs", json!({"results": [], "next": "more"})).await;
        let refused = currency_pair(&session, "BTC-USD").await;
        assert!(
            matches!(&refused, Err(McpError::Shape(why)) if why.contains("get_currency_pairs")),
            "{refused:?}"
        );
    }

    #[test]
    fn an_occ_symbol_reads_root_expiry_kind_and_strike() {
        assert_eq!(
            Occ::parse("ZZA260116C00012500"),
            Some(Occ {
                root: "ZZA".into(),
                expiry: "2026-01-16".into(),
                kind: "call",
                strike: 12.5,
            })
        );
        assert_eq!(
            Occ::parse("ZZA  260116P00012000").map(|o| o.kind),
            Some("put")
        );
        assert_eq!(Occ::parse("ZZA"), None);
        assert_eq!(Occ::parse("ZZA260116X00012500"), None);
        assert!(is_uuid("00000000-0000-4000-8000-000000000001"));
        assert!(!is_uuid("ZZA260116C00012500"));
    }

    /// `NDX` lists chains `NDX` and `NDXP`; a date is looked up on every chain
    /// that lists it, and on none that does not.
    #[test]
    fn every_chain_listing_the_expiry_is_walked() {
        let chain = |id: &str, symbol: &str, dates: &[&str]| {
            json!({"id": id, "symbol": symbol, "trade_value_multiplier": "100",
                "expiration_dates": dates})
        };
        let frame = json!({"chains": [
            chain("c1", "NDX", &["2026-12-18", "2026-12-31"]),
            chain("c2", "NDXP", &["2026-12-18", "2026-12-21"]),
        ]});
        let rows = decode_option_chains(&frame).unwrap();
        assert_eq!(chains_on(&rows, "2026-12-18"), ["NDX", "NDXP"]);
        assert_eq!(chains_on(&rows, "2026-12-21"), ["NDXP"]);
        assert!(chains_on(&rows, "2027-01-01").is_empty());
    }

    /// A web `instruments/` row (keys measured 2026-11-06) carries `tradability`
    /// beside `tradeable`, and every `internal_halt_*` key, the reason `""`
    /// when none.
    #[test]
    fn a_web_instrument_row_reads_its_tradability_and_an_empty_halt_is_none() {
        let body = |row: Value| json!({"next": null, "previous": null, "results": [row]});
        let row = json!({"symbol": "ZZE", "tradability": "tradable", "state": "active",
            "internal_halt_reason": "", "internal_halt_start_time": null,
            "fractional_tradability": "tradable", "short_selling_tradability": "tradable"});
        let read = decode_equity_tradability(&body(row.clone()), NOW).unwrap();
        assert_eq!(
            (&read[0]["tradable"], &read[0]["halted"]),
            (&json!(true), &json!(false))
        );
        let mut untradable = row;
        untradable["tradability"] = "untradable".into();
        untradable["tradeable"] = true.into();
        let read = decode_equity_tradability(&body(untradable), NOW).unwrap();
        assert_eq!(read[0]["tradable"], true, "tradeable is read first");
    }

    /// `get_financials` AAPL as the tool's frame is shaped, its figures made up:
    /// `period` annual and quarterly, two periods each, most recent first.
    fn financials(period: &str) -> Value {
        let both: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/financials.json"))
                .expect("the fixture frames");
        json!({"result": {"structuredContent": both[period].clone()}})
    }

    /// A period's row keeps the tool's order and its three lines as numbers; an
    /// annual period has no `fiscal_quarter`, and `net_margin` is not carried.
    #[test]
    fn financials_decode_one_row_per_period_as_given() {
        let annual = decode_financials(&financials("annual"), NOW).unwrap();
        assert_eq!(annual.len(), 2);
        assert_eq!(
            annual[0],
            json!({"symbol": "AAPL", "period": "annual", "period_end_date": "2026-09-26",
                "fiscal_year": 2026, "fiscal_quarter": null, "revenue": 400_000_000_000.0,
                "gross_profit": 200_000_000_000.0, "net_income": 100_000_000_000.0,
                "ts_utc": NOW})
        );
        assert_eq!(annual[1]["period_end_date"], "2025-09-27");

        let quarterly = decode_financials(&financials("quarterly"), NOW).unwrap();
        assert_eq!(
            quarterly
                .iter()
                .map(|r| (r["fiscal_quarter"].clone(), r["period_end_date"].clone()))
                .collect::<Vec<_>>(),
            [
                (json!(4), json!("2026-09-26")),
                (json!(3), json!("2026-06-27"))
            ]
        );
    }

    /// A period with no end date is no row's key: the decoder fails closed.
    #[test]
    fn a_financials_period_without_its_end_is_a_shape_error() {
        let frame = json!({"result": {"structuredContent": {"data": {"results": [{
            "symbol": "AAPL", "period": "annual", "financials": [{"revenue": "1"}]}]}}}});
        assert!(matches!(
            decode_financials(&frame, NOW),
            Err(McpError::Shape(_))
        ));
    }

    /// Income asks `get_financials` twice for the symbol, annual then quarterly,
    /// at the server's cap of periods.
    #[test]
    fn income_asks_financials_annual_then_quarterly() {
        let calls = income_calls("aapl").unwrap();
        assert_eq!(
            calls
                .iter()
                .map(|c| (c.tool_name(), c.arguments()))
                .collect::<Vec<_>>(),
            [
                (
                    "get_financials",
                    json!({"symbols": ["AAPL"], "period": "annual", "limit": 40})
                ),
                (
                    "get_financials",
                    json!({"symbols": ["AAPL"], "period": "quarterly", "limit": 40})
                ),
            ]
        );
    }
}
