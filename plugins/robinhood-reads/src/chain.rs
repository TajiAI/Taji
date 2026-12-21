//! A Robinhood chain read, composed once over either transport: agentic's
//! tool calls or web's REST `GET`s answer the same bodies, so a provider names
//! only its [`ChainCalls`].

use bytes::Bytes;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::{ChainRow, Expiry, Probability};
use taji_plugin::vendor::brokerage::facts::Settlement;
use taji_plugin::vendor::brokerage::intent::occ_symbol;
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{InstrumentClass, OptionRight, ProviderId};
use taji_plugin::vendor::chain::ChainWindow;
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Unit, VendorError};

use crate::market;

/// The contract's chain and read helpers, by the module name the bodies below
/// were written against.
mod products {
    pub(super) use taji_plugin::vendor::chain::{
        centred, chain_body, listing_body, per_expiry, windowed,
    };
    pub(super) use taji_plugin::vendor::read::{chain_window, count, underlying};
}

/// One transport's chain calls, each answering what `market`'s decoders read.
pub trait ChainCalls {
    /// The underlying's spot pages; `None` where the venue refuses it.
    fn spot(
        &self,
        underlying: &str,
        index: bool,
    ) -> impl Future<Output = Result<Option<Raw>, VendorError>> + Send;
    /// Listing rows (`decode_option_chains`' shape) and their pages.
    fn listing(
        &self,
        underlying: &str,
    ) -> impl Future<Output = Result<(Vec<Value>, Raw), VendorError>> + Send;
    /// One expiry's active contracts (`decode_option_instruments`' shape),
    /// every page, over the `listing` rows.
    fn instruments(
        &self,
        underlying: &str,
        listed: &[Value],
        expiry: &str,
    ) -> impl Future<Output = Result<(Vec<Value>, Raw), VendorError>> + Send;
    /// The kept contracts' quotes, chunked.
    fn quotes(&self, contracts: &[Value]) -> impl Future<Output = Result<Raw, VendorError>> + Send;
    /// Stateless, so a replay decodes with no client: this transport's pages
    /// as frames, `answered` (UTC seconds) the instant a quote stating none
    /// stands at.
    fn held(
        frames: &[Value],
        underlying: &str,
        answered: i64,
    ) -> Result<market::ChainFrames, String>;
}

/// `part`'s calls after `raw`'s.
pub fn joined(raw: &mut Raw, part: Raw) {
    raw.request.extend(part.request);
    raw.pages.extend(part.pages);
}

/// The spot a chain's frames price: an equity's last trade, an index's value.
fn spot_price(frames: &market::ChainFrames) -> Option<Decimal> {
    let row = frames.spot.as_ref()?;
    px::from_json(&row["last_trade_price"]).or_else(|| px::from_json(&row["value"]))
}

/// The contracts of one expiry a chain read quotes: those inside `window`, then
/// its `strikes` nearest `spot`.
fn kept_contracts(
    underlying: &str,
    contracts: Vec<Value>,
    window: &ChainWindow,
    spot: Option<Decimal>,
) -> Vec<Value> {
    let listed = contracts
        .iter()
        .filter_map(|c| contract_row(underlying, c))
        .collect();
    let mut kept = products::windowed(listed, window, spot);
    if let Some(n) = window.strikes {
        kept = products::centred(kept, spot, n);
    }
    let kept: Vec<String> = kept.into_iter().map(|r| r.contract).collect();
    contracts
        .into_iter()
        .filter(|c| contract_row(underlying, c).is_some_and(|r| kept.contains(&r.contract)))
        .collect()
}

/// A chain ask's every vendor call through `cx`, in order: the underlying's
/// spot, the listing, then each expiry inside the window (and `root`) as its
/// own gate call ([`products::per_expiry`]), its contracts and the quotes of
/// those it keeps; on `strikes=0` the listing alone. Then what no answer
/// states, the expiries refused and the instant the last call answered. A spot
/// the venue refuses is no spot.
pub async fn chains_raw<C: ChainCalls>(cx: &Cx, ask: &Unit, calls: &C) -> Result<Raw, VendorError> {
    let (underlying, class) = products::underlying(ask)?;
    let now = taji_plugin::clock::now().as_second();
    let window = products::chain_window(ask, now)?;
    let (spot, listed) = tokio::join!(
        cx.call(calls.spot(&underlying, class == InstrumentClass::Index)),
        cx.call(calls.listing(&underlying)),
    );
    let (spot, (listed, listing)) = (spot?, listed?);
    let mut raw = market::raw_of(listing.format);
    let mut price = None;
    if let Some(spot) = spot {
        let frames = market::frames(&spot.pages).map_err(|e| VendorError::Vendor(e.to_string()))?;
        price = spot_price(&C::held(&frames, &underlying, now).map_err(VendorError::Vendor)?);
        joined(&mut raw, spot);
    }
    joined(&mut raw, listing);
    let mut warnings = Vec::new();
    if window.strikes != Some(0) {
        let mut dates: Vec<jiff::civil::Date> = listed
            .iter()
            .filter_map(|row| {
                let date = row["expiration_date"].as_str()?.parse().ok()?;
                let root = row["chain_symbol"].as_str()?;
                ((window.from..=window.to).contains(&date)
                    && window.root.as_ref().is_none_or(|r| r == root))
                .then_some(date)
            })
            .collect();
        dates.sort_unstable();
        dates.dedup();
        let groups = dates
            .into_iter()
            .map(|d| (d.to_string(), d.to_string()))
            .collect();
        let (underlying, listed, window) = (&underlying, &listed, &window);
        let (parts, refused) = products::per_expiry(groups, |date: String| async move {
            cx.call(async {
                let (contracts, mut raw) = calls.instruments(underlying, listed, &date).await?;
                let contracts = kept_contracts(underlying, contracts, window, price);
                joined(&mut raw, calls.quotes(&contracts).await?);
                Ok(vec![raw])
            })
            .await
        })
        .await?;
        parts.into_iter().for_each(|part| joined(&mut raw, part));
        warnings = refused;
    }
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let told = json!({"chain_read": {"warnings": warnings, "answered_us": answered_us}});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// The chain [`chains_raw`]'s `pages` answer as `provider`'s, windowed at
/// `at_utc` and stamped when its last call answered, so nothing reads it
/// knowable before it was: on `strikes=0` the listing, else each expiry's
/// contracts cut as the read cut them, joined to their quotes.
pub fn chain_answer<C: ChainCalls>(
    pages: &[Bytes],
    ask: &Unit,
    at_utc: i64,
    provider: ProviderId,
) -> Result<Value, String> {
    let (underlying, _) = products::underlying(ask).map_err(|e| e.to_string())?;
    let window = products::chain_window(ask, at_utc).map_err(|e| e.to_string())?;
    let (told, frames): (Vec<Value>, Vec<Value>) = market::frames(pages)
        .map_err(|e| e.to_string())?
        .into_iter()
        .partition(|frame| frame.get("chain_read").is_some());
    let told = told
        .first()
        .map(|told| &told["chain_read"])
        .ok_or("no chain_read in the answer")?;
    let answered_us = told["answered_us"]
        .as_i64()
        .ok_or("no answered_us in the answer")?;
    let warnings = serde_json::from_value(told["warnings"].clone()).map_err(|e| e.to_string())?;
    let answered = answered_us.div_euclid(1_000_000);
    let held = C::held(&frames, &underlying, answered)?;
    let spot = spot_price(&held);
    let mut body = if window.strikes == Some(0) {
        let listed = held
            .listed
            .iter()
            .filter_map(|row| {
                Some(Expiry::listed(
                    row["expiration_date"].as_str()?.parse().ok()?,
                    row["chain_symbol"].as_str()?.to_string(),
                    window.today,
                ))
            })
            .collect();
        products::listing_body(&underlying, provider, spot, listed, &window, warnings)
    } else {
        let mut by_date: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
        for contract in held.contracts {
            let date = contract["expiration_date"].as_str().unwrap_or_default();
            by_date.entry(date.to_string()).or_default().push(contract);
        }
        let rows = by_date
            .into_values()
            .flat_map(|contracts| {
                let contracts = market::join_listing(contracts, &held.listed);
                let kept = kept_contracts(&underlying, contracts, &window, spot);
                market::join_chain(kept, &held.quotes, answered)
            })
            .filter_map(|c| contract_row(&underlying, &c))
            .collect();
        products::chain_body(&underlying, provider, spot, rows, &window, warnings)
    };
    body["ts"] = json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
    Ok(body)
}

/// One contract joined to its quote: spelled OCC off its chain symbol, its
/// ladder off its `min_ticks` and its net's off its chain's
/// `min_ticks_multileg` ([`market::join_listing`]), the quote stamped its own
/// time where the venue quoted one.
pub fn contract_row(underlying: &str, c: &Value) -> Option<ChainRow> {
    let expiry: jiff::civil::Date = c["expiration_date"].as_str()?.parse().ok()?;
    let right = match c["type"].as_str()? {
        "call" => OptionRight::Call,
        "put" => OptionRight::Put,
        _ => return None,
    };
    let occ = occ_symbol(
        c["chain_symbol"].as_str()?,
        expiry,
        px::from_json(&c["strike"])?,
        right,
    )?;
    let mut row = ChainRow::listing(underlying, &occ)?;
    row.facts.multiplier = px::from_json(&c["multiplier"]);
    row.facts.ticks = market::min_ticks(&c["min_ticks"]);
    row.facts.spread_ticks = market::min_ticks(&c["min_ticks_multileg"]);
    row.facts.settlement = c["settle_on_open"].as_bool().map(|on_open| {
        if on_open {
            Settlement::Am
        } else {
            Settlement::Pm
        }
    });
    row.tradable = c["tradability"].as_str().map(|t| t == "tradable");
    row.bid = px::from_json(&c["bid"]);
    row.ask = px::from_json(&c["ask"]);
    row.bid_size = products::count(&c["bid_size"]).ok()?;
    row.ask_size = products::count(&c["ask_size"]).ok()?;
    if row.bid.is_some() || row.ask.is_some() {
        row.ts = c["ts_utc"]
            .as_i64()
            .and_then(|t| jiff::Timestamp::from_second(t).ok());
    }
    row.volume = products::count(&c["volume"]).ok()?;
    row.open_interest = products::count(&c["open_interest"]).ok()?;
    row.iv = px::from_json(&c["implied_volatility"]);
    row.delta = px::from_json(&c["delta"]);
    row.gamma = px::from_json(&c["gamma"]);
    row.theta = px::from_json(&c["theta"]);
    row.vega = px::from_json(&c["vega"]);
    row.rho = px::from_json(&c["rho"]);
    row.breakeven = px::from_json(&c["break_even"]);
    let (be_iv, be_short_iv) = (
        px::from_json(&c["chance_of_profit_long"]),
        px::from_json(&c["chance_of_profit_short"]),
    );
    row.probability = (be_iv.is_some() || be_short_iv.is_some()).then_some(Probability {
        itm: None,
        otm: None,
        be: None,
        itm_iv: None,
        otm_iv: None,
        be_iv,
        be_short_iv,
    });
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contract_row_takes_breakeven_and_chances_of_profit() {
        let mut c = json!({"chain_symbol": "ZZA", "expiration_date": "2026-12-24",
            "strike": "10.0000", "type": "call", "break_even": 11.5,
            "chance_of_profit_long": 0.4, "chance_of_profit_short": 0.6});
        let row = contract_row("ZZA", &c).unwrap();
        let d = |s: &str| Some(s.parse::<Decimal>().unwrap());
        assert_eq!(row.breakeven, d("11.5"));
        let p = row.probability.unwrap();
        assert_eq!((p.be_iv, p.be_short_iv), (d("0.4"), d("0.6")));
        c["break_even"] = Value::Null;
        let row = contract_row("ZZA", &c).unwrap();
        assert_eq!(row.breakeven, None);
        c["chance_of_profit_long"] = Value::Null;
        c["chance_of_profit_short"] = Value::Null;
        assert_eq!(contract_row("ZZA", &c).unwrap().probability, None);
    }
}
