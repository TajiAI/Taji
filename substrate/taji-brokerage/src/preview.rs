//! What a venue answers before an order is sent, Taji's own half beside it,
//! and the one act on a held option contract that is not an order.

use rust_decimal::Decimal;

use crate::chain::Probability;
use crate::facts::Facts;
use crate::fill;
use crate::intent::OrderKind;
use crate::spread::{NetQuote, Payoff};

/// One preview: the venue's estimate, and Taji's — the fill the simulator's
/// rule reads, the spread's net and natural (what crosses it), its payoff at
/// expiry, the contract's facts, and `notional` the order's size at the last
/// close. `warnings` are the venue's lines verbatim, then Taji's.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Preview {
    /// The routed row's own estimate.
    pub venue: VenuePreview,
    /// How the rule the simulator fills by reads the order on the newest closed 1m bar as if placed at its open (the store's, else the bars `get/bars` would answer); `null` for an OCO, where no provider answers bars or where a spread's `net` has no `ts`, a fact beside the venue's and never a refusal.
    pub fill: Option<FillPreview>,
    /// The legs' net as a `spread:` quote answers it.
    pub net: Option<NetQuote>,
    /// `net`'s `ask`, what crosses it now.
    pub natural: Option<Decimal>,
    /// At expiry in dollars for the order's `qty`, a lone option's at its limit as one leg; `current`, `what_ifs`, `probability` and `win_rate` as `options/payoff` answers them at its three default what-ifs, empty and `null` with no spot or a leg's IV; `null` where the legs' multiplier is unstated (only where Taji's table holds none: an adjusted root), or over more than one expiry.
    pub payoff: Option<Payoff>,
    /// The order's facts as `chains` rows carry them, `Facts::table`'s under the multiplier the venue states (a spread's its legs' one stated multiplier, and the earliest leg's `expiry`).
    pub contract: Option<Facts>,
    /// The order's size at the last close.
    pub notional: Option<Decimal>,
    /// The venue's lines verbatim, then Taji's sentences (`multiplier unstated by <provider>: no payoff`, `no provider answers 1m bars for <symbol>: no fill`, `the simulator fills no spread off <provider>'s quotes: they carry no time`, `no net quote: <why>`).
    pub warnings: Vec<String>,
    /// A spread's legs' figures off their quoted rows; `null` on one contract
    /// or a refused net. Taji models no greek, theoretical value or probability.
    #[serde(default)]
    pub greeks: Option<Greeks>,
    /// Which of the provider's feeds quoted `net`, as a `spread:` quote names it; `null` for a provider with
    /// one feed, or no quote.
    #[serde(default)]
    pub feed: Option<String>,
}

/// Each leg's figures off its quoted row, in the legs' order, and their net per
/// combo. Per share, never times the multiplier.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "SpreadGreeks"))]
pub struct Greeks {
    /// The provider that quoted the legs' rows.
    pub provider: String,
    /// In the order's leg order, verbatim off the rows a `spread:` quote answers.
    pub legs: Vec<LegGreeks>,
    pub net: NetGreeks,
}

/// One leg's figures as its quoted row carries them, the vendor's unless named
/// in `computed`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LegGreeks {
    /// The leg's OCC-21 compact id.
    pub contract: String,
    /// Each figure the vendor's unless named in `computed` (Taji's model as on `get/chains` rows, spot the underlying's live last trade or its parity price), `null` where neither gives it.
    pub iv: Option<Decimal>,
    /// Per share: the option's price change for a 1.00 move in the underlying.
    pub delta: Option<Decimal>,
    /// Per share: delta's change for a 1.00 move in the underlying.
    pub gamma: Option<Decimal>,
    /// Per share, per calendar day in Taji's model.
    pub theta: Option<Decimal>,
    /// Per share, per 1.00 point of volatility in Taji's model.
    pub vega: Option<Decimal>,
    /// Per share, per 1.00 point of the rate in Taji's model.
    pub rho: Option<Decimal>,
    /// The leg's theoretical value per share.
    pub theo: Option<Decimal>,
    /// The underlying's one-standard-deviation move to expiry, as a fraction of its price.
    pub std_dev: Option<Decimal>,
    /// The leg's row's (`get/chains`); no net of it.
    pub probability: Option<Probability>,
    /// The figures Taji's model gave.
    pub computed: Vec<String>,
}

/// Σ sign·ratio·figure over the legs (a buy +, a sell −), `None` where any
/// leg's figure is.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetGreeks {
    /// The legs' net delta per share.
    pub delta: Option<Decimal>,
    /// The legs' net gamma per share.
    pub gamma: Option<Decimal>,
    /// The legs' net theta per share.
    pub theta: Option<Decimal>,
    /// The legs' net vega per share.
    pub vega: Option<Decimal>,
    /// The legs' net rho per share.
    pub rho: Option<Decimal>,
}

/// The venue's half, a sentence where it has none.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum VenuePreview {
    /// `<handle> has no preview`, where the venue offers none (the simulator included).
    Unsupported {
        /// The sentence itself, `<handle> has no preview`.
        unsupported: String,
    },
    /// The venue's words.
    Error {
        /// What the venue said in refusing the preview, verbatim.
        error: String,
    },
    Quoted(OrderPreview),
}

/// A venue's own estimate of an order it was shown and did not place. `raw` is
/// the venue's body verbatim; the typed fields are what it states, `None` where
/// it states nothing.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OrderPreview {
    /// The price the venue estimates the order fills at.
    pub estimated_price: Option<Decimal>,
    /// The cost the venue estimates for the order.
    pub estimated_cost: Option<Decimal>,
    /// The commission the venue states for the order.
    pub commission: Option<Decimal>,
    /// The venue's own warning lines, verbatim.
    pub warnings: Vec<String>,
    /// The venue's own preview document; on the refresh-token venue's option row `{risk_reward, request}`, its `riskreward` answer for the legs at the signed price the order would carry (a limit only; one expiry).
    pub raw: serde_json::Value,
}

/// How the simulator's fill rule reads an order on a bar it was shown: `verdict`
/// `fills` (at `price`), `rests` or `expires`, by `model`, off the bar opening
/// at `bar_utc`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FillPreview {
    /// A spread's `net_mid`, on its net bar.
    pub model: fill::Model,
    pub verdict: FillVerdict,
    /// What it fills at; a spread's signed, a credit negative.
    pub price: Option<Decimal>,
    /// The open of the bar the order was read on, Unix seconds.
    pub bar_utc: i64,
}

/// What the simulator's fill rule read of an order on one bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum FillVerdict {
    /// At `price`.
    Fills,
    Rests,
    Expires,
}

impl FillPreview {
    /// A spread's entry judged on its legs' net at the net's minute; `None`
    /// where the net has no time: the simulator fills off none.
    #[must_use]
    pub fn on_net(kind: &OrderKind, net: &NetQuote) -> Option<Self> {
        let open_at = net.ts?.as_second().div_euclid(60) * 60;
        Self::judged(kind, &fill::net_bar(net, open_at))
    }

    /// `kind`'s entry judged on `bar` as if placed at its open, a spread's
    /// net on its [`fill::net_bar`]; `None` for an OCO or a word no model
    /// fills.
    #[must_use]
    pub fn judged(kind: &OrderKind, bar: &fill::Bar) -> Option<Self> {
        let facts = Facts::table(kind.instrument());
        if let OrderKind::Spread {
            net,
            qty,
            tif,
            legs,
            ..
        } = kind
        {
            let model = fill::model(kind.word(), tif.tif_word(), kind.class())?;
            let ticks = facts.net_ticks_of(legs);
            let mut resting =
                fill::spread_resting(net, *qty, bar.open_at, tif.tif_word(), ticks.as_ref());
            return Some(Self::of(model, fill::judge(model, &mut resting, bar), bar));
        }
        let OrderKind::Order {
            instrument,
            side,
            qty,
            entry: Some(entry),
            tif,
            ..
        } = kind
        else {
            return None;
        };
        let class = instrument.class();
        let exec = fill::Exec::try_from(entry).ok()?;
        let model = fill::model(exec.word(), tif.tif_word(), class)?;
        let mut resting = fill::Resting {
            exec,
            side: *side,
            qty: *qty,
            placed_at: bar.open_at,
            tif: tif.tif_word(),
            expires_at: None,
            tick: fill::grid_at(facts.ticks.as_ref(), bar.c),
            triggered: false,
            extreme: None,
        };
        Some(Self::of(model, fill::judge(model, &mut resting, bar), bar))
    }

    fn of(model: fill::Model, verdict: fill::Verdict, bar: &fill::Bar) -> Self {
        let (verdict, price) = match verdict {
            fill::Verdict::Fill { price } => (FillVerdict::Fills, Some(price.normalize())),
            fill::Verdict::Working => (FillVerdict::Rests, None),
            fill::Verdict::Expire => (FillVerdict::Expires, None),
        };
        Self {
            model,
            verdict,
            price,
            bar_utc: bar.open_at,
        }
    }
}

/// Exercise a held option contract, or tell the venue not to auto-exercise it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExerciseRequest {
    /// Broker account number (opaque).
    pub account: String,
    /// The OCC symbol the venue's positions read spells.
    pub contract: String,
    /// `None` = the whole held quantity.
    pub qty: Option<Decimal>,
    pub action: ExerciseAction,
    /// Exercise, or lapse, regardless of the money (IB's `override`).
    #[serde(default, rename = "override")]
    pub force: bool,
}

/// Exercise a contract or let it lapse. A venue may carry both or only
/// `exercise`; the one it lacks is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExerciseAction {
    Exercise,
    DoNotExercise,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `force` is the wire's `override`; a request without it reads false.
    #[test]
    fn exercise_override_is_force() {
        let req: ExerciseRequest = serde_json::from_value(serde_json::json!({
            "account": "DU1", "contract": "AAPL261218C00330000", "qty": null,
            "action": "do_not_exercise", "override": true
        }))
        .unwrap();
        assert!(req.force);
        assert_eq!(serde_json::to_value(&req).unwrap()["override"], true);
        let old: ExerciseRequest = serde_json::from_value(serde_json::json!({
            "account": "DU1", "contract": "AAPL261218C00330000", "qty": null, "action": "exercise"
        }))
        .unwrap();
        assert!(!old.force);
    }

    fn buy(exec: Option<crate::intent::Exec>) -> OrderKind {
        OrderKind::Order {
            instrument: crate::intent::Instrument::Equity {
                symbol: "SPY".into(),
            },
            side: crate::intent::Side::Buy,
            qty: Decimal::ONE,
            entry: exec,
            exits: Vec::new(),
            tif: crate::intent::Tif::Day,
            session: crate::EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// A limit under the bar rests, one over it fills at the open, a Market
    /// at the open; an OCO judges nothing.
    #[test]
    fn an_order_is_judged_on_the_bar_it_is_shown() {
        use crate::intent::Exec;
        let bar = fill::Bar {
            open_at: 1_783_348_200,
            o: Decimal::from(100),
            h: Decimal::from(101),
            l: Decimal::new(995, 1),
            c: Decimal::new(1005, 1),
            phase: fill::Phase::Intra,
        };
        let judged = |exec| FillPreview::judged(&buy(exec), &bar).unwrap();
        let under = judged(Some(Exec::Limit(Decimal::from(99))));
        assert_eq!(
            (under.model, under.verdict, under.price),
            (fill::Model::Touch, FillVerdict::Rests, None)
        );
        assert_eq!(under.bar_utc, bar.open_at);
        let over = judged(Some(Exec::Limit(Decimal::from(102))));
        assert_eq!(
            (over.verdict, over.price),
            (FillVerdict::Fills, Some(Decimal::from(100)))
        );
        assert_eq!(judged(Some(Exec::Market)).price, Some(Decimal::from(100)));
        assert!(FillPreview::judged(&buy(None), &bar).is_none());
    }

    /// A put vertical sold for a 1.20 credit fills on a 1.30 net mid at its
    /// net, by `net_mid`.
    #[test]
    fn a_spread_is_judged_on_its_net_bar() {
        use crate::intent::{Instrument, Leg, NetPrice, Side, Tif};
        let leg = |contract: &str, side| Leg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio: 1,
            effect: None,
        };
        let kind = OrderKind::Spread {
            legs: vec![
                leg("SPY261016P00500000", Side::Sell),
                leg("SPY261016P00495000", Side::Buy),
            ],
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::new(120, 2)),
            tif: Tif::Day,
            session: crate::EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        let q = NetQuote {
            bid: Decimal::new(-135, 2),
            ask: Decimal::new(-125, 2),
            mid: Decimal::new(-130, 2),
            ts: Some(jiff::Timestamp::from_second(1_783_348_200).unwrap()),
        };
        assert_eq!(
            FillPreview::on_net(&kind, &NetQuote { ts: None, ..q }),
            None,
            "a net with no time fills nothing"
        );
        let judged = FillPreview::on_net(&kind, &q).unwrap();
        assert_eq!(
            (judged.model, judged.verdict, judged.price),
            (
                fill::Model::NetMid,
                FillVerdict::Fills,
                Some(Decimal::new(-12, 1))
            )
        );
    }

    /// Each venue half reads back as itself, a sentence where there is none.
    #[test]
    fn a_preview_round_trips_each_venue_half() {
        for venue in [
            VenuePreview::Unsupported {
                unsupported: "taji_sim has no preview".into(),
            },
            VenuePreview::Error {
                error: "refused".into(),
            },
            VenuePreview::Quoted(OrderPreview {
                estimated_price: Some(Decimal::ONE),
                estimated_cost: None,
                commission: None,
                warnings: vec!["a venue line".into()],
                raw: serde_json::json!({}),
            }),
        ] {
            let preview = Preview {
                venue,
                fill: None,
                net: None,
                natural: None,
                payoff: Some(Payoff {
                    max_gain: Some(Decimal::from(120)),
                    max_loss: None,
                    collateral: None,
                    premium: Decimal::from(120),
                    breakevens: vec![Decimal::from(498)],
                    vertices: vec![(Decimal::from(495), Decimal::from(-380))],
                    current: Vec::new(),
                    what_ifs: Vec::new(),
                    probability: Vec::new(),
                    probability_above: Vec::new(),
                    win_rate: None,
                    greek: Vec::new(),
                    greeks: None,
                }),
                contract: None,
                notional: None,
                warnings: Vec::new(),
                greeks: None,
                feed: None,
            };
            let json = serde_json::to_value(&preview).unwrap();
            assert_eq!(serde_json::from_value::<Preview>(json).unwrap(), preview);
        }
    }

    /// A future's contract and an option's state one `multiplier`.
    #[test]
    fn a_contract_round_trips_its_multiplier_in_every_class() {
        use crate::intent::Instrument;
        for (symbol, multiplier) in [("ESZ26", 50), ("SPY261016P00500000", 100)] {
            let preview = Preview {
                venue: VenuePreview::Unsupported {
                    unsupported: "taji_sim has no preview".into(),
                },
                fill: None,
                net: None,
                natural: None,
                payoff: None,
                contract: Some(Facts::table(&Instrument::of_symbol(symbol).unwrap())),
                notional: Some(Decimal::from(5)),
                warnings: Vec::new(),
                greeks: None,
                feed: None,
            };
            let json = serde_json::to_value(&preview).unwrap();
            assert_eq!(
                json["contract"]["multiplier"],
                multiplier.to_string(),
                "{symbol}"
            );
            assert_eq!(serde_json::from_value::<Preview>(json).unwrap(), preview);
        }
    }
}
