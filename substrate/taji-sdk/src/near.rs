//! Comparisons that call two values within 1e-10 equal, as Pine's do. Any
//! comparison with na (`NaN`) is false, but [`ne`]. Rust's `<` and `==` are
//! exact: a port of Pine's `a < b` is `near::lt(a, b)`.

const NEAR: f64 = 1e-10;

fn same(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= NEAR
}

/// `a` and `b` within 1e-10.
#[must_use]
pub fn eq(a: f64, b: f64) -> bool {
    same(a, b)
}

/// Not [`eq`]; true when either is na.
#[must_use]
pub fn ne(a: f64, b: f64) -> bool {
    !same(a, b)
}

/// `a` above `b` by more than 1e-10.
#[must_use]
pub fn gt(a: f64, b: f64) -> bool {
    a > b && (a - b).abs() > NEAR
}

/// [`gt`] or [`eq`].
#[must_use]
pub fn ge(a: f64, b: f64) -> bool {
    a > b || same(a, b)
}

/// `a` below `b` by more than 1e-10.
#[must_use]
pub fn lt(a: f64, b: f64) -> bool {
    a < b && (a - b).abs() > NEAR
}

/// [`lt`] or [`eq`].
#[must_use]
pub fn le(a: f64, b: f64) -> bool {
    a < b || same(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAN: f64 = f64::NAN;
    const INF: f64 = f64::INFINITY;

    #[test]
    fn compare_within_1e_10_and_never_equal_na() {
        assert!(eq(1.0, 1.0 + 5e-11) && !eq(1.0, 1.0 + 2e-10) && eq(INF, INF));
        assert!(!ne(1.0, 1.0 + 5e-11) && ne(1.0, 1.0 + 2e-10) && ne(NAN, NAN));
        assert!(gt(1.0 + 2e-10, 1.0) && !gt(1.0 + 5e-11, 1.0) && !gt(1.0, 2.0));
        assert!(ge(1.0 + 5e-11, 1.0) && ge(1.0, 1.0 + 5e-11) && !ge(1.0, 1.0 + 2e-10));
        assert!(lt(1.0, 1.0 + 2e-10) && !lt(1.0, 1.0 + 5e-11) && !lt(2.0, 1.0));
        assert!(le(1.0, 1.0 + 5e-11) && le(1.0 + 5e-11, 1.0) && !le(1.0 + 2e-10, 1.0));
        let with_na = [eq, gt, ge, lt, le]
            .iter()
            .any(|f| f(NAN, 1.0) || f(1.0, NAN));
        assert!(!with_na);
    }
}
