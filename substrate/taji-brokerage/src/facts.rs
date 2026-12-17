//! What a contract trades by: its multiplier, its tick ladders, its dates, its
//! size grid. A vendor's stated facts win over Taji's own table
//! ([`Facts::stated`]); a fact neither states stays `None`, never defaulted.
//! The gate, the fill model, the chase check and the preview read this one shape.

use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;

use crate::intent::{Instrument, Leg, occ_root};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Settlement {
    Am,
    Pm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Style {
    American,
    European,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExpiryType {
    Regular,
    Weekly,
    Quarterly,
    Daily,
}

/// The increment a price moves in from `from` up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Rung {
    /// The price from which `increment` applies, up to the next rung's.
    pub from: Decimal,
    /// The tick: the step a price moves in on this rung.
    pub increment: Decimal,
}

/// A tick ladder: each rung's tick applies from its `from` price up, `from`
/// ascending and the first at 0. Never empty.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Ticks(pub Vec<Rung>);

impl Ticks {
    #[must_use]
    pub fn one(increment: Decimal) -> Self {
        Self(vec![Rung {
            from: Decimal::ZERO,
            increment,
        }])
    }

    fn ladder(rungs: &[(&str, &str)]) -> Self {
        Self(
            rungs
                .iter()
                .map(|(from, increment)| Rung {
                    from: dec(from),
                    increment: dec(increment),
                })
                .collect(),
        )
    }

    /// The penny ladder, 0.01 under 3 and 0.05 from 3 (Cboe Rule 5.4(a), the
    /// Penny Interval Program). Taji cannot know which classes are in it, so
    /// this is the permissive default for an option the table does not name: a
    /// venue's own statement wins.
    #[must_use]
    pub fn penny() -> Self {
        Self::ladder(PENNY_NICKEL)
    }

    /// The non-penny ladder, 0.05 under 3 and 0.10 from 3 (Cboe Rule 5.4(a)).
    #[must_use]
    pub fn nickel_dime() -> Self {
        Self::ladder(NICKEL_DIME)
    }

    /// The increment at `px`, a credit's negative net read on its size.
    #[must_use]
    pub fn at(&self, px: Decimal) -> Decimal {
        let px = px.abs();
        self.0
            .iter()
            .rev()
            .find(|rung| px >= rung.from)
            .expect("a ladder's first rung is at 0")
            .increment
    }

    /// `px` on the grid at `px`; a price already on it is returned as
    /// written, so `5805` stays `5805` rather than `5805.00`.
    #[must_use]
    pub fn snap(&self, px: Decimal) -> Decimal {
        let tick = self.at(px);
        if (px % tick).is_zero() {
            return px;
        }
        (px / tick).round() * tick
    }
}

/// One contract's facts. `multiplier` is dollars per 1.0 of price per
/// contract in every class (FIX 231), never an option's deliverable;
/// `spread_ticks` a net's ladder, `None` meaning `ticks`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Facts {
    /// Dollars per 1.0 of price per contract, in every class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplier: Option<Decimal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<Ticks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread_ticks: Option<Ticks>,
    /// The contract's expiry date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Date>")
    )]
    pub expiry: Option<Date>,
    /// When the contract last trades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Timestamp>")
    )]
    pub last_trade_at: Option<Timestamp>,
    /// The first notice date of a future.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Date>")
    )]
    pub first_notice: Option<Date>,
    /// `am` settles an option on its expiry's opening prices, `pm` on its close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement: Option<Settlement>,
    /// `american` exercises any time to expiry, `european` only at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// The kind of expiry: `regular`, `weekly`, `quarterly` or `daily`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry_type: Option<ExpiryType>,
    /// The grid an order quantity is a whole multiple of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qty_step: Option<Decimal>,
    /// The smallest order quantity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_qty: Option<Decimal>,
}

// Tick and multiplier (dollars per 1.0 of price per contract) read off each
// root's CME contract-spec page on 2026-10-03,
// https://www.cmegroup.com/markets/<path>.contractSpecs.html: equities/sp/e-mini-sandp500,
// equities/sp/micro-e-mini-sandp-500, equities/nasdaq/e-mini-nasdaq-100,
// equities/nasdaq/micro-e-mini-nasdaq-100, equities/dow-jones/e-mini-dow,
// equities/dow-jones/micro-e-mini-dow, equities/russell/e-mini-russell-2000,
// equities/russell/micro-e-mini-russell-2000, metals/precious/gold,
// metals/precious/e-micro-gold, metals/precious/silver, energy/crude-oil/light-sweet-crude,
// energy/crude-oil/micro-wti-crude-oil, energy/natural-gas/natural-gas, metals/base/copper,
// interest-rates/us-treasury/{30-year-us-treasury-bond,10-year-us-treasury-note,
// 5-year-us-treasury-note,2-year-us-treasury-note}, fx/g10/{euro-fx,japanese-yen,british-pound},
// agriculture/grains/corn, agriculture/oilseeds/soybean, agriculture/grains/wheat,
// cryptocurrencies/bitcoin/{bitcoin,micro-bitcoin}. Grains quote in cents a bushel, live
// cattle (LE, 2026-11-08: CME's live-cattle options page's underlying, 40,000 lb at $0.00025 a
// pound = $10, Deliverable; the futures page refused the fetch) in cents a pound.
// Delivery is each page's Settlement Method, read 2026-10-11 off the data it renders,
// /CmeWS/mvc/ContractSpecs/List/productId/<id> (FX, grains and bitcoin now at
// <path>/specs): Deliverable is `Physical`, Financially Settled `Cash`.
const FUTURE_SPECS: &[(&str, &str, &str, Delivery)] = {
    use Delivery::{Cash, Physical};
    &[
        ("ES", "0.25", "50", Cash),
        ("MES", "0.25", "5", Cash),
        ("NQ", "0.25", "20", Cash),
        ("MNQ", "0.25", "2", Cash),
        ("YM", "1", "5", Cash),
        ("MYM", "1", "0.5", Cash),
        ("RTY", "0.1", "50", Cash),
        ("M2K", "0.1", "5", Cash),
        ("GC", "0.1", "100", Physical),
        ("MGC", "0.1", "10", Physical),
        ("SI", "0.005", "5000", Physical),
        ("CL", "0.01", "1000", Physical),
        ("MCL", "0.01", "100", Cash),
        ("NG", "0.001", "10000", Physical),
        ("HG", "0.0005", "25000", Physical),
        ("ZB", "0.03125", "1000", Physical),
        ("ZN", "0.015625", "1000", Physical),
        ("ZF", "0.0078125", "1000", Physical),
        ("ZT", "0.00390625", "2000", Physical),
        ("6E", "0.00005", "125000", Physical),
        ("6J", "0.0000005", "12500000", Physical),
        ("6B", "0.0001", "62500", Physical),
        ("ZC", "0.25", "50", Physical),
        ("ZS", "0.25", "50", Physical),
        ("ZW", "0.25", "50", Physical),
        ("LE", "0.025", "400", Physical),
        ("BTC", "5", "5", Cash),
        ("MBT", "5", "0.1", Cash),
    ]
};

/// How a future's expiring position settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Cash,
    Physical,
}

/// A future root's delivery, `None` for a root not in the table.
#[must_use]
pub fn delivery(root: &str) -> Option<Delivery> {
    FUTURE_SPECS.iter().find(|r| r.0 == root).map(|r| r.3)
}

/// Every micro root above. Named, not derived from the multiplier: the exchange
/// names a micro as a product family, which a multiplier ratio cannot (SIL/SI
/// is 1000/5000 oz, MBT/BTC 0.1/5), and venues price that family apart.
const MICRO_ROOTS: &[&str] = &["MES", "MNQ", "MYM", "M2K", "MGC", "MCL", "MBT"];

/// Treasury roots, quoted in points and 32nds of a point: a display fact, not a rung.
const THIRTY_SECONDS: &[&str] = &["ZB", "ZN", "ZF", "ZT"];

type Rungs = &'static [(&'static str, &'static str)];

const NICKEL_DIME: Rungs = &[("0", "0.05"), ("3", "0.10")];
const PENNY_NICKEL: Rungs = &[("0", "0.01"), ("3", "0.05")];
const PENNY_ALL: Rungs = &[("0", "0.01")];

/// Option roots whose tick Cboe, Nasdaq PHLX or ISE state apart from the
/// permissive default (Cboe Rule 5.4(a), (b), read 2026-12-07; the VIX row from
/// Cboe's penny-tick-type report, the rulebook text lagging it): root, whether
/// [`is_index_option_root`] holds it, single-leg ladder, net increment. Only
/// SPX and SPXW net at 0.05; every other class nets at 0.01. NDXP and MRUT are
/// index options that predicate never held.
const OPTION_TICKS: &[(&str, bool, Rungs, &str)] = &[
    ("SPX", true, NICKEL_DIME, "0.05"),
    ("SPXW", true, NICKEL_DIME, "0.05"),
    ("RUT", true, NICKEL_DIME, "0.01"),
    ("RUTW", true, NICKEL_DIME, "0.01"),
    ("NDX", true, NICKEL_DIME, "0.01"),
    ("NDXP", false, NICKEL_DIME, "0.01"),
    ("VIX", true, PENNY_NICKEL, "0.01"),
    ("DJX", true, PENNY_NICKEL, "0.01"),
    ("DJXW", true, PENNY_NICKEL, "0.01"),
    ("XSP", true, PENNY_ALL, "0.01"),
    ("VIXW", true, PENNY_ALL, "0.01"),
    ("MRUT", false, PENNY_ALL, "0.01"),
    ("SPY", false, PENNY_ALL, "0.01"),
    ("QQQ", false, PENNY_ALL, "0.01"),
    ("IWM", false, PENNY_ALL, "0.01"),
];

/// Whether `root` is an index option root: SPX, SPXW, VIX, VIXW, DJX, DJXW,
/// RUT, RUTW, NDX or XSP.
#[must_use]
pub fn is_index_option_root(root: &str) -> bool {
    OPTION_TICKS.iter().any(|row| row.0 == root && row.1)
}

fn dec(text: &str) -> Decimal {
    text.parse().expect("a table decimal")
}

/// Whether `root` lists a cash index's options, European-style: an index
/// option root ([`is_index_option_root`]) or NDXP.
#[must_use]
pub fn is_european_root(root: &str) -> bool {
    is_index_option_root(root) || root == "NDXP"
}

/// An [`crate::chain::INDEX_ROOTS`] index's own root settles AM on its open,
/// its weeklies PM on its close; VIX's and VIXW's AM on the VRO, the
/// Wednesday expiry's opening quotation (Cboe's VIX options specifications).
/// NDX settles AM on its third-Friday monthlies, last trading the Thursday,
/// NDXP PM (Nasdaq's NDX/NDXP pages); `None` for an NDX date of another day,
/// as for any other root.
fn index_settlement(root: &str, expiry: Date) -> Option<Settlement> {
    match root {
        "VIX" | "VIXW" => return Some(Settlement::Am),
        "NDX" => {
            let third_friday = expiry.weekday() == jiff::civil::Weekday::Friday
                && (15..=21).contains(&expiry.day());
            return third_friday.then_some(Settlement::Am);
        }
        "NDXP" => return Some(Settlement::Pm),
        _ => {}
    }
    let (index, _) = crate::chain::INDEX_ROOTS
        .iter()
        .find(|(_, roots)| roots.contains(&root))?;
    Some(if root == *index {
        Settlement::Am
    } else {
        Settlement::Pm
    })
}

/// A future root in an exchange's micro family.
#[must_use]
pub fn is_micro(root: &str) -> bool {
    MICRO_ROOTS.contains(&root)
}

/// A future root quoted in points and 32nds.
#[must_use]
pub fn thirty_seconds(root: &str) -> bool {
    THIRTY_SECONDS.contains(&root)
}

impl Facts {
    /// Taji's own rules (Cboe Rule 5.4, the CME pages above). Penny status per
    /// underlying is unknowable without a vendor, so every option not in
    /// [`OPTION_TICKS`] takes the permissive penny ladder and a 0.01 net (Rule
    /// 5.4(b)): a wrong default draws a venue refusal, never a silent clamp. An
    /// option root [`occ_root`] does not spell (`AAPL7`) has no multiplier.
    #[must_use]
    pub fn table(instrument: &Instrument) -> Facts {
        let one = Some(Decimal::ONE);
        let grid = Facts {
            qty_step: one,
            min_qty: one,
            ..Facts::default()
        };
        match instrument {
            Instrument::Equity { .. } => Facts {
                multiplier: one,
                ticks: Some(Ticks::ladder(&[("0", "0.0001"), ("1", "0.01")])),
                ..grid
            },
            Instrument::Option { root, expiry, .. } => {
                let (ticks, net) = match OPTION_TICKS.iter().find(|row| row.0 == root) {
                    Some(&(_, _, single, net)) => (Ticks::ladder(single), net),
                    None => (Ticks::penny(), "0.01"),
                };
                Facts {
                    multiplier: occ_root(root).map(|_| Decimal::ONE_HUNDRED),
                    ticks: Some(ticks),
                    spread_ticks: Some(Ticks::one(dec(net))),
                    expiry: Some(*expiry),
                    settlement: index_settlement(root, *expiry),
                    ..grid
                }
            }
            Instrument::Future { root, .. } => Facts::of_future_root(root),
            Instrument::Crypto { .. } => Facts {
                multiplier: one,
                ..Facts::default()
            },
            Instrument::Forex { .. } => Facts {
                multiplier: one,
                ..grid
            },
            Instrument::FutureOption { .. } => grid,
            Instrument::Index { .. } => Facts::default(),
        }
    }

    /// A future root's table facts; a continuous roll's (`@ES`) chart reads
    /// them too, though no order names one.
    #[must_use]
    pub fn of_future_root(root: &str) -> Facts {
        let one = Some(Decimal::ONE);
        let (ticks, multiplier) = FUTURE_SPECS
            .iter()
            .find(|(r, ..)| *r == root)
            .map(|(_, tick, multiplier, _)| (Ticks::one(dec(tick)), dec(multiplier)))
            .unzip();
        Facts {
            multiplier,
            ticks,
            qty_step: one,
            min_qty: one,
            ..Facts::default()
        }
    }

    /// `self` with every fact `vendor` states put in its place.
    #[must_use]
    pub fn stated(self, vendor: Facts) -> Facts {
        Facts {
            multiplier: vendor.multiplier.or(self.multiplier),
            ticks: vendor.ticks.or(self.ticks),
            spread_ticks: vendor.spread_ticks.or(self.spread_ticks),
            expiry: vendor.expiry.or(self.expiry),
            last_trade_at: vendor.last_trade_at.or(self.last_trade_at),
            first_notice: vendor.first_notice.or(self.first_notice),
            settlement: vendor.settlement.or(self.settlement),
            style: vendor.style.or(self.style),
            expiry_type: vendor.expiry_type.or(self.expiry_type),
            qty_step: vendor.qty_step.or(self.qty_step),
            min_qty: vendor.min_qty.or(self.min_qty),
        }
    }

    /// Whole days from `today` to the expiry, `None` past it or with none.
    #[must_use]
    pub fn dte(&self, today: Date) -> Option<u32> {
        u32::try_from((self.expiry? - today).get_days()).ok()
    }

    /// The ladder a spread's net moves on.
    #[must_use]
    pub fn net_ticks(&self) -> Option<&Ticks> {
        self.spread_ticks.as_ref().or(self.ticks.as_ref())
    }

    /// The ladder `legs`' net moves on: an SPX box or roll's ([`box_or_roll`]) in pennies,
    /// else [`Facts::net_ticks`].
    #[must_use]
    pub fn net_ticks_of(&self, legs: &[Leg]) -> Option<Ticks> {
        if box_or_roll(legs) {
            return Some(Ticks::one(dec("0.01")));
        }
        self.net_ticks().cloned()
    }
}

/// Whether `legs` are an SPX box or roll, the complex orders Cboe takes at a 0.01 net in a class
/// netting at 0.05 (Rule 5.4(b); the C1 complex book's Ratios page, read 2026-12-07). Cboe defines
/// neither, and its order types hold a calendar apart from a roll, so both are read narrowly:
/// four SPX or SPXW legs at ratio 1, a call and a put at each of two (strike, expiry) points, the
/// call and put at each point on opposite sides and the two calls on opposite sides. One expiry,
/// one root and two strikes is a box (a call vertical against the put vertical the other way);
/// one strike and two expiries a roll (a combo against the opposite combo). Read wider, a misread spread
/// would be refused for its increment; read narrower, a box only loses its pennies.
fn box_or_roll(legs: &[Leg]) -> bool {
    use crate::intent::OptionRight::{Call, Put};
    let points: Option<Vec<_>> = legs
        .iter()
        .map(|leg| match &leg.instrument {
            Instrument::Option {
                root,
                expiry,
                strike,
                right,
            } if leg.ratio == 1 && matches!(root.as_str(), "SPX" | "SPXW") => {
                Some(((*expiry, *strike), *right, leg.side, root.as_str()))
            }
            _ => None,
        })
        .collect();
    let Some(points) = points.filter(|points| points.len() == 4) else {
        return false;
    };
    let side = |at, right| {
        let mut found = points.iter().filter(|p| p.0 == at && p.1 == right);
        match (found.next(), found.next()) {
            (Some(p), None) => Some(p.2),
            _ => None,
        }
    };
    let (a, b) = (
        points[0].0,
        points.iter().map(|p| p.0).find(|at| *at != points[0].0),
    );
    let Some(b) = b else { return false };
    // A box's legs settle alike (SPX AM, SPXW PM); a roll may cross them.
    let one_root = points.iter().all(|p| p.3 == points[0].3);
    let one_axis = if a.0 == b.0 {
        a.1 != b.1 && one_root
    } else {
        a.1 == b.1
    };
    let sides = [side(a, Call), side(a, Put), side(b, Call), side(b, Put)];
    match sides {
        [Some(ac), Some(ap), Some(bc), Some(bp)] => one_axis && ac != ap && bc != bp && ac != bc,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::Side;

    fn d(text: &str) -> Decimal {
        dec(text)
    }

    fn of(symbol: &str) -> Facts {
        Facts::table(&Instrument::of_symbol(symbol).unwrap())
    }

    fn leg(occ: &str, side: Side) -> Leg {
        Leg {
            instrument: Instrument::of_symbol(occ).unwrap(),
            side,
            ratio: 1,
            effect: None,
        }
    }

    /// An SPX box (a call vertical against the put vertical the other way, one expiry) and an
    /// SPX roll (a combo against the opposite combo, one strike, two expiries; SPX and SPXW
    /// mixed) net in pennies; a calendar, a ratioed box, a box on RUT and an SPX vertical stay on
    /// their 0.05 (RUT's 0.01) net.
    #[test]
    fn an_spx_box_or_roll_nets_in_pennies() {
        use Side::{Buy, Sell};
        let net = |legs: &[Leg]| {
            Facts::table(&legs[0].instrument)
                .net_ticks_of(legs)
                .unwrap()
                .at(d("4.00"))
        };
        let long_box = [
            leg("SPXW261120C06000000", Buy),
            leg("SPXW261120C06100000", Sell),
            leg("SPXW261120P06000000", Sell),
            leg("SPXW261120P06100000", Buy),
        ];
        assert_eq!(net(&long_box), d("0.01"), "a long box");
        let short_box = long_box.clone().map(|l| Leg {
            side: if l.side == Buy { Sell } else { Buy },
            ..l
        });
        assert_eq!(net(&short_box), d("0.01"), "a short box");
        let roll = [
            leg("SPXW261120C06000000", Sell),
            leg("SPXW261120P06000000", Buy),
            leg("SPX261218C06000000", Buy),
            leg("SPX261218P06000000", Sell),
        ];
        assert_eq!(net(&roll), d("0.01"), "a roll");
        let calendar = [
            leg("SPXW261120C06000000", Sell),
            leg("SPX261218C06000000", Buy),
        ];
        assert_eq!(net(&calendar), d("0.05"), "a calendar");
        let mut ratioed = long_box.clone();
        ratioed[0].ratio = 2;
        assert_eq!(net(&ratioed), d("0.05"), "a ratioed box");
        let mut two_calls = long_box.clone();
        two_calls[2] = leg("SPXW261120P06000000", Buy);
        assert_eq!(net(&two_calls), d("0.05"), "both puts bought");
        let rut = [
            leg("RUT261120C02000000", Buy),
            leg("RUT261120C02100000", Sell),
            leg("RUT261120P02000000", Sell),
            leg("RUT261120P02100000", Buy),
        ];
        assert_eq!(net(&rut), d("0.01"), "RUT nets in pennies anyway");
        assert_eq!(net(&long_box[..2]), d("0.05"), "an SPX vertical");
        let mut mixed = long_box.clone();
        mixed[2] = leg("SPX261120P06000000", Sell);
        assert_eq!(net(&mixed), d("0.05"), "a box across AM and PM settlement");
    }

    /// Each row of the tick table: root, single-leg tick at 2.95 and 3.00, net.
    #[test]
    fn an_option_root_takes_its_ticks_and_its_net() {
        let rows = [
            ("SPX", "0.05", "0.10", "0.05"),
            ("SPXW", "0.05", "0.10", "0.05"),
            ("RUT", "0.05", "0.10", "0.01"),
            ("RUTW", "0.05", "0.10", "0.01"),
            ("NDX", "0.05", "0.10", "0.01"),
            ("NDXP", "0.05", "0.10", "0.01"),
            ("VIX", "0.01", "0.05", "0.01"),
            ("DJX", "0.01", "0.05", "0.01"),
            ("DJXW", "0.01", "0.05", "0.01"),
            ("XSP", "0.01", "0.01", "0.01"),
            ("VIXW", "0.01", "0.01", "0.01"),
            ("MRUT", "0.01", "0.01", "0.01"),
            ("SPY", "0.01", "0.01", "0.01"),
            ("QQQ", "0.01", "0.01", "0.01"),
            ("IWM", "0.01", "0.01", "0.01"),
            ("AAPL", "0.01", "0.05", "0.01"),
        ];
        for (root, below, from, net) in rows {
            let facts = of(&format!("{root}261120P00500000"));
            let ticks = facts.ticks.as_ref().unwrap();
            assert_eq!(ticks.at(d("2.95")), d(below), "{root} below 3");
            assert_eq!(ticks.at(d("3.00")), d(from), "{root} from 3");
            for px in ["1.20", "2.95", "3.00", "8.00"] {
                assert_eq!(facts.net_ticks().unwrap().at(d(px)), d(net), "{root} net");
            }
            assert_eq!(facts.multiplier, Some(Decimal::ONE_HUNDRED));
        }
    }

    #[test]
    fn spy_at_3_50_moves_in_pennies_and_a_non_spx_net_in_pennies() {
        let spy = of("SPY261120P00500000");
        assert_eq!(spy.ticks.as_ref().unwrap().at(d("3.50")), d("0.01"));
        assert_eq!(spy.ticks.as_ref().unwrap().snap(d("3.07")), d("3.07"));
        assert_eq!(spy.net_ticks().unwrap().at(d("3.50")), d("0.01"));
        let rut = of("RUT261120P05650000");
        assert_eq!(rut.net_ticks().unwrap().snap(d("1.23")), d("1.23"));
        assert_eq!(
            of("AAPL261120P00500000").ticks.unwrap().at(d("-3.20")),
            d("0.05"),
            "a credit reads on its size"
        );
    }

    #[test]
    fn index_option_roots_are_the_ones_the_calendar_and_underlying_always_held() {
        for root in [
            "SPX", "SPXW", "VIX", "VIXW", "DJX", "DJXW", "RUT", "RUTW", "NDX", "XSP",
        ] {
            assert!(is_index_option_root(root), "{root}");
        }
        for root in ["NDXP", "MRUT", "SPY", "QQQ", "IWM", "AAPL"] {
            assert!(!is_index_option_root(root), "{root}");
        }
    }

    #[test]
    fn a_price_on_the_grid_snaps_to_itself_as_written() {
        let ticks = of("AAPL261120P00500000").ticks.unwrap();
        assert_eq!(ticks.snap(d("5805")).to_string(), "5805");
        assert_eq!(ticks.snap(d("3.1")).to_string(), "3.1");
        assert_eq!(ticks.snap(d("3.07")).to_string(), "3.05");
    }

    #[test]
    fn a_future_takes_its_roots_tick_and_multiplier() {
        let es = of("ESZ26");
        assert_eq!(es.ticks, Some(Ticks::one(d("0.25"))));
        assert_eq!(es.multiplier, Some(d("50")));
        assert_eq!(of("XYZZ26").multiplier, None);
        assert!(is_micro("MNQ") && !is_micro("NQ") && thirty_seconds("ZN"));
    }

    /// Live cattle quotes in cents a pound on 40,000 lb: a 0.025 tick is $10.
    #[test]
    fn live_cattle_ticks_a_fortieth_of_a_cent_on_400_dollars_a_cent() {
        let le = of("LEZ26");
        assert_eq!(le.ticks, Some(Ticks::one(d("0.025"))));
        assert_eq!(le.multiplier, Some(d("400")));
        assert_eq!(delivery("LE"), Some(Delivery::Physical));
    }

    /// An index's own root settles AM beside its PM weeklies; an equity
    /// option's settlement is not the table's.
    #[test]
    fn an_index_root_states_its_settlement() {
        let settles = |s| of(s).settlement;
        assert_eq!(settles("SPX261120P05000000"), Some(Settlement::Am));
        assert_eq!(settles("SPXW261120P05000000"), Some(Settlement::Pm));
        assert_eq!(settles("SPY261120P00500000"), None);
    }

    /// NDX lists its third-Friday monthlies AM (last trading the Thursday);
    /// its other dates Taji does not know; NDXP's settle on the close.
    #[test]
    fn ndx_monthlies_settle_am_and_ndxp_pm() {
        let settles = |s| of(s).settlement;
        assert_eq!(settles("NDX261218C21000000"), Some(Settlement::Am));
        assert_eq!(settles("NDX261211C21000000"), None);
        assert_eq!(settles("NDXP261211C21000000"), Some(Settlement::Pm));
        assert_eq!(settles("NDXP261218C21000000"), Some(Settlement::Pm));
    }

    /// VIX and VIXW settle on the VRO, the Wednesday expiry's opening
    /// quotation: priced to 09:30 ET that day.
    #[test]
    fn vix_settles_am_on_its_wednesday_open() {
        for contract in ["VIX261216C00020000", "VIXW261209C00020000"] {
            assert_eq!(of(contract).settlement, Some(Settlement::Am), "{contract}");
        }
        let left = |now: &str| {
            crate::option_model::years_to(
                jiff::civil::date(2026, 12, 16),
                of("VIX261216C00020000").settlement,
                now.parse().unwrap(),
            )
        };
        assert!(left("2026-12-16T14:29:00Z").is_some());
        assert_eq!(left("2026-12-16T14:31:00Z"), None);
    }

    #[test]
    fn an_adjusted_root_has_no_multiplier() {
        let adjusted = Instrument::Option {
            root: "AAPL7".into(),
            expiry: jiff::civil::date(2026, 11, 20),
            strike: d("200"),
            right: crate::intent::OptionRight::Call,
        };
        assert_eq!(Facts::table(&adjusted).multiplier, None);
    }

    #[test]
    fn what_a_vendor_states_wins_and_the_rest_stays() {
        let vendor = Facts {
            multiplier: Some(d("10")),
            settlement: Some(Settlement::Am),
            ..Facts::default()
        };
        let facts = of("SPY261120P00500000").stated(vendor);
        assert_eq!(facts.multiplier, Some(d("10")));
        assert_eq!(facts.settlement, Some(Settlement::Am));
        assert_eq!(facts.ticks, of("SPY261120P00500000").ticks);
        assert_eq!(facts.dte(jiff::civil::date(2026, 11, 10)), Some(10));
        assert_eq!(facts.dte(jiff::civil::date(2026, 11, 21)), None);
    }

    #[test]
    fn a_ladder_serializes_as_its_rungs() {
        let json = serde_json::to_value(of("ESZ26")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "multiplier": "50",
                "ticks": [{"from": "0", "increment": "0.25"}],
                "qty_step": "1",
                "min_qty": "1",
            })
        );
    }
}
