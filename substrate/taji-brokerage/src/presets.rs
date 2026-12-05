//! Ready-made option setups (the Strategy builder's presets) as leg templates relative to the spot: each leg a
//! right (or shares), a side, a ratio and an offset in widths from the strike
//! nearest the spot, one width a run of listed strikes. [`resolve`] lays one
//! on a chain's expiry; the finder enumerates the same shapes; [`recognize`]
//! reads held legs back as one.

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

use crate::chain::ChainRow;
use crate::intent::{Leg, OptionRight, Side};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Directional,
    Income,
    Volatility,
    Neutral,
    Hedging,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Outlook {
    Bullish,
    SlightlyBullish,
    Bearish,
    SlightlyBearish,
    EitherDirection,
    RangeBound,
    NearStrike,
}

/// One leg of a template: `right` `None` is the underlying's shares (one
/// multiplier of them per ratio), `offset` in widths from the strike nearest
/// the spot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TemplateLeg {
    /// `call` or `put`; `null` is the underlying's shares.
    pub right: Option<OptionRight>,
    /// `buy` or `sell`.
    pub side: Side,
    /// The leg's multiple of the combo's quantity.
    pub ratio: u32,
    /// Widths from the strike nearest the spot; negative is below it.
    pub offset: i32,
}

/// One ready-made option setup of the Strategy builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Preset {
    /// The preset's key, `long_call`.
    pub id: &'static str,
    /// The builder's label, `Long Call`.
    pub name: &'static str,
    /// The builder's group: `directional`, `income`, `volatility`, `neutral` or `hedging`.
    pub group: Group,
    /// The view it expresses: `bullish`, `slightly_bullish`, `bearish`, `slightly_bearish`, `either_direction`, `range_bound` or `near_strike`.
    pub outlook: Outlook,
    /// One of the Strategy finder's types.
    pub finder: bool,
    pub legs: &'static [TemplateLeg],
}

const fn leg(right: Option<OptionRight>, side: Side, ratio: u32, offset: i32) -> TemplateLeg {
    TemplateLeg {
        right,
        side,
        ratio,
        offset,
    }
}

const C: Option<OptionRight> = Some(OptionRight::Call);
const P: Option<OptionRight> = Some(OptionRight::Put);
const SHARES: Option<OptionRight> = None;
const B: Side = Side::Buy;
const S: Side = Side::Sell;

const fn preset(
    id: &'static str,
    name: &'static str,
    group: Group,
    outlook: Outlook,
    finder: bool,
    legs: &'static [TemplateLeg],
) -> Preset {
    Preset {
        id,
        name,
        group,
        outlook,
        finder,
        legs,
    }
}

use Group::{Directional, Hedging, Income, Neutral, Volatility};
use Outlook::{
    Bearish, Bullish, EitherDirection, NearStrike, RangeBound, SlightlyBearish, SlightlyBullish,
};

/// Every preset in the order the builder's rows list them.
#[rustfmt::skip]
pub const PRESETS: [Preset; 33] = [
    preset("long_call", "Long Call", Directional, Bullish, true, &[leg(C, B, 1, 0)]),
    preset("long_put", "Long Put", Directional, Bearish, true, &[leg(P, B, 1, 0)]),
    preset("bull_call_spread", "Bull Call Spread", Directional, SlightlyBullish, true, &[leg(C, B, 1, 0), leg(C, S, 1, 1)]),
    preset("bear_put_spread", "Bear Put Spread", Directional, SlightlyBearish, true, &[leg(P, B, 1, 0), leg(P, S, 1, -1)]),
    preset("synthetic_long_underlying", "Synthetic Long Underlying", Directional, Bullish, false, &[leg(C, B, 1, 0), leg(P, S, 1, 0)]),
    preset("synthetic_short_underlying", "Synthetic Short Underlying", Directional, Bearish, false, &[leg(C, S, 1, 0), leg(P, B, 1, 0)]),
    preset("short_put", "Short Put", Income, SlightlyBullish, true, &[leg(P, S, 1, 0)]),
    preset("short_call", "Short Call", Income, SlightlyBearish, true, &[leg(C, S, 1, 0)]),
    preset("covered_call", "Covered Call", Income, SlightlyBullish, false, &[leg(SHARES, B, 1, 0), leg(C, S, 1, 1)]),
    preset("covered_put", "Covered Put", Income, SlightlyBearish, false, &[leg(SHARES, S, 1, 0), leg(P, S, 1, -1)]),
    preset("bull_put_spread", "Bull Put Spread", Income, SlightlyBullish, true, &[leg(P, S, 1, 0), leg(P, B, 1, -1)]),
    preset("bear_call_spread", "Bear Call Spread", Income, SlightlyBearish, true, &[leg(C, S, 1, 0), leg(C, B, 1, 1)]),
    preset("short_strangle", "Short Strangle", Income, RangeBound, true, &[leg(P, S, 1, -1), leg(C, S, 1, 1)]),
    preset("short_straddle", "Short Straddle", Income, NearStrike, true, &[leg(P, S, 1, 0), leg(C, S, 1, 0)]),
    preset("short_iron_condor", "Short Iron Condor", Income, RangeBound, true, &[leg(P, B, 1, -2), leg(P, S, 1, -1), leg(C, S, 1, 1), leg(C, B, 1, 2)]),
    preset("long_iron_butterfly", "Long Iron Butterfly", Income, NearStrike, true, &[leg(P, B, 1, -1), leg(P, S, 1, 0), leg(C, S, 1, 0), leg(C, B, 1, 1)]),
    preset("jade_lizard", "Jade Lizard", Income, SlightlyBullish, true, &[leg(P, S, 1, -1), leg(C, S, 1, 1), leg(C, B, 1, 2)]),
    preset("reverse_jade_lizard", "Reverse Jade Lizard", Income, SlightlyBearish, true, &[leg(C, S, 1, 1), leg(P, S, 1, -1), leg(P, B, 1, -2)]),
    preset("long_calls_condor", "Long Calls Condor", Income, EitherDirection, false, &[leg(C, B, 1, -2), leg(C, S, 1, -1), leg(C, S, 1, 1), leg(C, B, 1, 2)]),
    preset("long_puts_condor", "Long Puts Condor", Income, EitherDirection, false, &[leg(P, B, 1, -2), leg(P, S, 1, -1), leg(P, S, 1, 1), leg(P, B, 1, 2)]),
    preset("short_puts_condor", "Short Puts Condor", Income, EitherDirection, false, &[leg(P, S, 1, -2), leg(P, B, 1, -1), leg(P, B, 1, 1), leg(P, S, 1, 2)]),
    preset("short_puts_butterfly", "Short Puts Butterfly", Income, EitherDirection, true, &[leg(P, S, 1, -1), leg(P, B, 2, 0), leg(P, S, 1, 1)]),
    preset("short_calls_condor", "Short Calls Condor", Income, EitherDirection, false, &[leg(C, S, 1, -2), leg(C, B, 1, -1), leg(C, B, 1, 1), leg(C, S, 1, 2)]),
    preset("short_calls_butterfly", "Short Calls Butterfly", Income, EitherDirection, true, &[leg(C, S, 1, -1), leg(C, B, 2, 0), leg(C, S, 1, 1)]),
    preset("long_straddle", "Long Straddle", Volatility, EitherDirection, true, &[leg(P, B, 1, 0), leg(C, B, 1, 0)]),
    preset("long_strangle", "Long Strangle", Volatility, EitherDirection, true, &[leg(P, B, 1, -1), leg(C, B, 1, 1)]),
    preset("strap", "Strap", Volatility, EitherDirection, true, &[leg(C, B, 2, 0), leg(P, B, 1, 0)]),
    preset("strip", "Strip", Volatility, EitherDirection, true, &[leg(C, B, 1, 0), leg(P, B, 2, 0)]),
    preset("long_iron_condor", "Long Iron Condor", Volatility, EitherDirection, true, &[leg(P, S, 1, -2), leg(P, B, 1, -1), leg(C, B, 1, 1), leg(C, S, 1, 2)]),
    preset("short_iron_butterfly", "Short Iron Butterfly", Volatility, EitherDirection, true, &[leg(P, S, 1, -1), leg(P, B, 1, 0), leg(C, B, 1, 0), leg(C, S, 1, 1)]),
    preset("long_calls_butterfly", "Long Calls Butterfly", Neutral, NearStrike, true, &[leg(C, B, 1, -1), leg(C, S, 2, 0), leg(C, B, 1, 1)]),
    preset("long_puts_butterfly", "Long Puts Butterfly", Neutral, NearStrike, true, &[leg(P, B, 1, -1), leg(P, S, 2, 0), leg(P, B, 1, 1)]),
    preset("protective_put", "Protective Put", Hedging, Bullish, false, &[leg(SHARES, B, 1, 0), leg(P, B, 1, -1)]),
];

/// The preset named `id`.
#[must_use]
pub fn by_id(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl Preset {
    /// Whether it holds the underlying's shares beside its options.
    #[must_use]
    pub fn holds_shares(&self) -> bool {
        self.legs.iter().any(|l| l.right.is_none())
    }
}

/// Why a setup with shares is not laid: a draft holds 1 to 4 option legs on
/// one symbol and no shares, and its options alone are another position (a
/// covered call without its shares is a naked call).
pub const NO_SHARES: &str = "a draft holds option legs alone, and without its shares this setup is another position: not laid";

/// The listed strikes of `rows` (one expiry), ascending, each once.
#[must_use]
pub fn strikes(rows: &[ChainRow]) -> Vec<Decimal> {
    let mut strikes: Vec<Decimal> = rows.iter().map(|r| r.strike).collect();
    strikes.sort();
    strikes.dedup();
    strikes
}

/// The index of the strike nearest `spot` (the lower on a tie).
#[must_use]
pub fn nearest(strikes: &[Decimal], spot: Decimal) -> Option<usize> {
    (0..strikes.len()).min_by_key(|i| ((strikes[*i] - spot).abs(), *i))
}

/// `template`'s option legs on `rows` (one expiry), `centre` an index into
/// [`strikes`] and `width` strikes a width: each leg the row listed at its
/// strike and right. `None` where an offset runs off the strikes or a
/// contract is not listed. Share legs are left out: [`resolve`] lays no
/// setup that holds them.
#[must_use]
pub fn lay(
    template: &[TemplateLeg],
    rows: &[ChainRow],
    strikes: &[Decimal],
    centre: usize,
    width: usize,
) -> Option<Vec<Leg>> {
    template
        .iter()
        .filter_map(|t| t.right.map(|right| (t, right)))
        .map(|(t, right)| {
            let at =
                i64::try_from(centre).ok()? + i64::from(t.offset) * i64::try_from(width).ok()?;
            let strike = *strikes.get(usize::try_from(at).ok()?)?;
            let row = rows
                .iter()
                .find(|r| r.strike == strike && r.right == right)?;
            Some(Leg {
                instrument: row.instrument(),
                side: t.side,
                ratio: t.ratio,
                effect: None,
            })
        })
        .collect()
}

/// `preset` laid on `rows` (one expiry) around `spot`, `width` strikes a
/// width ([`lay`]); `None` for one that holds shares ([`NO_SHARES`]).
#[must_use]
pub fn resolve(
    preset: &Preset,
    rows: &[ChainRow],
    spot: Decimal,
    width: usize,
) -> Option<Vec<Leg>> {
    if preset.holds_shares() {
        return None;
    }
    let strikes = strikes(rows);
    lay(preset.legs, rows, &strikes, nearest(&strikes, spot)?, width)
}

/// One leg of a position held at a venue, as the group recognizer reads it. A
/// share leg has no `right`, `strike` or `expiry`; its `qty` is in units of
/// the option multiplier. `qty` is signed: negative is short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldLeg {
    pub right: Option<OptionRight>,
    pub qty: Decimal,
    pub strike: Option<Decimal>,
    pub expiry: Option<jiff::civil::Date>,
}

/// The preset `legs` are `k` copies of, and `k`. `None` unless every option
/// leg shares one expiry and every `qty` is whole. Strikes are compared by
/// dense rank, so a preset's offsets match any spacing; the first match in
/// [`PRESETS`] order wins.
#[must_use]
pub fn recognize(legs: &[HeldLeg]) -> Option<(&'static Preset, Decimal)> {
    let mut expiries = legs.iter().filter(|l| l.right.is_some()).map(|l| l.expiry);
    let first = expiries.next()??;
    if expiries.any(|e| e != Some(first)) {
        return None;
    }
    let mut sizes = Vec::with_capacity(legs.len());
    for l in legs {
        if !l.qty.fract().is_zero() || l.qty.is_zero() {
            return None;
        }
        sizes.push(l.qty.abs().to_u64()?);
    }
    let k = sizes.iter().copied().reduce(gcd)?;
    let mut strikes = Vec::new();
    for l in legs.iter().filter(|l| l.right.is_some()) {
        strikes.push(l.strike?);
    }
    strikes.sort();
    strikes.dedup();
    let mut held = Vec::with_capacity(legs.len());
    for (l, size) in legs.iter().zip(sizes) {
        let rank = match l.strike {
            Some(strike) if l.right.is_some() => strikes.binary_search(&strike).ok()?,
            _ => 0,
        };
        let side = if l.qty.is_sign_positive() {
            Side::Buy
        } else {
            Side::Sell
        };
        held.push((l.right, side, u32::try_from(size / k).ok()?, rank));
    }
    held.sort_unstable();
    PRESETS.iter().find_map(|p| {
        let mut offsets: Vec<i32> = p
            .legs
            .iter()
            .filter(|t| t.right.is_some())
            .map(|t| t.offset)
            .collect();
        offsets.sort_unstable();
        offsets.dedup();
        let mut shape: Vec<_> = p
            .legs
            .iter()
            .map(|t| {
                let rank = offsets.binary_search(&t.offset).unwrap_or(0);
                (
                    t.right,
                    t.side,
                    t.ratio,
                    if t.right.is_some() { rank } else { 0 },
                )
            })
            .collect();
        shape.sort_unstable();
        (shape == held).then(|| (p, Decimal::from(k)))
    })
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<ChainRow> {
        [95, 100, 105, 110, 115]
            .into_iter()
            .flat_map(|k| {
                ["C", "P"].map(|r| {
                    ChainRow::listing("SPY", &format!("SPY261016{r}{:08}", k * 1000)).unwrap()
                })
            })
            .collect()
    }

    #[test]
    fn every_preset_is_once_and_its_legs_are_one_to_four_options() {
        let mut ids: Vec<&str> = PRESETS.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len());
        assert_eq!(PRESETS.iter().filter(|p| p.finder).count(), 24);
        for p in &PRESETS {
            let options = p.legs.iter().filter(|l| l.right.is_some()).count();
            assert!((1..=4).contains(&options), "{}", p.id);
        }
    }

    /// A short iron condor at 103 with one strike a width: the strike nearest
    /// is 105, its wings one and two strikes out.
    #[test]
    fn a_condor_lays_around_the_strike_nearest_spot() {
        let legs = resolve(
            by_id("short_iron_condor").unwrap(),
            &rows(),
            Decimal::from(103),
            1,
        )
        .unwrap();
        let spelled: Vec<(String, Side)> =
            legs.iter().map(|l| (l.instrument.id(), l.side)).collect();
        assert_eq!(
            spelled,
            [
                ("SPY261016P00095000".to_string(), Side::Buy),
                ("SPY261016P00100000".to_string(), Side::Sell),
                ("SPY261016C00110000".to_string(), Side::Sell),
                ("SPY261016C00115000".to_string(), Side::Buy),
            ]
        );
        assert_eq!(
            resolve(
                by_id("short_iron_condor").unwrap(),
                &rows(),
                Decimal::from(103),
                2
            ),
            None
        );
    }

    /// A setup holding shares is never laid as its option legs alone: a
    /// covered call without its shares is a naked call.
    #[test]
    fn a_setup_with_shares_is_not_laid() {
        for id in ["covered_call", "covered_put", "protective_put"] {
            assert_eq!(
                resolve(by_id(id).unwrap(), &rows(), Decimal::from(100), 1),
                None,
                "{id}"
            );
        }
        assert!(resolve(by_id("long_call").unwrap(), &rows(), Decimal::from(100), 1).is_some());
    }

    fn held(preset: &Preset, k: i64) -> Vec<HeldLeg> {
        let expiry = jiff::civil::date(2026, 10, 16);
        preset
            .legs
            .iter()
            .map(|t| {
                let sign = if t.side == Side::Buy { 1 } else { -1 };
                HeldLeg {
                    right: t.right,
                    qty: Decimal::from(sign * i64::from(t.ratio) * k),
                    strike: t
                        .right
                        .map(|_| Decimal::from(100 + 5 * i64::from(t.offset))),
                    expiry: t.right.map(|_| expiry),
                }
            })
            .collect()
    }

    #[test]
    fn every_preset_recognizes_as_itself() {
        for p in &PRESETS {
            let got = recognize(&held(p, 1));
            assert_eq!(got.map(|(q, k)| (q.id, k)), Some((p.id, Decimal::ONE)));
        }
    }

    #[test]
    fn a_scaled_vertical_is_the_vertical_at_its_multiple() {
        let (p, k) = recognize(&held(by_id("bull_call_spread").unwrap(), 3)).unwrap();
        assert_eq!((p.id, k), ("bull_call_spread", Decimal::from(3)));
    }

    #[test]
    fn two_expiries_a_fraction_or_no_legs_is_none() {
        let spread = by_id("bull_call_spread").unwrap();
        let mut calendar = held(spread, 1);
        calendar[1].expiry = Some(jiff::civil::date(2026, 11, 20));
        assert_eq!(recognize(&calendar), None);
        let mut half = held(spread, 1);
        half[0].qty = Decimal::new(15, 1);
        assert_eq!(recognize(&half), None);
        assert_eq!(recognize(&[]), None);
    }

    #[test]
    fn leg_order_does_not_matter() {
        for p in &PRESETS {
            let mut legs = held(p, 2);
            legs.reverse();
            assert_eq!(recognize(&legs).map(|(q, _)| q.id), Some(p.id));
            legs.rotate_left(1);
            assert_eq!(recognize(&legs).map(|(q, _)| q.id), Some(p.id));
        }
    }
}
