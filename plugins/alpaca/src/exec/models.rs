//! Alpaca REST wire DTOs (deserialize-only) for the execution surface.
//!
//! These mirror Alpaca's JSON response envelopes. They are EXTERNAL-API DTOs, not
//! persisted/owned structs, so (deliberately, and as the no-silent-default
//! rule allows for external DTOs): unknown fields are IGNORED, not denied -- Alpaca adds response
//! fields over time; `deny_unknown_fields` would brittle-fail on every API
//! addition. The no-silent-default rule guards OUR persisted data (see
//! `taji_plugin::vendor::brokerage::execution`'s `OrderSnapshot`/`InstrumentPosition`, which DO
//! carry `deny_unknown_fields` -- those are owned, journal-bound types), not a
//! third party's evolving envelope. Nullable fields are `Option<_>`; monetary/
//! quantity fields arrive as STRINGS (Alpaca encodes decimals as strings) and are
//! parsed at the call site.
//!
//! Field names were taken from a captured real response, whose shape `OPG_FIXTURE`
//! below keeps with generated values, and are verified against it by the unit test below.

use serde::Deserialize;

/// `GET /v2/account` -- the subset the exec client reads.
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaAccount {
    pub id: String,
    pub account_number: String,
    pub status: String,
    pub currency: String,
    pub cash: String,
    /// Total account value = cash + long market value - short market value (Alpaca `equity`).
    pub equity: String,
    pub buying_power: String,
    pub regt_buying_power: String,
    pub options_buying_power: Option<String>,
    pub non_marginable_buying_power: Option<String>,
    pub maintenance_margin: Option<String>,
    /// A number on the paper key, so kept as sent and rendered as text.
    pub options_trading_level: Option<serde_json::Value>,
    pub multiplier: String,
    pub shorting_enabled: bool,
    pub trading_blocked: bool,
    pub account_blocked: bool,
}

/// `POST /v2/orders` response and `GET /v2/orders[/{id}]` -- the Alpaca order
/// object. Also decodes the `trade_updates` WS `data.order` sub-object directly
/// (same shape; see `exec::ws`'s module doc comment).
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaOrder {
    pub id: String,
    pub client_order_id: String,
    pub symbol: String,
    /// `us_equity` | `us_option` | `crypto`; absent reads as not crypto.
    #[serde(default)]
    pub asset_class: String,
    pub qty: Option<String>,
    /// Set in place of `qty` on a dollar-sized order.
    pub notional: Option<String>,
    pub filled_qty: String,
    pub filled_avg_price: Option<String>,
    pub side: String,
    /// Alpaca emits both `type` and `order_type`; `type` is the canonical one.
    #[serde(rename = "type")]
    pub order_type: String,
    pub time_in_force: String,
    pub status: String,
    pub limit_price: Option<String>,
    /// `""` for a simple order, `"bracket"`/`"oco"`/`"oto"`/`"mleg"` otherwise.
    /// The PARENT is the order; its class decides how its children fold into it.
    pub order_class: Option<String>,
    pub stop_price: Option<String>,
    /// `buy_to_open` | `buy_to_close` | `sell_to_open` | `sell_to_close`; read for an option order.
    #[serde(default)]
    pub position_intent: Option<String>,
    /// The venue-minted child legs of a bracket/OCO/mleg group. Populated on the
    /// POST response and on nested reads (measured 2026-09-03: an mleg parent
    /// carried its four children on the POST response with no `nested` param).
    /// Children are NOT independent orders to stadium (they carry no
    /// `client_order_id` this adapter staked); `orders_impl` keeps them here,
    /// `snapshot_from_mleg_parent` reads them as legs and a group parent's
    /// snapshot carries their executions.
    pub legs: Option<Vec<AlpacaOrder>>,
    pub created_at: String,
    pub submitted_at: Option<String>,
    pub filled_at: Option<String>,
    pub canceled_at: Option<String>,
    pub expired_at: Option<String>,
    pub failed_at: Option<String>,
    /// On a replaced order, the id of the order that replaced it.
    #[serde(default)]
    pub replaced_by: Option<String>,
    /// On a replacement, the id of the order it replaced.
    #[serde(default)]
    pub replaces: Option<String>,
    /// On a replacement, the fills it reports that are the orders' it replaced, each under
    /// the id that order's own read reports it by. Set by the adapter, never on the wire.
    #[serde(skip)]
    pub carried: Vec<taji_plugin::vendor::brokerage::Execution>,
}

/// One execution, `GET /v2/account/activities/FILL` (`order_id` filter).
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaFill {
    pub id: String,
    pub order_id: String,
    pub qty: String,
    pub cum_qty: String,
    pub price: String,
    pub side: String,
    pub symbol: String,
    pub transaction_time: String,
}

/// One `FEE` or `CFEE` non-trade activity, `GET /v2/account/activities`.
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaFeeActivity {
    pub id: String,
    pub activity_type: String,
    #[serde(default)]
    pub activity_sub_type: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub net_amount: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// `GET /v2/positions` -- the subset the reconcile/flatten path reads.
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaPosition {
    pub symbol: String,
    /// `us_equity` | `us_option` | `crypto`; absent reads as not crypto.
    #[serde(default)]
    pub asset_class: String,
    pub asset_id: String,
    pub qty: String,
    pub side: String,
    pub avg_entry_price: String,
    pub current_price: Option<String>,
    pub market_value: Option<String>,
}

/// `GET /v2/options/contracts` -- one page. Measured 2026-09-23 on paper
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaOptionContracts {
    pub option_contracts: Vec<AlpacaOptionContract>,
    pub next_page_token: Option<String>,
}

/// One row of [`AlpacaOptionContracts`]: the subset an order is spelled from.
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaOptionContract {
    pub id: String,
    /// OCC, unpadded (`F261016C00025000`).
    pub symbol: String,
    pub underlying_symbol: String,
    pub expiration_date: String,
    pub strike_price: String,
    /// `call` | `put`.
    #[serde(rename = "type")]
    pub right: String,
    pub tradable: bool,
    pub close_price: Option<String>,
}

/// `GET /v3/clock` -- one row per market asked.
#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaClocks {
    pub clocks: Vec<AlpacaMarketClock>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaMarketClock {
    pub market: AlpacaMarket,
    pub next_market_open: String,
    pub next_market_close: String,
    /// `closed`, `pre`, `core`, `lunch` or `post`.
    pub phase: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AlpacaMarket {
    pub acronym: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A MOO (`opg`) order response in `paper-api.alpaca.markets`'s shape, values generated.
    const OPG_FIXTURE: &str = r#"{"id":"00000000-0000-0000-0000-000000000293","client_order_id":"00000000-0000-0000-0000-000000000324","created_at":"2026-06-30T01:15:00.00000000Z","updated_at":"2026-06-30T01:15:00.00100000Z","submitted_at":"2026-06-30T01:15:00.00000000Z","filled_at":null,"expired_at":null,"canceled_at":null,"failed_at":null,"replaced_at":null,"replaced_by":null,"replaces":null,"asset_id":"00000000-0000-0000-0000-000000000301","symbol":"AAPL","asset_class":"us_equity","notional":null,"qty":"1","filled_qty":"0","filled_avg_price":null,"order_class":"","order_type":"market","type":"market","side":"buy","position_intent":"buy_to_open","time_in_force":"opg","limit_price":null,"stop_price":null,"status":"accepted","extended_hours":false,"legs":null,"trail_percent":null,"trail_price":null,"hwm":null,"subtag":null,"source":null,"expires_at":"2026-06-30T20:00:00Z"}"#;

    #[test]
    fn alpaca_order_deserializes_real_opg_response() {
        // A paper `opg` order response's shape: fails loudly if Alpaca's shape drifts from the DTO.
        let order: AlpacaOrder =
            serde_json::from_str(OPG_FIXTURE).expect("AlpacaOrder must deserialize the real frame");

        assert_eq!(order.symbol, "AAPL");
        assert_eq!(order.side, "buy");
        assert_eq!(order.order_type, "market"); // from `type`
        assert_eq!(order.time_in_force, "opg"); // MOO
        assert_eq!(order.status, "accepted");
        assert_eq!(order.qty.as_deref(), Some("1"));
        assert_eq!(order.filled_qty, "0");
        // Nullable-while-unfilled fields must parse as None, not error.
        assert!(order.filled_avg_price.is_none());
        assert!(order.filled_at.is_none());
        assert!(order.limit_price.is_none());
        assert!(!order.id.is_empty());
        assert!(!order.client_order_id.is_empty());
    }
}
