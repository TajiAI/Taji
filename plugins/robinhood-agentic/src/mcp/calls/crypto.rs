//! The crypto surface. Its account word is `rhs_account_number` — the NUMERIC
//! account id off `get_accounts`, a different field from the alphanumeric
//! `account_number` every equity tool takes, so it gets its own newtype rather
//! than sharing [`super::AccountRef`].

use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use super::orders::{EquitySide, TaxLot, check_lots, lots_json};
use super::{IdList, put, put_json};

/// The numeric brokerage account id the crypto tools route on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RhsAccount(String);

impl RhsAccount {
    /// # Errors
    ///
    /// Empty, or carrying anything but digits — this is the numeric id, not the
    /// alphanumeric `account_number`.
    pub fn new(number: &str) -> Result<Self, String> {
        let number = number.trim();
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!(
                "{} is not an rhs_account_number",
                super::masked(number)
            ));
        }
        Ok(Self(number.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `get_currency_pairs`: the tradable pair catalog.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CurrencyPairs {
    pub cursor: Option<String>,
    /// Clamped to 1..=700; the server defaults to 25.
    pub limit: Option<u32>,
}

impl CurrencyPairs {
    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "cursor", self.cursor.as_deref());
        put_json(&mut args, "limit", self.limit.map(|v| json!(v)));
        args
    }
}

/// `get_crypto_quotes`: bid, ask and mark per pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoQuotes {
    pub symbols: IdList,
    /// IANA name anchoring the previous-close day boundary.
    pub timezone: Option<String>,
    /// Prices the quote on this account's own execution routing.
    pub account: Option<RhsAccount>,
}

impl CryptoQuotes {
    /// # Errors
    ///
    /// An empty symbol list. The tool states no cap.
    pub fn new(symbols: &[String]) -> Result<Self, String> {
        Ok(Self {
            symbols: IdList::new(symbols, None)?,
            timezone: None,
            account: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"symbols": self.symbols.as_slice()});
        put(&mut args, "timezone", self.timezone.as_deref());
        put(
            &mut args,
            "rhs_account_number",
            self.account.as_ref().map(RhsAccount::as_str),
        );
        args
    }
}

/// `get_crypto_positions`: one page of holdings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoPositions {
    pub account: RhsAccount,
    pub cursor: Option<String>,
}

impl CryptoPositions {
    #[must_use]
    pub fn new(account: RhsAccount) -> Self {
        Self {
            account,
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"rhs_account_number": self.account.as_str()});
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `get_crypto_orders`: the account's crypto orders, filtered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoOrders {
    pub account: RhsAccount,
    pub order_id: Option<String>,
    /// One state. Mutually exclusive with `state_group`.
    pub state: Option<String>,
    /// `open` or `closed`.
    pub state_group: Option<String>,
    pub side: Option<EquitySide>,
    pub symbol: Option<String>,
    pub created_at_gte: Option<String>,
    /// Each state transition bumps `updated_at`, which is how a poll sees a fill.
    pub updated_at_gte: Option<String>,
    pub cursor: Option<String>,
}

impl CryptoOrders {
    #[must_use]
    pub fn new(account: RhsAccount) -> Self {
        Self {
            account,
            order_id: None,
            state: None,
            state_group: None,
            side: None,
            symbol: None,
            created_at_gte: None,
            updated_at_gte: None,
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"rhs_account_number": self.account.as_str()});
        put(&mut args, "order_id", self.order_id.as_deref());
        put(&mut args, "state", self.state.as_deref());
        put(&mut args, "state_group", self.state_group.as_deref());
        put(&mut args, "side", self.side.map(EquitySide::wire));
        put(&mut args, "symbol", self.symbol.as_deref());
        put(&mut args, "created_at_gte", self.created_at_gte.as_deref());
        put(&mut args, "updated_at_gte", self.updated_at_gte.as_deref());
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `cancel_crypto_order`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelCryptoOrder {
    pub account: RhsAccount,
    pub order_id: String,
}

impl CancelCryptoOrder {
    #[must_use]
    pub fn new(account: RhsAccount, order_id: &str) -> Self {
        Self {
            account,
            order_id: order_id.trim().to_string(),
        }
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"rhs_account_number": self.account.as_str(), "order_id": self.order_id})
    }
}

/// What a crypto order does when it reaches the book. The venue calls a
/// stop-triggered MARKET order `stop_loss` here — the same concept the equity and
/// option tools call `stop_market`, on buys as well as sells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoKind {
    Market,
    Limit(Decimal),
    Stop(Decimal),
    StopLimit { stop: Decimal, limit: Decimal },
}

impl CryptoKind {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Market => "market",
            Self::Limit(_) => "limit",
            Self::Stop(_) => "stop_loss",
            Self::StopLimit { .. } => "stop_limit",
        }
    }
}

/// How the order is SIZED: in coins, or in dollars the server converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoSize {
    /// Units of the asset — coins, never "shares".
    Quantity(Decimal),
    /// USD notional. Valid with every crypto order type.
    DollarAmount(Decimal),
}

/// One crypto order. `place_crypto_order` and `preview_crypto_order` take the same
/// shape; the preview simply carries no `ref_id`.
///
/// Lot-selected sells are spelled by [`Self::with_tax_lots`]. Nothing in Taji's
/// order intent carries lots, so no broker path calls it: the order the broker
/// builds always sells on the default disposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoOrder {
    account: RhsAccount,
    ref_id: Uuid,
    symbol: String,
    side: EquitySide,
    kind: CryptoKind,
    size: CryptoSize,
    /// Market and limit take `gtc` only; stops take `gtc`, `gfd`, `gfw` or `gfm`;
    /// `ioc` is never a crypto word. The venue's per-type rule, so the word is
    /// passed through rather than enumerated here.
    pub time_in_force: Option<String>,
    tax_lots: Vec<TaxLot>,
}

impl CryptoOrder {
    /// # Errors
    ///
    /// An empty symbol, a non-positive size or price. Exactly one of quantity and
    /// dollar amount reaches the wire because [`CryptoSize`] can only be one of
    /// them — the schema's "provide exactly one" is the TYPE here, not a check.
    pub fn new(
        account: RhsAccount,
        ref_id: Uuid,
        symbol: &str,
        side: EquitySide,
        kind: CryptoKind,
        size: CryptoSize,
    ) -> Result<Self, String> {
        let symbol = symbol.trim().to_uppercase();
        if symbol.is_empty()
            || !symbol
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!("{symbol:?} is not a crypto symbol or pair"));
        }
        let (CryptoSize::Quantity(amount) | CryptoSize::DollarAmount(amount)) = size;
        if amount <= Decimal::ZERO {
            return Err(format!("size {amount} is not positive"));
        }
        for price in match kind {
            CryptoKind::Market => Vec::new(),
            CryptoKind::Limit(px) | CryptoKind::Stop(px) => vec![px],
            CryptoKind::StopLimit { stop, limit } => vec![stop, limit],
        } {
            if price <= Decimal::ZERO {
                return Err(format!("price {price} is not positive"));
            }
        }
        Ok(Self {
            account,
            ref_id,
            symbol,
            side,
            kind,
            size,
            time_in_force: None,
            tax_lots: Vec::new(),
        })
    }

    /// Sell these lots instead of the default disposal.
    ///
    /// # Errors
    ///
    /// What `tax_lots` says it rules out: "Sell only; market and limit orders only
    /// (not stop_loss or stop_limit); quantity-based orders only (not
    /// dollar_amount); at most 50 lots", and lots whose quantities do not sum to the
    /// order quantity. "Only when the lot listing reports selection_state 'enabled'"
    /// and the pair's quantity increment are the venue's to check.
    pub fn with_tax_lots(mut self, lots: Vec<TaxLot>) -> Result<Self, String> {
        if self.side != EquitySide::Sell {
            return Err("tax_lots is for a SELL order only".to_string());
        }
        if !matches!(self.kind, CryptoKind::Market | CryptoKind::Limit(_)) {
            return Err("tax_lots is for market and limit orders only".to_string());
        }
        let CryptoSize::Quantity(quantity) = self.size else {
            return Err("tax_lots is for quantity-based orders, not dollar_amount".to_string());
        };
        check_lots(&lots, 50, quantity)?;
        self.tax_lots = lots;
        Ok(self)
    }

    #[must_use]
    pub fn ref_id(&self) -> Uuid {
        self.ref_id
    }

    #[must_use]
    pub(crate) fn symbol(&self) -> &str {
        &self.symbol
    }

    #[must_use]
    pub(crate) const fn kind(&self) -> CryptoKind {
        self.kind
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = self.common();
        args["ref_id"] = json!(self.ref_id.to_string());
        args
    }

    /// `preview_crypto_order`: the same order without the idempotency key.
    pub(super) fn preview_arguments(&self) -> Value {
        self.common()
    }

    fn common(&self) -> Value {
        let mut args = json!({
            "rhs_account_number": self.account.as_str(),
            "symbol": self.symbol,
            "side": self.side.wire(),
            "type": self.kind.wire(),
        });
        match self.size {
            CryptoSize::Quantity(amount) => {
                args["quantity"] = json!(amount.normalize().to_string());
            }
            CryptoSize::DollarAmount(amount) => {
                args["dollar_amount"] = json!(amount.normalize().to_string());
            }
        }
        let (limit, stop) = match self.kind {
            CryptoKind::Market => (None, None),
            CryptoKind::Limit(px) => (Some(px), None),
            CryptoKind::Stop(px) => (None, Some(px)),
            CryptoKind::StopLimit { stop, limit } => (Some(limit), Some(stop)),
        };
        put_json(
            &mut args,
            "limit_price",
            limit.map(|px| json!(px.normalize().to_string())),
        );
        put_json(
            &mut args,
            "stop_price",
            stop.map(|px| json!(px.normalize().to_string())),
        );
        put(&mut args, "time_in_force", self.time_in_force.as_deref());
        if !self.tax_lots.is_empty() {
            args["tax_lots"] = lots_json(&self.tax_lots);
        }
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> RhsAccount {
        RhsAccount::new("999000006").expect("a fake numeric account")
    }

    /// The crypto account word is numeric; the equity one is not, and mixing them
    /// is a silent mis-route the type refuses.
    #[test]
    fn an_rhs_account_is_digits() {
        assert_eq!(
            RhsAccount::new("RH1EXAMPLE01").unwrap_err(),
            "****LE01 is not an rhs_account_number"
        );
        assert!(RhsAccount::new("").is_err());
        assert_eq!(account().as_str(), "999000006");
    }

    /// Quantity and notional are the two arms of ONE field, so a body can never
    /// carry both — the schema's "exactly one" rule, as a type.
    #[test]
    fn a_crypto_order_sizes_in_coins_or_in_dollars_never_both() {
        let coins = CryptoOrder::new(
            account(),
            Uuid::nil(),
            "btc-usd",
            EquitySide::Buy,
            CryptoKind::Limit(Decimal::from(50_000)),
            CryptoSize::Quantity(Decimal::new(25, 2)),
        )
        .expect("a quarter of a coin");
        let args = coins.arguments();
        assert_eq!(args["symbol"], "BTC-USD");
        assert_eq!(args["quantity"], "0.25");
        assert_eq!(args["limit_price"], "50000");
        assert!(args.get("dollar_amount").is_none(), "{args}");
        assert!(args.get("stop_price").is_none(), "{args}");
        assert!(coins.preview_arguments().get("ref_id").is_none());

        let dollars = CryptoOrder::new(
            account(),
            Uuid::nil(),
            "BTC",
            EquitySide::Buy,
            CryptoKind::Market,
            CryptoSize::DollarAmount(Decimal::from(100)),
        )
        .expect("a hundred dollars of it")
        .arguments();
        assert_eq!(dollars["dollar_amount"], "100");
        assert!(dollars.get("quantity").is_none(), "{dollars}");

        assert!(
            CryptoOrder::new(
                account(),
                Uuid::nil(),
                "BTC",
                EquitySide::Buy,
                CryptoKind::Market,
                CryptoSize::DollarAmount(Decimal::ZERO),
            )
            .is_err()
        );
        assert!(
            CryptoOrder::new(
                account(),
                Uuid::nil(),
                "BTC/USD",
                EquitySide::Buy,
                CryptoKind::Market,
                CryptoSize::Quantity(Decimal::ONE),
            )
            .is_err()
        );
    }

    /// `tax_lots`: sell only, market or limit, quantity-based, at most 50 lots
    /// summing to the quantity.
    #[test]
    fn a_lot_selected_crypto_sell_holds_the_tools_rules() {
        let lot = |id: &str, qty: i64| TaxLot::new(id, Decimal::from(qty)).expect("a lot");
        let order = |side, kind, size| {
            CryptoOrder::new(account(), Uuid::nil(), "BTC", side, kind, size).expect("an order")
        };
        let coins = CryptoSize::Quantity(Decimal::from(3));
        let ok = order(EquitySide::Sell, CryptoKind::Market, coins)
            .with_tax_lots(vec![lot("lot-1", 1), lot("lot-2", 2)])
            .expect("two lots of a market sell");
        assert_eq!(
            ok.arguments()["tax_lots"],
            json!([
                {"open_lot_id": "lot-1", "quantity": "1"},
                {"open_lot_id": "lot-2", "quantity": "2"},
            ])
        );
        assert_eq!(
            ok.preview_arguments()["tax_lots"],
            ok.arguments()["tax_lots"]
        );
        assert!(
            order(EquitySide::Sell, CryptoKind::Limit(Decimal::from(9)), coins)
                .with_tax_lots(vec![lot("lot-1", 3)])
                .is_ok()
        );
        let refused = |o: CryptoOrder, lots| o.with_tax_lots(lots).is_err();
        assert!(refused(
            order(EquitySide::Buy, CryptoKind::Market, coins),
            vec![lot("l", 3)]
        ));
        assert!(refused(
            order(EquitySide::Sell, CryptoKind::Stop(Decimal::from(9)), coins),
            vec![lot("l", 3)]
        ));
        assert!(refused(
            order(
                EquitySide::Sell,
                CryptoKind::StopLimit {
                    stop: Decimal::from(9),
                    limit: Decimal::from(8)
                },
                coins
            ),
            vec![lot("l", 3)]
        ));
        assert!(refused(
            order(
                EquitySide::Sell,
                CryptoKind::Market,
                CryptoSize::DollarAmount(Decimal::from(3))
            ),
            vec![lot("l", 3)]
        ));
        assert!(refused(
            order(EquitySide::Sell, CryptoKind::Market, coins),
            vec![lot("l", 2)]
        ));
        let many = |n: i64| (0..n).map(|i| lot(&format!("l{i}"), 1)).collect::<Vec<_>>();
        assert!(!refused(
            order(
                EquitySide::Sell,
                CryptoKind::Market,
                CryptoSize::Quantity(Decimal::from(50))
            ),
            many(50)
        ));
        assert!(refused(
            order(
                EquitySide::Sell,
                CryptoKind::Market,
                CryptoSize::Quantity(Decimal::from(51))
            ),
            many(51)
        ));
    }
}
