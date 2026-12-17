//! Maths on `f64`, from the `libm` crate pinned at `=0.2.16`, so every
//! machine computes the same bits.
//!
//! Under `#![no_std]` the `f64` methods `sqrt`, `ln`, `exp`, `powf`,
//! `floor` and the like do not exist. `use taji::*;` brings in the
//! [`Float`] trait, which adds them back from `libm`: `x.sqrt()`,
//! `x.ln()`, `x.powi(2)` work as in std Rust. The free functions here are
//! the same maths: `math::sqrt(x)`.
//!
//! In `core` without this trait: `abs`, `max`, `min`, `clamp`, `signum`,
//! `copysign`, `recip`, `is_nan`, `is_finite`, `to_degrees`, `to_radians`,
//! `total_cmp`.

/// Square root; na for a negative `x`.
#[must_use]
pub fn sqrt(x: f64) -> f64 {
    libm::sqrt(x)
}
/// Cube root.
#[must_use]
pub fn cbrt(x: f64) -> f64 {
    libm::cbrt(x)
}
/// `e^x`.
#[must_use]
pub fn exp(x: f64) -> f64 {
    libm::exp(x)
}
/// Natural logarithm.
#[must_use]
pub fn ln(x: f64) -> f64 {
    libm::log(x)
}
/// Base-10 logarithm.
#[must_use]
pub fn log10(x: f64) -> f64 {
    libm::log10(x)
}
/// Base-2 logarithm.
#[must_use]
pub fn log2(x: f64) -> f64 {
    libm::log2(x)
}
/// `x^y`.
#[must_use]
pub fn pow(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}
/// Largest whole number `<= x`.
#[must_use]
pub fn floor(x: f64) -> f64 {
    libm::floor(x)
}
/// Smallest whole number `>= x`.
#[must_use]
pub fn ceil(x: f64) -> f64 {
    libm::ceil(x)
}
/// Nearest whole number, halves away from zero.
#[must_use]
pub fn round(x: f64) -> f64 {
    libm::round(x)
}
/// Whole part, towards zero.
#[must_use]
pub fn trunc(x: f64) -> f64 {
    libm::trunc(x)
}
/// `sqrt(x² + y²)`.
#[must_use]
pub fn hypot(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}
/// Sine (radians).
#[must_use]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}
/// Cosine (radians).
#[must_use]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}
/// Tangent (radians).
#[must_use]
pub fn tan(x: f64) -> f64 {
    libm::tan(x)
}
/// Arcsine.
#[must_use]
pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}
/// Arccosine.
#[must_use]
pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}
/// Arctangent.
#[must_use]
pub fn atan(x: f64) -> f64 {
    libm::atan(x)
}
/// Arctangent of `y/x`, by quadrant.
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}
/// Hyperbolic tangent.
#[must_use]
pub fn tanh(x: f64) -> f64 {
    libm::tanh(x)
}

/// `x^n` by repeated squaring, as std's `powi` (compiler-rt `__powidf2`).
#[must_use]
pub fn powi(x: f64, n: i32) -> f64 {
    let (mut a, mut b, mut r) = (x, n, 1.0_f64);
    let recip = b < 0;
    loop {
        if b & 1 != 0 {
            r *= a;
        }
        b /= 2;
        if b == 0 {
            break;
        }
        a *= a;
    }
    if recip { 1.0 / r } else { r }
}

/// `x` to `precision` decimal places, halves away from zero (Pine's
/// `math.round(x, precision)`); `precision` 0 to 20, else a panic. A value
/// too large to hold that many places comes back as it is.
#[must_use]
#[track_caller]
pub fn round_to(x: f64, precision: u32) -> f64 {
    if precision > 20 {
        panic!("math::round_to: precision {precision} outside 0..20");
    }
    let f = (0..precision).fold(1.0, |f, _| f * 10.0);
    if x.abs() * f >= 4_503_599_627_370_496.0 {
        return x;
    }
    libm::round(x * f) / f
}

/// The std `f64` maths methods, back under `no_std`. In scope with
/// `use taji::*;`.
pub trait Float: Sized {
    /// Square root; na for a negative number.
    fn sqrt(self) -> f64;
    /// Cube root.
    fn cbrt(self) -> f64;
    /// `e^self`.
    fn exp(self) -> f64;
    /// Natural logarithm.
    fn ln(self) -> f64;
    /// Base-10 logarithm.
    fn log10(self) -> f64;
    /// Base-2 logarithm.
    fn log2(self) -> f64;
    /// Logarithm in `base`.
    fn log(self, base: f64) -> f64;
    /// `self^n`, `n` an `f64`.
    fn powf(self, n: f64) -> f64;
    /// `self^n`, `n` an `i32`.
    fn powi(self, n: i32) -> f64;
    /// Largest whole number `<= self`.
    fn floor(self) -> f64;
    /// Smallest whole number `>= self`.
    fn ceil(self) -> f64;
    /// Nearest whole number, halves away from zero.
    fn round(self) -> f64;
    /// Whole part, towards zero.
    fn trunc(self) -> f64;
    /// `self - self.trunc()`.
    fn fract(self) -> f64;
    /// `sqrt(self² + other²)`.
    fn hypot(self, other: f64) -> f64;
    /// Sine (radians).
    fn sin(self) -> f64;
    /// Cosine (radians).
    fn cos(self) -> f64;
    /// Tangent (radians).
    fn tan(self) -> f64;
    /// Arcsine.
    fn asin(self) -> f64;
    /// Arccosine.
    fn acos(self) -> f64;
    /// Arctangent.
    fn atan(self) -> f64;
    /// Arctangent of `self/other`, by quadrant.
    fn atan2(self, other: f64) -> f64;
    /// Hyperbolic tangent.
    fn tanh(self) -> f64;
    /// `self·a + b`, rounded once.
    fn mul_add(self, a: f64, b: f64) -> f64;
    /// Remainder of `self / rhs`, never negative.
    fn rem_euclid(self, rhs: f64) -> f64;
}

impl Float for f64 {
    fn sqrt(self) -> f64 {
        libm::sqrt(self)
    }
    fn cbrt(self) -> f64 {
        libm::cbrt(self)
    }
    fn exp(self) -> f64 {
        libm::exp(self)
    }
    fn ln(self) -> f64 {
        libm::log(self)
    }
    fn log10(self) -> f64 {
        libm::log10(self)
    }
    fn log2(self) -> f64 {
        libm::log2(self)
    }
    fn log(self, base: f64) -> f64 {
        libm::log(self) / libm::log(base)
    }
    fn powf(self, n: f64) -> f64 {
        libm::pow(self, n)
    }
    fn powi(self, n: i32) -> f64 {
        powi(self, n)
    }
    fn floor(self) -> f64 {
        libm::floor(self)
    }
    fn ceil(self) -> f64 {
        libm::ceil(self)
    }
    fn round(self) -> f64 {
        libm::round(self)
    }
    fn trunc(self) -> f64 {
        libm::trunc(self)
    }
    fn fract(self) -> f64 {
        self - libm::trunc(self)
    }
    fn hypot(self, other: f64) -> f64 {
        libm::hypot(self, other)
    }
    fn sin(self) -> f64 {
        libm::sin(self)
    }
    fn cos(self) -> f64 {
        libm::cos(self)
    }
    fn tan(self) -> f64 {
        libm::tan(self)
    }
    fn asin(self) -> f64 {
        libm::asin(self)
    }
    fn acos(self) -> f64 {
        libm::acos(self)
    }
    fn atan(self) -> f64 {
        libm::atan(self)
    }
    fn atan2(self, other: f64) -> f64 {
        libm::atan2(self, other)
    }
    fn tanh(self) -> f64 {
        libm::tanh(self)
    }
    fn mul_add(self, a: f64, b: f64) -> f64 {
        libm::fma(self, a, b)
    }
    fn rem_euclid(self, rhs: f64) -> f64 {
        let r = libm::fmod(self, rhs);
        if r < 0.0 { r + rhs.abs() } else { r }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_to_rounds_halves_away_from_zero() {
        let cases: [(f64, u32, f64); 21] = [
            (2.5, 0, 3.0),
            (-2.5, 0, -3.0),
            (0.125, 2, 0.13),
            (0.5, 0, 1.0),
            (1.5, 0, 2.0),
            (3.5, 0, 4.0),
            (1.0 / 3.0, 0, 0.0),
            (2.0 / 3.0, 0, 1.0),
            (5e-9, 0, 0.0),
            (987_654_321.246_813_5, 0, 987_654_321.0),
            (1e21, 0, 1e21),
            (1e300, 20, 1e300),
            (1.4, 0, 1.0),
            (-1.4, 0, -1.0),
            (1.2345, 2, 1.23),
            (-1.2355, 3, -1.236),
            (12.5, 0, 13.0),
            (0.499_999_999_999_999_94, 0, 0.0),
            (1_234_567.891, 2, 1_234_567.89),
            (0.12345, 2, 0.12),
            (-0.5, 2, -0.5),
        ];
        for (x, p, want) in cases {
            assert_eq!(round_to(x, p), want, "round_to({x}, {p})");
        }
        assert!(round_to(f64::NAN, 0).is_nan());
        assert!(std::panic::catch_unwind(|| round_to(1.0, 21)).is_err());
    }

    #[test]
    fn powi_multiplies_as_compiler_rt() {
        assert_eq!(powi(3.0, 3), 27.0);
        assert_eq!(powi(2.0, -2), 0.25);
        assert_eq!(Float::powi(1.1, 2), 1.1 * 1.1);
    }
}
