//! FMP's dated events, of one stock or of the market over a span: `earnings`,
//! `corporate_actions` (dividends, splits and spin-offs) and `ipos`, the
//! market's alone. A body is `{rows, reach_utc}`: FMP's rows inside the ask's
//! `[from, to)`, each stamped `ts_utc` at its date's UTC midnight, and, where
//! the plan's `limit` cut the answer after `from`, how far back it holds.

use chrono::{Days, NaiveDate};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{
    Caev, corporate_actions, earnings as reports, ipos as offerings, knowable,
};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Unit, VendorError, read};

use crate::source::{one_of, trading};
use crate::{Client, FmpError, spell, stock};

/// The most days before `to` a calendar answers for: an ask from further back is
/// answered 200 without them.
const WINDOW: Days = Days::new(90);

/// The most rows a calendar answers, its oldest dropped without a word
/// (`earnings-calendar`, measured).
const LONG: usize = 4_000;

/// The words `ipos.status` takes.
const STATUSES: [&str; 5] = ["filed", "expected", "priced", "withdrawn", "postponed"];

/// Fields no row reads that can change on a past row: kept, each change would
/// have the store take the row for a corrected one and read its whole span
/// again.
const RESTATED: [&str; 3] = ["lastUpdated", "adjDividend", "yield"];

/// One kind of event, read off a route of one stock's and a route of the
/// market's.
struct Events {
    kind: &'static str,
    stock: &'static str,
    /// The `limit` a stock's are asked at.
    want: u32,
    market: &'static str,
    /// Asks for each report's hour, fiscal period and whether it is confirmed.
    report_times: bool,
}

const EARNINGS: Events = Events {
    kind: "earnings",
    stock: "/stable/earnings",
    want: 200,
    market: "/stable/earnings-calendar",
    report_times: true,
};

const DIVIDENDS: Events = Events {
    kind: "dividend",
    stock: "/stable/dividends",
    want: 1000,
    market: "/stable/dividends-calendar",
    report_times: false,
};

const SPLITS: Events = Events {
    kind: "split",
    stock: "/stable/splits",
    want: 1000,
    market: "/stable/splits-calendar",
    report_times: false,
};

/// Rows as [`stamped`], and the oldest one's instant where a `limit` cut them.
type Held = (Vec<Value>, Option<i64>);

impl Events {
    /// The asked stock's newest, or the market's over the ask's days.
    async fn read(&self, client: &Client, ask: &Unit) -> Result<Held, VendorError> {
        let mut query = Vec::new();
        if self.report_times {
            query.push(("includeReportTimes", "true".to_string()));
        }
        let Some(item) = &ask.asked else {
            let found = calendar(client, self.market, &query, days(ask)?).await;
            return Ok((stamped(found.map_err(one_of)?, self.kind, None), None));
        };
        let symbol = spell(item)
            .ok_or_else(|| VendorError::NoSource(format!("fmp: no {} of {item}", self.kind)))?;
        query.push(("symbol", symbol));
        let found = client.limited(self.stock, &query, self.want).await;
        let found = found.map_err(one_of)?;
        let cut = found.len() >= client.limit(self.stock, self.want) as usize;
        let rows = stamped(found, self.kind, Some(&item.key()));
        let oldest = rows.iter().filter_map(|row| row["ts_utc"].as_i64()).min();
        Ok((rows, oldest.filter(|_| cut)))
    }
}

/// Every row `route` dates in the days given, the latest first, asked a [`WINDOW`] at a
/// time and, below a [`LONG`] answer, again from its oldest day, which the cut
/// may have split.
pub(crate) async fn calendar(
    client: &Client,
    route: &'static str,
    query: &[(&'static str, String)],
    (first, mut last): (NaiveDate, NaiveDate),
) -> Result<Vec<Value>, FmpError> {
    let mut found = Vec::new();
    while first <= last {
        let from = first.max(last - WINDOW);
        let days = [("from", from.to_string()), ("to", last.to_string())];
        let (_, mut rows) = client.get(route, &[query, &days].concat()).await?;
        let oldest = rows.iter().filter_map(|row| date(&row["date"])).min();
        last = match oldest.filter(|oldest| rows.len() >= LONG && *oldest < last) {
            Some(oldest) => {
                rows.retain(|row| date(&row["date"]) != Some(oldest));
                oldest
            }
            None => from - Days::new(1),
        };
        found.extend(rows);
    }
    Ok(found)
}

/// The ask's first and last day, which FMP takes both inclusive.
fn days(ask: &Unit) -> Result<(NaiveDate, NaiveDate), VendorError> {
    let (Some(from), Some(to)) = (ask.from, ask.to) else {
        return Err(VendorError::Vendor("from and to are required".into()));
    };
    let day = |at: i64| chrono::DateTime::from_timestamp(at, 0).map(|t| t.date_naive());
    (day(from).zip(day(to - 1)))
        .ok_or_else(|| VendorError::Ask(format!("no days in [{from}, {to})")))
}

/// FMP's `found` as body rows of `kind`, each `of` that symbol, else under its
/// own in Taji's spelling; another market's (a `.` suffix, `ZZZ.DE`) and an
/// undated one are dropped.
fn stamped(found: Vec<Value>, kind: &str, of: Option<&str>) -> Vec<Value> {
    (found.into_iter())
        .filter_map(|mut row| {
            let symbol = match of {
                Some(symbol) => symbol.to_string(),
                None => stock(&row["symbol"])?,
            };
            let midnight = date(&row["date"])?.and_time(chrono::NaiveTime::MIN);
            let fields = row.as_object_mut()?;
            fields.retain(|field, _| !RESTATED.contains(&field.as_str()));
            fields.insert("symbol".into(), symbol.into());
            fields.insert("kind".into(), kind.into());
            fields.insert("ts_utc".into(), midnight.and_utc().timestamp().into());
            Some(row)
        })
        .collect()
}

/// The body of `rows` inside the ask's span; `NoSource` where a `limit` cut
/// them to ones all past it, for FMP may hold older.
fn body(ask: &Unit, (mut rows, reach): Held) -> Result<Value, VendorError> {
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    if reach.is_some_and(|reach| to <= reach) {
        return Err(VendorError::NoSource(format!(
            "fmp: the {} its limit allows all follow the span asked",
            ask.product.wire()
        )));
    }
    rows.retain(|row| (row["ts_utc"].as_i64()).is_some_and(|at| (from..to).contains(&at)));
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    let mut body = json!({ "rows": rows });
    if let Some(reach) = reach.filter(|reach| from < *reach) {
        body["reach_utc"] = reach.into();
    }
    Ok(body)
}

/// The asked stock's reports, or the market's.
pub(crate) async fn earnings(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let held = EARNINGS.read(client, ask).await?;
    if let (Some(item), true) = (&ask.asked, held.0.is_empty()) {
        return Err(VendorError::NoSource(format!("fmp: no earnings of {item}")));
    }
    body(ask, held)
}

/// The asked stock's dividends and splits, or the market's; one route's refusal
/// is the ask's.
pub(crate) async fn actions(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let ((mut rows, paid), (splits, split)) =
        tokio::try_join!(DIVIDENDS.read(client, ask), SPLITS.read(client, ask))?;
    rows.extend(splits);
    body(ask, (rows, paid.max(split)))
}

/// The market's offerings.
pub(crate) async fn ipos(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let found = calendar(client, "/stable/ipos-calendar", &[], days(ask)?).await;
    body(ask, (stamped(found.map_err(trading)?, "ipo", None), None))
}

fn date(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.get(..10)?.parse().ok()
}

fn body_rows(raw: &Value) -> impl Iterator<Item = &Value> {
    raw["rows"].as_array().into_iter().flatten()
}

/// Each [`earnings`] body row, known at its date's end, or when fetched if
/// sooner. FMP states no surprise.
pub(crate) fn earnings_rows(raw: &Value, seen: i64) -> Vec<reports::Row> {
    body_rows(raw)
        .filter_map(|row| {
            let day = date(&row["date"])?;
            let figure = |key: &str| px::from_json(&row[key]);
            Some(reports::Row {
                symbol: read::text(&row["symbol"])?,
                knowable_utc: knowable(None, Some(day), seen).min(seen),
                report_date: Some(day),
                timing: read::text(&row["time"]).filter(|time| time == "bmo" || time == "amc"),
                fiscal_year: row["fiscalYear"].as_i64(),
                fiscal_period: read::text(&row["fiscalPeriod"]),
                eps_estimate: figure("epsEstimated"),
                eps_actual: figure("epsActual"),
                revenue_estimate: figure("revenueEstimated"),
                revenue_actual: figure("revenueActual"),
                verified: row["confirmed"].as_bool(),
                ..Default::default()
            })
        })
        .collect()
}

/// Each [`actions`] body row, known at the end of the day a dividend was
/// declared, else of its ex-date, or when fetched if sooner. FMP states no
/// currency.
pub(crate) fn actions_rows(raw: &Value, seen: i64) -> Vec<corporate_actions::Row> {
    body_rows(raw)
        .filter_map(|row| {
            let (symbol, kind) = (read::text(&row["symbol"])?, row["kind"].as_str()?);
            let ex = date(&row["date"])?;
            let known = |day| knowable(None, Some(day), seen).min(seen);
            let id = format!("fmp:{symbol}:{kind}:{ex}");
            if kind == "dividend" {
                let declared = date(&row["declarationDate"]);
                return Some(corporate_actions::Row {
                    // A special one can share its ex-date with a regular one.
                    id: format!("{id}:{}", row["dividend"]),
                    symbol,
                    knowable_utc: known(declared.unwrap_or(ex)),
                    caev: Some(Caev::Dvca),
                    announce_date: declared,
                    ex_date: Some(ex),
                    record_date: date(&row["recordDate"]),
                    pay_date: date(&row["paymentDate"]),
                    amount: px::from_json(&row["dividend"]),
                    ..Default::default()
                });
            }
            let (caev, ratio_from, ratio_to) = match row["splitType"].as_str()? {
                "stock-split" => {
                    let from = px::from_json(&row["denominator"])?;
                    let to = px::from_json(&row["numerator"])?;
                    let caev = if to >= from { Caev::Splf } else { Caev::Splr };
                    (caev, Some(from), Some(to))
                }
                // Its figures are a price factor, not shares.
                "spin-off" => (Caev::Soff, None, None),
                _ => return None,
            };
            Some(corporate_actions::Row {
                id,
                symbol,
                knowable_utc: known(ex),
                caev: Some(caev),
                ex_date: Some(ex),
                effective_date: Some(ex),
                ratio_from,
                ratio_to,
                ..Default::default()
            })
        })
        .collect()
}

/// Each [`ipos`] body row as revised when fetched. `priceRange` is
/// `low - high`, or a priced offering's one price.
pub(crate) fn ipos_rows(raw: &Value, seen: i64) -> Vec<offerings::Row> {
    body_rows(raw)
        .filter_map(|row| {
            let status = (read::text(&row["actions"]))
                .map(|word| word.to_lowercase())
                .filter(|word| STATUSES.contains(&word.as_str()));
            let range = &row["priceRange"];
            let (price_low, price_high, offer_price) =
                match range.as_str().and_then(|range| range.split_once('-')) {
                    Some((low, high)) => (low.trim().parse().ok(), high.trim().parse().ok(), None),
                    None => {
                        let priced = status.as_deref() == Some("priced");
                        (None, None, px::from_json(range).filter(|_| priced))
                    }
                };
            Some(offerings::Row {
                symbol: read::text(&row["symbol"])?,
                knowable_utc: seen,
                company: read::text(&row["company"]),
                exchange: read::text(&row["exchange"]),
                status,
                listing_date: date(&row["date"]),
                price_low,
                price_high,
                offer_price,
                shares: px::from_json(&row["shares"]),
                ..Default::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
