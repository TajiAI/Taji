//! Prices between `f64` and `Decimal`, exact both ways for every decimal of
//! at most 15 significant digits: the shortest text an `f64` prints, and a
//! correctly rounded parse back.

use std::str::FromStr;

use rust_decimal::Decimal;

/// `v` as the decimal its shortest round-trip text spells (`0.1` is `0.1`);
/// `None` when not finite or past `Decimal`'s range.
#[must_use]
pub fn from_f64(v: f64) -> Option<Decimal> {
    if !v.is_finite() {
        return None;
    }
    // `Display` never uses an exponent; `from_str` refuses one past 28 places,
    // which `from_scientific` takes rounded.
    let text = v.to_string();
    Decimal::from_str(&text)
        .ok()
        .or_else(|| Decimal::from_scientific(&format!("{v:e}")).ok())
}

/// A vendor figure as a `Decimal`: a JSON number or decimal text, as its
/// text spells; `None` for anything else. A number is serde_json's f64 (the
/// workspaces set `float_roundtrip`), so it is exact to 15 significant digits.
#[must_use]
pub fn from_json(v: &serde_json::Value) -> Option<Decimal> {
    let text = match v {
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.trim().to_string(),
        _ => return None,
    };
    Decimal::from_str(&text)
        .or_else(|_| Decimal::from_scientific(&text))
        .ok()
}

/// `volume`, a `vendor`'s bar volume or size, as a count it may state: not
/// negative, and rounded to a whole count (half to even) unless `coin`. A
/// vendor reports fractional-share volume; Taji keeps whole shares.
///
/// # Errors
/// The words naming `vendor` and the value, where it is negative.
pub fn count(vendor: &str, volume: Decimal, coin: bool) -> Result<Decimal, String> {
    if volume < Decimal::ZERO {
        return Err(format!("{vendor}: volume {volume} is negative"));
    }
    Ok(if coin { volume } else { volume.round() })
}

const POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// `d` as the nearest `f64`. `ToPrimitive::to_f64` does not promise correct
/// rounding, which [`from_f64`]'s round trip needs.
#[must_use]
pub fn to_f64(d: Decimal) -> f64 {
    let d = d.normalize();
    let (mantissa, scale) = (d.mantissa(), d.scale() as usize);
    // Both exact as f64, so the one division rounds once, correctly.
    if mantissa.unsigned_abs() < 1 << 53 && scale < POW10.len() {
        return mantissa as f64 / POW10[scale];
    }
    d.to_string().parse().unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift64*: every bit pattern, so subnormals and huge exponents too.
    fn bits(seed: &mut u64) -> u64 {
        *seed ^= *seed >> 12;
        *seed ^= *seed << 25;
        *seed ^= *seed >> 27;
        seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    #[test]
    fn an_f64_survives_the_decimal_round_trip() {
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        let mut checked = 0;
        for _ in 0..200_000 {
            let x = f64::from_bits(bits(&mut seed));
            let Some(d) = from_f64(x) else {
                assert!(!x.is_finite() || x.abs() > 7.9e28, "{x:e} refused");
                continue;
            };
            // A decimal holds 28 places: smaller than that is no round trip.
            if x != 0.0 && x.abs() < 1e-10 {
                continue;
            }
            assert_eq!(to_f64(d).to_bits(), x.to_bits(), "{x:e} via {d}");
            checked += 1;
        }
        // And prices, the values that matter.
        for _ in 0..200_000 {
            let x = (bits(&mut seed) % 10_000_000_000) as f64
                / 10f64.powi((bits(&mut seed) % 11) as i32);
            assert_eq!(to_f64(from_f64(x).unwrap()), x, "{x}");
            checked += 1;
        }
        assert!(checked > 200_000);
        assert_eq!(from_f64(0.1).unwrap().to_string(), "0.1");
        assert_eq!(from_f64(f64::NAN), None);
    }

    #[test]
    fn json_reads_as_its_text() {
        let v: serde_json::Value = serde_json::from_str(
            r#"[1234.5678901, "0.30000000000000004", 7, 1e-7, null, " 2.5 "]"#,
        )
        .unwrap();
        let got: Vec<_> = v.as_array().unwrap().iter().map(from_json).collect();
        assert_eq!(
            got[0].map(|d| d.to_string()).as_deref(),
            Some("1234.5678901")
        );
        assert_eq!(
            got[1].map(|d| d.to_string()).as_deref(),
            Some("0.30000000000000004")
        );
        assert_eq!(got[2], Some(Decimal::from(7)));
        assert_eq!(got[3], Some(Decimal::new(1, 7)));
        assert_eq!(got[4], None);
        assert_eq!(got[5], Some(Decimal::new(25, 1)));
    }

    #[test]
    fn a_count_is_rounded_but_a_coins() {
        let half = Decimal::new(5, 1);
        assert_eq!(
            count("alpaca", Decimal::from(300), false),
            Ok(Decimal::from(300))
        );
        assert_eq!(count("alpaca", half, true), Ok(half));
        // Half to even: 10.5 -> 10, 11.5 -> 12.
        assert_eq!(
            count("alpaca", Decimal::new(105, 1), false),
            Ok(Decimal::from(10))
        );
        assert_eq!(
            count("alpaca", Decimal::new(115, 1), false),
            Ok(Decimal::from(12))
        );
        assert_eq!(
            count("alpaca", Decimal::new(8_452_014_341, 6), false),
            Ok(Decimal::from(8452))
        );
        assert_eq!(
            count("alpaca", -Decimal::ONE, true),
            Err("alpaca: volume -1 is negative".into())
        );
    }

    #[test]
    fn a_ten_place_decimal_is_its_texts_f64() {
        let mut seed = 0x0123_4567_89AB_CDEF;
        for _ in 0..200_000 {
            let mantissa = i64::try_from(bits(&mut seed) >> 4).unwrap() - (1 << 59);
            let d = Decimal::new(mantissa, 10);
            assert_eq!(
                to_f64(d).to_bits(),
                d.to_string().parse::<f64>().unwrap().to_bits(),
                "{d}"
            );
        }
    }
}
