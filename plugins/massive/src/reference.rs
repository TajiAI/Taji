//! Massive's reference reads: a dated future's settlements, a future's or an
//! option's statistics now, corporate actions, news, fundamentals, Benzinga
//! earnings and the market snapshots a screener reads. Each row is the
//! vendor's own object plus `ts_utc`; every path and parameter is
//! `api.massive.com/openapi`'s (read 2026-09-29).

use bytes::Bytes;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{BrokerageError, InstrumentClass, Subject};

use crate::products::{class_of, date, day, ns, path_ticker, rfc3339, stamped, unserved};
use crate::{
    CORPORATE_ACTIONS_FORMAT, EARNINGS_FORMAT, FUNDAMENTALS_FORMAT, IPOS_FORMAT, LIMIT,
    MassiveClient, NEWS_FORMAT, SCREENER_FORMAT, STATISTICS_FORMAT, WINDOWS, docs, raw_of, results,
    take, unlisted,
};

/// The `fundamentals` kinds, each one statement or series.
pub const KINDS: [&str; 7] = [
    "income",
    "balance",
    "cash_flow",
    "ratios",
    "short_interest",
    "short_volume",
    "float",
];

/// Ten years of sessions, one window.
const SESSION_WIDTH: i64 = 3_653 * 86_400;

impl MassiveClient {
    /// A dated future's sessions over `[from, to)` off its `1session`
    /// aggregates as the vendor sent them, each carrying `settlement_price`
    /// ([`settlement_rows`] reads them).
    ///
    /// # Errors
    /// Not a dated future, a span past [`WINDOWS`], or the vendor's refusal.
    pub async fn settlements_raw(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
    ) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Future {
            return Err(unserved("statistics history", class));
        }
        let t = path_ticker(item)?;
        let windows = (to - from + SESSION_WIDTH - 1) / SESSION_WIDTH;
        if windows > WINDOWS {
            return Err(BrokerageError::Unsupported(format!(
                "massive: {item} sessions over {windows} windows, {WINDOWS} at most"
            )));
        }
        let ns = |secs: i64| (i128::from(secs) * 1_000_000_000).to_string();
        let mut raw = raw_of(STATISTICS_FORMAT);
        let mut start = from;
        while start < to {
            let end = (start + SESSION_WIDTH).min(to);
            // A session candle opens before the date it settles on, a Tuesday's
            // after a Monday holiday before the weekend.
            let query = [
                ("resolution", "1session".to_string()),
                ("window_start.gte", ns(start - 3 * 86_400)),
                ("window_start.lt", ns(end)),
                ("sort", "window_start.asc".to_string()),
                ("limit", LIMIT.to_string()),
            ];
            let url = self.url(&format!("/futures/v1/aggs/{t}"), &query)?;
            self.pages_into(&mut raw, &url).await?;
            start = end;
        }
        Ok(raw)
    }

    /// An equity's option open interest, summed over its whole chain per
    /// session, calls and puts apart, over `[from, to)` as the vendor sent it
    /// ([`open_interest_rows`] reads it).
    ///
    /// # Errors
    /// Not an equity, or the vendor's refusal (Options Advanced only).
    pub async fn open_interest_raw(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
    ) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Equity {
            return Err(unserved("open interest", class));
        }
        let query = [
            ("underlying_ticker", path_ticker(item)?),
            ("date.gte", date(from)?),
            ("date.lte", date(to - 1)?),
            ("sort", "date.asc".to_string()),
            ("limit", "50000".to_string()),
        ];
        let mut raw = raw_of(STATISTICS_FORMAT);
        let url = self.url("/options/v1/open-interest/underlying", &query)?;
        self.pages_into(&mut raw, &url).await?;
        Ok(raw)
    }

    /// An equity's dividends (by ex-date), splits (by execution date)
    /// and ticker changes over `[from, to)` as the vendor sent them
    /// ([`action_rows`] reads them): every dividend page, every split page, then
    /// the ticker events, none where the ticker has none (its 404 is in `request`).
    ///
    /// # Errors
    /// Not an equity, or the vendor's refusal.
    pub async fn corporate_actions_raw(
        &self,
        item: &Subject,
        from: i64,
        to: i64,
    ) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Equity {
            return Err(unserved("corporate actions", class));
        }
        let t = path_ticker(item)?;
        let (first, last) = (date(from)?, date(to - 1)?);
        let mut raw = raw_of(CORPORATE_ACTIONS_FORMAT);
        for (path, (gte, lte)) in [
            (
                "/stocks/v1/dividends",
                ("ex_dividend_date.gte", "ex_dividend_date.lte"),
            ),
            (
                "/stocks/v1/splits",
                ("execution_date.gte", "execution_date.lte"),
            ),
        ] {
            let query = [
                ("ticker", t.clone()),
                (gte, first.clone()),
                (lte, last.clone()),
                ("limit", "5000".to_string()),
            ];
            self.pages_into(&mut raw, &self.url(path, &query)?).await?;
        }
        let url = self.url(
            &format!("/vX/reference/tickers/{t}/events"),
            &[("types", "ticker_change".to_string())],
        )?;
        // A ticker with no events answers 404 NOT_FOUND, which is no rows.
        match self.reference_into(&mut raw, &url).await {
            Ok(_) => Ok(raw),
            Err(e) if unlisted(&e) => Ok(raw),
            Err(e) => Err(e),
        }
    }

    /// Every offering listing in `[from, to)` as the vendor sent it
    /// ([`ipo_rows`] reads it).
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn ipos_raw(&self, from: i64, to: i64) -> Result<Raw, BrokerageError> {
        let query = [
            ("listing_date.gte", date(from)?),
            ("listing_date.lte", date(to - 1)?),
            ("sort", "listing_date".to_string()),
            ("order", "asc".to_string()),
            ("limit", "1000".to_string()),
        ];
        let mut raw = raw_of(IPOS_FORMAT);
        self.pages_into(&mut raw, &self.url("/vX/reference/ipos", &query)?)
            .await?;
        Ok(raw)
    }

    /// Every story tagged `item` (every story where `None`, the market's
    /// feed) published in `[from, to)` as the vendor sent it ([`news_rows`] reads
    /// it).
    ///
    /// # Errors
    /// The vendor's refusal.
    pub async fn news_raw(
        &self,
        item: Option<&Subject>,
        from: i64,
        to: i64,
    ) -> Result<Raw, BrokerageError> {
        let mut query = vec![
            ("published_utc.gte", instant(from)?),
            ("published_utc.lt", instant(to)?),
            ("order", "asc".to_string()),
            ("sort", "published_utc".to_string()),
            ("limit", "1000".to_string()),
        ];
        if let Some(item) = item {
            query.push(("ticker", path_ticker(item)?));
        }
        let mut raw = raw_of(NEWS_FORMAT);
        self.pages_into(&mut raw, &self.url("/v2/reference/news", &query)?)
            .await?;
        Ok(raw)
    }

    /// One of [`KINDS`] for an equity, every row the vendor holds, each
    /// stamped at its own date (a statement's `period_end`).
    ///
    /// # Errors
    /// Not an equity or a kind, or the vendor's refusal.
    pub async fn fundamentals(
        &self,
        item: &Subject,
        kind: &str,
    ) -> Result<Vec<Value>, BrokerageError> {
        fundamental_rows(&self.fundamentals_raw(item, kind).await?.pages, kind)
    }

    /// [`fundamentals`](Self::fundamentals)' pages as the vendor sent them.
    ///
    /// # Errors
    /// As [`fundamentals`](Self::fundamentals).
    pub async fn fundamentals_raw(
        &self,
        item: &Subject,
        kind: &str,
    ) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Equity {
            return Err(unserved("fundamentals", class));
        }
        let (path, ticker, limit, _) = statement(kind)?;
        let query = [(ticker, path_ticker(item)?), ("limit", limit.to_string())];
        let mut raw = raw_of(FUNDAMENTALS_FORMAT);
        self.pages_into(&mut raw, &self.url(path, &query)?).await?;
        Ok(raw)
    }

    /// Benzinga's earnings rows for an equity as the vendor sent them
    /// ([`earning_rows`] reads them): the $99 add-on, whose absence is the plan's
    /// 403.
    ///
    /// # Errors
    /// Not an equity, or the vendor's refusal.
    pub async fn earnings_raw(&self, item: &Subject) -> Result<Raw, BrokerageError> {
        let class = class_of(item)?;
        if class != InstrumentClass::Equity {
            return Err(unserved("earnings", class));
        }
        let query = [("ticker", path_ticker(item)?), ("limit", LIMIT.to_string())];
        let mut raw = raw_of(EARNINGS_FORMAT);
        self.pages_into(&mut raw, &self.url("/benzinga/v1/earnings", &query)?)
            .await?;
        Ok(raw)
    }

    /// One of `SCANS` (`taji_brokerage::reference`) for `class` as the vendor sent it
    /// ([`screener_rows`] reads it): an equity's or a pair's gainers, losers or
    /// every ticker, one GET each; every index or every future contract, paged
    /// under the page cap.
    ///
    /// # Errors
    /// A scan the class has none of, a result past the page cap, or the
    /// vendor's refusal.
    pub async fn screener_raw(
        &self,
        class: InstrumentClass,
        scan: &str,
    ) -> Result<Raw, BrokerageError> {
        let mut raw = raw_of(SCREENER_FORMAT);
        let market = match class {
            InstrumentClass::Equity => "us/markets/stocks",
            InstrumentClass::Crypto => "global/markets/crypto",
            InstrumentClass::Index if scan == "all" => {
                let url = self.url("/v3/snapshot/indices", &[("limit", "250".to_string())])?;
                self.pages_into(&mut raw, &url).await?;
                return Ok(raw);
            }
            InstrumentClass::Future if scan == "all" => {
                let url = self.url("/futures/v1/snapshot", &[("limit", LIMIT.to_string())])?;
                self.pages_into(&mut raw, &url).await?;
                return Ok(raw);
            }
            _ => return Err(unserved(&format!("{scan} screener"), class)),
        };
        let leaf = match scan {
            "gainers" | "losers" => scan,
            "all" => "tickers",
            _ => return Err(unserved(&format!("{scan} screener"), class)),
        };
        let url = self.url(&format!("/v2/snapshot/locale/{market}/{leaf}"), &[])?;
        self.fetch(&mut raw, &url).await?;
        Ok(raw)
    }
}

/// A fundamentals `kind`'s path, ticker word, page limit and date key.
fn statement(
    kind: &str,
) -> Result<(&'static str, &'static str, u32, &'static str), BrokerageError> {
    Ok(match kind {
        "income" => (
            "/stocks/financials/v1/income-statements",
            "tickers",
            LIMIT,
            "period_end",
        ),
        "balance" => (
            "/stocks/financials/v1/balance-sheets",
            "tickers",
            LIMIT,
            "period_end",
        ),
        "cash_flow" => (
            "/stocks/financials/v1/cash-flow-statements",
            "tickers",
            LIMIT,
            "period_end",
        ),
        "ratios" => ("/stocks/financials/v1/ratios", "ticker", LIMIT, "date"),
        "short_interest" => (
            "/stocks/v1/short-interest",
            "ticker",
            LIMIT,
            "settlement_date",
        ),
        "short_volume" => ("/stocks/v1/short-volume", "ticker", LIMIT, "date"),
        "float" => ("/stocks/vX/float", "ticker", 5_000, "effective_date"),
        other => {
            return Err(BrokerageError::Unsupported(format!(
                "massive has no {other} fundamentals"
            )));
        }
    })
}

/// The sessions of `pages` ([`MassiveClient::settlements_raw`]'s) inside `[from, to)`.
///
/// # Errors
/// A body that is not JSON.
pub fn settlement_rows(pages: &[Bytes], from: i64, to: i64) -> Result<Vec<Value>, BrokerageError> {
    Ok(inside(
        stamped(results(pages)?, |row| day(&row["session_end_date"])),
        from,
        to,
    ))
}

/// The sessions of `pages` ([`MassiveClient::open_interest_raw`]'s) inside
/// `[from, to)`, each at its `date`'s UTC midnight.
///
/// # Errors
/// A body that is not JSON.
pub fn open_interest_rows(
    pages: &[Bytes],
    from: i64,
    to: i64,
) -> Result<Vec<Value>, BrokerageError> {
    Ok(inside(
        stamped(results(pages)?, |row| day(&row["date"])),
        from,
        to,
    ))
}

/// The dividends, splits and ticker changes of `pages`
/// ([`MassiveClient::corporate_actions_raw`]'s) inside `[from, to)`, ascending. A
/// dividend is the row that has an `ex_dividend_date`, a split any other; the
/// ticker events are the one answer whose `results` is an object.
///
/// # Errors
/// A body that is not JSON.
pub fn action_rows(pages: &[Bytes], from: i64, to: i64) -> Result<Vec<Value>, BrokerageError> {
    let mut rows = Vec::new();
    for mut doc in docs(pages)? {
        match take(&mut doc, "results") {
            Value::Array(found) => {
                for row in found {
                    let (kind, word) = if row.get("ex_dividend_date").is_some() {
                        ("dividend", "ex_dividend_date")
                    } else {
                        ("split", "execution_date")
                    };
                    rows.extend(kinded(vec![row], kind, |row| day(&row[word])));
                }
            }
            Value::Object(mut results) => {
                if let Some(Value::Array(events)) = results.remove("events") {
                    rows.extend(kinded(events, "ticker_change", |row| day(&row["date"])));
                }
            }
            _ => {}
        }
    }
    let mut rows = inside(rows, from, to);
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    Ok(rows)
}

/// The stories of `pages` ([`MassiveClient::news_raw`]'s).
///
/// # Errors
/// A body that is not JSON.
pub fn news_rows(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    Ok(stamped(results(pages)?, |row| {
        rfc3339(&row["published_utc"])
    }))
}

/// The offerings of `pages` ([`MassiveClient::ipos_raw`]'s) listed inside
/// `[from, to)`, ascending.
///
/// # Errors
/// A body that is not JSON.
pub fn ipo_rows(pages: &[Bytes], from: i64, to: i64) -> Result<Vec<Value>, BrokerageError> {
    Ok(inside(
        stamped(results(pages)?, |row| day(&row["listing_date"])),
        from,
        to,
    ))
}

/// The `kind` rows of `pages` ([`MassiveClient::fundamentals_raw`]'s).
///
/// # Errors
/// Not a kind, or a body that is not JSON.
pub fn fundamental_rows(pages: &[Bytes], kind: &str) -> Result<Vec<Value>, BrokerageError> {
    let stamp = statement(kind)?.3;
    Ok(kinded(results(pages)?, kind, |row| day(&row[stamp])))
}

/// The earnings rows of `pages` ([`MassiveClient::earnings_raw`]'s).
///
/// # Errors
/// A body that is not JSON.
pub fn earning_rows(pages: &[Bytes]) -> Result<Vec<Value>, BrokerageError> {
    Ok(stamped(results(pages)?, |row| day(&row["date"])))
}

/// The tickers of `pages` ([`MassiveClient::screener_raw`]'s) of `class`: an
/// index's or a future's paged `results`, else the snapshot's `tickers`.
///
/// # Errors
/// A body that is not JSON.
pub fn screener_rows(
    pages: &[Bytes],
    class: InstrumentClass,
) -> Result<Vec<Value>, BrokerageError> {
    Ok(match class {
        InstrumentClass::Index => stamped(results(pages)?, |row| ns(&row["last_updated"])),
        InstrumentClass::Future => stamped(results(pages)?, |row| {
            ns(&row["last_trade"]["last_updated"])
                .or_else(|| ns(&row["last_quote"]["last_updated"]))
        }),
        _ => {
            let tickers = match docs(pages)?
                .into_iter()
                .next()
                .map(|mut doc| take(&mut doc, "tickers"))
            {
                Some(Value::Array(rows)) => rows,
                _ => Vec::new(),
            };
            stamped(tickers, |row| ns(&row["updated"]))
        }
    })
}

/// `rows` each with `kind` and `ts_utc` off `at`.
fn kinded(rows: Vec<Value>, kind: &str, at: impl Fn(&Value) -> Option<i64>) -> Vec<Value> {
    stamped(rows, at)
        .into_iter()
        .map(|mut row| {
            if let Some(fields) = row.as_object_mut() {
                fields.insert("kind".into(), kind.into());
            }
            row
        })
        .collect()
}

/// The rows stamped inside `[from, to)`.
fn inside(rows: Vec<Value>, from: i64, to: i64) -> Vec<Value> {
    rows.into_iter()
        .filter(|row| {
            row["ts_utc"]
                .as_i64()
                .is_some_and(|ts| (from..to).contains(&ts))
        })
        .collect()
}

/// UTC seconds as the RFC 3339 instant `published_utc` takes.
fn instant(secs: i64) -> Result<String, BrokerageError> {
    DateTime::<Utc>::from_timestamp(secs, 0)
        .map(|at| at.to_rfc3339_opts(SecondsFormat::Secs, true))
        .ok_or_else(|| BrokerageError::Provider(format!("{secs} is not UTC seconds")))
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use serde_json::json;
    use wiremock::matchers::{path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::products::statistics_row;

    /// 2024-01-02 00:00 UTC.
    const JAN_2: i64 = 1_704_153_600;
    const DAY: i64 = 86_400;

    use crate::tests::client;

    fn ok(body: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(body)
    }

    /// From Tuesday 2024-01-16, after the Monday holiday: its session opened
    /// before the Monday, so the look-back reaches past it.
    #[tokio::test]
    async fn a_futures_settlements_are_its_session_aggregates() {
        let tuesday = JAN_2 + 14 * DAY;
        let server = MockServer::start().await;
        Mock::given(path("/futures/v1/aggs/ESZ6"))
            .and(query_param("resolution", "1session"))
            .and(query_param(
                "window_start.gte",
                ((tuesday - 3 * DAY) * 1_000_000_000).to_string(),
            ))
            .and(query_param("sort", "window_start.asc"))
            .respond_with(ok(json!({"results": [
                {"session_end_date": "2024-01-12", "settlement_price": 4_800.0},
                {"session_end_date": "2024-01-16", "settlement_price": 4_810.25},
            ]})))
            .mount(&server)
            .await;
        let client = client(&server);
        let rows = settlement_rows(
            &client
                .settlements_raw(&it("future:ESZ26"), tuesday, tuesday + DAY)
                .await
                .expect("sessions")
                .pages,
            tuesday,
            tuesday + DAY,
        )
        .expect("sessions");
        assert_eq!(rows.len(), 1, "the session before from is cut: {rows:?}");
        assert_eq!(
            (
                rows[0]["ts_utc"].clone(),
                rows[0]["settlement_price"].clone()
            ),
            (json!(tuesday), json!(4_810.25))
        );
        assert!(matches!(
            client
                .settlements_raw(&it("equity:AAPL"), JAN_2, JAN_2 + DAY)
                .await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    /// The docs' `/options/v1/open-interest/underlying` example, and a Basic
    /// key's refusal of it.
    #[tokio::test]
    async fn an_equitys_open_interest_is_its_chains_sessions() {
        let server = MockServer::start().await;
        Mock::given(path("/options/v1/open-interest/underlying"))
            .and(query_param("underlying_ticker", "SPY"))
            .and(query_param("date.gte", "2026-01-23"))
            .and(query_param("date.lte", "2026-01-23"))
            .and(query_param("sort", "date.asc"))
            .respond_with(ok(json!({"request_id": "0a9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d",
                "results": [{"date": "2026-01-23", "open_interest": 20_987_654,
                    "open_interest_calls": 8_765_432, "open_interest_puts": 12_222_222,
                    "underlying_ticker": "SPY"}],
                "status": "OK"})))
            .mount(&server)
            .await;
        Mock::given(path("/options/v1/open-interest/underlying"))
            .and(query_param("underlying_ticker", "QQQ"))
            .respond_with(ResponseTemplate::new(403).set_body_json(
                json!({"status": "NOT_AUTHORIZED", "message": "You are not entitled to this data."}),
            ))
            .mount(&server)
            .await;
        let client = client(&server);
        let (from, to) = (1_769_126_400, 1_769_126_400 + DAY);
        let raw = client
            .open_interest_raw(&it("equity:SPY"), from, to)
            .await
            .expect("open interest");
        let rows = open_interest_rows(&raw.pages, from, to).expect("open interest");
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (
                rows[0]["ts_utc"].clone(),
                rows[0]["open_interest_calls"].clone()
            ),
            (json!(from), json!(8_765_432))
        );
        let refused = client
            .open_interest_raw(&it("equity:QQQ"), from, to)
            .await
            .expect_err("Basic");
        assert!(matches!(
            crate::source::error(refused),
            taji_plugin::vendor::VendorError::PlanRefused(words)
                if words == "massive: You are not entitled to this data."
        ));
        assert!(matches!(
            client
                .open_interest_raw(&it("future:ESZ26"), from, to)
                .await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    #[tokio::test]
    async fn statistics_now_are_a_contracts_snapshot() {
        let server = MockServer::start().await;
        Mock::given(path("/v3/snapshot/options/SPY/O:SPY251219C00650000"))
            .respond_with(ok(json!({"results": {"open_interest": 1_234, "last_quote": {"last_updated": JAN_2 * 1_000_000_000}}})))
            .mount(&server)
            .await;
        let client = client(&server);
        let item = it("option:SPY251219C00650000");
        let row = statistics_row(
            &client
                .statistics_raw(&item)
                .await
                .expect("a snapshot")
                .pages,
            &item,
        )
        .expect("a snapshot");
        assert_eq!(
            (row["open_interest"].clone(), row["ts_utc"].clone()),
            (json!(1_234), json!(JAN_2))
        );
        assert!(matches!(
            client.statistics_raw(&it("equity:AAPL")).await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    #[tokio::test]
    async fn corporate_actions_are_three_reads_each_kinded() {
        let server = MockServer::start().await;
        Mock::given(path("/stocks/v1/dividends"))
            .and(query_param("ticker", "AAPL"))
            .and(query_param("ex_dividend_date.gte", "2024-01-02"))
            .and(query_param("ex_dividend_date.lte", "2024-01-31"))
            .respond_with(ok(
                json!({"results": [{"ex_dividend_date": "2024-01-10", "cash_amount": 0.24}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/stocks/v1/splits"))
            .and(query_param("execution_date.gte", "2024-01-02"))
            .respond_with(ok(
                json!({"results": [{"execution_date": "2024-01-05", "split_from": 1, "split_to": 4}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/vX/reference/tickers/AAPL/events"))
            .and(query_param("types", "ticker_change"))
            .respond_with(ok(json!({"results": {"events": [
                {"date": "2024-01-20", "type": "ticker_change", "ticker_change": {"ticker": "AAPL"}},
                {"date": "2012-05-18", "type": "ticker_change", "ticker_change": {"ticker": "OLD"}},
            ]}})))
            .mount(&server)
            .await;
        let client = client(&server);
        let rows = action_rows(
            &client
                .corporate_actions_raw(&it("equity:AAPL"), JAN_2, JAN_2 + 30 * DAY)
                .await
                .expect("actions")
                .pages,
            JAN_2,
            JAN_2 + 30 * DAY,
        )
        .expect("actions");
        let kinds: Vec<&str> = rows.iter().filter_map(|row| row["kind"].as_str()).collect();
        assert_eq!(kinds, ["split", "dividend", "ticker_change"], "{rows:?}");
        assert!(
            client
                .corporate_actions_raw(&it("crypto:BTC/USD"), JAN_2, JAN_2 + DAY)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_ticker_with_no_events_still_has_its_dividends_and_splits() {
        let server = MockServer::start().await;
        Mock::given(path("/stocks/v1/dividends"))
            .respond_with(ok(
                json!({"results": [{"ex_dividend_date": "2024-01-10", "cash_amount": 0.24}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/stocks/v1/splits"))
            .respond_with(ok(
                json!({"results": [{"execution_date": "2024-01-05", "split_from": 1, "split_to": 4}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/vX/reference/tickers/ZZZZ/events"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "status": "NOT_FOUND", "request_id": "r", "message": "No events found for given ID"
            })))
            .mount(&server)
            .await;
        Mock::given(path("/vX/reference/tickers/BAD/events"))
            .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
            .mount(&server)
            .await;
        let client = client(&server);
        let rows = action_rows(
            &client
                .corporate_actions_raw(&it("equity:ZZZZ"), JAN_2, JAN_2 + 30 * DAY)
                .await
                .expect("actions")
                .pages,
            JAN_2,
            JAN_2 + 30 * DAY,
        )
        .expect("actions");
        let kinds: Vec<&str> = rows.iter().filter_map(|row| row["kind"].as_str()).collect();
        assert_eq!(kinds, ["split", "dividend"], "{rows:?}");
        assert!(
            client
                .corporate_actions_raw(&it("equity:BAD"), JAN_2, JAN_2 + 30 * DAY)
                .await
                .is_err(),
            "any other status still errors"
        );
    }

    #[tokio::test]
    async fn ipos_are_the_markets_listings_in_the_span() {
        let server = MockServer::start().await;
        Mock::given(path("/vX/reference/ipos"))
            .and(query_param("listing_date.gte", "2024-01-02"))
            .and(query_param("listing_date.lte", "2024-01-31"))
            .respond_with(ok(json!({"results": [
                {"ticker": "NEW", "listing_date": "2024-01-10", "ipo_status": "history"},
                {"ticker": "LATE", "listing_date": "2024-02-10", "ipo_status": "pending"},
            ]})))
            .mount(&server)
            .await;
        let raw = client(&server)
            .ipos_raw(JAN_2, JAN_2 + 30 * DAY)
            .await
            .expect("ipos");
        let rows = ipo_rows(&raw.pages, JAN_2, JAN_2 + 30 * DAY).expect("ipos");
        let tickers: Vec<&str> = rows.iter().filter_map(|r| r["ticker"].as_str()).collect();
        assert_eq!(tickers, ["NEW"], "{rows:?}");
        assert_eq!(rows[0]["ts_utc"], json!(JAN_2 + 8 * DAY));
    }

    #[tokio::test]
    async fn news_is_the_tickers_stories_in_published_order() {
        let server = MockServer::start().await;
        Mock::given(path("/v2/reference/news"))
            .and(query_param("ticker", "AAPL"))
            .and(query_param("published_utc.gte", "2024-01-02T00:00:00Z"))
            .and(query_param("published_utc.lt", "2024-01-03T00:00:00Z"))
            .and(query_param("order", "asc"))
            .respond_with(ok(json!({"results": [{"title": "t", "published_utc": "2024-01-02T14:30:00Z", "insights": [{"ticker": "AAPL", "sentiment": "positive"}]}]})))
            .mount(&server)
            .await;
        let raw = client(&server)
            .news_raw(Some(&it("equity:AAPL")), JAN_2, JAN_2 + DAY)
            .await
            .expect("stories");
        let rows = news_rows(&raw.pages).expect("stories");
        assert_eq!(rows[0]["ts_utc"], JAN_2 + 52_200);
        assert_eq!(rows[0]["insights"][0]["sentiment"], "positive");
    }

    #[tokio::test]
    async fn each_fundamentals_kind_reads_its_own_path() {
        let server = MockServer::start().await;
        let kinds = [
            (
                "income",
                "/stocks/financials/v1/income-statements",
                "tickers",
                "period_end",
            ),
            (
                "balance",
                "/stocks/financials/v1/balance-sheets",
                "tickers",
                "period_end",
            ),
            (
                "cash_flow",
                "/stocks/financials/v1/cash-flow-statements",
                "tickers",
                "period_end",
            ),
            ("ratios", "/stocks/financials/v1/ratios", "ticker", "date"),
            (
                "short_interest",
                "/stocks/v1/short-interest",
                "ticker",
                "settlement_date",
            ),
            ("short_volume", "/stocks/v1/short-volume", "ticker", "date"),
            ("float", "/stocks/vX/float", "ticker", "effective_date"),
        ];
        for (_, at, ticker, stamp) in kinds {
            Mock::given(path(at))
                .and(query_param(ticker, "AAPL"))
                .respond_with(ok(json!({"results": [{stamp: "2024-01-02"}]})))
                .mount(&server)
                .await;
        }
        let client = client(&server);
        assert_eq!(kinds.map(|(kind, ..)| kind), KINDS);
        for kind in KINDS {
            let rows = client
                .fundamentals(&it("equity:AAPL"), kind)
                .await
                .expect(kind);
            assert_eq!(rows[0]["ts_utc"], JAN_2, "{kind}");
            assert_eq!(rows[0]["kind"], kind);
        }
        assert!(matches!(
            client.fundamentals(&it("equity:AAPL"), "ratings").await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    #[tokio::test]
    async fn earnings_without_the_add_on_are_the_plans_refusal() {
        let server = MockServer::start().await;
        Mock::given(path("/benzinga/v1/earnings"))
            .and(query_param("ticker", "AAPL"))
            .respond_with(ok(
                json!({"results": [{"date": "2024-01-02", "actual_eps": 2.18}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/benzinga/v1/earnings"))
            .and(query_param("ticker", "MSFT"))
            .respond_with(ResponseTemplate::new(403).set_body_json(
                json!({"status": "NOT_AUTHORIZED", "message": "You are not entitled to this data."}),
            ))
            .mount(&server)
            .await;
        let client = client(&server);
        let raw = client
            .earnings_raw(&it("equity:AAPL"))
            .await
            .expect("earnings");
        let rows = earning_rows(&raw.pages).expect("earnings");
        assert_eq!(rows[0]["ts_utc"], JAN_2);
        let refused = client
            .earnings_raw(&it("equity:MSFT"))
            .await
            .expect_err("no add-on");
        assert!(crate::plan(&refused).is_some(), "{refused:?}");
    }

    #[tokio::test]
    async fn each_scan_reads_its_classes_snapshot() {
        let server = MockServer::start().await;
        let ns = JAN_2 * 1_000_000_000;
        for at in [
            "/v2/snapshot/locale/us/markets/stocks/gainers",
            "/v2/snapshot/locale/us/markets/stocks/tickers",
            "/v2/snapshot/locale/global/markets/crypto/losers",
        ] {
            Mock::given(path(at))
                .respond_with(ok(json!({"tickers": [{"ticker": at, "updated": ns}]})))
                .mount(&server)
                .await;
        }
        Mock::given(path("/v3/snapshot/indices"))
            .and(query_param("limit", "250"))
            .respond_with(ok(
                json!({"results": [{"ticker": "I:SPX", "last_updated": ns}]}),
            ))
            .mount(&server)
            .await;
        Mock::given(path("/futures/v1/snapshot"))
            .respond_with(ok(json!({"results": [{"details": {"ticker": "ESZ6"}, "last_trade": {"last_updated": ns}}]})))
            .mount(&server)
            .await;
        let client = client(&server);
        for (class, scan) in [
            (InstrumentClass::Equity, "gainers"),
            (InstrumentClass::Equity, "all"),
            (InstrumentClass::Crypto, "losers"),
            (InstrumentClass::Index, "all"),
            (InstrumentClass::Future, "all"),
        ] {
            let raw = client.screener_raw(class, scan).await.expect(scan);
            let rows = screener_rows(&raw.pages, class).expect(scan);
            assert_eq!(rows[0]["ts_utc"], JAN_2, "{class:?} {scan}");
        }
        assert!(matches!(
            client.screener_raw(InstrumentClass::Index, "gainers").await,
            Err(BrokerageError::Unsupported(_))
        ));
    }

    /// A scan past the page cap is refused, never cut short.
    #[tokio::test]
    async fn a_scan_past_the_page_cap_is_refused() {
        let server = MockServer::start().await;
        let next = |cursor: &str| {
            ok(
                json!({"results": [{"ticker": "I:X"}], "next_url": format!("{}/v3/snapshot/indices?cursor={cursor}", server.uri())}),
            )
        };
        Mock::given(path("/v3/snapshot/indices"))
            .and(query_param_is_missing("cursor"))
            .respond_with(next("a"))
            .mount(&server)
            .await;
        Mock::given(path("/v3/snapshot/indices"))
            .and(query_param("cursor", "a"))
            .respond_with(next("b"))
            .mount(&server)
            .await;
        Mock::given(path("/v3/snapshot/indices"))
            .and(query_param("cursor", "b"))
            .respond_with(next("a"))
            .mount(&server)
            .await;
        assert!(matches!(
            client(&server)
                .screener_raw(InstrumentClass::Index, "all")
                .await,
            Err(BrokerageError::Unsupported(words)) if words.contains("pages")
        ));
    }
}
