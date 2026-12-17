//! The reads answered in the vendor's own JSON, one endpoint each (the
//! operationId of `docs.alpaca.markets/us/openapi/market-data-api.json` or
//! `trading-api.json` beside it); the caller shapes rows. Every page the vendor
//! hands out is followed, so a caller gets the whole answer or the error.

use bytes::Bytes;
use serde_json::Value;
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{BrokerageError, InstrumentClass};

use crate::{
    AlpacaClient, BARS_FORMAT, BARS_PER_PAGE, CRYPTO_PATH, OPTION_BARS_PATH,
    format_alpaca_timestamp,
};

/// [`Raw::format`] of [`AlpacaClient::news_raw`]: `{"news":[...]}` pages.
pub const NEWS_FORMAT: &str = "alpaca.news.v1";
/// [`Raw::format`] of [`AlpacaClient::auctions_raw`]: `{"auctions":{"SYM":[...]}}`
/// pages.
pub const STATISTICS_FORMAT: &str = "alpaca.statistics.v1";
/// [`Raw::format`] of [`AlpacaClient::movers_raw`] and
/// [`AlpacaClient::most_actives_raw`], one answer each.
pub const SCREENER_FORMAT: &str = "alpaca.screener.v1";
/// [`Raw::format`] of one asset or contract row.
pub const INSTRUMENT_FORMAT: &str = "alpaca.instrument.v1";
/// [`Raw::format`] of one chain read: every call's answer in order, back to back.
pub const CHAINS_FORMAT: &str = "alpaca.chains.v1";

/// What a Basic key is told when it asks the real-time feed, and (403, measured
/// 2026-10-18 on a paper key) what one is told on `opra` without the OPRA
/// agreement; either reads the delayed feed instead.
const NOT_PERMITTED: [&str; 2] = [
    "subscription does not permit",
    "OPRA agreement is not signed",
];

fn not_permitted(words: &str) -> bool {
    NOT_PERMITTED.iter().any(|w| words.contains(w))
}
/// The most symbols one [`AlpacaClient::snapshots`] asks: 100 for options
/// (`option_symbols`); `StockSnapshots` publishes no limit
/// (docs.alpaca.markets/us/openapi/market-data-api.json), so 100 there too.
pub const MAX_SNAPSHOT_SYMBOLS: usize = 100;
/// The most contracts one [`AlpacaClient::option_bars_raw`] asks: `OptionBars`'
/// `symbols` holds at most 100 (docs.alpaca.markets/reference/optionbars).
pub const MAX_OPTION_BARS_SYMBOLS: usize = 100;

/// `body[key]`, taken; `Null` where the body holds no such key (an index
/// would panic on a body that is not an object).
fn take(body: &mut Value, key: &str) -> Value {
    body.get_mut(key).map(Value::take).unwrap_or_default()
}

/// Every JSON value of `pages`, each entry of which may hold several back to back.
///
/// # Errors
/// A body that is not JSON.
pub fn answers(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    let mut values = Vec::new();
    for body in pages {
        for value in serde_json::Deserializer::from_slice(body).into_iter::<Value>() {
            values.push(value.map_err(|e| BrokerageError::Provider(format!("Alpaca body: {e}")))?);
        }
    }
    Ok(values)
}

/// The arrays under `key` (and under `symbol` inside it, for a symbol-keyed
/// answer) of `pages`, joined.
///
/// # Errors
/// As [`answers`].
pub fn rows_under(
    pages: &[Bytes],
    key: &str,
    symbol: Option<&str>,
) -> Result<Vec<Value>, BrokerageError> {
    let mut rows = Vec::new();
    for mut answer in answers(pages)? {
        let part = match symbol {
            Some(symbol) => take(&mut take(&mut answer, key), symbol),
            None => take(&mut answer, key),
        };
        if let Value::Array(part) = part {
            rows.extend(part);
        }
    }
    Ok(rows)
}

/// An option-chain ask's narrowing, each set field one vendor word: dates
/// `YYYY-MM-DD`, `right` `call`|`put`, strikes decimal text, `status`
/// `active`|`inactive`.
#[derive(Debug, Clone, Default)]
pub struct ChainFilter {
    pub expiry: Option<String>,
    pub expiry_from: Option<String>,
    pub expiry_to: Option<String>,
    pub right: Option<String>,
    pub strike_min: Option<String>,
    pub strike_max: Option<String>,
    pub status: Option<String>,
}

impl ChainFilter {
    /// The vendor's word for each set field.
    #[must_use]
    pub fn query(&self) -> Vec<(&'static str, &str)> {
        [
            ("expiration_date", &self.expiry),
            ("expiration_date_gte", &self.expiry_from),
            ("expiration_date_lte", &self.expiry_to),
            ("type", &self.right),
            ("strike_price_gte", &self.strike_min),
            ("strike_price_lte", &self.strike_max),
            ("status", &self.status),
        ]
        .into_iter()
        .filter_map(|(word, value)| Some((word, value.as_deref()?)))
        .collect()
    }
}

impl AlpacaClient {
    /// Every page of `url` with `query`, encoded, as sent.
    async fn read_raw(
        &self,
        format: &'static str,
        label: &str,
        url: &str,
        query: &[(&str, &str)],
    ) -> Result<Raw, BrokerageError> {
        let url = reqwest::Url::parse_with_params(url, query)
            .map_err(|e| BrokerageError::Provider(format!("{url}: {e}")))?;
        self.answered_raw(format, label, url.as_str()).await
    }

    /// One GET of `url` with `query`, encoded.
    async fn read(
        &self,
        label: &str,
        url: &str,
        query: &[(&str, &str)],
    ) -> Result<Value, BrokerageError> {
        let url = reqwest::Url::parse_with_params(url, query)
            .map_err(|e| BrokerageError::Provider(format!("{url}: {e}")))?;
        self.fetch_json(label, url.as_str()).await
    }

    /// Every page of `url`, the parts under `key` (and under `symbol` inside
    /// it, for a symbol-keyed answer) joined: arrays appended, maps merged.
    async fn pages(
        &self,
        label: &str,
        url: &str,
        query: &[(&str, &str)],
        key: &str,
        symbol: Option<&str>,
    ) -> Result<Value, BrokerageError> {
        let mut joined = Value::Null;
        let mut token: Option<String> = None;
        loop {
            let mut asked = query.to_vec();
            if let Some(token) = &token {
                asked.push(("page_token", token));
            }
            let mut body = self.read(label, url, &asked).await?;
            let part = match symbol {
                Some(symbol) => take(&mut take(&mut body, key), symbol),
                None => take(&mut body, key),
            };
            match (&mut joined, part) {
                (Value::Array(all), Value::Array(more)) => all.extend(more),
                (Value::Object(all), Value::Object(more)) => all.extend(more),
                (_, Value::Null) => {}
                (all, part) => *all = part,
            }
            match body["next_page_token"].as_str() {
                Some(next) if !next.is_empty() => token = Some(next.to_string()),
                _ => return Ok(joined),
            }
        }
    }

    /// `real` asked first, `delayed` when the key's subscription refuses it,
    /// answering which feed spoke.
    async fn fed(
        &self,
        label: &str,
        url: &str,
        query: &[(&str, &str)],
        (real, delayed): (&'static str, &'static str),
    ) -> Result<(&'static str, Value), BrokerageError> {
        let with = |feed| {
            let mut asked = query.to_vec();
            asked.push(("feed", feed));
            asked
        };
        match self.read(label, url, &with(real)).await {
            Err(BrokerageError::Provider(words)) if not_permitted(&words) => self
                .read(label, url, &with(delayed))
                .await
                .map(|body| (delayed, body)),
            answer => answer.map(|body| (real, body)),
        }
    }

    /// The snapshot — latest trade, latest quote, minute and daily bars — and
    /// the feed that answered: `StockSnapshotSingle` on `sip`, else
    /// `delayed_sip`; an option's or a pair's off [`snapshots`](Self::snapshots).
    /// `Null` where the vendor has none for the symbol.
    ///
    /// # Errors
    /// The vendor's refusal; [`BrokerageError::Provider`] for a class with no
    /// snapshot.
    pub async fn snapshot(
        &self,
        class: InstrumentClass,
        symbol: &str,
    ) -> Result<(&'static str, Value), BrokerageError> {
        if class == InstrumentClass::Equity {
            let url = format!("{}/v2/stocks/{symbol}/snapshot", self.data_url);
            return self.fed(symbol, &url, &[], ("sip", "delayed_sip")).await;
        }
        let (feed, mut map) = self.snapshots(class, &[symbol.to_string()]).await?;
        Ok((feed, take(&mut map, symbol)))
    }

    /// Every symbol's snapshot in one GET, keyed by symbol, and the feed that
    /// answered: `StockSnapshots` on `sip`, else `delayed_sip`;
    /// `OptionSnapshots` on `opra`, else `indicative`; `CryptoSnapshots`. Up
    /// to [`MAX_SNAPSHOT_SYMBOLS`] `symbols`, comma-joined.
    ///
    /// # Errors
    /// The vendor's refusal; [`BrokerageError::Provider`] for another class.
    pub async fn snapshots(
        &self,
        class: InstrumentClass,
        symbols: &[String],
    ) -> Result<(&'static str, Value), BrokerageError> {
        let joined = symbols.join(",");
        match class {
            // Keyed by symbol at the top level, no `snapshots` wrapper.
            InstrumentClass::Equity => {
                let url = format!("{}/v2/stocks/snapshots", self.data_url);
                self.fed(
                    &joined,
                    &url,
                    &[("symbols", &joined)],
                    ("sip", "delayed_sip"),
                )
                .await
            }
            InstrumentClass::Option => {
                let url = format!("{}/v1beta1/options/snapshots", self.data_url);
                let (feed, mut body) = self
                    .fed(
                        &joined,
                        &url,
                        &[("symbols", &joined)],
                        ("opra", "indicative"),
                    )
                    .await?;
                Ok((feed, take(&mut body, "snapshots")))
            }
            InstrumentClass::Crypto => {
                let url = format!("{}{CRYPTO_PATH}/snapshots", self.data_url);
                let mut body = self.read(&joined, &url, &[("symbols", &joined)]).await?;
                Ok(("us-1", take(&mut body, "snapshots")))
            }
            _ => Err(BrokerageError::Provider(format!("no {class:?} snapshots"))),
        }
    }

    /// Raw prints over `[start, end]` (RFC 3339), ascending: `OptionTrades`
    /// `{t, x, p, s, c}` or `CryptoTrades` `{t, p, s, i, tks}`. Equity prints
    /// are [`taji_plugin::vendor::brokerage::HistoricalData::fetch_trades`].
    ///
    /// # Errors
    /// The vendor's refusal; [`BrokerageError::Provider`] for another class.
    pub async fn trades_of(
        &self,
        class: InstrumentClass,
        symbol: &str,
        start: &str,
        end: &str,
    ) -> Result<Vec<Value>, BrokerageError> {
        let url = match class {
            InstrumentClass::Option => format!("{}/v1beta1/options/trades", self.data_url),
            InstrumentClass::Crypto => format!("{}{CRYPTO_PATH}/trades", self.data_url),
            _ => {
                return Err(BrokerageError::Provider(format!(
                    "no {class:?} trades here"
                )));
            }
        };
        self.ticks(&url, "trades", symbol, start, end, &[]).await
    }

    /// Historical quotes over `[start, end]` (RFC 3339): `StockQuotes`
    /// `{t, bx, bp, bs, ax, ap, as, c, z}` on `feed=sip`, never IEX, or
    /// `CryptoQuotes` `{t, bp, bs, ap, as}`. Every page, ascending; with a
    /// `tail`, one request for the newest `tail`, descending.
    ///
    /// # Errors
    /// The vendor's refusal; [`BrokerageError::Provider`] for another class.
    pub async fn quotes_of(
        &self,
        class: InstrumentClass,
        symbol: &str,
        start: &str,
        end: &str,
        tail: Option<usize>,
    ) -> Result<Vec<Value>, BrokerageError> {
        let (url, feed): (String, &[(&str, &str)]) = match class {
            InstrumentClass::Equity => (
                format!("{}/v2/stocks/quotes", self.data_url),
                &[("feed", "sip")],
            ),
            InstrumentClass::Crypto => (format!("{}{CRYPTO_PATH}/quotes", self.data_url), &[]),
            _ => {
                return Err(BrokerageError::Provider(format!(
                    "no {class:?} quotes here"
                )));
            }
        };
        let Some(tail) = tail else {
            return self.ticks(&url, "quotes", symbol, start, end, feed).await;
        };
        // 10,000 is the endpoint's largest `limit`.
        let limit = tail.min(10_000).to_string();
        let mut query = vec![
            ("symbols", symbol),
            ("start", start),
            ("end", end),
            ("limit", &limit),
            ("sort", "desc"),
        ];
        query.extend_from_slice(feed);
        let mut body = self.read(symbol, &url, &query).await?;
        Ok(match take(&mut take(&mut body, "quotes"), symbol) {
            Value::Array(rows) => rows,
            _ => Vec::new(),
        })
    }

    /// `StockAuctions` over `[start, end]` on `feed=sip`, never IEX, as sent: one
    /// `{d, o, c}` per session, `o` and `c` its opening and closing prints
    /// `{t, x, p, s, c}`. A session without an auction is absent.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn auctions_raw(
        &self,
        symbol: &str,
        start: &str,
        end: &str,
    ) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v2/stocks/auctions", self.data_url);
        let query = [
            ("symbols", symbol),
            ("start", start),
            ("end", end),
            ("limit", "10000"),
            ("sort", "asc"),
            ("feed", "sip"),
        ];
        self.read_raw(STATISTICS_FORMAT, symbol, &url, &query).await
    }

    /// Every page of one symbol's ticks under `key`, ascending.
    async fn ticks(
        &self,
        url: &str,
        key: &str,
        symbol: &str,
        start: &str,
        end: &str,
        extra: &[(&str, &str)],
    ) -> Result<Vec<Value>, BrokerageError> {
        let mut query = vec![
            ("symbols", symbol),
            ("start", start),
            ("end", end),
            ("limit", "10000"),
            ("sort", "asc"),
        ];
        query.extend_from_slice(extra);
        let rows = self.pages(symbol, url, &query, key, Some(symbol)).await?;
        Ok(match rows {
            Value::Array(rows) => rows,
            _ => Vec::new(),
        })
    }

    /// `News` for one symbol (every symbol's where `None`, the market's feed)
    /// over `[start, end]`, ascending, every page as sent, each story with its
    /// `content` (the vendor sends none without `include_content`).
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn news_raw(
        &self,
        symbol: Option<&str>,
        start: &str,
        end: &str,
    ) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v1beta1/news", self.data_url);
        let mut query = vec![
            ("start", start),
            ("end", end),
            ("limit", "50"),
            ("sort", "asc"),
            ("include_content", "true"),
        ];
        query.extend(symbol.map(|symbol| ("symbols", symbol)));
        let label = symbol.unwrap_or("news");
        self.read_raw(NEWS_FORMAT, label, &url, &query).await
    }

    /// `Movers` for `market` (`stocks` or `crypto`), as sent: `{gainers, losers,
    /// last_updated, market_type}`, `top` of each (the vendor caps it at 50).
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn movers_raw(&self, market: &str, top: usize) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v1beta1/screener/{market}/movers", self.data_url);
        let top = top.min(50).to_string();
        self.read_raw(SCREENER_FORMAT, market, &url, &[("top", &top)])
            .await
    }

    /// `MostActives` ranked `by` `volume` or `trades`, as sent: `{most_actives,
    /// last_updated}`, `top` (the vendor caps it at 100).
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn most_actives_raw(&self, top: usize, by: &str) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v1beta1/screener/stocks/most-actives", self.data_url);
        let top = top.min(100).to_string();
        let query = [("top", top.as_str()), ("by", by)];
        self.read_raw(SCREENER_FORMAT, "most_actives", &url, &query)
            .await
    }

    /// `get-option-contract-symbol_or_id` on the key's trading host: the one
    /// contract `symbol` (an OCC symbol), its whole row as sent.
    ///
    /// # Errors
    /// The vendor's refusal; a symbol it lists none for is its 404.
    pub async fn option_contract_raw(&self, symbol: &str) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v2/options/contracts/{symbol}", self.trading_url);
        self.answered_raw(INSTRUMENT_FORMAT, symbol, &url).await
    }

    /// [`get_asset`](Self::get_asset)'s row as sent.
    ///
    /// # Errors
    /// `Unsupported` for an item Alpaca names no symbol for, else the vendor's
    /// refusal.
    pub async fn asset_raw(
        &self,
        item: &taji_plugin::vendor::brokerage::Subject,
    ) -> Result<Raw, BrokerageError> {
        let symbol = &crate::spelled(item)?;
        let url = format!(
            "{}/v2/assets/{}",
            self.trading_url,
            symbol.replace('/', "%2F")
        );
        self.answered_raw(INSTRUMENT_FORMAT, symbol, &url).await
    }

    /// `CryptoLatestOrderbooks` on `us-1`, like every crypto read, keyed by pair:
    /// `{t, b, a}`, each side best first.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn latest_orderbooks(&self, symbols: &[String]) -> Result<Value, BrokerageError> {
        let (url, joined) = (
            format!("{}/v1beta3/crypto/us-1/latest/orderbooks", self.data_url),
            symbols.join(","),
        );
        let mut body = self.read(&joined, &url, &[("symbols", &joined)]).await?;
        Ok(take(&mut body, "orderbooks"))
    }

    /// `real`'s pages as sent, `delayed`'s when the key's subscription refuses it,
    /// and which feed spoke.
    async fn fed_raw(
        &self,
        label: &str,
        url: &str,
        query: &[(&str, &str)],
        (real, delayed): (&'static str, &'static str),
    ) -> Result<(&'static str, Raw), BrokerageError> {
        let with = |feed| {
            let mut asked = query.to_vec();
            asked.push(("feed", feed));
            asked
        };
        match self.read_raw(CHAINS_FORMAT, label, url, &with(real)).await {
            Err(BrokerageError::Provider(words)) if not_permitted(&words) => self
                .read_raw(CHAINS_FORMAT, label, url, &with(delayed))
                .await
                .map(|raw| (delayed, raw)),
            answer => answer.map(|raw| (real, raw)),
        }
    }

    /// `StockSnapshotSingle` as sent, for a chain's spot: on `sip`, else `delayed_sip`.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn chain_spot_raw(&self, symbol: &str) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v2/stocks/{symbol}/snapshot", self.data_url);
        let (_, raw) = self
            .fed_raw(symbol, &url, &[], ("sip", "delayed_sip"))
            .await?;
        Ok(raw)
    }

    /// `get-options-contracts` on the key's trading host as sent: every active
    /// contract on `underlying` inside `filter` or, with no expiry in it, the
    /// vendor's default window (through the next weekend); under `option_contracts`.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn option_contracts_raw(
        &self,
        underlying: &str,
        filter: &ChainFilter,
    ) -> Result<Raw, BrokerageError> {
        let url = format!("{}/v2/options/contracts", self.trading_url);
        let mut query = vec![("underlying_symbols", underlying), ("limit", "10000")];
        query.extend(filter.query());
        self.read_raw(CHAINS_FORMAT, underlying, &url, &query).await
    }

    /// `OptionChain`'s pages as sent: every contract's snapshot on `underlying` inside
    /// `filter`, keyed by its OCC symbol, on `opra` else `indicative`, and the feed
    /// that answered.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn option_chain_raw(
        &self,
        underlying: &str,
        filter: &ChainFilter,
    ) -> Result<(&'static str, Raw), BrokerageError> {
        let url = format!("{}/v1beta1/options/snapshots/{underlying}", self.data_url);
        let mut query = vec![("limit", "1000")];
        query.extend(filter.query());
        self.fed_raw(underlying, &url, &query, ("opra", "indicative"))
            .await
    }

    /// `OptionBars` daily bars of `contracts` (OCC symbols, at most
    /// [`MAX_OPTION_BARS_SYMBOLS`]) over `[start, end]` UTC seconds as sent:
    /// `{"bars":{"OCC":[...]}}` pages, a contract with no bar in the window
    /// absent. A Basic key's `end` inside the last 15 minutes is 403.
    ///
    /// # Errors
    /// `Unsupported` for more contracts than one call holds, else the vendor's refusal.
    pub async fn option_bars_raw(
        &self,
        contracts: &[String],
        start: i64,
        end: i64,
    ) -> Result<Raw, BrokerageError> {
        if contracts.len() > MAX_OPTION_BARS_SYMBOLS {
            return Err(BrokerageError::Unsupported(format!(
                "{} option contracts in one OptionBars call, at most {MAX_OPTION_BARS_SYMBOLS}",
                contracts.len()
            )));
        }
        let url = format!("{}{OPTION_BARS_PATH}", self.data_url);
        let (symbols, start, end) = (
            contracts.join(","),
            format_alpaca_timestamp(start),
            format_alpaca_timestamp(end),
        );
        let limit = BARS_PER_PAGE.to_string();
        let query = [
            ("symbols", symbols.as_str()),
            ("timeframe", "1Day"),
            ("start", &start),
            ("end", &end),
            ("limit", &limit),
            ("sort", "asc"),
        ];
        let label = format!("{} option contracts", contracts.len());
        self.read_raw(BARS_FORMAT, &label, &url, &query).await
    }

    /// `Calendar` for NYSE over `[start, end]` (`YYYY-MM-DD`, inclusive): one
    /// row per trading day, `{date, pre_start, pre_end, core_start, core_end,
    /// post_start, post_end, settlement_date}` in New York's offset.
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn calendar(&self, start: &str, end: &str) -> Result<Vec<Value>, BrokerageError> {
        let url = format!("{}/v3/calendar/NYSE", self.trading_url);
        let mut body = self
            .read("calendar", &url, &[("start", start), ("end", end)])
            .await?;
        Ok(match take(&mut body, "calendar") {
            Value::Array(days) => days,
            _ => Vec::new(),
        })
    }
}

#[cfg(test)]
mod not_permitted_tests {
    /// Both refusals of the real-time feed read the delayed one; any other
    /// refusal stays a refusal.
    #[test]
    fn an_unsigned_opra_agreement_reads_the_delayed_feed() {
        assert!(super::not_permitted(
            "Alpaca unexpected 403 Forbidden for SPY: {\"message\":\"OPRA agreement is not signed\"}"
        ));
        assert!(super::not_permitted(
            "subscription does not permit querying recent SIP data"
        ));
        assert!(!super::not_permitted(
            "Alpaca unexpected 403 Forbidden: forbidden"
        ));
    }
}
