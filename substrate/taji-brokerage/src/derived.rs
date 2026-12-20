//! The kernel's derivations: each optional column (of `statistics`, each stat)
//! Taji computes on a read where its provider left it out, and what it is
//! computed from. A row
//! is a promise the read keeps ([`crate::option_model::complete`] for
//! `chains`), so a provider that fills a field's inputs serves the field.

use crate::DataProduct;

/// `(product, field, inputs)`: `field` of `product`'s rows is computed from
/// `inputs`, each itself filled or derived.
pub const DERIVED: &[(DataProduct, &str, &[&str])] = &[
    (DataProduct::Chains, "iv", &["bid", "ask"]),
    (DataProduct::Chains, "delta", &["iv"]),
    (DataProduct::Chains, "gamma", &["iv"]),
    (DataProduct::Chains, "theta", &["iv"]),
    (DataProduct::Chains, "vega", &["iv"]),
    (DataProduct::Chains, "rho", &["iv"]),
    (DataProduct::Chains, "theo", &["iv"]),
    (DataProduct::Chains, "std_dev", &["iv"]),
    (DataProduct::Chains, "breakeven", &["bid", "ask"]),
    (DataProduct::Chains, "p_itm_iv", &["iv"]),
    (DataProduct::Chains, "p_otm_iv", &["iv"]),
    (DataProduct::Chains, "p_be_iv", &["iv", "bid", "ask"]),
    (DataProduct::Chains, "p_be_short_iv", &["iv", "bid", "ask"]),
    (
        DataProduct::Statistics,
        "put_call_volume",
        &["call_volume", "put_volume"],
    ),
    (
        DataProduct::Statistics,
        "put_call_oi",
        &["call_oi", "put_oi"],
    ),
    // Over the provider's stated 52-week IV range, else its daily `iv` of the past 252 sessions.
    (DataProduct::Statistics, "iv_rank", &["iv"]),
    // Over the provider's daily `iv` of the past 252 sessions.
    (DataProduct::Statistics, "iv_percentile", &["iv"]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::fills_of;

    #[test]
    fn every_field_and_input_is_one_a_provider_fills() {
        for (i, (product, field, inputs)) in DERIVED.iter().enumerate() {
            let fills = fills_of(*product);
            for column in std::iter::once(field).chain(*inputs) {
                assert!(fills.contains(column), "{} {column}", product.wire());
            }
            assert!(
                !DERIVED[..i]
                    .iter()
                    .any(|(p, f, _)| p == product && f == field),
                "{} {field} twice",
                product.wire()
            );
        }
    }

    /// Readiness follows a derived field's inputs transitively: a loop would never end.
    #[test]
    fn no_field_derives_from_itself() {
        fn reaches(product: DataProduct, from: &str, to: &str, depth: usize) -> bool {
            assert!(depth <= DERIVED.len(), "{} {from}: a loop", product.wire());
            DERIVED
                .iter()
                .filter(|(p, f, _)| *p == product && *f == from)
                .flat_map(|(_, _, inputs)| inputs.iter())
                .any(|i| *i == to || reaches(product, i, to, depth + 1))
        }
        for (product, field, _) in DERIVED {
            assert!(
                !reaches(*product, field, field, 0),
                "{} {field} derives from itself",
                product.wire()
            );
        }
    }
}
