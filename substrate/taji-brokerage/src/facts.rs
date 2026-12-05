//! What a contract trades by: its multiplier, its tick ladders, its dates, its
//! size grid. A vendor's stated facts win over Taji's own table
//! ([`Facts::stated`]); a fact neither states stays `None`, never defaulted.
//! The gate, the fill model, the chase check and the preview read this one shape.

use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;

use crate::intent::{Instrument, occ_root};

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

/// A tick ladder, `from` ascending and the first at 0. Built through [`Ticks::one`]
/// or [`Facts::table`]: an empty ladder is a bug.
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

    /// The penny ladder, 0.01 under 3 and 0.05 from 3 (SEC Rule 612's
    /// options program).
    #[must_use]
    pub fn penny() -> Self {
        Self::ladder(&[("0", "0.01"), ("3", "0.05")])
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

/// Index option roots on the nickel-dime ladder (IB, tastytrade, Cboe SPX).
const INDEX_OPTION_ROOTS: &[&str] = &[
    "SPX", "SPXW", "VIX", "VIXW", "DJX", "DJXW", "RUT", "RUTW", "NDX", "XSP",
];

/// Whether `root` is an index option root ([`INDEX_OPTION_ROOTS`]).
#[must_use]
pub fn is_index_option_root(root: &str) -> bool {
    INDEX_OPTION_ROOTS.contains(&root)
}

fn dec(text: &str) -> Decimal {
    text.parse().expect("a table decimal")
}

/// Whether `root` lists a cash index's options, European-style: an
/// [`INDEX_OPTION_ROOTS`] root or NDXP.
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
    /// Taji's own rules (SEC Rule 612, the CME pages above, Cboe's SPX
    /// ladders). Penny status per underlying is unknowable without a vendor,
    /// so every other option takes the permissive penny ladder: a wrong
    /// default draws a venue refusal, never a silent clamp. An option root
    /// [`occ_root`] does not spell (`AAPL7`) has no multiplier.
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
                let index = INDEX_OPTION_ROOTS.contains(&root.as_str());
                Facts {
                    multiplier: occ_root(root).map(|_| Decimal::ONE_HUNDRED),
                    ticks: Some(if index {
                        Ticks::ladder(&[("0", "0.05"), ("3", "0.10")])
                    } else {
                        Ticks::penny()
                    }),
                    spread_ticks: index.then(|| Ticks::one(dec("0.05"))),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        dec(text)
    }

    fn of(symbol: &str) -> Facts {
        Facts::table(&Instrument::of_symbol(symbol).unwrap())
    }

    #[test]
    fn an_index_option_moves_in_nickels_then_dimes_and_its_net_in_nickels() {
        let spx = of("SPX261120P05650000");
        let ticks = spx.ticks.as_ref().unwrap();
        assert_eq!(ticks.at(d("2.95")), d("0.05"));
        assert_eq!(ticks.at(d("3.00")), d("0.10"));
        assert_eq!(spx.net_ticks().unwrap().at(d("1.20")), d("0.05"));
        assert_eq!(spx.multiplier, Some(Decimal::ONE_HUNDRED));
    }

    #[test]
    fn an_equity_option_moves_on_the_penny_ladder() {
        let spy = of("SPY261120P00500000");
        let ticks = spy.ticks.as_ref().unwrap();
        assert_eq!(ticks.at(d("2.95")), d("0.01"));
        assert_eq!(ticks.at(d("3.00")), d("0.05"));
        assert_eq!(
            ticks.at(d("-3.20")),
            d("0.05"),
            "a credit reads on its size"
        );
        assert_eq!(spy.net_ticks(), Some(ticks));
        assert_eq!(ticks.snap(d("3.07")), d("3.05"));
    }

    #[test]
    fn a_price_on_the_grid_snaps_to_itself_as_written() {
        let ticks = of("SPY261120P00500000").ticks.unwrap();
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
