//! The order and position lines, as chart objects.
//!
//! They implement the existing [`ChartObject`] trait and live in their own
//! per-symbol [`ChartObjectState`](taji_chart_objects::geometry::ChartObjectState), never in an annotation set. **They are not
//! undoable.** No `ChartCommand` variant reaches them and
//! [`ChartObject::snapshot`] is unreachable: the venue is the source of truth
//! for a money object, so an "undo" of one is a new order, and a staged draft
//! is free to discard and re-stage.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use taji_brokerage::intent::Side;
use taji_brokerage::order::Leg;
use taji_chart_objects::geometry::ChartAabb;
use taji_chart_objects::id::ObjectId;
use taji_chart_objects::object::ChartObject;
use taji_chart_objects::snapshot::ChartObjectSnapshot;
use taji_chart_objects::source::ChartObjectSource;

use taji_trading::{Exec, LineState};

/// A money cell: signed, grouped in thousands, no decimals and no currency.
/// The numbers beside it are PRICES, and a second two-decimal figure in the
/// same pill reads as one.
#[must_use]
pub fn money(x: f64) -> String {
    let r = x.round();
    let digits = (r.abs() as i64).to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let sign = if r < 0.0 { "\u{2212}" } else { "+" };
    format!("{sign}{grouped}")
}

/// A line's `price` of `symbol` as the ticket states it ([`super::ticket::px`]).
fn price(symbol: &str, price: f64) -> String {
    let price = Decimal::from_f64(price).unwrap_or_default();
    taji_trading::hub::untyped_item(symbol).map_or_else(
        || price.normalize().to_string(),
        |item| super::ticket::px(&item, price),
    )
}

fn hash_f64(h: &mut DefaultHasher, v: f64) {
    v.to_bits().hash(h);
}

/// One order — staged, pending, working or supervised — drawn at its price.
#[derive(Debug, Clone)]
pub struct OrderLine {
    pub id: ObjectId,
    pub source: ChartObjectSource,
    /// The node this line projects — `trading/<account>/orders/<intent_id>` for
    /// an order, `trading/<account>/draft` for the staged one.
    pub node: Option<String>,
    /// Nothing here may act on this line. Two cases: a recording's
    /// (`TAJI_SNAPSHOT`) and an app whose order path did not come up. It SHOWS
    /// and cannot be acted on.
    pub inert: bool,
    /// `None` while the line is a draft or staged: nothing has been composed.
    pub intent_id: Option<uuid::Uuid>,
    pub symbol: String,
    pub side: Side,
    pub exec: Exec,
    pub price: f64,
    pub qty: Decimal,
    pub state: LineState,
    /// The actor prefix the label wears — `agent · BUY LMT …` on a draft the
    /// agent proposed. `None` for a line the human drew.
    pub actor: Option<&'static str>,
}

impl OrderLine {
    /// `BUY LMT 212.40 · 100 · WORKING`.
    ///
    /// A pending line carries the word `PENDING` and no fill price: it left the
    /// app, the venue has not answered, and nothing here may read as filled.
    #[must_use]
    pub fn label(&self) -> String {
        let side = match self.side {
            Side::Buy => "BUY",
            Side::Sell => "SELL",
        };
        let exec = self.exec.glyph();
        let prefix = self.actor.map_or(String::new(), |a| format!("{a} · "));
        format!(
            "{prefix}{side} {exec} {} · {} · {}",
            price(&self.symbol, self.price),
            self.qty,
            self.state.glyph()
        )
    }

    /// The pill's cells: `[{actor · }SIDE] [EXEC price] [qty] [STATE]`.
    #[must_use]
    pub fn segments(&self) -> Vec<String> {
        let side = match self.side {
            Side::Buy => "BUY",
            Side::Sell => "SELL",
        };
        let exec = self.exec.glyph();
        let prefix = self.actor.map_or(String::new(), |a| format!("{a} · "));
        vec![
            format!("{prefix}{side}"),
            format!("{exec} {}", price(&self.symbol, self.price)),
            self.qty.to_string(),
            self.state.glyph().to_string(),
        ]
    }
}

impl ChartObject for OrderLine {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &ChartObjectSource {
        &self.source
    }

    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: f64::NEG_INFINITY,
            time_max: f64::INFINITY,
            price_min: self.price,
            price_max: self.price,
        }
    }

    fn snapshot(&self) -> ChartObjectSnapshot {
        unreachable!(
            "an order line is never undoable: the venue is the source of truth, so undoing a \
             money act is a new order, and a staged draft is discarded rather than rewound"
        )
    }

    fn content_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.id.hash(&mut h);
        self.symbol.hash(&mut h);
        (self.side as u8).hash(&mut h);
        self.exec.glyph().hash(&mut h);
        hash_f64(&mut h, self.price);
        self.qty.hash(&mut h);
        (self.state as u8).hash(&mut h);
        self.actor.hash(&mut h);
        h.finish()
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

/// One leg of the exit plan: one pair's target or its stop.
///
/// A draft leg is a dashed ghost — writing a plan is free and nothing about it
/// has left the app — and it keeps the same dash after the confirm, because
/// most exit legs are worked by taji rather than resting at the venue.
#[derive(Debug, Clone)]
pub struct PlanLegLine {
    pub id: ObjectId,
    pub source: ChartObjectSource,
    /// The node this leg projects — `trading/<account>/plans/<item>/legs/<label>`.
    /// `None` for a leg being created that the plan does not hold yet.
    pub node: Option<String>,
    /// No arm behind this leg — see [`OrderLine::inert`].
    pub inert: bool,
    pub symbol: String,
    /// `TP1`, `SL1`, … — derived by the plan, never stored.
    pub label: String,
    pub leg: Leg,
    pub price: f64,
    pub qty: Decimal,
    pub state: LineState,
    /// The uncover ceremony's question, while this leg is the one being asked
    /// about. `None` the rest of the time, which is nearly always.
    pub ask: Option<String>,
    /// What this leg is worth against the plan's basis: a target's gain, a
    /// stop's loss, signed. `None` where there is no basis to measure against.
    pub mark: Option<f64>,
}

impl PlanLegLine {
    /// The pill's cells: `[label] [price] [qty] [STATE]{ [ask]}`.
    #[must_use]
    pub fn segments(&self) -> Vec<String> {
        let mut segs = vec![
            self.label.clone(),
            price(&self.symbol, self.price),
            self.qty.to_string(),
            self.state.glyph().to_string(),
        ];
        segs.extend(self.ask.clone());
        segs.extend(self.mark.map(money));
        segs
    }
}

impl ChartObject for PlanLegLine {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &ChartObjectSource {
        &self.source
    }

    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: f64::NEG_INFINITY,
            time_max: f64::INFINITY,
            price_min: self.price,
            price_max: self.price,
        }
    }

    fn snapshot(&self) -> ChartObjectSnapshot {
        unreachable!("a plan leg is never undoable — see OrderLine::snapshot")
    }

    fn content_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.id.hash(&mut h);
        self.symbol.hash(&mut h);
        self.label.hash(&mut h);
        (self.leg as u8).hash(&mut h);
        hash_f64(&mut h, self.price);
        self.qty.hash(&mut h);
        (self.state as u8).hash(&mut h);
        self.ask.hash(&mut h);
        self.mark.map(f64::to_bits).hash(&mut h);
        h.finish()
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

/// The plan's own caption, pinned to the BOTTOM-left of the pane: what the
/// confirm states before the click (mock `trade.chart.plan.confirm`,
/// `trade.chart.residency.crash`). Bottom-left: the legend overlay owns the
/// top-left.
///
/// Its own object rather than a leg's label because it is a statement about the
/// WHOLE plan — the crash numbers are not any one line's property, and hanging
/// them off one would make the reader think they were.
#[derive(Debug, Clone)]
pub struct PlanNote {
    pub id: ObjectId,
    pub source: ChartObjectSource,
    /// The node the caption projects — `trading/<account>/plans/<item>`, the whole
    /// plan, because that is what it is a statement about.
    pub node: String,
    pub symbol: String,
    /// Where the note sits on the price axis, so the R-tree has a box for it.
    pub anchor: f64,
    pub text: String,
}

impl ChartObject for PlanNote {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &ChartObjectSource {
        &self.source
    }

    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: f64::NEG_INFINITY,
            time_max: f64::INFINITY,
            price_min: self.anchor,
            price_max: self.anchor,
        }
    }

    fn snapshot(&self) -> ChartObjectSnapshot {
        unreachable!("a plan caption is never undoable — see OrderLine::snapshot")
    }

    fn content_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.id.hash(&mut h);
        self.symbol.hash(&mut h);
        self.text.hash(&mut h);
        hash_f64(&mut h, self.anchor);
        h.finish()
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

/// What the venue just said, drawn where the hand is: the mock's
/// `trade.mode.fill` seat. One at a time, newest wins, and it ages out — an
/// echo that stayed would be a log, and the book is the log.
///
/// It names no node: an echo is a timer this app owns, and nothing under
/// `trading/…` is a receipt that has two seconds left to live.
#[derive(Debug, Clone)]
pub struct EchoChip {
    pub id: ObjectId,
    pub source: ChartObjectSource,
    pub symbol: String,
    /// Where on the price axis it sits.
    pub price: f64,
    pub text: String,
}

impl ChartObject for EchoChip {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &ChartObjectSource {
        &self.source
    }

    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: f64::NEG_INFINITY,
            time_max: f64::INFINITY,
            price_min: self.price,
            price_max: self.price,
        }
    }

    fn snapshot(&self) -> ChartObjectSnapshot {
        unreachable!("a venue echo is never undoable — see OrderLine::snapshot")
    }

    fn content_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.id.hash(&mut h);
        self.symbol.hash(&mut h);
        self.text.hash(&mut h);
        hash_f64(&mut h, self.price);
        h.finish()
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

/// The position, drawn at its average fill price.
#[derive(Debug, Clone)]
pub struct PositionLine {
    pub id: ObjectId,
    pub source: ChartObjectSource,
    /// The node this line projects —
    /// `trading/<account>/account/positions/<symbol>`.
    pub node: String,
    /// No arm behind this line — see [`OrderLine::inert`].
    pub inert: bool,
    pub symbol: String,
    /// Signed net, long positive.
    pub qty: Decimal,
    pub basis: f64,
    /// What the position is worth right now: `(spot − basis) × qty`, signed.
    /// `None` where no pane shows a price for the symbol.
    pub mark: Option<f64>,
}

impl PositionLine {
    /// `+600 AMD @ 100.00`.
    #[must_use]
    pub fn label(&self) -> String {
        let sign = if self.qty.is_sign_negative() { "" } else { "+" };
        let basis = price(&self.symbol, self.basis);
        format!("{sign}{} {} @ {basis}", self.qty, self.symbol)
    }

    /// The statement, then what it is worth. Two cells, not four: the position
    /// is one fact and one number.
    #[must_use]
    pub fn segments(&self) -> Vec<String> {
        let mut segs = vec![self.label()];
        segs.extend(self.mark.map(money));
        segs
    }
}

impl ChartObject for PositionLine {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &ChartObjectSource {
        &self.source
    }

    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: f64::NEG_INFINITY,
            time_max: f64::INFINITY,
            price_min: self.basis,
            price_max: self.basis,
        }
    }

    fn snapshot(&self) -> ChartObjectSnapshot {
        unreachable!("a position line is never undoable — see OrderLine::snapshot")
    }

    fn content_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.id.hash(&mut h);
        self.symbol.hash(&mut h);
        self.qty.hash(&mut h);
        hash_f64(&mut h, self.basis);
        self.mark.map(f64::to_bits).hash(&mut h);
        h.finish()
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_chart_objects::source::{DeskId, ObjectOwner};

    fn source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::Builtin,
            desk_id: DeskId(taji_types::ids::mint("desk")),
            model: None,
            turn_id: None,
        }
    }

    fn node(tail: &str) -> String {
        format!("trading/alpaca_paper_0000/{tail}")
    }

    fn order(state: LineState) -> OrderLine {
        OrderLine {
            id: ObjectId::new(),
            source: source(),
            node: Some(node("orders/id")),
            inert: false,
            intent_id: None,
            symbol: "AMD".into(),
            side: Side::Buy,
            exec: Exec::Lmt,
            price: 212.40,
            qty: Decimal::new(100, 0),
            state,
            actor: None,
        }
    }

    fn plan_leg(state: LineState) -> PlanLegLine {
        PlanLegLine {
            id: ObjectId::new(),
            source: source(),
            node: Some(node("plans/equity:AMD/legs/SL1")),
            inert: false,
            symbol: "AMD".into(),
            label: "SL1".into(),
            leg: Leg::Stop,
            price: 211.75,
            qty: Decimal::new(600, 0),
            state,
            ask: None,
            mark: None,
        }
    }

    fn position(mark: Option<f64>) -> PositionLine {
        PositionLine {
            id: ObjectId::new(),
            source: source(),
            node: node("account/positions/AMD"),
            inert: false,
            symbol: "AMD".into(),
            qty: Decimal::new(600, 0),
            basis: 100.00,
            mark,
        }
    }

    /// A pending line says PENDING and no fill price, a proposal wears its
    /// actor, and a sub-cent price reads at its own precision, never as 0.00.
    #[test]
    fn an_order_line_reads_its_side_type_price_size_and_state() {
        let mut proposal = order(LineState::Staged);
        proposal.actor = Some("agent");
        let mut coin = order(LineState::Working);
        (coin.symbol, coin.price) = ("SHIB/USD".into(), 0.000012);
        for (case, line, segments, label) in [
            (
                "pending",
                order(LineState::Pending),
                ["BUY", "LMT 212.40", "100", "PENDING"],
                "BUY LMT 212.40 · 100 · PENDING",
            ),
            (
                "working",
                order(LineState::Working),
                ["BUY", "LMT 212.40", "100", "WORKING"],
                "BUY LMT 212.40 · 100 · WORKING",
            ),
            (
                "an agent's proposal",
                proposal,
                ["agent · BUY", "LMT 212.40", "100", "STAGED"],
                "agent · BUY LMT 212.40 · 100 · STAGED",
            ),
            (
                "a sub-cent price",
                coin,
                ["BUY", "LMT 0.000012", "100", "WORKING"],
                "BUY LMT 0.000012 · 100 · WORKING",
            ),
        ] {
            assert_eq!(line.segments(), segments, "{case}");
            assert_eq!(line.label(), label, "{case}: the one-line form");
        }
    }

    /// A leg says its state, its uncover ask, and what it is worth, last; a
    /// sub-cent price at its own precision.
    #[test]
    fn a_leg_reads_label_price_size_state_ask_and_money() {
        let mut leg = plan_leg(LineState::Supervised);
        leg.ask = Some("UNCOVER · Enter confirms · Esc keeps".into());
        leg.mark = Some(-288.0);
        assert_eq!(
            leg.segments(),
            [
                "SL1",
                "211.75",
                "600",
                "SUPERVISED",
                "UNCOVER · Enter confirms · Esc keeps",
                "−288"
            ]
        );
        let mut coin = plan_leg(LineState::Supervised);
        (coin.symbol, coin.price) = ("SHIB/USD".into(), 0.000012);
        assert_eq!(coin.segments(), ["SL1", "0.000012", "600", "SUPERVISED"]);
    }

    #[test]
    fn the_position_line_names_its_symbol_and_average_fill() {
        let mut coin = position(None);
        (coin.symbol, coin.basis) = ("SHIB/USD".into(), 0.000012);
        for (case, line, segments) in [
            ("no mark", position(None), vec!["+600 AMD @ 100.00"]),
            (
                "marked",
                position(Some(1240.0)),
                vec!["+600 AMD @ 100.00", "+1,240"],
            ),
            ("a sub-cent basis", coin, vec!["+600 SHIB/USD @ 0.000012"]),
        ] {
            assert_eq!(line.segments(), segments, "{case}");
            assert_eq!(line.label(), segments[0], "{case}: the one-line form");
        }
    }

    /// Money is stated the way money is read: grouped, signed, and never with
    /// the two decimals a PRICE beside it already owns.
    #[test]
    fn money_is_grouped_signed_and_whole() {
        assert_eq!(money(1240.0), "+1,240");
        assert_eq!(money(-318.4), "−318");
        assert_eq!(money(0.0), "+0");
        assert_eq!(money(-0.4), "+0");
        assert_eq!(money(-1_234_567.0), "−1,234,567");
    }
}
