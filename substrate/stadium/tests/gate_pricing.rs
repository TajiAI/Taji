//! The gate's single-pricing-site pin: its subject is this crate's own `src/gate.rs`.

use std::path::Path;

/// **`gate.rs`'s production code reads `ref_price` at exactly one site, inside
/// `gate_bound_price`.**
///
/// It answers: is there any path from `RiskGate::evaluate` to a notional comparison that does
/// not go through it? Rule 4's notional comparison and rule 4a's defined-risk cross-check must
/// multiply by the SAME number, obtained from the SAME place. A second `.ref_price` read
/// appearing in this file is how those two silently start disagreeing — which is the
/// `#[serde(default)]` failure the no-defaults rule forbids, wearing a different shape.
///
/// Scope and its two deliberate narrowings:
///
/// - **`.ref_price` with the dot** -- a FIELD READ. `ref_price: Decimal` (the
///   `RejectReason::RefPriceUnderstatesMaxLoss` declaration) and
///   `ref_price: bound_price` (that reject's payload) are a declaration and a
///   struct-literal key; neither is a price the gate multiplies by.
/// - **`ref_price_asof` is masked before matching.** It is a different field, read
///   by rule 4's staleness check, and it is not a price.
///
/// Comments are stripped before matching so that prose about the rule (of which
/// this file's neighbour has a great deal) cannot fail it, and `#[cfg(test)]`
/// ends the scan -- the gate's own unit tests construct intents and legitimately
/// read the field.
#[test]
fn gate_prices_only_through_gate_bound_price() {
    let gate_rs = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("gate.rs");
    let text = std::fs::read_to_string(&gate_rs).expect("stadium/src/gate.rs is readable");

    // The byte range of `gate_bound_price`'s body: from its `pub fn` line to the
    // next item at column 0. Derived from the file rather than hardcoded, so a
    // moved function does not silently widen the sanctioned region.
    let fn_start = text
        .find("\npub fn gate_bound_price(")
        .expect("gate.rs declares `pub fn gate_bound_price`");
    let fn_end = text[fn_start + 1..]
        .find("\n}\n")
        .map(|off| fn_start + 1 + off + 3)
        .expect("`gate_bound_price` has a closing brace at column 0");

    let mut offenders: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    for (i, line) in text.lines().enumerate() {
        let line_start = cursor;
        cursor += line.len() + 1;
        // `#[cfg(test)]` at column 0 opens the unit-test module; stop there.
        if line.starts_with("#[cfg(test)]") {
            break;
        }
        let mut code = line.to_string();
        if let Some(pos) = code.find("//") {
            code.truncate(pos);
        }
        let code = code.replace("ref_price_asof", "\u{0}");
        if !code.contains(".ref_price") {
            continue;
        }
        if line_start >= fn_start && line_start < fn_end {
            continue;
        }
        offenders.push(format!("{}:{} {}", gate_rs.display(), i + 1, line.trim()));
    }

    assert!(
        offenders.is_empty(),
        "the gate must read a price ONLY through `gate_bound_price`: a second reader is how \
         rule 4's notional comparison and rule 4a's cross-check start multiplying by different \
         numbers.\n{}",
        offenders.join("\n")
    );

    // The pin is only meaningful if the sanctioned region actually contains a
    // read: a `gate_bound_price` that stopped reading the field would make the
    // scan above vacuously green.
    assert!(
        text[fn_start..fn_end].contains(".ref_price"),
        "`gate_bound_price` no longer reads `ref_price`; the scan above is now vacuous"
    );
}
