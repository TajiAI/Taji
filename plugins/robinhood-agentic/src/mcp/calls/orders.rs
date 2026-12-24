//! The equity order surface: the plain order Taji sends, the OCO pair, and the
//! cancels.
//!
//! Every type here is constructor-checked against the rules the tool's own
//! description states, so a shape the venue rejects is refused before it is a
//! request.

use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{AccountRef, put, put_json, rfc3339};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquitySide {
    Buy,
    Sell,
}

impl EquitySide {
    pub(super) const fn wire(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }
}

/// What the order does when it reaches the book. `Limit`, `StopMarket` and
/// `StopLimit` carry the venue's own prices as `Decimal` — never a float, and never
/// a string the caller formatted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityKind {
    Market,
    Limit(Decimal),
    StopMarket(Decimal),
    StopLimit { stop: Decimal, limit: Decimal },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityTif {
    Gfd,
    Gtc,
}

impl EquityTif {
    pub(super) const fn wire(self) -> &'static str {
        match self {
            Self::Gfd => "gfd",
            Self::Gtc => "gtc",
        }
    }
}

/// The session the order is sent into. The word is the venue's own, named off
/// the ET clock in `crate::mcp::broker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityHours {
    Regular,
    Extended,
    AllDay,
}

impl EquityHours {
    pub(super) const fn wire(self) -> &'static str {
        match self {
            Self::Regular => "regular_hours",
            Self::Extended => "extended_hours",
            Self::AllDay => "all_day_hours",
        }
    }
}

/// Shares, or USD notional the server converts off `last_trade_price`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquitySize {
    Shares(Decimal),
    /// `dollar_amount`: `gfd` market orders in the regular session only (the
    /// tool's own parameter rules).
    Dollars(Decimal),
}

/// One lot of a specified-lot sell: the `open_lot_id` off the lot listing
/// (`get_equity_tax_lots`, or the account's crypto lots) and the amount to sell from
/// it, which is the schema's `{open_lot_id, quantity}` item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxLot {
    open_lot_id: String,
    quantity: Decimal,
}

impl TaxLot {
    /// # Errors
    ///
    /// An empty lot id or a non-positive quantity.
    pub fn new(open_lot_id: &str, quantity: Decimal) -> Result<Self, String> {
        let open_lot_id = open_lot_id.trim();
        if open_lot_id.is_empty() {
            return Err("a tax lot needs its open_lot_id".to_string());
        }
        if quantity <= Decimal::ZERO {
            return Err(format!("tax lot quantity {quantity} is not positive"));
        }
        Ok(Self {
            open_lot_id: open_lot_id.to_string(),
            quantity,
        })
    }
}

/// The lots a `tax_lots` argument may carry: `1..=max` of them, their quantities
/// summing to the order's ("whose quantities sum to the order quantity").
pub(super) fn check_lots(
    lots: &[TaxLot],
    max: usize,
    order_quantity: Decimal,
) -> Result<(), String> {
    if lots.is_empty() || lots.len() > max {
        return Err(format!(
            "tax_lots takes 1 to {max} lots (omit it for the default cost basis), got {}",
            lots.len()
        ));
    }
    let sum: Decimal = lots.iter().map(|lot| lot.quantity).sum();
    if sum != order_quantity {
        return Err(format!(
            "tax_lots quantities sum to {sum}, not the order quantity {order_quantity}"
        ));
    }
    Ok(())
}

/// `tax_lots` as the schema's `[{open_lot_id, quantity}]`.
pub(super) fn lots_json(lots: &[TaxLot]) -> Value {
    Value::Array(
        lots.iter()
            .map(|lot| {
                json!({
                    "open_lot_id": lot.open_lot_id,
                    "quantity": lot.quantity.normalize().to_string(),
                })
            })
            .collect(),
    )
}

/// One equity order, constructor-checked before anything can name it.
///
/// The fields are private and [`Self::new`] is the only way in, so the two facts
/// this type exists to hold cannot be varied at a call site: the ACCOUNT it trades
/// (stamped once by the adapter that was bound to it) and the `ref_id` (the
/// intent's own id, so one intent is one ref for life, which upstream
/// deduplicates on).
///
/// Lot-selected sells are spelled by [`Self::with_tax_lots`]. Nothing in Taji's
/// order intent carries lots, so no broker path calls it: the order the broker
/// builds always sells on the default (FIFO) cost basis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquityOrder {
    account: AccountRef,
    ref_id: Uuid,
    symbol: String,
    side: EquitySide,
    size: EquitySize,
    kind: EquityKind,
    tif: EquityTif,
    hours: EquityHours,
    tax_lots: Vec<TaxLot>,
}

impl EquityOrder {
    /// # Errors
    ///
    /// A symbol outside a ticker's alphabet, a non-positive size or price, a
    /// non-limit order outside [`EquityHours::Regular`] — the venue executes LIMIT
    /// only outside the regular session, so a market or a stop there is refused
    /// here rather than sent and rejected — a dollar size on anything but a
    /// regular-session `gfd` market order, or a fractional share count on
    /// anything but a regular-session `gfd` market order or past 6 decimal places.
    #[allow(clippy::too_many_arguments)] // one per field the venue's order takes
    pub fn new(
        account: AccountRef,
        ref_id: Uuid,
        symbol: &str,
        side: EquitySide,
        size: EquitySize,
        kind: EquityKind,
        tif: EquityTif,
        hours: EquityHours,
    ) -> Result<Self, String> {
        let symbol = ticker(symbol)?;
        let (EquitySize::Shares(amount) | EquitySize::Dollars(amount)) = size;
        if amount <= Decimal::ZERO {
            return Err(format!("size {amount} is not positive"));
        }
        let market_gfd_regular =
            kind == EquityKind::Market && tif == EquityTif::Gfd && hours == EquityHours::Regular;
        if matches!(size, EquitySize::Dollars(_)) && !market_gfd_regular {
            return Err(
                "dollar_amount is a regular-session market order with time_in_force gfd only"
                    .to_string(),
            );
        }
        if matches!(size, EquitySize::Shares(_)) && !amount.fract().is_zero() {
            if !market_gfd_regular {
                return Err(
                    "a fractional quantity is a regular-session market order with \
                     time_in_force gfd only"
                        .to_string(),
                );
            }
            if amount.normalize().scale() > 6 {
                return Err(format!("quantity {amount} has more than 6 decimal places"));
            }
        }
        for price in prices(kind) {
            if price <= Decimal::ZERO {
                return Err(format!("price {price} is not positive"));
            }
        }
        if hours != EquityHours::Regular && !matches!(kind, EquityKind::Limit(_)) {
            return Err(format!(
                "{kind:?} in {} -- only a plain limit executes outside the regular session",
                hours.wire()
            ));
        }
        Ok(Self {
            account,
            ref_id,
            symbol,
            side,
            size,
            kind,
            tif,
            hours,
            tax_lots: Vec::new(),
        })
    }

    /// Sell these lots instead of the default (FIFO) cost basis.
    ///
    /// # Errors
    ///
    /// What `tax_lots` says it rules out: "Sell only; at most 30 lots", "Not allowed
    /// with dollar_amount, stop_market/stop_limit, all_day_hours, or fractional-share
    /// limit orders" (that last one is already refused by [`Self::new`]), and lots
    /// whose quantities do not sum to the order quantity.
    pub fn with_tax_lots(mut self, lots: Vec<TaxLot>) -> Result<Self, String> {
        if self.side != EquitySide::Sell {
            return Err("tax_lots is for a SELL order only".to_string());
        }
        let EquitySize::Shares(quantity) = self.size else {
            return Err("tax_lots is not allowed with dollar_amount".to_string());
        };
        if matches!(
            self.kind,
            EquityKind::StopMarket(_) | EquityKind::StopLimit { .. }
        ) {
            return Err("tax_lots is not allowed with stop_market or stop_limit".to_string());
        }
        if self.hours == EquityHours::AllDay {
            return Err("tax_lots is not allowed with all_day_hours".to_string());
        }
        check_lots(&lots, 30, quantity)?;
        self.tax_lots = lots;
        Ok(self)
    }

    /// The account this order can name — the bound one, and no other.
    #[must_use]
    pub fn account(&self) -> &str {
        self.account.as_str()
    }

    #[must_use]
    pub fn ref_id(&self) -> Uuid {
        self.ref_id
    }

    /// `place_equity_order`: the reviewed order plus its idempotency key.
    pub(super) fn arguments(&self) -> Value {
        let mut args = self.review_arguments();
        // The intent's own id; upstream deduplicates on it. A review takes no ref
        // and declares none.
        args["ref_id"] = json!(self.ref_id.to_string());
        args
    }

    /// `review_equity_order`: the whole order but the idempotency key, and the
    /// body `place_equity_order` is built from.
    pub(super) fn review_arguments(&self) -> Value {
        let (order_type, limit, stop) = match self.kind {
            EquityKind::Market => ("market", None, None),
            EquityKind::Limit(px) => ("limit", Some(px), None),
            EquityKind::StopMarket(px) => ("stop_market", None, Some(px)),
            EquityKind::StopLimit { stop, limit } => ("stop_limit", Some(limit), Some(stop)),
        };
        let mut args = json!({
            "account_number": self.account.as_str(),
            "symbol": self.symbol,
            "side": self.side.wire(),
            "type": order_type,
            "time_in_force": self.tif.wire(),
            "market_hours": self.hours.wire(),
        });
        match self.size {
            EquitySize::Shares(n) => args["quantity"] = json!(n.normalize().to_string()),
            EquitySize::Dollars(usd) => args["dollar_amount"] = json!(usd.normalize().to_string()),
        }
        // Each is REQUIRED for its own order types and absent on the others.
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
        if !self.tax_lots.is_empty() {
            args["tax_lots"] = lots_json(&self.tax_lots);
        }
        args
    }
}

/// `symbol`, upper-cased, when it is a ticker's alphabet.
fn ticker(symbol: &str) -> Result<String, String> {
    let symbol = symbol.trim().to_uppercase();
    if symbol.is_empty()
        || !symbol
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err(format!("{symbol:?} is not a symbol this adapter will send"));
    }
    Ok(symbol)
}

/// One OCO (`place_advanced_order`, `review_advanced_order`): a take-profit limit
/// and a stop-market stop-loss on one symbol, side and whole-share quantity, where
/// a fill of one cancels the other. Regular session only, the one OCO supports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcoOrder {
    account: AccountRef,
    ref_id: Uuid,
    symbol: String,
    side: EquitySide,
    quantity: Decimal,
    take_profit: Decimal,
    stop_loss: Decimal,
    tif: EquityTif,
}

impl OcoOrder {
    /// # Errors
    ///
    /// The rules the tool states: a whole positive quantity, positive prices at
    /// least $0.10 apart, and the take-profit above the stop-loss on a sell (below
    /// on a buy). The 0.25% distance from the market is the venue's to check.
    #[allow(clippy::too_many_arguments)] // one per field the venue's order takes
    pub fn new(
        account: AccountRef,
        ref_id: Uuid,
        symbol: &str,
        side: EquitySide,
        quantity: Decimal,
        take_profit: Decimal,
        stop_loss: Decimal,
        tif: EquityTif,
    ) -> Result<Self, String> {
        let symbol = ticker(symbol)?;
        if quantity <= Decimal::ZERO || !quantity.fract().is_zero() {
            return Err(format!(
                "quantity {quantity} is not a whole positive share count"
            ));
        }
        if take_profit <= Decimal::ZERO || stop_loss <= Decimal::ZERO {
            return Err("both legs' prices are positive".to_string());
        }
        if (take_profit - stop_loss).abs() < Decimal::new(10, 2) {
            return Err("the two legs' prices are at least $0.10 apart".to_string());
        }
        let ordered = match side {
            EquitySide::Sell => take_profit > stop_loss,
            EquitySide::Buy => stop_loss > take_profit,
        };
        if !ordered {
            return Err(format!(
                "a {} OCO's take-profit is {} its stop-loss",
                side.wire(),
                if side == EquitySide::Sell {
                    "above"
                } else {
                    "below"
                }
            ));
        }
        Ok(Self {
            account,
            ref_id,
            symbol,
            side,
            quantity,
            take_profit,
            stop_loss,
            tif,
        })
    }

    #[must_use]
    pub fn ref_id(&self) -> Uuid {
        self.ref_id
    }

    /// `place_advanced_order`: the reviewed pair plus its idempotency key.
    pub(super) fn arguments(&self) -> Value {
        let mut args = self.review_arguments();
        args["ref_id"] = json!(self.ref_id.to_string());
        args
    }

    /// `review_advanced_order`.
    pub(super) fn review_arguments(&self) -> Value {
        json!({
            "account_number": self.account.as_str(),
            "symbol": self.symbol,
            "side": self.side.wire(),
            "quantity": self.quantity.normalize().to_string(),
            "take_profit_limit_price": self.take_profit.normalize().to_string(),
            "stop_loss_stop_price": self.stop_loss.normalize().to_string(),
            "time_in_force": self.tif.wire(),
            "market_hours": EquityHours::Regular.wire(),
        })
    }
}

/// `get_advanced_orders`: the account's OCO and other contingency orders, each
/// with its legs' equity orders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedOrders {
    pub account: AccountRef,
    pub order_id: Option<String>,
    /// `oco`, `oto` or `fx_at_trade`.
    pub contingency_type: Option<String>,
    /// Sent as RFC 3339 with a time and an offset: the server refuses a bare date.
    pub created_at_gte: Option<jiff::Timestamp>,
    pub cursor: Option<String>,
}

impl AdvancedOrders {
    #[must_use]
    pub fn new(account: AccountRef) -> Self {
        Self {
            account,
            order_id: None,
            contingency_type: None,
            created_at_gte: None,
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"account_number": self.account.as_str()});
        put(&mut args, "order_id", self.order_id.as_deref());
        put(
            &mut args,
            "contingency_type",
            self.contingency_type.as_deref(),
        );
        put(
            &mut args,
            "created_at_gte",
            self.created_at_gte.map(rfc3339).as_deref(),
        );
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// Every price an order kind carries, for the one positivity check.
fn prices(kind: EquityKind) -> Vec<Decimal> {
    match kind {
        EquityKind::Market => Vec::new(),
        EquityKind::Limit(px) | EquityKind::StopMarket(px) => vec![px],
        EquityKind::StopLimit { stop, limit } => vec![stop, limit],
    }
}

/// `cancel_equity_order`, `cancel_option_order` and `cancel_advanced_order` take
/// the same two words; the
/// TOOL NAME is what distinguishes them, and it comes from the enum variant rather
/// than from this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelOrder {
    pub account: AccountRef,
    pub order_id: String,
}

impl CancelOrder {
    #[must_use]
    pub fn new(account: AccountRef, order_id: &str) -> Self {
        Self {
            account,
            order_id: order_id.trim().to_string(),
        }
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"account_number": self.account.as_str(), "order_id": self.order_id})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> AccountRef {
        AccountRef::new("RH1EXAMPLE01").expect("a fake account number")
    }

    fn px(text: &str) -> Decimal {
        text.parse().expect("a decimal")
    }

    /// A place's body, field for field: the account the order was constructed with, named once and
    /// the only one a place can name, and shares, never notional and never a lot selection. Its
    /// review is that body without the idempotency key, an OCO's too, in the regular session.
    #[test]
    fn a_place_names_the_bound_account_and_its_review_drops_the_idempotency_key() {
        let limit = EquityOrder::new(
            account(),
            Uuid::nil(),
            "aapl",
            EquitySide::Buy,
            EquitySize::Shares(Decimal::from(1)),
            EquityKind::Limit(px("100")),
            EquityTif::Gfd,
            EquityHours::Regular,
        )
        .expect("a plain limit");
        let place = super::super::OrderCall::PlaceEquity(limit.clone()).arguments();
        assert_eq!(
            place,
            json!({
                "account_number": "RH1EXAMPLE01",
                "symbol": "AAPL",
                "side": "buy",
                "quantity": "1",
                "type": "limit",
                "time_in_force": "gfd",
                "market_hours": "regular_hours",
                "ref_id": Uuid::nil().to_string(),
                "limit_price": "100",
            })
        );
        let printed = place.to_string();
        assert_eq!(printed.matches("RH1EXAMPLE01").count(), 1, "{printed}");

        let pair = oco(EquitySide::Sell, "10", "120.50", "90").expect("a sell OCO");
        for (case, place, review) in [
            ("a plain limit", limit.arguments(), limit.review_arguments()),
            ("a sell OCO", pair.arguments(), pair.review_arguments()),
        ] {
            assert_eq!(place["ref_id"], Uuid::nil().to_string(), "{case}");
            assert!(review.get("ref_id").is_none(), "{case}: {review}");
            let mut without_ref = place;
            without_ref
                .as_object_mut()
                .expect("an object")
                .remove("ref_id");
            assert_eq!(without_ref, review, "{case}");
        }
        let review = pair.review_arguments();
        assert_eq!(review["market_hours"], "regular_hours");
        assert_eq!(review["take_profit_limit_price"], "120.5");
        assert_eq!(review["quantity"], "10");
    }

    fn plain(
        size: EquitySize,
        kind: EquityKind,
        tif: EquityTif,
        hours: EquityHours,
    ) -> Result<EquityOrder, String> {
        EquityOrder::new(
            account(),
            Uuid::nil(),
            "AAPL",
            EquitySide::Buy,
            size,
            kind,
            tif,
            hours,
        )
    }

    /// `place_equity_order`'s own rules, refused before there is an order: its size and every price
    /// are over zero; `dollar_amount` and a fractional quantity, the latter to 6 decimal places,
    /// are each market + gfd + regular hours; and outside the regular session only a plain limit
    /// executes.
    #[test]
    fn an_order_the_venue_would_refuse_is_never_constructed() {
        let usd = EquitySize::Dollars(px("50"));
        let share = |text: &str| EquitySize::Shares(px(text));
        let (market, limit) = (EquityKind::Market, EquityKind::Limit(px("100")));
        let (gfd, gtc) = (EquityTif::Gfd, EquityTif::Gtc);
        let (regular, at_zero) = (EquityHours::Regular, EquityKind::Limit(Decimal::ZERO));
        for (case, size, kind, tif, hours, taken) in [
            ("dollars", usd, market, gfd, regular, true),
            ("dollars gtc", usd, market, gtc, regular, false),
            (
                "dollars all day",
                usd,
                market,
                gfd,
                EquityHours::AllDay,
                false,
            ),
            ("dollars at a limit", usd, limit, gfd, regular, false),
            ("six places", share("0.123456"), market, gfd, regular, true),
            (
                "six places and a zero",
                share("0.1234560"),
                market,
                gfd,
                regular,
                true,
            ),
            (
                "seven places",
                share("0.1234567"),
                market,
                gfd,
                regular,
                false,
            ),
            ("a fraction gtc", share("1.5"), market, gtc, regular, false),
            ("whole shares gtc", share("2"), market, gtc, regular, true),
            (
                "a fraction at a limit",
                share("1.5"),
                limit,
                gfd,
                regular,
                false,
            ),
            (
                "whole shares at an extended limit",
                share("2"),
                limit,
                gtc,
                EquityHours::Extended,
                true,
            ),
            ("no shares", share("0"), market, gfd, regular, false),
            (
                "shares below none",
                share("-1"),
                market,
                gfd,
                regular,
                false,
            ),
            ("a limit of zero", share("1"), at_zero, gfd, regular, false),
            (
                "a stop limit below zero",
                share("1"),
                EquityKind::StopLimit {
                    stop: Decimal::ONE,
                    limit: px("-1"),
                },
                gfd,
                regular,
                false,
            ),
            (
                "a stop limit's stop of zero",
                share("1"),
                EquityKind::StopLimit {
                    stop: Decimal::ZERO,
                    limit: Decimal::ONE,
                },
                gfd,
                regular,
                false,
            ),
            (
                "a stop of zero",
                share("1"),
                EquityKind::StopMarket(Decimal::ZERO),
                gfd,
                regular,
                false,
            ),
        ] {
            let got = plain(size, kind, tif, hours);
            assert_eq!(got.is_ok(), taken, "{case}: {got:?}");
        }

        for hours in [EquityHours::Extended, EquityHours::AllDay] {
            for kind in [
                EquityKind::Market,
                EquityKind::StopMarket(px("180")),
                EquityKind::StopLimit {
                    stop: px("180"),
                    limit: px("181"),
                },
            ] {
                let refused = sell(share("1"), kind, hours).expect_err("only a limit executes");
                assert!(
                    refused.contains("only a plain limit"),
                    "{kind:?} in {hours:?}: {refused}"
                );
            }
            let taken = plain(share("1"), limit, gfd, hours);
            assert!(taken.is_ok(), "a limit executes in {hours:?}: {taken:?}");
        }
        for kind in [EquityKind::Market, EquityKind::StopMarket(Decimal::ONE)] {
            let order = EquityOrder::new(
                account(),
                Uuid::nil(),
                "AAPL",
                EquitySide::Sell,
                share("1"),
                kind,
                gtc,
                regular,
            );
            assert!(order.is_ok(), "{kind:?} in the regular session: {order:?}");
        }
    }

    fn lot(id: &str, qty: &str) -> TaxLot {
        TaxLot::new(id, px(qty)).expect("a lot")
    }

    fn sell(size: EquitySize, kind: EquityKind, hours: EquityHours) -> Result<EquityOrder, String> {
        EquityOrder::new(
            account(),
            Uuid::nil(),
            "AAPL",
            EquitySide::Sell,
            size,
            kind,
            EquityTif::Gfd,
            hours,
        )
    }

    /// `tax_lots`: sell only, no dollar_amount / stop / all_day_hours, at most 30
    /// lots summing to the quantity; a held shape sends `{open_lot_id, quantity}`.
    #[test]
    fn a_lot_selected_sell_holds_the_tools_rules() {
        let lots = || vec![lot("lot-1", "3"), lot("lot-2", "2")];
        let shares = EquitySize::Shares(px("5"));
        let limit = EquityKind::Limit(px("100"));
        let ok = sell(shares, limit, EquityHours::Extended)
            .and_then(|o| o.with_tax_lots(lots()))
            .expect("two lots of a limit sell");
        let args = ok.review_arguments();
        assert_eq!(
            args["tax_lots"],
            json!([
                {"open_lot_id": "lot-1", "quantity": "3"},
                {"open_lot_id": "lot-2", "quantity": "2"},
            ])
        );
        assert_eq!(ok.arguments()["tax_lots"], args["tax_lots"]);
        let plain = sell(shares, limit, EquityHours::Regular).expect("a sell");
        assert!(plain.review_arguments().get("tax_lots").is_none());

        let buy = plain_buy().with_tax_lots(lots());
        assert!(buy.is_err(), "{buy:?}");
        let dollars = sell(
            EquitySize::Dollars(px("50")),
            EquityKind::Market,
            EquityHours::Regular,
        )
        .and_then(|o| o.with_tax_lots(lots()));
        assert!(dollars.is_err(), "{dollars:?}");
        let stop = sell(
            shares,
            EquityKind::StopMarket(px("90")),
            EquityHours::Regular,
        )
        .and_then(|o| o.with_tax_lots(lots()));
        assert!(stop.is_err(), "{stop:?}");
        let all_day =
            sell(shares, limit, EquityHours::AllDay).and_then(|o| o.with_tax_lots(lots()));
        assert!(all_day.is_err(), "{all_day:?}");
        let short = plain.clone().with_tax_lots(vec![lot("lot-1", "4")]);
        assert!(short.is_err(), "{short:?}");
        assert!(plain.clone().with_tax_lots(Vec::new()).is_err());
        let thirty_one = sell(EquitySize::Shares(px("31")), limit, EquityHours::Regular)
            .and_then(|o| o.with_tax_lots((0..31).map(|i| lot(&format!("l{i}"), "1")).collect()));
        assert!(thirty_one.is_err(), "{thirty_one:?}");
        let thirty = sell(EquitySize::Shares(px("30")), limit, EquityHours::Regular)
            .and_then(|o| o.with_tax_lots((0..30).map(|i| lot(&format!("l{i}"), "1")).collect()));
        assert!(thirty.is_ok(), "{thirty:?}");
        assert!(TaxLot::new("", px("1")).is_err());
        assert!(TaxLot::new("lot-1", px("0")).is_err());
    }

    fn plain_buy() -> EquityOrder {
        plain(
            EquitySize::Shares(px("5")),
            EquityKind::Limit(px("100")),
            EquityTif::Gfd,
            EquityHours::Regular,
        )
        .expect("a buy")
    }

    fn oco(side: EquitySide, qty: &str, tp: &str, sl: &str) -> Result<OcoOrder, String> {
        OcoOrder::new(
            account(),
            Uuid::nil(),
            "AAPL",
            side,
            px(qty),
            px(tp),
            px(sl),
            EquityTif::Gtc,
        )
    }

    /// The tool's OCO rules: a sell's take-profit above its stop-loss, a buy's
    /// below, $0.10 apart, whole shares.
    #[test]
    fn an_oco_holds_the_tools_rules() {
        assert!(oco(EquitySide::Sell, "10", "120", "90").is_ok());
        assert!(oco(EquitySide::Buy, "10", "90", "120").is_ok());
        assert!(oco(EquitySide::Sell, "10", "90", "120").is_err());
        assert!(oco(EquitySide::Buy, "10", "120", "90").is_err());
        assert!(oco(EquitySide::Sell, "10", "100.05", "100").is_err());
        assert!(oco(EquitySide::Sell, "1.5", "120", "90").is_err());
        assert!(oco(EquitySide::Sell, "0", "120", "90").is_err());
    }
}
