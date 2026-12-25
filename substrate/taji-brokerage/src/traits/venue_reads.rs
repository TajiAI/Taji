//! `VenueReads` — the account reads that are not order flow.
//!
//! The money on an account and whether the venue's bell has rung are facts
//! `ExecutionOps` does not carry and must not grow for: nothing here places,
//! amends or cancels anything. A root binds one of these beside its adapter so
//! the engine above can ask a venue for its own numbers without naming the
//! vendor type that answers.

use std::future::Future;
use std::pin::Pin;

use crate::error::BrokerageError;
use crate::groups::Membership;

/// A venue read's boxed answer.
type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// The venue's own money on an account, verbatim: decimal TEXT as it was sent,
/// never parsed and never summed. Nothing here is derived, so nothing here can
/// disagree with the venue about what a figure means.
///
/// Only `equity` is required, because it is the one figure every venue in scope
/// reports. A venue that does not publish the others answers `None` rather than
/// an empty string or a locally derived stand-in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Money {
    /// The ISO code the figures are kept in (`JPY`), as the venue states it; absent where it states none, read as dollars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// The venue's cash balance.
    pub cash: Option<String>,
    /// The account's net liquidating value, the one figure every venue states.
    pub equity: String,
    /// The venue's general buying power; the route weighs an order against it unless a narrower figure below applies.
    pub buying_power: Option<String>,
    /// The key-and-secret venue's alone.
    pub regt_buying_power: Option<String>,
    /// The key-and-secret venue's alone; the route weighs an option against it, falling back to `buying_power`.
    pub options_buying_power: Option<String>,
    /// The key-and-secret venue's alone; the route weighs crypto against it, falling back to `buying_power`.
    pub non_marginable_buying_power: Option<String>,
    /// The venue's maintenance margin requirement across the account.
    pub maintenance_margin: Option<String>,
    /// The venue's approval level for options, such as `AccountDetail.OptionApprovalLevel` or an `option_level` digit, off the account listing at bind; the route refuses an option on `no options level` and `options level under spreads`.
    pub options_level: Option<String>,
    /// The venue's own flag beside its money: the account may sell short, `false` on a cash account, which the route weighs as `shorting disabled`.
    pub shorting_enabled: Option<bool>,
    /// When the venue answered, Unix seconds.
    pub asof_utc: i64,
}

impl Money {
    /// Whether the figures are dollars: a reader that sizes, weighs or sums them asks first.
    #[must_use]
    pub fn in_dollars(&self) -> bool {
        (self.currency.as_deref()).is_none_or(|code| code.eq_ignore_ascii_case("USD"))
    }
}

/// The venue's own margin and liquidation state, decimals as text.
/// A figure the venue did not send is `None`, never `"0"`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Margin {
    /// The venue's initial margin requirement (Tradovate's `initialMargin`); Schwab states none.
    pub initial: Option<String>,
    /// The venue's maintenance margin requirement (Tradovate's `maintenanceMargin`, Schwab's `maintenanceRequirement`).
    pub maintenance: Option<String>,
    /// The venue's margin-in-use figure (Tradovate's `totalUsedMargin`, Schwab's `marginBalance`).
    pub used: Option<String>,
    /// The margin the venue holds against open positions (Tradovate's `positionMargin`); Schwab states none.
    pub position: Option<String>,
    /// Net liquidating value at which the venue liquidates the account.
    pub auto_liq_level: Option<String>,
    /// Net liquidating value at which the venue allows closing trades only.
    pub liq_only_level: Option<String>,
    /// The account may only reduce positions.
    pub liquidation_only: Option<bool>,
    /// The venue's risk desk's last action on the account, its own word.
    pub admin_action: Option<String>,
    pub limits: Option<AutoLiq>,
    /// When the venue answered, Unix seconds.
    pub asof_utc: i64,
}

/// The venue's auto-liquidation thresholds on an account, as the user set
/// them in the venue's own app.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AutoLiq {
    /// The day's loss at which the venue liquidates the account.
    pub daily_loss: Option<String>,
    /// The week's loss at which the venue liquidates the account.
    pub weekly_loss: Option<String>,
    /// The day's profit at which the venue liquidates the account.
    pub daily_profit: Option<String>,
    /// The week's profit at which the venue liquidates the account.
    pub weekly_profit: Option<String>,
    /// The trailing maximum drawdown at which the venue liquidates the account; `trailing_max_drawdown_mode` names how it trails.
    pub trailing_max_drawdown: Option<String>,
    /// The venue's `trailingMaxDrawdownLimit`, in dollars; the venue documents
    /// no more of it.
    pub trailing_max_drawdown_limit: Option<String>,
    /// The margin percentage at which the venue liquidates the account.
    pub margin_pct: Option<String>,
    /// The day's loss at which the venue allows closing trades only.
    pub daily_loss_liq_only: Option<String>,
    /// The margin percentage at which the venue allows closing trades only.
    pub margin_pct_liq_only: Option<String>,
    /// `EOD` or `RealTime`, the venue's word.
    pub trailing_max_drawdown_mode: Option<String>,
}

/// One fee the venue charged the account outside any fill (its fee activities
/// carry no order id): booked against the day, never a fill.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "FeeRow"))]
pub struct Fee {
    /// The venue's id of the fee activity.
    pub id: String,
    /// Unix seconds.
    pub at_utc: i64,
    /// The venue's own sub-type word: `TAF`, `REG`, `CFEE`.
    pub kind: String,
    /// What it was charged on, in the venue's spelling; `null` where the venue
    /// names nothing.
    pub symbol: Option<String>,
    /// USD at the venue's sign, a charge negative; `0` on a fee paid in the
    /// asset, which already reached the position.
    pub amount: rust_decimal::Decimal,
    /// The venue's own words for it (`Coinbase Transaction Fee`); `null` where
    /// it gives none.
    pub description: Option<String>,
}

/// One execution the venue reports on the account, whoever placed the order;
/// the fills read lists the ones whose order no journal of ours names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VenueFill {
    pub instrument: crate::intent::Instrument,
    pub side: crate::intent::Side,
    pub qty: rust_decimal::Decimal,
    pub price: rust_decimal::Decimal,
    /// Unix seconds.
    pub at: i64,
    pub order_id: String,
    pub execution_id: String,
}

/// Whether the venue is open, and when it next is — the venue's clock, not the
/// machine's. `next_open`/`next_close` are RFC-3339 as sent, at the venue's own
/// offset.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VenueClock {
    /// Whether the venue's market is open now.
    pub is_open: bool,
    /// The next open, RFC-3339.
    pub next_open: String,
    /// The next close, RFC-3339.
    pub next_close: String,
    /// When the venue answered, Unix seconds.
    pub asof_utc: i64,
}

/// One route the venue lists, as sent: `id` is the word an order names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VenueRoute {
    /// The word an order names to take this route.
    pub id: String,
    /// The route's display name, as the venue lists it.
    pub name: String,
    /// The asset types the route takes, in the venue's words.
    pub asset_types: Vec<String>,
}

/// Read-only account surface, consumed as `Arc<dyn VenueReads>` — boxed futures
/// rather than `async fn`, for [`ExecutionOps`](crate::traits::ExecutionOps)'
/// reason exactly: an `async fn` in a trait is not dyn-compatible.
pub trait VenueReads: Send + Sync {
    /// The account's money as the venue reports it. `Err` is "the venue would
    /// not answer", which a caller holding a previous value must not read as
    /// "the money is gone".
    fn money(
        &self,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Money, BrokerageError>> + Send + '_>>;

    /// The venue's clock, or `Ok(None)` from a venue that publishes none —
    /// which is a declaration, not a failed read.
    fn clock(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<VenueClock>, BrokerageError>> + Send + '_>>;

    /// The venue's margin and liquidation state, or `Ok(None)` from a venue
    /// that publishes none.
    fn margin(
        &self,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Margin>, BrokerageError>> + Send + '_>> {
        let _ = account;
        Box::pin(async { Ok(None) })
    }

    /// The fees the venue charged at or after `since_utc` (Unix seconds), or
    /// `Ok(None)` from a venue that states none.
    fn fees(&self, account: &str, since_utc: i64) -> Reply<'_, Option<Vec<Fee>>> {
        let _ = (account, since_utc);
        Box::pin(async { Ok(None) })
    }

    /// The executions the venue reports at or after `since_utc` (Unix
    /// seconds), or `Ok(None)` from a venue that states none.
    fn fills(&self, account: &str, since_utc: i64) -> Reply<'_, Option<Vec<VenueFill>>> {
        let _ = (account, since_utc);
        Box::pin(async { Ok(None) })
    }

    /// The routes an order may name, or `Ok(None)` from a venue that lists
    /// none.
    fn routes(&self) -> Reply<'_, Option<Vec<VenueRoute>>> {
        Box::pin(async { Ok(None) })
    }

    /// The groups the venue holds over `account`'s option positions, or
    /// `Ok(None)` from a venue that holds none, which is a declaration, not a
    /// failed read.
    fn groups(&self, account: &str) -> Reply<'_, Option<Vec<Membership>>> {
        let _ = account;
        Box::pin(async { Ok(None) })
    }

    /// Dollars per 1.0 of price on `contract`, a future or an option, as the
    /// venue states it, or `Ok(None)` from a venue that states none.
    fn multiplier(
        &self,
        contract: &str,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<rust_decimal::Decimal>, BrokerageError>> + Send + '_>,
    > {
        let _ = contract;
        Box::pin(async { Ok(None) })
    }
}
