//! Cboe's daily index history (`cboe-daily`): `index_daily` of `$SPX`, `$VIX`,
//! `$VIX1D` and `$VVIX`, and `$SPX`'s `iv` statistic (the VIX close, Cboe's
//! 30-day implied volatility of the S&P 500), one keyless GET of the symbol's whole CSV per read,
//! stored as Cboe served it. A row is knowable [`crate::LAG_S`] after
//! its stamp, the lag the hub reads off [`FACTS`] to hold a span to the
//! newest released day.

use bytes::Bytes;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::{
    self, DataProduct, InstrumentClass,
    data_request::{CostClass, ProviderCap},
    reference,
    traits::Raw,
};
use taji_plugin::vendor::{Facts, Plan, Rows, Seated, Source, Span, Unit, VendorError};

/// Cboe's bars row.
static CAP: ProviderCap = ProviderCap {
    // Its own product alone, no bars (`plugins/cboe-daily/README.md`).
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // Cboe states no rate limit and none was measured (`plugins/cboe-daily/README.md`); 0 shows no budget.
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What Cboe declares.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: &[
        (
            InstrumentClass::Index,
            DataProduct::IndexDaily,
            Span::History,
        ),
        (
            InstrumentClass::Index,
            DataProduct::Statistics,
            Span::History,
        ),
    ],
    // SPX and VVIX files are close-only (`plugins/cboe-daily/README.md`); VIX's and VIX1D's carry the day's open, high and low.
    fills: &[
        (
            InstrumentClass::Index,
            DataProduct::IndexDaily,
            &["open", "high", "low"],
        ),
        (InstrumentClass::Index, DataProduct::Statistics, &["iv"]),
    ],
    formats: &[crate::FORMAT],
    permits: 4,
    available: &[
        (DataProduct::IndexDaily, crate::LAG_S),
        (DataProduct::Statistics, crate::LAG_S),
    ],
    parse,
    rows,
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// One GET's whole time, as `taji-fred`'s.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Cboe's CSVs, fetched whole: the vendor takes no range.
pub struct Cboe {
    http: reqwest::Client,
    base: String,
}

impl Cboe {
    /// Cboe's own host.
    #[must_use]
    pub fn new() -> Self {
        Self::at(format!("https://{}", crate::HOST))
    }

    /// Cboe at `base`, a test's local vendor, on FRED's pool and timeout. A
    /// redirect is answered, never followed: the file is only ever where
    /// [`crate::url`] says.
    #[must_use]
    pub fn at(base: String) -> Self {
        let http = brokerage::http::pooled(reqwest::Client::builder())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("invariant: reqwest client builder accepts a timeout");
        Self { http, base }
    }

    /// `ask`'s whole CSV, one GET through the gate.
    async fn get(&self, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
        let symbol = file_symbol(ask).map_err(VendorError::NoSource)?;
        let url = crate::url(&self.base, symbol);
        let vendor = |why: String| VendorError::Vendor(format!("cboe-daily {symbol}: {why}"));
        let page = cx
            .call(async {
                let answer =
                    (self.http.get(&url).send().await).map_err(|e| vendor(e.to_string()))?;
                let status = answer.status();
                let body = answer.bytes().await.map_err(|e| vendor(e.to_string()))?;
                if !status.is_success() {
                    let words = String::from_utf8_lossy(&body);
                    return Err(vendor(format!("{status} {}", words.trim())));
                }
                Ok(body)
            })
            .await?;
        Ok(Raw {
            format: crate::FORMAT,
            request: vec![json!({ "method": "GET", "url": url })],
            pages: vec![page],
        })
    }
}

impl Default for Cboe {
    fn default() -> Self {
        Self::new()
    }
}

#[taji_plugin::async_trait]
impl Source for Cboe {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Keyless: linked with neither half, its reads its own. No request.
    fn seat(&self, _cx: &Cx) -> Option<Seated> {
        Some(Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    /// No key, so no plan to learn, as Yahoo's: the hub keeps no grants, and
    /// an ungated class reads. No request.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let raw = self.get(cx, ask).await?;
        let now = taji_plugin::clock::now().as_second();
        parse(raw.format, &raw.pages, ask, now).map_err(VendorError::Vendor)
    }

    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        Some(self.get(cx, ask).await)
    }
}

/// `ask`'s Cboe file name: its index without the `$`, one of
/// [`crate::SYMBOLS`]; `$SPX`'s statistics are the VIX file's.
fn file_symbol(ask: &Unit) -> Result<&'static str, String> {
    let asked = ask.symbol().unwrap_or_default();
    if ask.product == DataProduct::Statistics {
        return (ask.class == InstrumentClass::Index && asked == "$SPX")
            .then_some("VIX")
            .ok_or_else(|| format!("cboe-daily states statistics of $SPX alone, not {asked}"));
    }
    (crate::SYMBOLS.iter().copied())
        .filter(|_| ask.class == InstrumentClass::Index)
        .find(|symbol| asked.strip_prefix('$') == Some(*symbol))
        .ok_or_else(|| {
            let held: Vec<String> = crate::SYMBOLS.map(|s| format!("${s}")).to_vec();
            format!("cboe-daily reads {}, not {asked}", held.join(", "))
        })
}

/// The one stored page, Cboe's CSV, as the rows of `ask`'s span, each
/// knowable [`crate::LAG_S`] after its stamp.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, _at_utc: i64) -> Result<Value, String> {
    if format != crate::FORMAT {
        return Err(format!("cboe-daily parses no {format}"));
    }
    let symbol = file_symbol(ask)?;
    let [page] = pages else {
        return Err(format!("cboe-daily: {} pages, not one", pages.len()));
    };
    let text = std::str::from_utf8(page).map_err(|e| format!("cboe-daily {symbol}: {e}"))?;
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let held = crate::rows(symbol, text, None)?
        .into_iter()
        .filter(|row| (from..to).contains(&row.ts_utc));
    if ask.product == DataProduct::Statistics {
        // VIX is Cboe's 30-day implied volatility of the S&P 500, in percent.
        let rows: Vec<Value> = held
            .map(|row| {
                json!({
                    "symbol": "$SPX",
                    "ts_utc": row.ts_utc,
                    "price": (row.close / rust_decimal::Decimal::ONE_HUNDRED).to_string(),
                    "knowable_utc": row.ts_utc + crate::LAG_S,
                })
            })
            .collect();
        return Ok(json!({ "rows": rows }));
    }
    let rows: Vec<Value> = held
        .map(|row| {
            json!({
                "symbol": format!("${symbol}"),
                "ts_utc": row.ts_utc,
                "open": row.open,
                "high": row.high,
                "low": row.low,
                "close": row.close,
                "knowable_utc": row.ts_utc + crate::LAG_S,
            })
        })
        .collect();
    Ok(json!({ "rows": rows }))
}

/// `raw`'s typed rows: [`parse`]'s, which state when each is knowable.
fn rows(product: DataProduct, raw: &Value, _seen: i64) -> Rows {
    if product == DataProduct::Statistics {
        return Rows::Statistics(statistics_rows(raw));
    }
    if product != DataProduct::IndexDaily {
        return Rows::None;
    }
    let row = |row: &Value| serde_json::from_value::<reference::index_daily::Row>(row.clone()).ok();
    Rows::IndexDaily(
        raw["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(row)
            .collect(),
    )
}

/// `raw`'s `iv` rows: stamped at the session's UTC midnight, knowable at `knowable_utc`.
fn statistics_rows(raw: &Value) -> Vec<reference::statistics::Row> {
    const NS: i64 = 1_000_000_000;
    let row = |row: &Value| {
        Some(reference::statistics::Row {
            symbol: row["symbol"].as_str()?.to_owned(),
            ts_event: row["ts_utc"].as_i64()? * NS,
            ts_init: row["knowable_utc"].as_i64()? * NS,
            stat: Some(reference::Stat::Iv),
            price: row["price"].as_str()?.parse().ok(),
            ..Default::default()
        })
    };
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(row)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::read::Filled;

    /// The columns filled in the rows `parse` and `rows` make of `csv`.
    fn filled(symbol: &str, csv: &str) -> Vec<&'static str> {
        let ask = Unit {
            product: DataProduct::IndexDaily,
            class: InstrumentClass::Index,
            asked: Some(format!("index:${symbol}").parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        };
        let body = parse(crate::FORMAT, &[Bytes::from(csv.to_owned())], &ask, 0).unwrap();
        let Rows::IndexDaily(rows) = rows(DataProduct::IndexDaily, &body, 0) else {
            panic!("index_daily rows")
        };
        rows.iter().flat_map(Filled::filled).collect()
    }

    /// Cboe's VIX close in percent is `$SPX`'s `iv` as a fraction, stamped at the
    /// session's midnight and knowable a lag later; no other symbol has one.
    #[test]
    fn the_vix_close_is_spxs_iv_as_a_fraction() {
        let ask = |symbol: &str| Unit {
            product: DataProduct::Statistics,
            class: InstrumentClass::Index,
            asked: Some(format!("index:${symbol}").parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        };
        let csv = "DATE,OPEN,HIGH,LOW,CLOSE\n01/02/1990,18,19,18,18.5\n";
        let pages = [Bytes::from(csv)];
        let body = parse(crate::FORMAT, &pages, &ask("SPX"), 0).unwrap();
        let Rows::Statistics(rows) = rows(DataProduct::Statistics, &body, 0) else {
            panic!("statistics rows")
        };
        let [row] = rows.as_slice() else {
            panic!("one row")
        };
        assert_eq!(row.symbol, "$SPX");
        assert_eq!(row.stat, Some(reference::Stat::Iv));
        assert_eq!(row.price.map(|p| p.to_string()).as_deref(), Some("0.185"));
        assert_eq!(row.ts_event, 631_238_400 * 1_000_000_000);
        assert_eq!(row.ts_init, (631_238_400 + crate::LAG_S) * 1_000_000_000);
        let filled: Vec<_> = rows.iter().flat_map(Filled::filled).collect();
        taji_plugin::vendor::assert_fills(
            &FACTS,
            InstrumentClass::Index,
            DataProduct::Statistics,
            filled,
        );
        assert!(parse(crate::FORMAT, &pages, &ask("VIX"), 0).is_err());
    }

    #[test]
    fn each_files_rows_fill_what_facts_declares() {
        let close_only = filled("SPX", "DATE,SPX\n01/02/1990,5000.25\n");
        assert!(close_only.is_empty(), "{close_only:?}");
        let ohlc = filled(
            "VIX",
            "DATE,OPEN,HIGH,LOW,CLOSE\n01/02/1990,20.00,21.00,19.00,20.50\n",
        );
        taji_plugin::vendor::assert_fills(
            &FACTS,
            InstrumentClass::Index,
            DataProduct::IndexDaily,
            ohlc,
        );
    }
}
