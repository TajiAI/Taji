//! SSGA's fund holdings (`ssga`): `constituents` of a fund, and of `index:$SPX`
//! off SPY's, one keyless GET of the fund's whole workbook per read, stored as
//! SSGA served it. A row is knowable [`crate::LAG_S`] after its "As of" date.

use bytes::Bytes;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::{
    self, DataProduct, InstrumentClass,
    data_request::{CostClass, ProviderCap},
    traits::Raw,
};
use taji_plugin::vendor::{Facts, Plan, Seated, Source, Span, Unit, VendorError};

/// SSGA's bars row: the walk asks only a source with one.
static CAP: ProviderCap = ProviderCap {
    // Its own product alone, no bars.
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // SSGA states no rate limit and none was measured; 0 shows no budget.
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What SSGA declares.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: &[
        (InstrumentClass::Index, DataProduct::Constituents, Span::Now),
        (
            InstrumentClass::Equity,
            DataProduct::Constituents,
            Span::Now,
        ),
    ],
    // The file's `Name` and `Weight`; the kernel's join states the rest.
    fills: &[
        (
            InstrumentClass::Index,
            DataProduct::Constituents,
            &["name", "weight"],
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Constituents,
            &["name", "weight"],
        ),
    ],
    formats: &[crate::FORMAT],
    permits: 2,
    parse,
    bars_cap: Some(&CAP),
    ..Facts::NONE
};

/// One GET's whole time.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// SSGA's workbook, fetched whole.
pub struct Ssga {
    http: reqwest::Client,
    base: String,
}

impl Ssga {
    /// SSGA's own host.
    #[must_use]
    pub fn new() -> Self {
        Self::at(format!("https://{}", crate::HOST))
    }

    /// SSGA at `base`, a test's local vendor. A redirect is answered, never
    /// followed: the file is only ever where [`crate::url`] says.
    #[must_use]
    pub fn at(base: String) -> Self {
        let http = brokerage::http::pooled(reqwest::Client::builder())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("invariant: reqwest client builder accepts a timeout");
        Self { http, base }
    }

    /// `ask`'s workbook, one GET through the gate; `NoSource` where SSGA files
    /// none or the file names no US stock, a bond fund's.
    async fn get(&self, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
        let url = file_url(&self.base, ask).map_err(VendorError::NoSource)?;
        let asked = ask.symbol().unwrap_or_default();
        let vendor = |why: String| VendorError::Vendor(format!("ssga: {why}"));
        let page = cx
            .call(async {
                let answer =
                    (self.http.get(&url).send().await).map_err(|e| vendor(e.to_string()))?;
                let status = answer.status();
                if status == reqwest::StatusCode::NOT_FOUND {
                    let why = format!("ssga files no holdings of {asked}");
                    return Err(VendorError::NoSource(why));
                }
                let body = answer.bytes().await.map_err(|e| vendor(e.to_string()))?;
                if !status.is_success() {
                    let words = String::from_utf8_lossy(&body);
                    return Err(vendor(format!("{status} {}", words.trim())));
                }
                Ok(body)
            })
            .await?;
        // A file that does not read is kept, and [`parse`] says why.
        if crate::holdings(&page).is_ok_and(|held| held.members.is_empty()) {
            return Err(VendorError::NoSource(format!(
                "ssga's file of {asked} names no US ticker"
            )));
        }
        Ok(Raw {
            format: crate::FORMAT,
            request: vec![json!({ "method": "GET", "url": url })],
            pages: vec![page],
        })
    }
}

impl Default for Ssga {
    fn default() -> Self {
        Self::new()
    }
}

#[taji_plugin::async_trait]
impl Source for Ssga {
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

    /// No key, so no plan to learn. No request.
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

/// The file `ask` names under `base`, or why none.
fn file_url(base: &str, ask: &Unit) -> Result<String, String> {
    let asked = ask.symbol().unwrap_or_default();
    crate::url(base, ask.class, &asked)
        .ok_or_else(|| format!("ssga reads {} and funds, not {asked}", crate::INDEX))
}

/// The one stored page, SSGA's workbook, as the member rows of what `ask`
/// names, each knowable [`crate::LAG_S`] after the file's date.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, _at_utc: i64) -> Result<Value, String> {
    if format != crate::FORMAT {
        return Err(format!("ssga parses no {format}"));
    }
    file_url("", ask)?;
    let [page] = pages else {
        return Err(format!("ssga: {} pages, not one", pages.len()));
    };
    let held = crate::holdings(page).map_err(|e| format!("ssga: {e}"))?;
    Ok(rows_json(&held))
}

/// `held` as `constituents` rows, each knowable [`crate::LAG_S`] after the
/// file's date; the kernel's join states the rest of the columns.
fn rows_json(held: &crate::Holdings) -> Value {
    let knowable_utc = held.as_of + crate::LAG_S;
    let rows: Vec<Value> = (held.members.iter())
        .map(|m| {
            json!({
                "symbol": m.symbol,
                "name": m.name,
                "weight": m.weight,
                "knowable_utc": knowable_utc,
            })
        })
        .collect();
    json!({ "rows": rows })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_plugin::vendor::Unit;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};

    use super::{file_url, rows_json};
    use crate::{Holdings, LAG_S, Member};

    fn ask(class: InstrumentClass, subject: &str) -> Unit {
        Unit {
            product: DataProduct::Constituents,
            class,
            asked: Some(subject.parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        }
    }

    #[test]
    fn spx_is_spys_file_and_a_fund_its_own() {
        for (class, item, fund) in [
            (InstrumentClass::Index, "index:$SPX", "spy"),
            (InstrumentClass::Equity, "equity:SPY", "spy"),
            (InstrumentClass::Equity, "equity:XLK", "xlk"),
        ] {
            assert_eq!(
                file_url("https://x", &ask(class, item)).unwrap(),
                format!(
                    "https://x/library-content/products/fund-data/etfs/us/holdings-daily-us-en-{fund}.xlsx"
                )
            );
        }
        let error = file_url("https://x", &ask(InstrumentClass::Index, "index:$NDX")).unwrap_err();
        assert!(error.contains("$NDX"), "{error}");
    }

    #[test]
    fn a_ticker_past_letters_digits_dot_and_dash_reaches_no_path() {
        let url = |symbol| crate::url("https://x", InstrumentClass::Equity, symbol);
        assert!(url("AB.C-1").is_some_and(|url| url.ends_with("-ab.c-1.xlsx")));
        for symbol in ["", "../X", "A/B", "A%2F", "A?B", "A#B", "A B", "A\\B", "É"] {
            assert_eq!(url(symbol), None, "{symbol}");
        }
    }

    #[test]
    fn a_member_is_a_row_knowable_after_the_files_date() {
        let held = Holdings {
            as_of: 1_796_083_200,
            members: vec![Member {
                symbol: "BRK.B".into(),
                name: None,
                weight: "1.5".parse().unwrap(),
            }],
        };
        assert_eq!(
            rows_json(&held),
            json!({ "rows": [{
                "symbol": "BRK.B", "name": null, "weight": "1.5",
                "knowable_utc": 1_796_083_200 + LAG_S,
            }] })
        );
    }
}
