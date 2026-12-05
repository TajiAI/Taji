//! The market-data REST reads (paths and parameters off schwab-rs's Market
//! Data OpenAPI), each answering the vendor's
//! JSON as sent: `/quotes`, `/chains` and `/expirationchain`,
//! `/movers/{index}`, `/instruments` and `/instruments/{cusip}`, `/markets`
//! and `/markets/{market}`. A 429 holds the sign-in's market budget
//! ([`SchwabClient::get`]).

use bytes::Bytes;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::traits::Raw;

use crate::{SchwabClient, SchwabError};

const MARKET: &str = "/marketdata/v1";

/// `/quotes` takes at most this many symbols in one call.
pub const QUOTE_BATCH: usize = 500;

/// The indexes and lists `/movers/{index}` ranks (the OpenAPI's enum).
pub const MOVERS: [&str; 11] = [
    "$DJI",
    "$COMPX",
    "$SPX",
    "NYSE",
    "NASDAQ",
    "OTCBB",
    "INDEX_ALL",
    "EQUITY_ALL",
    "OPTION_ALL",
    "OPTION_PUT",
    "OPTION_CALL",
];

/// `/instruments`' `projection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    SymbolSearch,
    SymbolRegex,
    DescSearch,
    DescRegex,
    Search,
    Fundamental,
}

impl Projection {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::SymbolSearch => "symbol-search",
            Self::SymbolRegex => "symbol-regex",
            Self::DescSearch => "desc-search",
            Self::DescRegex => "desc-regex",
            Self::Search => "search",
            Self::Fundamental => "fundamental",
        }
    }
}

/// The markets `/markets` takes.
pub const MARKETS: [&str; 5] = ["equity", "option", "bond", "future", "forex"];

/// `/quotes`' `fields`: which parts of each entry Schwab sends; none is all.
pub const QUOTE_FIELDS: [&str; 5] = ["quote", "fundamental", "extended", "reference", "regular"];

/// `GET /quotes?symbols=…`: a map keyed by each symbol as Schwab spells it,
/// futures included (never `/{symbol}/quotes`, which breaks on `/ES`), every
/// field.
///
/// # Errors
/// As [`quotes_with`].
pub async fn quotes(client: &SchwabClient, symbols: &[String]) -> Result<Value, SchwabError> {
    quotes_with(client, symbols, &[]).await
}

/// [`quotes`] with `fields` (of [`QUOTE_FIELDS`]; none is all).
///
/// # Errors
/// More than [`QUOTE_BATCH`] symbols or a field Schwab has not; the
/// client's.
pub async fn quotes_with(
    client: &SchwabClient,
    symbols: &[String],
    fields: &[&str],
) -> Result<Value, SchwabError> {
    let query = quotes_query(symbols, fields)?;
    client.get(&format!("{MARKET}/quotes"), &query).await
}

fn quotes_query(
    symbols: &[String],
    fields: &[&str],
) -> Result<Vec<(&'static str, String)>, SchwabError> {
    if symbols.is_empty() || symbols.len() > QUOTE_BATCH {
        return Err(SchwabError::Unsupported(format!(
            "schwab quotes 1 to {QUOTE_BATCH} symbols a call"
        )));
    }
    if let Some(field) = fields.iter().find(|f| !QUOTE_FIELDS.contains(f)) {
        return Err(SchwabError::Unsupported(format!(
            "schwab quotes fields are {}, not {field}",
            QUOTE_FIELDS.join(", ")
        )));
    }
    let mut query = vec![("symbols", symbols.join(","))];
    if !fields.is_empty() {
        query.push(("fields", fields.join(",")));
    }
    Ok(query)
}

/// `GET /{symbol}/quotes`, schwab-py's `get_quote`: one symbol's entry under
/// its own key, as `/quotes` answers it; a symbol with a `/` (a future) or a
/// `$` breaks the path, so those ride [`quotes_with`].
///
/// # Errors
/// A symbol the path cannot carry, a field Schwab has not; the client's.
pub async fn quote(
    client: &SchwabClient,
    symbol: &str,
    fields: &[&str],
) -> Result<Value, SchwabError> {
    if !symbol
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == ' ')
    {
        return Err(SchwabError::Unsupported(format!(
            "schwab's one-symbol quote path cannot carry {symbol}"
        )));
    }
    if let Some(field) = fields.iter().find(|f| !QUOTE_FIELDS.contains(f)) {
        return Err(SchwabError::Unsupported(format!(
            "schwab quotes fields are {}, not {field}",
            QUOTE_FIELDS.join(", ")
        )));
    }
    let query: Vec<(&str, String)> = if fields.is_empty() {
        Vec::new()
    } else {
        vec![("fields", fields.join(","))]
    };
    client
        .get(
            &format!("{MARKET}/{}/quotes", symbol.replace(' ', "%20")),
            &query,
        )
        .await
}

fn chains_query<'a>(
    symbol: &str,
    params: &[(&'a str, String)],
) -> Result<Vec<(&'a str, String)>, SchwabError> {
    if let Some((name, _)) = params.iter().find(|(name, _)| !CHAIN_PARAMS.contains(name)) {
        return Err(SchwabError::Unsupported(format!(
            "schwab chains take {}, not {name}",
            CHAIN_PARAMS.join(", ")
        )));
    }
    let mut query = vec![("symbol", symbol.to_string())];
    query.extend(params.iter().cloned());
    Ok(query)
}

/// Every `/chains` parameter beside `symbol` (schwab-py's `get_option_chain`):
/// `strategy` `ANALYTICAL` prices off `volatility`, `underlyingPrice`,
/// `interestRate` and `daysToExpiration`; a spread strategy answers
/// `monthlyStrategyList`.
pub const CHAIN_PARAMS: [&str; 16] = [
    "contractType",
    "strikeCount",
    "includeUnderlyingQuote",
    "strategy",
    "interval",
    "strike",
    "range",
    "fromDate",
    "toDate",
    "volatility",
    "underlyingPrice",
    "interestRate",
    "daysToExpiration",
    "expMonth",
    "optionType",
    "entitlement",
];

/// `/movers`' `sort`.
pub const MOVER_SORTS: [&str; 4] = [
    "VOLUME",
    "TRADES",
    "PERCENT_CHANGE_UP",
    "PERCENT_CHANGE_DOWN",
];

/// `/movers`' `frequency`, minutes; 0 is the whole day.
pub const MOVER_FREQUENCIES: [u8; 6] = [0, 1, 5, 10, 30, 60];

type MoversQuery = (String, Vec<(&'static str, String)>);

fn movers_query(
    index: &str,
    sort: Option<&str>,
    frequency: Option<u8>,
) -> Result<MoversQuery, SchwabError> {
    if !MOVERS.contains(&index) {
        return Err(SchwabError::Unsupported(format!(
            "schwab ranks movers on {}, not {index}",
            MOVERS.join(", ")
        )));
    }
    if sort.is_some_and(|sort| !MOVER_SORTS.contains(&sort))
        || frequency.is_some_and(|f| !MOVER_FREQUENCIES.contains(&f))
    {
        return Err(SchwabError::Unsupported(format!(
            "schwab movers sort by {} over {MOVER_FREQUENCIES:?} minutes",
            MOVER_SORTS.join(", ")
        )));
    }
    let mut query = Vec::new();
    if let Some(sort) = sort {
        query.push(("sort", sort.to_string()));
    }
    if let Some(frequency) = frequency {
        query.push(("frequency", frequency.to_string()));
    }
    Ok((format!("{MARKET}/movers/{index}"), query))
}

fn instruments_query(
    symbol: &str,
    projection: Projection,
) -> (String, Vec<(&'static str, String)>) {
    (
        format!("{MARKET}/instruments"),
        vec![
            ("symbol", symbol.to_string()),
            ("projection", projection.word().into()),
        ],
    )
}

/// [`Raw::format`] of a `movers` answer: its one body.
pub const SCREENER_FORMAT: &str = "schwab.screener.v1";
/// [`Raw::format`] of a `search` answer: one `/instruments` body per lookup, in order.
pub const SEARCH_FORMAT: &str = "schwab.search.v1";
/// [`Raw::format`] of the `fundamental` projection's body, the details call's.
pub const FUNDAMENTALS_FORMAT: &str = "schwab.fundamentals.v1";
/// [`Raw::format`] of an `instrument` answer: the listing's body, then, where
/// Schwab sent it, the `reference` block of `/quotes`.
pub const INSTRUMENT_FORMAT: &str = "schwab.instrument.v1";

/// [`Raw::format`] of a `chains` answer: the one body of [`chains_raw`] (or of
/// [`expirations_raw`] where only the expiries are asked), then Taji's
/// `{"chain_read": {"answered_us": …}}`, which the caller appends.
pub const CHAINS_FORMAT: &str = "schwab.chains.v1";
/// A future root's candidate months' `/quotes`, those Schwab lists a contract.
pub const CONTRACTS_FORMAT: &str = "schwab.contracts.v1";

const fn empty(format: &'static str) -> Raw {
    Raw {
        format,
        request: Vec::new(),
        pages: Vec::new(),
    }
}

/// `path` asked with `query`, its body and its words appended to `raw`; `raw`
/// is as it was where the call fails.
async fn append(
    client: &SchwabClient,
    raw: &mut Raw,
    path: &str,
    query: Vec<(&str, String)>,
) -> Result<(), SchwabError> {
    let page = client.get_bytes(path, &query).await?;
    let params: serde_json::Map<String, Value> = query
        .into_iter()
        .map(|(name, value)| (name.to_string(), value.into()))
        .collect();
    raw.request
        .push(json!({ "method": "GET", "url": client.url(path), "params": params }));
    raw.pages.push(page);
    Ok(())
}

/// `GET /movers/{index}` as Schwab sent it, under [`SCREENER_FORMAT`]:
/// `screeners`, ten rows, `sort` and `frequency` the vendor's words.
///
/// # Errors
/// An index [`MOVERS`] does not hold, a sort or frequency Schwab has not;
/// the client's.
pub async fn movers_raw(
    client: &SchwabClient,
    index: &str,
    sort: Option<&str>,
    frequency: Option<u8>,
) -> Result<Raw, SchwabError> {
    let (path, query) = movers_query(index, sort, frequency)?;
    let mut raw = empty(SCREENER_FORMAT);
    append(client, &mut raw, &path, query).await?;
    Ok(raw)
}

/// One `GET /instruments?symbol=…&projection=…` per lookup, each body
/// (`instruments`) as Schwab sent it, under `format`.
///
/// # Errors
/// The client's.
pub async fn instruments_raw(
    client: &SchwabClient,
    format: &'static str,
    lookups: &[(&str, Projection)],
) -> Result<Raw, SchwabError> {
    let mut raw = empty(format);
    for &(symbol, projection) in lookups {
        let (path, query) = instruments_query(symbol, projection);
        append(client, &mut raw, &path, query).await?;
    }
    Ok(raw)
}

/// `GET /quotes` of `symbols`, each one's `reference` as Schwab sent it, under
/// [`CONTRACTS_FORMAT`]: one Schwab does not list has no entry.
///
/// # Errors
/// The client's, or more symbols than one call takes.
pub async fn contracts_raw(client: &SchwabClient, symbols: &[String]) -> Result<Raw, SchwabError> {
    let mut raw = empty(CONTRACTS_FORMAT);
    let query = quotes_query(symbols, &["reference"])?;
    append(client, &mut raw, &format!("{MARKET}/quotes"), query).await?;
    Ok(raw)
}

/// `GET /instruments/{cusip}` as Schwab sent it, under [`INSTRUMENT_FORMAT`].
///
/// # Errors
/// `Unsupported` for a cusip not nine ASCII letters or digits, sent nowhere:
/// it is a path segment. Else the client's.
pub async fn instrument_raw(client: &SchwabClient, cusip: &str) -> Result<Raw, SchwabError> {
    if cusip.len() != 9 || !cusip.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(SchwabError::Unsupported(format!(
            "a cusip is nine letters or digits, not {cusip:?}"
        )));
    }
    let mut raw = empty(INSTRUMENT_FORMAT);
    let path = format!("{MARKET}/instruments/{cusip}");
    append(client, &mut raw, &path, Vec::new()).await?;
    Ok(raw)
}

/// `symbol`'s `/quotes` `reference` block appended to an [`INSTRUMENT_FORMAT`]
/// answer; `raw` is as it was where the call fails.
///
/// # Errors
/// As [`quotes_with`].
pub async fn reference_raw(
    client: &SchwabClient,
    raw: &mut Raw,
    symbol: &str,
) -> Result<(), SchwabError> {
    let query = quotes_query(&[symbol.to_string()], &["reference"])?;
    append(client, raw, &format!("{MARKET}/quotes"), query).await
}

/// `GET /chains?symbol=…` with the caller's own parameters (`contractType`,
/// `fromDate`, `toDate`, `strikeCount`, …) as Schwab sent it, under
/// [`CHAINS_FORMAT`]: `callExpDateMap` and `putExpDateMap`, keyed
/// `"<date>:<dte>"` then strike.
///
/// # Errors
/// The client's.
pub async fn chains_raw(
    client: &SchwabClient,
    symbol: &str,
    params: &[(&str, String)],
) -> Result<Raw, SchwabError> {
    let query = chains_query(symbol, params)?;
    let mut raw = empty(CHAINS_FORMAT);
    append(client, &mut raw, &format!("{MARKET}/chains"), query).await?;
    Ok(raw)
}

/// `GET /expirationchain?symbol=…` as Schwab sent it, under
/// [`CHAINS_FORMAT`]: `expirationList`.
///
/// # Errors
/// The client's.
pub async fn expirations_raw(client: &SchwabClient, symbol: &str) -> Result<Raw, SchwabError> {
    let mut raw = empty(CHAINS_FORMAT);
    let path = format!("{MARKET}/expirationchain");
    append(
        client,
        &mut raw,
        &path,
        vec![("symbol", symbol.to_string())],
    )
    .await?;
    Ok(raw)
}

/// The bodies of `pages`, a page holding one or several back to back.
///
/// # Errors
/// `Decode` for a page that is not JSON.
pub fn documents(pages: &[Bytes]) -> Result<Vec<Value>, SchwabError> {
    let mut bodies = Vec::new();
    for page in pages {
        for body in serde_json::Deserializer::from_slice(page).into_iter::<Value>() {
            bodies.push(body.map_err(|e| SchwabError::Decode(e.to_string()))?);
        }
    }
    Ok(bodies)
}

/// `GET /markets?markets=…&date=…`: per market, per product, its `Hours`.
/// `date` reaches today to a year ahead.
///
/// # Errors
/// A market [`MARKETS`] does not hold; the client's.
pub async fn markets(
    client: &SchwabClient,
    markets: &[&str],
    date: Option<&str>,
) -> Result<Value, SchwabError> {
    if markets.is_empty() || !markets.iter().all(|m| MARKETS.contains(m)) {
        return Err(SchwabError::Unsupported(format!(
            "schwab lists hours for {}",
            MARKETS.join(", ")
        )));
    }
    let mut query = vec![("markets", markets.join(","))];
    if let Some(date) = date {
        query.push(("date", date.to_string()));
    }
    client.get(&format!("{MARKET}/markets"), &query).await
}

/// `GET /markets/{market}?date=…`.
///
/// # Errors
/// A market [`MARKETS`] does not hold; the client's.
pub async fn market(
    client: &SchwabClient,
    market: &str,
    date: Option<&str>,
) -> Result<Value, SchwabError> {
    if !MARKETS.contains(&market) {
        return Err(SchwabError::Unsupported(format!(
            "schwab lists hours for {}",
            MARKETS.join(", ")
        )));
    }
    let query: Vec<(&str, String)> = date.map(|d| ("date", d.to_string())).into_iter().collect();
    client
        .get(&format!("{MARKET}/markets/{market}"), &query)
        .await
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::http::tests::client;

    fn first(raw: Result<Raw, SchwabError>) -> Result<Value, SchwabError> {
        Ok(documents(&raw?.pages)?.remove(0))
    }

    async fn answer(server: &MockServer, at: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn quotes_take_every_class_in_one_call_futures_included() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .and(query_param(
                "symbols",
                "AAPL,AAPL  251219C00200000,/ESZ26,$SPX",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "AAPL": {"assetMainType": "EQUITY", "quote": {"lastPrice": 190.5}},
                "/ESZ26": {"assetMainType": "FUTURE", "quote": {"lastPrice": 6000.25}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        let symbols = ["AAPL", "AAPL  251219C00200000", "/ESZ26", "$SPX"].map(String::from);
        let body = quotes(&client(&server), &symbols).await.unwrap();
        assert_eq!(body["/ESZ26"]["quote"]["lastPrice"], 6000.25);
        let many = vec!["X".to_string(); QUOTE_BATCH + 1];
        assert!(quotes(&client(&server), &many).await.is_err());
    }

    /// `fields` ride the batch and the one-symbol path, which refuses what it
    /// cannot carry before any HTTP.
    #[tokio::test]
    async fn quotes_take_fields_and_the_one_symbol_path() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .and(query_param("symbols", "SPY"))
            .and(query_param("fields", "quote,reference"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "SPY": {"quote": {"lastPrice": 500.0}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/AAPL/quotes"))
            .and(query_param("fields", "fundamental"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "AAPL": {"fundamental": {"peRatio": 30.1}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        let c = client(&server);
        let body = quotes_with(&c, &["SPY".into()], &["quote", "reference"])
            .await
            .unwrap();
        assert_eq!(body["SPY"]["quote"]["lastPrice"], 500.0);
        let one = quote(&c, "AAPL", &["fundamental"]).await.unwrap();
        assert_eq!(one["AAPL"]["fundamental"]["peRatio"], 30.1);
        assert!(quote(&c, "/ESZ26", &[]).await.is_err());
        assert!(quotes_with(&c, &["SPY".into()], &["greeks"]).await.is_err());
    }

    /// Every chain parameter rides the ask as named; an unknown one is
    /// refused before HTTP. Movers take each sort and frequency.
    #[tokio::test]
    async fn chains_take_every_parameter_and_movers_each_sort() {
        let server = MockServer::start().await;
        let mut chain = Mock::given(method("GET")).and(path("/marketdata/v1/chains"));
        let values: Vec<(&str, String)> = CHAIN_PARAMS
            .iter()
            .map(|name| (*name, format!("v-{name}")))
            .collect();
        for (name, value) in &values {
            chain = chain.and(query_param(*name, value.as_str()));
        }
        chain
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "SUCCESS"})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/movers/$SPX"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"screeners": []})))
            .expect((MOVER_SORTS.len() * MOVER_FREQUENCIES.len()) as u64)
            .mount(&server)
            .await;
        let c = client(&server);
        assert_eq!(
            first(chains_raw(&c, "AAPL", &values).await).unwrap()["status"],
            "SUCCESS"
        );
        assert!(first(chains_raw(&c, "AAPL", &[("greeks", "1".into())]).await).is_err());
        for sort in MOVER_SORTS {
            for frequency in MOVER_FREQUENCIES {
                first(movers_raw(&c, "$SPX", Some(sort), Some(frequency)).await).unwrap();
            }
        }
        assert!(first(movers_raw(&c, "$SPX", Some("NAME"), None).await).is_err());
        assert!(first(movers_raw(&c, "$SPX", None, Some(2)).await).is_err());
        server.verify().await;
    }

    #[tokio::test]
    async fn chains_and_expirations_ask_the_underlying() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/chains"))
            .and(query_param("symbol", "AAPL"))
            .and(query_param("fromDate", "2026-12-18"))
            .and(query_param("contractType", "CALL"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "symbol": "AAPL", "status": "SUCCESS", "callExpDateMap": {}, "putExpDateMap": {},
            })))
            .expect(1)
            .mount(&server)
            .await;
        answer(
            &server,
            "/marketdata/v1/expirationchain",
            json!({"expirationList": [{"expirationDate": "2026-12-18", "daysToExpiration": 78}]}),
        )
        .await;
        let c = client(&server);
        let chain = first(
            chains_raw(
                &c,
                "AAPL",
                &[
                    ("fromDate", "2026-12-18".into()),
                    ("contractType", "CALL".into()),
                ],
            )
            .await,
        )
        .unwrap();
        assert_eq!(chain["status"], "SUCCESS");
        let list = first(expirations_raw(&c, "AAPL").await).unwrap();
        assert_eq!(list["expirationList"][0]["daysToExpiration"], 78);
    }

    #[tokio::test]
    async fn movers_rank_one_listed_index() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/movers/$SPX"))
            .and(query_param("sort", "VOLUME"))
            .and(query_param("frequency", "5"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "screeners": [{"symbol": "AAPL", "description": "Apple", "last": 190.5,
                               "change": 1.2, "direction": "up", "totalVolume": 1000}],
            })))
            .expect(1)
            .mount(&server)
            .await;
        let c = client(&server);
        let body = first(movers_raw(&c, "$SPX", Some("VOLUME"), Some(5)).await).unwrap();
        assert_eq!(body["screeners"][0]["symbol"], "AAPL");
        assert!(first(movers_raw(&c, "$NDX", None, None).await).is_err());
    }

    #[tokio::test]
    async fn instruments_answer_each_projection_and_a_cusip() {
        let server = MockServer::start().await;
        for projection in [
            Projection::SymbolSearch,
            Projection::SymbolRegex,
            Projection::DescSearch,
            Projection::DescRegex,
            Projection::Search,
            Projection::Fundamental,
        ] {
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/instruments"))
                .and(query_param("symbol", "AAPL"))
                .and(query_param("projection", projection.word()))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "instruments": [{"symbol": "AAPL", "cusip": "037833100",
                                     "assetType": "EQUITY", "exchange": "NASDAQ"}],
                })))
                .expect(1)
                .mount(&server)
                .await;
        }
        answer(
            &server,
            "/marketdata/v1/instruments/037833100",
            json!({"symbol": "AAPL", "cusip": "037833100"}),
        )
        .await;
        let c = client(&server);
        for projection in [
            Projection::SymbolSearch,
            Projection::SymbolRegex,
            Projection::DescSearch,
            Projection::DescRegex,
            Projection::Search,
            Projection::Fundamental,
        ] {
            let body =
                first(instruments_raw(&c, SEARCH_FORMAT, &[("AAPL", projection)]).await).unwrap();
            assert_eq!(body["instruments"][0]["cusip"], "037833100");
        }
        assert_eq!(
            first(instrument_raw(&c, "037833100").await).unwrap()["symbol"],
            "AAPL"
        );
    }

    /// A cusip word that is not nine letters or digits is refused before
    /// any request: `../` would reach another Trader API path with the bearer.
    #[tokio::test]
    async fn a_cusip_that_is_not_nine_alphanumerics_sends_nothing() {
        let server = MockServer::start().await;
        let c = client(&server);
        for cusip in [
            "../../trader/v1/accounts/accountNumbers",
            "03783310?",
            "0378331000",
        ] {
            let err = instrument_raw(&c, cusip).await.unwrap_err();
            assert!(
                matches!(err, SchwabError::Unsupported(_)),
                "{cusip}: {err:?}"
            );
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn markets_list_hours_for_a_date() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/markets"))
            .and(query_param("markets", "equity,option"))
            .and(query_param("date", "2026-10-02"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "equity": {"EQ": {"isOpen": true}}, "option": {"EQO": {"isOpen": true}},
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/markets/future"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"future": {"ES": {"isOpen": true}}})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let c = client(&server);
        let both = markets(&c, &["equity", "option"], Some("2026-10-02"))
            .await
            .unwrap();
        assert_eq!(both["option"]["EQO"]["isOpen"], true);
        let one = market(&c, "future", None).await.unwrap();
        assert_eq!(one["future"]["ES"]["isOpen"], true);
        assert!(market(&c, "crypto", None).await.is_err());
        assert!(markets(&c, &[], None).await.is_err());
    }

    /// Each raw read keeps the vendor's bytes and one `request` entry per call,
    /// never the token; a refused reference call leaves the listing as it was.
    #[tokio::test]
    async fn the_raw_reads_keep_the_bodies_and_their_words() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/instruments"))
            .and(query_param("projection", "symbol-search"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"instruments": []}"#))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/movers/$SPX"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"screeners": []})))
            .mount(&server)
            .await;
        let c = client(&server);
        let mut raw = instruments_raw(&c, INSTRUMENT_FORMAT, &[("AAPL", Projection::SymbolSearch)])
            .await
            .unwrap();
        assert_eq!(raw.pages[0], r#"{"instruments": []}"#);
        assert_eq!(raw.request[0]["method"], "GET");
        assert_eq!(raw.request[0]["params"]["projection"], "symbol-search");
        assert!(reference_raw(&c, &mut raw, "AAPL").await.is_err());
        assert_eq!((raw.request.len(), raw.pages.len()), (1, 1));
        let moved = movers_raw(&c, "$SPX", None, None).await.unwrap();
        assert_eq!(moved.format, SCREENER_FORMAT);
        assert!(movers_raw(&c, "$NDX", None, None).await.is_err());
        let sent = format!("{:?}{}", raw.request, moved.request.len());
        for secret in ["test-access", "test-key", "test-secret", "Bearer"] {
            assert!(!sent.contains(secret), "{secret} in {sent}");
        }
        let joined = Bytes::from(format!("{}{}", r#"{"a":1}"#, r#"{"b":2}"#));
        assert_eq!(documents(&[joined]).unwrap().len(), 2);
        assert!(documents(&[Bytes::from("{")]).is_err());
    }
}
