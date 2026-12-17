//! The options surface: chains and contracts, quotes and bars, positions and
//! orders, the 1–4-leg order itself, and the exercise pair.
//!
//! Several filters are COMMA-SEPARATED STRINGS rather than arrays (`chain_ids`,
//! `option_ids`, `expiration_dates`, `ids`) — the schema's own types, kept as it
//! spells them.

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::PositionIntentEffect;
use uuid::Uuid;

use super::equity::Bounds;
use super::orders::{EquitySide, EquityTif};
use super::{AccountRef, IdList, Interval, put, put_json, rfc3339};

/// `get_option_chains`: the chains themselves. The server wants one of
/// `underlying_symbol` or `ids`; a call with neither is refused there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OptionChains {
    /// Comma-separated chain UUIDs.
    pub ids: Option<String>,
    pub underlying_symbol: Option<String>,
}

impl OptionChains {
    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "ids", self.ids.as_deref());
        put(
            &mut args,
            "underlying_symbol",
            self.underlying_symbol.as_deref(),
        );
        args
    }
}

/// `get_option_instruments`: the contracts in a chain, filtered. The server wants
/// one of `chain_symbol`, `chain_id` or `ids`; a call with none is refused there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OptionInstruments {
    pub chain_id: Option<String>,
    pub chain_symbol: Option<String>,
    /// Comma-separated `YYYY-MM-DD`.
    pub expiration_dates: Option<String>,
    pub strike_price: Option<String>,
    /// `call` or `put`.
    pub kind: Option<String>,
    /// `active` (default), `expired`, `inactive`.
    pub state: Option<String>,
    /// `tradable` only: the tool layer rejects `untradable`.
    pub tradability: Option<String>,
    /// Comma-separated instrument UUIDs.
    pub ids: Option<String>,
    pub cursor: Option<String>,
}

impl OptionInstruments {
    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "chain_id", self.chain_id.as_deref());
        put(&mut args, "chain_symbol", self.chain_symbol.as_deref());
        put(
            &mut args,
            "expiration_dates",
            self.expiration_dates.as_deref(),
        );
        put(&mut args, "strike_price", self.strike_price.as_deref());
        put(&mut args, "type", self.kind.as_deref());
        put(&mut args, "state", self.state.as_deref());
        put(&mut args, "tradability", self.tradability.as_deref());
        put(&mut args, "ids", self.ids.as_deref());
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `get_option_historicals`: contract bars. `bounds` takes `regular`, `24_5` or
/// `24_7` on this tool alone.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionHistoricals {
    pub instrument_ids: IdList,
    pub start_time: jiff::Timestamp,
    pub end_time: Option<jiff::Timestamp>,
    /// Omitted lets the SERVER pick the granularity — see the note on
    /// `DataCall::EquityHistoricals`.
    pub interval: Option<Interval>,
    bounds: Option<Bounds>,
}

impl OptionHistoricals {
    /// # Errors
    ///
    /// 0 or more than 10 instruments — the tool's own cap.
    pub fn new(instrument_ids: &[String], start_time: jiff::Timestamp) -> Result<Self, String> {
        Ok(Self {
            instrument_ids: IdList::new(instrument_ids, Some(crate::mcp::MAX_IDS_PER_CALL))?,
            start_time,
            end_time: None,
            interval: None,
            bounds: None,
        })
    }

    /// The session the bars are drawn from; `regular` when never set.
    ///
    /// # Errors
    ///
    /// `extended`, `trading` or `hyper_trading`: the tool takes `regular`, `24_5`
    /// and `24_7`.
    pub fn with_bounds(mut self, bounds: Bounds) -> Result<Self, String> {
        if !matches!(
            bounds,
            Bounds::Regular | Bounds::Hours24x5 | Bounds::Hours24x7
        ) {
            return Err(format!(
                "get_option_historicals bounds is regular, 24_5 or 24_7, not {}",
                bounds.wire()
            ));
        }
        self.bounds = Some(bounds);
        Ok(self)
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({
            "instrument_ids": self.instrument_ids.as_slice(),
            "start_time": rfc3339(self.start_time),
        });
        put(&mut args, "end_time", self.end_time.map(rfc3339).as_deref());
        put(&mut args, "interval", self.interval.map(Interval::wire));
        put(&mut args, "bounds", self.bounds.map(Bounds::wire));
        args
    }
}

/// `get_option_positions`: open (and, without `nonzero`, closed) contracts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionPositions {
    pub account: AccountRef,
    /// `true` returns only currently-open positions.
    pub nonzero: Option<bool>,
    /// Comma-separated chain UUIDs.
    pub chain_ids: Option<String>,
    /// Comma-separated instrument UUIDs.
    pub option_ids: Option<String>,
    /// `long` or `short`.
    pub kind: Option<String>,
    /// `call` or `put`.
    pub option_type: Option<String>,
    pub expiration_date: Option<String>,
    pub expiration_date_lte: Option<String>,
    pub expiration_date_gte: Option<String>,
    pub cursor: Option<String>,
}

impl OptionPositions {
    #[must_use]
    pub fn new(account: AccountRef) -> Self {
        Self {
            account,
            nonzero: None,
            chain_ids: None,
            option_ids: None,
            kind: None,
            option_type: None,
            expiration_date: None,
            expiration_date_lte: None,
            expiration_date_gte: None,
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"account_number": self.account.as_str()});
        put_json(&mut args, "nonzero", self.nonzero.map(|v| json!(v)));
        put(&mut args, "chain_ids", self.chain_ids.as_deref());
        put(&mut args, "option_ids", self.option_ids.as_deref());
        put(&mut args, "type", self.kind.as_deref());
        put(&mut args, "option_type", self.option_type.as_deref());
        put(
            &mut args,
            "expiration_date",
            self.expiration_date.as_deref(),
        );
        put(
            &mut args,
            "expiration_date_lte",
            self.expiration_date_lte.as_deref(),
        );
        put(
            &mut args,
            "expiration_date_gte",
            self.expiration_date_gte.as_deref(),
        );
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `get_option_orders`: the account's option orders, filtered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionOrders {
    pub account: AccountRef,
    pub order_id: Option<String>,
    pub state: Option<String>,
    /// `open` or `closed`.
    pub state_group: Option<String>,
    pub created_at_gte: Option<String>,
    pub updated_at_gte: Option<String>,
    /// Comma-separated chain UUIDs.
    pub chain_ids: Option<String>,
    /// `equity` or `index`.
    pub underlying_type: Option<String>,
    /// `user`, `agentic`, `recurring`, `drip`, …
    pub placed_agent: Option<String>,
    /// `true` only agent-initiated orders, `false` only the customer's own.
    pub agent_initiated: Option<bool>,
    pub cursor: Option<String>,
}

impl OptionOrders {
    #[must_use]
    pub fn new(account: AccountRef) -> Self {
        Self {
            account,
            order_id: None,
            state: None,
            state_group: None,
            created_at_gte: None,
            updated_at_gte: None,
            chain_ids: None,
            underlying_type: None,
            placed_agent: None,
            agent_initiated: None,
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"account_number": self.account.as_str()});
        put(&mut args, "order_id", self.order_id.as_deref());
        put(&mut args, "state", self.state.as_deref());
        put(&mut args, "state_group", self.state_group.as_deref());
        put(&mut args, "created_at_gte", self.created_at_gte.as_deref());
        put(&mut args, "updated_at_gte", self.updated_at_gte.as_deref());
        put(&mut args, "chain_ids", self.chain_ids.as_deref());
        put(
            &mut args,
            "underlying_type",
            self.underlying_type.as_deref(),
        );
        put(&mut args, "placed_agent", self.placed_agent.as_deref());
        put_json(
            &mut args,
            "agent_initiated",
            self.agent_initiated.map(Value::Bool),
        );
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// One leg of an option order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboLeg {
    pub option_id: String,
    pub side: EquitySide,
    /// To close a long, sell; to close a short, buy.
    pub position_effect: PositionIntentEffect,
    /// Contracts per unit of the order's quantity. 1 on a single leg, and in
    /// lowest terms across legs (1:2, never 2:4).
    pub ratio_quantity: u32,
}

impl ComboLeg {
    #[must_use]
    pub fn new(option_id: &str, side: EquitySide, position_effect: PositionIntentEffect) -> Self {
        Self {
            option_id: option_id.trim().to_string(),
            side,
            position_effect,
            ratio_quantity: 1,
        }
    }

    fn arguments(&self) -> Value {
        json!({
            "option_id": self.option_id,
            "side": self.side.wire(),
            "position_effect": effect_wire(self.position_effect),
            "ratio_quantity": self.ratio_quantity,
        })
    }
}

const fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

const fn effect_wire(effect: PositionIntentEffect) -> &'static str {
    match effect {
        PositionIntentEffect::Open => "open",
        PositionIntentEffect::Close => "close",
    }
}

/// Which way the net premium flows on a multi-leg order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionDirection {
    Debit,
    Credit,
}

impl OptionDirection {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Debit => "debit",
            Self::Credit => "credit",
        }
    }
}

/// What the option order does when it reaches the book. Only [`Self::Limit`] is
/// available with two or more legs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
    Market,
    Limit(rust_decimal::Decimal),
    StopMarket(rust_decimal::Decimal),
    StopLimit {
        stop: rust_decimal::Decimal,
        limit: rust_decimal::Decimal,
    },
}

impl OptionKind {
    const fn wire(self) -> &'static str {
        match self {
            Self::Market => "market",
            Self::Limit(_) => "limit",
            Self::StopMarket(_) => "stop_market",
            Self::StopLimit { .. } => "stop_limit",
        }
    }
}

/// The session an option order is sent into. The venue's own words, and not the
/// equity ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionHours {
    Regular,
    RegularCurbOvernight,
}

impl OptionHours {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Regular => "regular_hours",
            Self::RegularCurbOvernight => "regular_curb_overnight_hours",
        }
    }
}

/// One option order, 1–4 legs filled together as one strategy.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionOrder {
    account: AccountRef,
    ref_id: Uuid,
    legs: Vec<ComboLeg>,
    direction: Option<OptionDirection>,
    kind: OptionKind,
    quantity: u32,
    tif: EquityTif,
    hours: OptionHours,
}

impl OptionOrder {
    /// # Errors
    ///
    /// Outside 1–4 legs, a repeated contract, a non-positive quantity or price, a
    /// `ratio_quantity` of 0, a single leg whose ratio is not 1, ratios not in
    /// lowest terms (1:2, not 2:4), a multi-leg order that is not a limit or
    /// carries no direction, a direction on a single leg (the venue derives that
    /// one from the leg's side), or a `stop_market` that is not a sell-to-close.
    ///
    /// "All legs on the same underlying, one expiry" is the venue's rule and is NOT
    /// checked here: a leg is a contract UUID, which carries neither. Distinctness
    /// is what this type can see, and it checks that.
    pub fn new(
        account: AccountRef,
        ref_id: Uuid,
        legs: Vec<ComboLeg>,
        quantity: u32,
        kind: OptionKind,
        direction: Option<OptionDirection>,
    ) -> Result<Self, String> {
        if legs.is_empty() || legs.len() > 4 {
            return Err(format!(
                "an option order takes 1..=4 legs on one underlying; got {}",
                legs.len()
            ));
        }
        let mut seen: Vec<&str> = legs.iter().map(|l| l.option_id.as_str()).collect();
        seen.sort_unstable();
        let distinct = seen.len();
        seen.dedup();
        if seen.len() != distinct || seen.iter().any(|id| id.is_empty()) {
            return Err("each leg is a different, named contract".to_string());
        }
        if quantity == 0 {
            return Err("an option order trades at least one contract".to_string());
        }
        for leg in &legs {
            if leg.ratio_quantity == 0 {
                return Err("a leg's ratio_quantity is at least 1".to_string());
            }
        }
        if legs.len() == 1 {
            if legs[0].ratio_quantity != 1 {
                return Err("a single-leg order's ratio_quantity must be 1".to_string());
            }
            if direction.is_some() {
                return Err(
                    "a single leg's direction is derived from its side; omit it".to_string()
                );
            }
        } else {
            if legs.iter().fold(0, |g, l| gcd(g, l.ratio_quantity)) > 1 {
                return Err("leg ratios must be in lowest terms (1:2, not 2:4)".to_string());
            }
            if direction.is_none() {
                return Err("two or more legs need a net direction: debit or credit".to_string());
            }
            if !matches!(kind, OptionKind::Limit(_)) {
                return Err(format!(
                    "{} is a single-leg shape; only a limit is available with two or more legs",
                    kind.wire()
                ));
            }
        }
        if matches!(kind, OptionKind::StopMarket(_))
            && (legs[0].side != EquitySide::Sell
                || legs[0].position_effect != PositionIntentEffect::Close)
        {
            return Err("stop_market is sell-to-close only".to_string());
        }
        for price in match kind {
            OptionKind::Market => Vec::new(),
            OptionKind::Limit(px) | OptionKind::StopMarket(px) => vec![px],
            OptionKind::StopLimit { stop, limit } => vec![stop, limit],
        } {
            if price <= rust_decimal::Decimal::ZERO {
                return Err(format!("price {price} is not positive"));
            }
        }
        Ok(Self {
            account,
            ref_id,
            legs,
            direction,
            kind,
            quantity,
            tif: EquityTif::Gfd,
            hours: OptionHours::Regular,
        })
    }

    #[must_use]
    pub fn account(&self) -> &str {
        self.account.as_str()
    }

    #[must_use]
    pub fn ref_id(&self) -> Uuid {
        self.ref_id
    }

    /// `gtc` instead of the default `gfd`. A market or `stop_market` order must
    /// stay `gfd`.
    ///
    /// # Errors
    ///
    /// `gtc` on a market or `stop_market` order.
    pub fn with_tif(mut self, tif: EquityTif) -> Result<Self, String> {
        if tif == EquityTif::Gtc
            && matches!(self.kind, OptionKind::Market | OptionKind::StopMarket(_))
        {
            return Err("market and stop_market option orders are day only".to_string());
        }
        self.tif = tif;
        Ok(self)
    }

    /// `regular_curb_overnight_hours` instead of the default regular session. It
    /// needs an index chain with `extended_hours_state: enabled`, which only the
    /// venue knows, so the refusal for a chain without it arrives at place time.
    ///
    /// # Errors
    ///
    /// A non-limit order outside the regular session.
    pub fn with_hours(mut self, hours: OptionHours) -> Result<Self, String> {
        if hours != OptionHours::Regular && !matches!(self.kind, OptionKind::Limit(_)) {
            return Err(format!(
                "{} outside regular_hours -- regular_curb_overnight_hours takes limit orders only",
                self.kind.wire()
            ));
        }
        self.hours = hours;
        Ok(self)
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = self.common();
        args["ref_id"] = json!(self.ref_id.to_string());
        args
    }

    /// `review_option_order`: the place without its idempotency key. The review
    /// reads the chain and underlying type off the legs' contracts.
    pub(super) fn review_arguments(&self) -> Value {
        self.common()
    }

    fn common(&self) -> Value {
        let legs: Vec<Value> = self.legs.iter().map(ComboLeg::arguments).collect();
        let mut args = json!({
            "account_number": self.account.as_str(),
            "legs": legs,
            "quantity": self.quantity.to_string(),
            "type": self.kind.wire(),
            "time_in_force": self.tif.wire(),
            "market_hours": self.hours.wire(),
        });
        put(
            &mut args,
            "direction",
            self.direction.map(OptionDirection::wire),
        );
        let (price, stop) = match self.kind {
            OptionKind::Market => (None, None),
            OptionKind::Limit(px) => (Some(px), None),
            OptionKind::StopMarket(px) => (None, Some(px)),
            OptionKind::StopLimit { stop, limit } => (Some(limit), Some(stop)),
        };
        // Each is REQUIRED for its own shapes and refused on the others, so an
        // absent key is part of the contract rather than a default.
        put_json(
            &mut args,
            "price",
            price.map(|px| json!(px.normalize().to_string())),
        );
        put_json(
            &mut args,
            "stop_price",
            stop.map(|px| json!(px.normalize().to_string())),
        );
        args
    }
}

/// `exercise_option`: turn a long contract into the underlying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionExercise {
    account: AccountRef,
    option_id: String,
    quantity: u32,
    ref_id: Uuid,
    /// `covering_early_assignment`, `buying_stocks`,
    /// `not_enough_liquidity_or_spread_too_wide`, `hedging_position`.
    pub reason: Option<String>,
    /// Lets a PUT exercise open a SHORT in the underlying. Off unless the user
    /// said so in those words.
    pub allow_shorts: Option<bool>,
}

impl OptionExercise {
    /// # Errors
    ///
    /// An empty contract id or a quantity of 0.
    pub fn new(
        account: AccountRef,
        ref_id: Uuid,
        option_id: &str,
        quantity: u32,
    ) -> Result<Self, String> {
        let option_id = option_id.trim().to_string();
        if option_id.is_empty() {
            return Err("an exercise names one contract".to_string());
        }
        if quantity == 0 {
            return Err("an exercise is at least one contract".to_string());
        }
        Ok(Self {
            account,
            option_id,
            quantity,
            ref_id,
            reason: None,
            allow_shorts: None,
        })
    }

    #[must_use]
    pub fn ref_id(&self) -> Uuid {
        self.ref_id
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({
            "account_number": self.account.as_str(),
            "option_id": self.option_id,
            "quantity": self.quantity,
            "ref_id": self.ref_id.to_string(),
        });
        put(&mut args, "reason", self.reason.as_deref());
        put_json(
            &mut args,
            "allow_shorts",
            self.allow_shorts.map(|v| json!(v)),
        );
        args
    }
}

/// `cancel_option_exercise`: the pending exercise on this contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelOptionExercise {
    pub account: AccountRef,
    pub option_id: String,
}

impl CancelOptionExercise {
    #[must_use]
    pub fn new(account: AccountRef, option_id: &str) -> Self {
        Self {
            account,
            option_id: option_id.trim().to_string(),
        }
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"account_number": self.account.as_str(), "option_id": self.option_id})
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;

    fn account() -> AccountRef {
        AccountRef::new("RH1EXAMPLE01").expect("a fake account number")
    }

    fn leg(id: &str, side: EquitySide) -> ComboLeg {
        ComboLeg::new(id, side, PositionIntentEffect::Open)
    }

    #[test]
    fn option_orders_send_agent_initiated_only_when_set() {
        let mut orders = OptionOrders::new(account());
        assert!(orders.arguments().get("agent_initiated").is_none());
        orders.agent_initiated = Some(true);
        assert_eq!(
            orders.arguments(),
            json!({"account_number": "RH1EXAMPLE01", "agent_initiated": true})
        );
    }

    /// The leg-count, distinctness and multi-leg rules the tool's description
    /// states.
    #[test]
    fn an_option_order_is_one_to_four_distinct_legs_and_multi_leg_means_limit() {
        let one = OptionOrder::new(
            account(),
            Uuid::nil(),
            vec![leg("opt-1", EquitySide::Buy)],
            2,
            OptionKind::Limit(Decimal::new(150, 2)),
            None,
        )
        .expect("a single-leg limit");
        let args = one.arguments();
        assert_eq!(args["quantity"], "2");
        assert_eq!(args["price"], "1.5");
        assert_eq!(args["legs"][0]["ratio_quantity"], 1);
        assert!(args.get("direction").is_none(), "{args}");
        assert!(args.get("stop_price").is_none(), "{args}");
        assert!(one.review_arguments().get("ref_id").is_none());
        for ignored in ["chain_symbol", "underlying_type"] {
            assert!(one.review_arguments().get(ignored).is_none(), "{ignored}");
        }

        let spread = vec![
            leg("opt-1", EquitySide::Buy),
            leg("opt-2", EquitySide::Sell),
        ];
        assert!(
            OptionOrder::new(
                account(),
                Uuid::nil(),
                spread.clone(),
                1,
                OptionKind::Limit(Decimal::ONE),
                Some(OptionDirection::Credit),
            )
            .is_ok()
        );

        // Five legs, a repeated contract, a market spread, a spread with no
        // direction, and a direction on a single leg.
        let five: Vec<ComboLeg> = (0..5)
            .map(|i| leg(&format!("opt-{i}"), EquitySide::Buy))
            .collect();
        let e = OptionOrder::new(
            account(),
            Uuid::nil(),
            five,
            1,
            OptionKind::Limit(Decimal::ONE),
            Some(OptionDirection::Debit),
        )
        .expect_err("five legs");
        assert!(e.contains("1..=4"), "{e}");

        let e = OptionOrder::new(
            account(),
            Uuid::nil(),
            vec![
                leg("opt-1", EquitySide::Buy),
                leg("opt-1", EquitySide::Sell),
            ],
            1,
            OptionKind::Limit(Decimal::ONE),
            Some(OptionDirection::Debit),
        )
        .expect_err("the same contract twice");
        assert!(e.contains("different"), "{e}");

        let e = OptionOrder::new(
            account(),
            Uuid::nil(),
            spread.clone(),
            1,
            OptionKind::Market,
            Some(OptionDirection::Debit),
        )
        .expect_err("a market spread");
        assert!(e.contains("only a limit"), "{e}");

        assert!(
            OptionOrder::new(
                account(),
                Uuid::nil(),
                spread,
                1,
                OptionKind::Limit(Decimal::ONE),
                None,
            )
            .is_err()
        );
        assert!(
            OptionOrder::new(
                account(),
                Uuid::nil(),
                vec![leg("opt-1", EquitySide::Buy)],
                1,
                OptionKind::Limit(Decimal::ONE),
                Some(OptionDirection::Debit),
            )
            .is_err()
        );
        assert!(
            OptionOrder::new(
                account(),
                Uuid::nil(),
                vec![leg("opt-1", EquitySide::Buy)],
                0,
                OptionKind::Market,
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn a_market_option_order_stays_gfd_and_in_the_regular_session() {
        let market = || {
            OptionOrder::new(
                account(),
                Uuid::nil(),
                vec![leg("opt-1", EquitySide::Sell)],
                1,
                OptionKind::Market,
                None,
            )
            .expect("a single-leg market")
        };
        assert!(market().with_tif(EquityTif::Gtc).is_err());
        assert!(market().with_tif(EquityTif::Gfd).is_ok());
        assert!(
            market()
                .with_hours(OptionHours::RegularCurbOvernight)
                .is_err()
        );
        let curb = OptionOrder::new(
            account(),
            Uuid::nil(),
            vec![leg("opt-1", EquitySide::Sell)],
            1,
            OptionKind::Limit(Decimal::ONE),
            None,
        )
        .expect("a limit")
        .with_hours(OptionHours::RegularCurbOvernight)
        .expect("a limit reaches CURB");
        assert_eq!(
            curb.arguments()["market_hours"],
            "regular_curb_overnight_hours"
        );
    }

    /// `get_option_historicals` lists `regular`, `24_5` and `24_7` alone.
    #[test]
    fn option_bars_refuse_the_sessions_the_tool_does_not_list() {
        let bars = || OptionHistoricals::new(&["opt-1".to_string()], jiff::Timestamp::UNIX_EPOCH);
        for refused in [Bounds::Extended, Bounds::Trading, Bounds::HyperTrading] {
            assert!(bars().unwrap().with_bounds(refused).is_err());
        }
        let bars = bars()
            .unwrap()
            .with_bounds(Bounds::Hours24x7)
            .expect("24_7");
        assert_eq!(bars.arguments()["bounds"], "24_7");
    }

    #[test]
    fn a_stop_market_is_gfd_and_sell_to_close() {
        let stop = |side, effect| {
            OptionOrder::new(
                account(),
                Uuid::nil(),
                vec![ComboLeg::new("opt-1", side, effect)],
                1,
                OptionKind::StopMarket(Decimal::ONE),
                None,
            )
        };
        let close = PositionIntentEffect::Close;
        let open = PositionIntentEffect::Open;
        let e = stop(EquitySide::Buy, close).expect_err("a buy stop");
        assert!(e.contains("sell-to-close"), "{e}");
        assert!(stop(EquitySide::Sell, open).is_err());
        let ok = stop(EquitySide::Sell, close).expect("a sell-to-close stop");
        assert!(ok.clone().with_tif(EquityTif::Gtc).is_err());
        assert!(ok.with_tif(EquityTif::Gfd).is_ok());
    }

    #[test]
    fn leg_ratios_must_be_in_lowest_terms() {
        let spread = |a: u32, b: u32| {
            let mut first = leg("opt-1", EquitySide::Buy);
            first.ratio_quantity = a;
            let mut second = leg("opt-2", EquitySide::Sell);
            second.ratio_quantity = b;
            OptionOrder::new(
                account(),
                Uuid::nil(),
                vec![first, second],
                1,
                OptionKind::Limit(Decimal::ONE),
                Some(OptionDirection::Debit),
            )
        };
        let e = spread(2, 4).expect_err("2:4");
        assert!(e.contains("lowest terms"), "{e}");
        assert!(spread(2, 2).is_err());
        assert!(spread(1, 2).is_ok());
        assert!(spread(2, 3).is_ok());
    }

    #[test]
    fn an_exercise_names_one_contract_and_at_least_one_of_it() {
        assert!(OptionExercise::new(account(), Uuid::nil(), " ", 1).is_err());
        assert!(OptionExercise::new(account(), Uuid::nil(), "opt-1", 0).is_err());
        let args = OptionExercise::new(account(), Uuid::nil(), "opt-1", 3)
            .expect("three contracts")
            .arguments();
        assert_eq!(args["quantity"], 3);
        assert!(args.get("allow_shorts").is_none(), "{args}");
    }
}
