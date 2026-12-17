//! One underlying's volatility and volume off one chain read: the smile of
//! each asked expiry, the ATM IV of every expiry and by tenor, and volume by
//! strike and expiry. Today's figures only: no vendor serves volume or IV
//! history by strike.

use jiff::civil::Date;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};

use crate::chain::ChainRow;
use crate::intent::OptionRight;

/// The tenors of the ATM IV term structure, in calendar days.
pub const TENORS: [(&str, u32); 8] = [
    ("1W", 7),
    ("2W", 14),
    ("1M", 30),
    ("2M", 61),
    ("3M", 91),
    ("6M", 182),
    ("9M", 273),
    ("1Y", 365),
];

/// One expiry's `[strike, iv]`, ascending, each strike's out-of-the-money
/// contract's IV (the call at or above spot, the put below), the other's
/// where it has none.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Smile {
    /// Expiry date, `YYYY-MM-DD`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
    pub expiry: Date,
    /// The OCC series root (`SPX` beside `SPXW`).
    pub root: String,
    /// Calendar days from today to the expiry; 0 on the day.
    pub dte: i32,
    /// `[strike, iv]` pairs, ascending by strike; `iv` a fraction (0.21 is 21%).
    pub points: Vec<(Decimal, Decimal)>,
}

/// One expiry's at-the-money IV: the mean of the call's and put's IV at each
/// of the two strikes around spot, straight between them by strike.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Atm {
    /// Expiry date, `YYYY-MM-DD`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
    pub expiry: Date,
    /// The OCC series root (`SPX` beside `SPXW`).
    pub root: String,
    /// Calendar days from today to the expiry; 0 on the day.
    pub dte: i32,
    /// Implied volatility as a fraction (0.21 is 21%).
    pub iv: Decimal,
}

/// A tenor's ATM IV, straight in total variance (σ²·days) between the listed
/// expiries around it, which `from` names (one where one lists on the day);
/// `None` and no `from` outside the listed expiries: never extrapolated.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Tenor {
    /// The tenor's label: `1W`, `2W`, `1M`, `2M`, `3M`, `6M`, `9M` or `1Y`.
    pub tenor: &'static str,
    /// The tenor in calendar days.
    pub days: u32,
    /// Implied volatility as a fraction (0.21 is 21%); `null` outside the listed expiries.
    pub iv: Option<Decimal>,
    /// The listed expiries the IV is read from: one where one lists on the day, two where it is straight between them, none where `iv` is `null`.
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::jiff_schema::Date>"))]
    pub from: Vec<Date>,
}

/// One strike's traded contracts on one expiry, by right.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Volume {
    /// Expiry date, `YYYY-MM-DD`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
    pub expiry: Date,
    /// The OCC series root (`SPX` beside `SPXW`).
    pub root: String,
    /// Strike price, shared by the call and the put.
    pub strike: Decimal,
    /// The call's volume in contracts; `null` where the vendor states none or the strike has no call.
    pub calls: Option<u64>,
    /// The put's volume in contracts; `null` where the vendor states none or the strike has no put.
    pub puts: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Surface {
    pub smiles: Vec<Smile>,
    pub atm: Vec<Atm>,
    pub tenors: Vec<Tenor>,
    pub volume: Vec<Volume>,
}

fn f(d: Option<Decimal>) -> Option<f64> {
    d.and_then(|d| d.to_f64()).filter(|x| *x > 0.0)
}

fn dec(x: f64, dp: u32) -> Option<Decimal> {
    Decimal::from_f64(x).map(|d| d.round_dp(dp).normalize())
}

/// `rows` at `spot` on `today`, a smile for each of `smiles` (expiries).
#[must_use]
pub fn surface(rows: &[ChainRow], spot: Decimal, today: Date, smiles: &[Date]) -> Surface {
    let mut sorted: Vec<&ChainRow> = rows.iter().collect();
    sorted.sort_by(|a, b| {
        (a.expiry, &a.root, a.strike, a.right).cmp(&(b.expiry, &b.root, b.strike, b.right))
    });
    let mut out = Surface {
        smiles: Vec::new(),
        atm: Vec::new(),
        tenors: Vec::new(),
        volume: Vec::new(),
    };
    for group in sorted.chunk_by(|a, b| a.expiry == b.expiry && a.root == b.root) {
        let (expiry, root) = (group[0].expiry, group[0].root.clone());
        let dte = today.until(expiry).map_or(0, |s| s.get_days());
        // Per strike: (call, put).
        let mut by_strike: Vec<(Decimal, Option<&ChainRow>, Option<&ChainRow>)> = Vec::new();
        for row in group {
            if by_strike.last().is_none_or(|s| s.0 != row.strike) {
                by_strike.push((row.strike, None, None));
            }
            let last = by_strike.last_mut().expect("pushed");
            match row.right {
                OptionRight::Call => last.1 = Some(row),
                OptionRight::Put => last.2 = Some(row),
            }
        }
        out.volume
            .extend(by_strike.iter().map(|(strike, call, put)| Volume {
                expiry,
                root: root.clone(),
                strike: *strike,
                calls: call.and_then(|r| r.volume),
                puts: put.and_then(|r| r.volume),
            }));
        if smiles.contains(&expiry) {
            let points = by_strike
                .iter()
                .filter_map(|(strike, call, put)| {
                    let (otm, itm) = if *strike >= spot {
                        (call, put)
                    } else {
                        (put, call)
                    };
                    let iv = otm.and_then(|r| r.iv).or_else(|| itm.and_then(|r| r.iv))?;
                    Some((*strike, iv))
                })
                .collect();
            out.smiles.push(Smile {
                expiry,
                root: root.clone(),
                dte,
                points,
            });
        }
        let mean_iv = |(_, call, put): &(Decimal, Option<&ChainRow>, Option<&ChainRow>)| {
            let ivs: Vec<f64> = [call, put]
                .iter()
                .filter_map(|r| f(r.and_then(|r| r.iv)))
                .collect();
            #[allow(clippy::cast_precision_loss)]
            (!ivs.is_empty()).then(|| ivs.iter().sum::<f64>() / ivs.len() as f64)
        };
        let marked: Vec<(f64, f64)> = by_strike
            .iter()
            .filter_map(|s| Some((s.0.to_f64()?, mean_iv(s)?)))
            .collect();
        let Some(spot) = spot.to_f64() else { continue };
        let atm = match marked.iter().position(|(k, _)| *k >= spot) {
            None => marked.last().map(|m| m.1),
            Some(0) => marked.first().map(|m| m.1),
            Some(i) => {
                let ((k0, v0), (k1, v1)) = (marked[i - 1], marked[i]);
                Some(v0 + (v1 - v0) * (spot - k0) / (k1 - k0))
            }
        };
        if let Some(iv) = atm.and_then(|iv| dec(iv, 4)) {
            out.atm.push(Atm {
                expiry,
                root,
                dte,
                iv,
            });
        }
    }
    let term: Vec<(f64, f64, Date)> = out
        .atm
        .iter()
        .filter(|a| a.dte > 0)
        .filter_map(|a| Some((f64::from(a.dte), a.iv.to_f64()?, a.expiry)))
        .collect();
    out.tenors = TENORS
        .iter()
        .map(|(tenor, days)| {
            let d = f64::from(*days);
            let (iv, from) = match term.iter().position(|(t, ..)| *t >= d) {
                Some(i) if (term[i].0 - d).abs() < f64::EPSILON => {
                    (Some(term[i].1), vec![term[i].2])
                }
                Some(i) if i > 0 => {
                    let ((t0, v0, e0), (t1, v1, e1)) = (term[i - 1], term[i]);
                    let w = v0 * v0 * t0 + (v1 * v1 * t1 - v0 * v0 * t0) * (d - t0) / (t1 - t0);
                    (Some((w / d).sqrt()), vec![e0, e1])
                }
                _ => (None, Vec::new()),
            };
            Tenor {
                tenor,
                days: *days,
                iv: iv.and_then(|iv| dec(iv, 4)),
                from,
            }
        })
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn row(contract: &str, iv: i64, volume: u64) -> ChainRow {
        let mut row = ChainRow::listing("SPY", contract).unwrap();
        row.iv = Some(Decimal::new(iv, 2));
        row.volume = Some(volume);
        row
    }

    /// Two expiries 10 and 40 days out: the smile reads the out-of-the-money
    /// side, ATM is straight between the strikes around spot, a tenor between
    /// two expiries is straight in total variance, and none past the last.
    #[test]
    fn smile_atm_and_tenors_off_two_expiries() {
        let today = date(2026, 10, 6);
        let rows = [
            row("SPY261016C00100000", 20, 5),
            row("SPY261016P00100000", 22, 7),
            row("SPY261016C00110000", 18, 1),
            row("SPY261016P00110000", 24, 2),
            row("SPY261115C00100000", 30, 3),
            row("SPY261115P00100000", 30, 4),
            row("SPY261115C00110000", 30, 0),
            row("SPY261115P00110000", 30, 9),
        ];
        let s = surface(&rows, Decimal::from(105), today, &[date(2026, 10, 16)]);
        assert_eq!(s.smiles.len(), 1);
        assert_eq!(
            s.smiles[0].points,
            [
                (Decimal::from(100), Decimal::new(22, 2)),
                (Decimal::from(110), Decimal::new(18, 2))
            ]
        );
        // (21% + 21%) / 2 at 100 and 110: 21%.
        assert_eq!(s.atm[0].iv, Decimal::new(21, 2));
        assert_eq!((s.atm[0].dte, s.atm[1].dte), (10, 40));
        let two_weeks = &s.tenors[1];
        assert_eq!(two_weeks.from, [date(2026, 10, 16), date(2026, 11, 15)]);
        // w = 0.21²·10 + (0.30²·40 − 0.21²·10)·4/30, σ = √(w/14).
        let w: f64 = 0.0441 * 10.0 + (0.09 * 40.0 - 0.0441 * 10.0) * 4.0 / 30.0;
        assert_eq!(two_weeks.iv, dec((w / 14.0).sqrt(), 4));
        assert_eq!(s.tenors[0].iv, None);
        assert_eq!(s.tenors[3].iv, None);
        assert_eq!(s.volume.len(), 4);
        assert_eq!((s.volume[3].calls, s.volume[3].puts), (Some(0), Some(9)));
    }
}
