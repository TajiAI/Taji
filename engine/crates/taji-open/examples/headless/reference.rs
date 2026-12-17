//! `fake`'s reference and tick products for [`crate::fake::SYMBOL`]: its
//! `instrument`, `search` and `screener` rows (all known from [`crate::book::OPEN`])
//! and its `status`, `statistics` and `imbalance` rows stamped inside the first
//! minute of that session, as the product rows of the trading crate take them.

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::reference::details;
use taji_plugin::vendor::{Rows, Unit, VendorError};

use crate::book::{self, OPEN};
use crate::fake::SYMBOL;

/// The products [`read`] answers.
pub const SERVES: [DataProduct; 6] = [
    DataProduct::Instrument,
    DataProduct::Search,
    DataProduct::Screener,
    DataProduct::Status,
    DataProduct::Statistics,
    DataProduct::Imbalance,
];

const NS: i64 = 1_000_000_000;
pub const NAME: &str = "Fake Corp";
/// The screener's volume: the session's 390 one-minute bars of 1000 shares.
pub const VOLUME: i64 = 390_000;

/// The ticks as `(seconds past OPEN, row)`, a row's own columns beside its stamps.
fn ticks(product: DataProduct) -> Vec<(i64, Value)> {
    match product {
        DataProduct::Status => vec![
            (
                0,
                json!({ "action": "halt", "reason": "news pending", "trading_event": "halt",
                    "is_trading": false, "is_quoting": false, "is_short_restricted": false }),
            ),
            (
                60,
                json!({ "action": "resume", "reason": "news released", "trading_event": "resume",
                    "is_trading": true, "is_quoting": true, "is_short_restricted": false }),
            ),
        ],
        DataProduct::Statistics => vec![
            (
                0,
                json!({ "stat": "close", "price": "100.01", "quantity": "1000" }),
            ),
            (1, json!({ "stat": "high_52w", "price": "150.00" })),
        ],
        DataProduct::Imbalance => vec![(
            2,
            json!({ "ref_price": "101.15", "indicative_price": "101.20", "paired_qty": "5000",
                "imbalance_qty": "1200", "side": "buy", "auction": "open" }),
        )],
        _ => Vec::new(),
    }
}

/// `ask`'s body: the symbol's one row of `instrument`, `search` and `screener`
/// (a search keeping it only where its text is in the symbol or the name), or
/// the ticks of `status`, `statistics` and `imbalance` inside `[from, to)`.
pub fn read(ask: &Unit) -> Result<Value, VendorError> {
    if ask.symbol().is_some_and(|symbol| symbol != SYMBOL) {
        return Err(VendorError::NoSource(format!(
            "fake lists {SYMBOL} alone, not {}",
            ask.symbol().unwrap_or_default()
        )));
    }
    let known =
        json!({ "symbol": SYMBOL, "item": format!("equity:{SYMBOL}"), "knowable_utc": OPEN });
    let with = |row: Value| {
        let mut all = known.clone();
        all.as_object_mut()
            .expect("an object")
            .extend(row.as_object().expect("an object").clone());
        all
    };
    let rows = match ask.product {
        DataProduct::Instrument => vec![with(json!({
            "class": "equity", "kind": "stock", "exchange": "NASDAQ", "currency": "USD",
            "tick_size": "0.01", "tick_schedule": [], "min_quantity": "1", "tradable": true,
            "shortable": true, "fractionable": false, "listed_date": "2020-01-02",
        }))],
        DataProduct::Search => {
            let text = ask.words.get("search").map(|text| text.to_lowercase());
            let found = text.is_none_or(|text| {
                SYMBOL.to_lowercase().contains(&text) || NAME.to_lowercase().contains(&text)
            });
            found
                .then(|| {
                    with(json!({
                        "provider": "fake", "served_by": [], "name": NAME, "class": "equity",
                        "kind": "stock", "exchange": "NASDAQ", "active": true, "delisted": false,
                    }))
                })
                .into_iter()
                .collect()
        }
        DataProduct::Screener => vec![with(json!({
            "rank": 1, "name": NAME, "last": "101.15", "change": "1.15", "change_pct": "1.15",
            "volume": VOLUME.to_string(),
        }))],
        product => {
            let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
            ticks(product)
                .into_iter()
                .filter(|(t, _)| (from..to).contains(&(OPEN + t)))
                .map(|(t, mut row)| {
                    let at = (OPEN + t) * NS;
                    row.as_object_mut().expect("an object").extend(
                        json!({ "symbol": SYMBOL, "ts_utc": OPEN + t, "ts_event": at, "ts_init": at })
                            .as_object()
                            .expect("an object")
                            .clone(),
                    );
                    row
                })
                .collect()
        }
    };
    Ok(json!({ "rows": rows, "served_by": [crate::fake::ID] }))
}

/// `fake`'s details row of [`SYMBOL`].
pub fn details() -> details::Row {
    details::Row {
        symbol: SYMBOL.to_string(),
        item: format!("equity:{SYMBOL}"),
        knowable_utc: OPEN,
        ..details::Row::default()
    }
}

/// `raw`'s typed rows of `product`: each body row less the `ts_utc` the hub
/// stamps a range by; depth is the book's.
pub fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    let rows = || {
        raw["rows"].as_array().into_iter().flatten().map(|row| {
            let mut row = row.clone();
            row.as_object_mut().expect("an object").remove("ts_utc");
            row
        })
    };
    macro_rules! typed {
        ($kind:ident) => {
            Rows::$kind(
                rows()
                    // A row the schema refuses is the fake's defect or the schema's: never dropped.
                    .map(|row| serde_json::from_value(row).expect("fake's row decodes"))
                    .collect(),
            )
        };
    }
    match product {
        DataProduct::Instrument => typed!(Instrument),
        DataProduct::Search => typed!(Search),
        DataProduct::Screener => typed!(Screener),
        DataProduct::Status => typed!(Status),
        DataProduct::Statistics => typed!(Statistics),
        DataProduct::Imbalance => typed!(Imbalance),
        other => book::rows(other, raw, seen),
    }
}
