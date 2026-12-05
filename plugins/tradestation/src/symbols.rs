//! Batch symbol details -- `GET /v3/marketdata/symbols/{comma,separated,list}`.
//!
//! # Why this endpoint rather than a chain endpoint
//!
//! TradeStation v3 has **no futures chain endpoint**. `symbollists` 404s and
//! `options/expirations/@NQ` returns 400 "Symbol not supported by this endpoint"
//! (it is options-only). The v2 search does return a chain, but v3 is the
//! standing decision for market data and a v3-only path exists that is better on
//! the merits:
//!
//! 1. **A not-listed contract is reported, not silently dropped.** It lands in
//!    `Errors[]` as a distinguishable `NotFound`, so "this contract does not
//!    exist" and "the request failed" stay separable. A search endpoint answers
//!    both with an absence.
//! 2. **The caller generates the candidate ladder locally**, so a roll pin that
//!    cross-checks a locally generated ladder against venue-supplied expiries is
//!    comparing two genuinely independent things, not two reads of one vendor
//!    list.
//! 3. **Generating over all twelve month codes** (not just the quarterly cycle)
//!    turns "this product is quarterly-only" into a measurement instead of a
//!    premise -- a serial listing would be discovered rather than assumed away.
//!
//! # Two vendor behaviours the caller MUST handle
//!
//! - **Expired contracts resolve.** No liveness filter is applied: probed on
//!   2026-07-30, `NQH26` (expired 2026-03-20) and `NQM26` (expired 2026-06-18)
//!   both came back in `Symbols[]`. Filtering on [`SymbolDetail::expiration`]
//!   against an as-of date is the CALLER's job, and skipping it silently trades
//!   a dead contract.
//! - **`ExpirationDate` is not always a date.** Continuous symbols (`@NQ`) carry
//!   none: SIM's `symbols/@NQ` (2026-11-05)
//!   omits it. [`SymbolDetail::expiration`] is therefore an `Option`; a
//!   `0001-01-01` sentinel (not measured) also decodes to `None` rather than to
//!   a year-1 date that would sort as "long expired" and quietly disappear from
//!   a ladder.
//!
//! Symbol families to keep OUT of a generated ladder, all of which resolve:
//! `.D` (`NQU26.D` -- not simply a delayed feed; it reports `IsDelayed: false`
//! with a *different* `Last`), continuous (`@NQ`), and continuous-anchored
//! (`@NQU26`). A locally generated `ROOT+MONTH+YY` superset never produces any of
//! them, which is a fourth advantage over search-and-filter.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;

use crate::error::{Result, TsError};
use crate::http::TsClient;

/// A year-1 `ExpirationDate` is a no-expiry sentinel (not measured; SIM omits
/// the field on `@NQ`). It is not a date and must never be parsed as one.
const NO_EXPIRY_SENTINEL_YEAR: i32 = 1;

/// One resolved symbol. Only the fields a caller acts on are modelled.
///
/// `deny_unknown_fields` is deliberately NOT applied: this is a third-party
/// envelope, and the crate's standing split is to tolerate vendor ADDITIONS
/// while still failing loudly on omissions (no `serde(default)` anywhere below).
#[derive(Debug, Clone, Deserialize)]
pub struct RawSymbol {
    #[serde(rename = "Symbol")]
    pub symbol: String,
    #[serde(rename = "Root")]
    pub root: String,
    #[serde(rename = "AssetType")]
    pub asset_type: String,
    #[serde(rename = "ExpirationDate")]
    pub expiration_date: Option<String>,
    #[serde(rename = "Exchange")]
    pub exchange: Option<String>,
    #[serde(rename = "FutureType")]
    pub future_type: Option<String>,
    /// The dated contract a continuous series currently maps to. Present only
    /// on continuous symbols; absent on dated outrights.
    #[serde(rename = "Underlying")]
    pub underlying: Option<String>,
    #[serde(rename = "PriceFormat")]
    pub price_format: Option<PriceFormat>,
    #[serde(rename = "QuantityFormat")]
    pub quantity_format: Option<QuantityFormat>,
}

/// The price-format block. `PointValue` is the contract multiplier -- the vendor's
/// own statement of what one point is worth, which is what a size or cost
/// calculation should be reading rather than a constant copied into our tree.
#[derive(Debug, Clone, Deserialize)]
pub struct PriceFormat {
    #[serde(rename = "PointValue")]
    pub multiplier: Option<String>,
    #[serde(rename = "Increment")]
    pub increment: Option<String>,
    /// `Simple` or `Schedule`; `Increment` holds only under `Simple`.
    #[serde(rename = "IncrementStyle")]
    pub increment_style: Option<String>,
    #[serde(rename = "IncrementSchedule")]
    pub increment_schedule: Option<Vec<IncrementScheduleRow>>,
}

/// A price at or above `StartsAt` moves by `Increment`.
#[derive(Debug, Clone, Deserialize)]
pub struct IncrementScheduleRow {
    #[serde(rename = "Increment")]
    pub increment: String,
    #[serde(rename = "StartsAt")]
    pub starts_at: String,
}

/// The quantity-format block: the order quantity's step and minimum.
#[derive(Debug, Clone, Deserialize)]
pub struct QuantityFormat {
    #[serde(rename = "Increment")]
    pub increment: Option<String>,
    #[serde(rename = "MinimumTradeQuantity")]
    pub minimum_trade_quantity: Option<String>,
}

/// A resolved symbol, decoded into the shapes a caller reasons about.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolDetail {
    pub symbol: String,
    pub root: String,
    pub asset_type: String,
    /// `None` for a non-expiring symbol (no field, or the `0001-01-01`
    /// sentinel), NOT a year-1 date. A ladder builder must treat the two differently.
    pub expiration: Option<NaiveDate>,
    pub exchange: Option<String>,
    pub future_type: Option<String>,
    /// The dated contract a continuous series currently maps to (`@ES` →
    /// `ESU26`), vendor-supplied. `None` on a dated outright, which has no
    /// underlying of its own.
    ///
    /// This is the **roll detector**: a continuous series is back-adjusted, so
    /// when this value changes the vendor has rolled and every historical bar
    /// in the series has been restated. A stored copy is stale from that
    /// moment, and comparing this field is what tells a refresh whether it owes
    /// a cheap tail append or a full replace.
    pub underlying: Option<String>,
    /// Contract multiplier (dollars per point), the vendor's `PointValue`.
    pub multiplier: Option<f64>,
    /// Minimum price increment (one tick), vendor-supplied; `None` under a
    /// `Schedule`, which has no single tick.
    pub tick: Option<f64>,
    /// `(StartsAt, Increment)` per row of a `Schedule`; empty under `Simple`.
    pub tick_schedule: Vec<(f64, f64)>,
    /// `QuantityFormat.Increment`; `None` when absent or not a number.
    pub qty_increment: Option<f64>,
    /// `QuantityFormat.MinimumTradeQuantity`; `None` when absent or not a number.
    pub min_qty: Option<f64>,
    /// The vendor's `Symbols` element as it came.
    pub raw: serde_json::Value,
}

impl SymbolDetail {
    /// Is this contract still live as of `asof`?
    ///
    /// A symbol with no expiry (continuous) answers `false`: it is not a dated
    /// outright, and a ladder that admitted it would be selecting a synthetic
    /// series. Saying so here keeps the decision in one place.
    #[must_use]
    pub fn is_live(&self, asof: NaiveDate) -> bool {
        self.expiration.is_some_and(|e| e > asof)
    }

    fn from_raw(r: RawSymbol, raw: serde_json::Value) -> Result<Self> {
        let expiration = match r.expiration_date.as_deref() {
            None => None,
            Some(s) => {
                let dt: DateTime<Utc> = s.parse().map_err(|e| {
                    TsError::Stamp(format!("ExpirationDate {s:?} on {}: {e}", r.symbol))
                })?;
                let d = dt.date_naive();
                // The sentinel is not a date. Mapping it to `None` keeps a
                // continuous symbol from sorting to the front of an
                // expiry-ascending ladder as the "nearest" contract.
                if d.format("%Y").to_string().parse::<i32>().ok() == Some(NO_EXPIRY_SENTINEL_YEAR) {
                    None
                } else {
                    Some(d)
                }
            }
        };
        let scheduled = r
            .price_format
            .as_ref()
            .is_some_and(|pf| pf.increment_style.as_deref() == Some("Schedule"));
        let tick_schedule = r
            .price_format
            .as_ref()
            .and_then(|pf| pf.increment_schedule.as_ref())
            .filter(|_| scheduled)
            .map(|rows| {
                rows.iter()
                    .map(|row| Ok((row.starts_at.parse()?, row.increment.parse()?)))
                    .collect::<std::result::Result<Vec<(f64, f64)>, std::num::ParseFloatError>>()
                    .map_err(|e| TsError::Stamp(format!("IncrementSchedule on {}: {e}", r.symbol)))
            })
            .transpose()?
            .unwrap_or_default();
        let (multiplier, tick) = match &r.price_format {
            None => (None, None),
            Some(_) if scheduled => (None, None),
            Some(pf) => (
                pf.multiplier
                    .as_deref()
                    .map(str::parse::<f64>)
                    .transpose()
                    .map_err(|e| TsError::Stamp(format!("PointValue on {}: {e}", r.symbol)))?,
                pf.increment
                    .as_deref()
                    .map(str::parse::<f64>)
                    .transpose()
                    .map_err(|e| TsError::Stamp(format!("Increment on {}: {e}", r.symbol)))?,
            ),
        };
        let quantity = |f: fn(&QuantityFormat) -> &Option<String>| {
            r.quantity_format
                .as_ref()
                .and_then(|q| f(q).as_deref())
                .and_then(|s| s.parse::<f64>().ok())
        };
        Ok(Self {
            qty_increment: quantity(|q| &q.increment),
            min_qty: quantity(|q| &q.minimum_trade_quantity),
            raw,
            symbol: r.symbol,
            root: r.root,
            asset_type: r.asset_type,
            expiration,
            exchange: r.exchange,
            future_type: r.future_type,
            underlying: r.underlying,
            multiplier,
            tick,
            tick_schedule,
        })
    }
}

/// One symbol the venue declined to resolve.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SymbolError {
    #[serde(rename = "Symbol")]
    pub symbol: String,
    #[serde(rename = "Error")]
    pub error: String,
    #[serde(rename = "Message")]
    pub message: String,
}

impl SymbolError {
    /// Does this error mean "the venue does not list this symbol", as opposed to
    /// "the request failed"? A generated superset expects many of the former and
    /// none of the latter, so the distinction decides whether a ladder is
    /// trustworthy or was silently truncated by a transport problem.
    #[must_use]
    pub fn is_not_listed(&self) -> bool {
        self.error.eq_ignore_ascii_case("NotFound")
    }
}

/// The decoded batch response: what resolved, and what did not.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolBatch {
    pub resolved: Vec<SymbolDetail>,
    pub errors: Vec<SymbolError>,
}

/// Decode a `GET /v3/marketdata/symbols/{list}` body.
///
/// Both arrays are optional in shape but their ABSENCE is not defaulted away: a
/// body carrying neither key is a response we do not understand, and it errors
/// rather than decoding to an empty chain that a caller would read as "this
/// product has no contracts".
pub fn decode_symbols_response(body: &serde_json::Value) -> Result<SymbolBatch> {
    if body.get("Symbols").is_none() && body.get("Errors").is_none() {
        return Err(TsError::InvalidRequest(
            "symbols response carries neither a Symbols nor an Errors array".into(),
        ));
    }
    let resolved = match body.get("Symbols").and_then(|s| s.as_array()) {
        None => Vec::new(),
        Some(arr) => arr
            .iter()
            .map(|v| {
                serde_json::from_value::<RawSymbol>(v.clone())
                    .map_err(TsError::Json)
                    .and_then(|r| SymbolDetail::from_raw(r, v.clone()))
            })
            .collect::<Result<Vec<_>>>()?,
    };
    let errors = match body.get("Errors").and_then(|s| s.as_array()) {
        None => Vec::new(),
        Some(arr) => arr
            .iter()
            .map(|v| serde_json::from_value::<SymbolError>(v.clone()).map_err(TsError::Json))
            .collect::<Result<Vec<_>>>()?,
    };
    Ok(SymbolBatch { resolved, errors })
}

/// The most symbols `GET /v3/marketdata/symbols/{symbols}` accepts in ONE
/// request.
///
/// > "List of valid symbols in comma separated format; for example
/// > `"MSFT,BTCUSD"`, **no more than 50 symbols per request.**"
///
/// (the v3 OpenAPI document
/// -- the `symbols` path parameter of `GetSymbolDetails`, read directly.)
///
/// # This is HALF the quote endpoints' cap, and that is the point
///
/// [`crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS`] and
/// [`crate::quotes::MAX_QUOTE_STREAM_SYMBOLS`] are **100**. Those paths differ
/// from this one by a single segment (`marketdata/quotes/{symbols}` vs
/// `marketdata/symbols/{symbols}`), take an identically-shaped comma-joined
/// list, and are validated by code that reads almost the same -- so a 51..=100
/// batch is a legal quote request and an illegal symbol-details request, and
/// nothing at the call site says so. That asymmetry is the entire reason each
/// endpoint carries its own constant rather than sharing one; see
/// [`crate::enforce_batch_cap`].
///
/// The boundary is inclusive by necessity, not by taste: the vendor accepts
/// exactly this number, so a `<` here would refuse a request it takes.
pub const MAX_SYMBOL_DETAIL_SYMBOLS: usize = 50;

/// Build the batch URL for `symbols`.
///
/// Refuses an empty list, any symbol carrying a comma (which would silently
/// split into two requested symbols and shift every subsequent result), and any
/// batch over [`MAX_SYMBOL_DETAIL_SYMBOLS`].
pub fn symbols_url(symbols: &[String]) -> Result<String> {
    if symbols.is_empty() {
        return Err(TsError::InvalidRequest("symbols batch is empty".into()));
    }
    crate::enforce_batch_cap(
        symbols.len(),
        MAX_SYMBOL_DETAIL_SYMBOLS,
        "/v3/marketdata/symbols/{symbols}",
        "symbol",
    )?;
    if let Some(bad) = symbols
        .iter()
        .find(|s| s.trim().is_empty() || s.contains(','))
    {
        return Err(TsError::InvalidRequest(format!(
            "symbol {bad:?} is empty or contains a comma (the batch separator)"
        )));
    }
    Ok(crate::v3_url(&format!(
        "marketdata/symbols/{}",
        symbols.join(",")
    )))
}

/// Fetch details for a batch of symbols in ONE request.
pub async fn get_symbol_details(client: &TsClient, symbols: &[String]) -> Result<SymbolBatch> {
    let url = symbols_url(symbols)?;
    let body = client.get_json(&url).await?;
    decode_symbols_response(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The continuous sentinel decodes to `None`, not to a year-1 date. A date
    /// would sort as the nearest expiry and be picked as the front contract.
    #[test]
    fn continuous_expiry_sentinel_is_none_not_year_one() {
        let body = serde_json::json!({
            "Symbols": [{
                "Symbol": "@NQ", "Root": "NQ", "AssetType": "FUTURE",
                "ExpirationDate": "0001-01-01T00:00:00Z"
            }],
            "Errors": []
        });
        let b = decode_symbols_response(&body).unwrap();
        assert_eq!(b.resolved[0].expiration, None);
        assert!(!b.resolved[0].is_live(NaiveDate::from_ymd_opt(2026, 7, 30).unwrap()));
    }

    /// `Underlying` names the dated contract a continuous series currently maps
    /// to. It is the only signal that a roll has happened, and a roll restates
    /// every historical bar in a back-adjusted series -- so a decoder that
    /// dropped this field leaves a stored
    /// copy silently stale from the roll onward.
    ///
    /// Shapes taken from a live batch measured 2026-08-03.
    #[test]
    fn underlying_decodes_on_continuous_and_is_absent_on_a_dated_outright() {
        let body = serde_json::json!({
            "Symbols": [
                {
                    "Symbol": "@ES", "Root": "ES", "AssetType": "FUTURE",
                    "ExpirationDate": "0001-01-01T00:00:00Z",
                    "Underlying": "ESU26",
                    "Description": "E-mini S&P 500 Continuous Contract [Sep26]"
                },
                {
                    "Symbol": "ESU26", "Root": "ES", "AssetType": "FUTURE",
                    "ExpirationDate": "2026-09-18T00:00:00Z"
                }
            ],
            "Errors": []
        });
        let b = decode_symbols_response(&body).unwrap();

        // The continuous series names its current front contract.
        assert_eq!(b.resolved[0].underlying.as_deref(), Some("ESU26"));
        assert_eq!(b.resolved[0].expiration, None);

        // A dated outright has no underlying of its own. Absent, not empty --
        // an empty string would compare unequal to itself across a roll check.
        assert_eq!(b.resolved[1].underlying, None);
    }

    /// A body we do not recognise must not decode to an empty chain -- that
    /// reads to a caller as "this product has no contracts", which is a wrong
    /// answer wearing the shape of a right one.
    #[test]
    fn unrecognised_body_refuses_rather_than_returning_an_empty_chain() {
        let err = decode_symbols_response(&serde_json::json!({"Message": "nope"})).unwrap_err();
        assert!(format!("{err}").contains("neither a Symbols nor an Errors"));
    }

    /// Vendor ADDITIONS are tolerated (the crate-wide envelope split); a missing
    /// REQUIRED field still fails loudly.
    #[test]
    fn additive_vendor_field_is_tolerated_but_an_omission_is_not() {
        let ok = serde_json::json!({
            "Symbols": [{
                "Symbol": "NQU26", "Root": "NQ", "AssetType": "FUTURE",
                "ExpirationDate": "2026-09-18T00:00:00Z",
                "SomeFieldTradeStationAddedLater": 42
            }], "Errors": []
        });
        assert!(decode_symbols_response(&ok).is_ok());

        let missing_root = serde_json::json!({
            "Symbols": [{ "Symbol": "NQU26", "AssetType": "FUTURE" }], "Errors": []
        });
        assert!(decode_symbols_response(&missing_root).is_err());
    }

    #[test]
    fn a_comma_in_a_symbol_refuses_rather_than_shifting_the_batch() {
        let err = symbols_url(&["NQU26,MNQU26".to_string()]).unwrap_err();
        assert!(format!("{err}").contains("comma"));
        assert!(symbols_url(&[]).is_err());
    }

    #[test]
    fn batch_url_is_a_v3_url_with_a_comma_separated_list() {
        let u = symbols_url(&["NQU26".to_string(), "MNQU26".to_string()]).unwrap();
        assert_eq!(
            u,
            "https://api.tradestation.com/v3/marketdata/symbols/NQU26,MNQU26"
        );
    }

    fn n_symbols(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("SYM{i}")).collect()
    }

    /// The cap boundary. 50 must build -- `futures_discover`'s `BATCH_SIZE` is
    /// exactly 50 and ships today, so an exclusive bound here would break a
    /// working caller. 51 refuses, naming the count and the cap.
    #[test]
    fn fifty_symbols_build_and_fifty_one_refuse() {
        assert!(
            symbols_url(&n_symbols(MAX_SYMBOL_DETAIL_SYMBOLS)).is_ok(),
            "the shipping caller chunks to exactly 50"
        );
        let err = symbols_url(&n_symbols(MAX_SYMBOL_DETAIL_SYMBOLS + 1)).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("51 symbols"), "{msg}");
        assert!(msg.contains("at most 50"), "{msg}");
        assert!(
            msg.contains("/v3/marketdata/symbols/{symbols}"),
            "the refusal names WHICH endpoint's cap: {msg}"
        );
    }

    /// The 100-vs-50 distinction, pinned from the side that gets conflated
    /// UPWARD: this endpoint's cap is not the quote endpoints' cap, and a batch
    /// sized for a quote request is refused here.
    #[test]
    fn the_symbol_detail_cap_is_half_the_quote_cap_and_is_enforced_separately() {
        assert_eq!(MAX_SYMBOL_DETAIL_SYMBOLS, 50, "symbol detail cap");
        assert_eq!(
            crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS,
            100,
            "quote snapshot cap"
        );
        assert_ne!(
            MAX_SYMBOL_DETAIL_SYMBOLS,
            crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS,
            "one path segment apart, and NOT the same cap"
        );

        let quote_sized = n_symbols(crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS);
        assert!(crate::quotes::quotes_url(&quote_sized).is_ok());
        assert!(
            symbols_url(&quote_sized).is_err(),
            "a batch the quotes endpoint accepts is too big for this one"
        );
    }
}
