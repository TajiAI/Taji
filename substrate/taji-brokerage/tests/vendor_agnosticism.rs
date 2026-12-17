//! The static half: no vendor identity above the venue boundary.
//!
//! The residency compile, the plan model and the FSM read
//! DECLARATIONS, never venue names: no `match provider`, no `if venue ==`, no
//! vendor-shaped branch. A venue that behaves differently says so in its
//! `ProtectionMatrix`, and adding a venue is adding a declaration, never an arm.
//!
//! SCOPED, not repo-wide, and deliberately so: the trait files and the adapters
//! carry sanctioned vendor prose (a doc comment naming the venue whose lattice
//! row a declaration cites is exactly the citation this program wants). What is
//! scanned is the six pure modules that must never learn a venue's name at
//! all, and what is scanned IN them is code -- comments and string literals are
//! stripped first, so a citation is legal and an identifier is not.
//!
//! The rule is the simplest one that says what it means: the scope is six
//! modules where no vendor token may appear in code at all, so no IDENTIFIER
//! on a code line contains a vendor token, in any casing. A word-boundary match
//! would pass `AlpacaOrderRequest`, which is precisely the thing forbidden.

use std::fs;
use std::path::{Path, PathBuf};

/// The six pure modules. Each reads declarations and nothing else.
const SCANNED: &[&str] = &[
    "src/order.rs",
    "src/residency.rs",
    "src/fsm.rs",
    "src/capabilities.rs",
    "src/supervisor.rs",
    "src/rules.rs",
];

/// Every venue this program has ever named, lowercased. Widening this list is
/// free; narrowing it is not, and nothing here should ever need to.
const VENDOR_TOKENS: &[&str] = &[
    "robinhood",
    "alpaca",
    "tradestation",
    "schwab",
    "ibkr",
    "interactive",
];

/// The identifiers on a line, lowercased: maximal runs of `[A-Za-z0-9_]`.
fn identifiers(line: &str) -> Vec<String> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect()
}

/// The vendor tokens this line's identifiers carry, if any.
fn vendor_hits(line: &str) -> Vec<&'static str> {
    let ids = identifiers(&code_only(line));
    VENDOR_TOKENS
        .iter()
        .copied()
        .filter(|token| ids.iter().any(|id| id.contains(token)))
        .collect()
}

/// Strip what a vendor name is ALLOWED to appear in: string literals first (so
/// a `//` inside one cannot truncate the line early), then line comments.
fn code_only(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '/' if chars.peek() == Some(&'/') => break,
            _ => out.push(c),
        }
    }
    out
}

fn crate_root() -> PathBuf {
    Path::new(env!("TAJI_CHECKOUT")).join("substrate/taji-brokerage")
}

#[test]
fn no_vendor_identity_in_the_declaration_readers() {
    let root = crate_root();
    let mut hits = Vec::new();
    for rel in SCANNED {
        let path = root.join(rel);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{rel} must exist and be readable: {e}"));
        for (lineno, line) in text.lines().enumerate() {
            for token in vendor_hits(line) {
                hits.push(format!("{rel}:{}: {token} -- {}", lineno + 1, line.trim()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "vendor identity above the venue boundary ({} hit(s)). A venue that behaves \
         differently declares it in its ProtectionMatrix; it never earns an arm.\n{}",
        hits.len(),
        hits.join("\n")
    );
}

#[test]
fn the_scan_actually_reads_every_scanned_module() {
    let root = crate_root();
    for rel in SCANNED {
        let text = fs::read_to_string(root.join(rel)).expect("scanned module");
        assert!(text.len() > 500, "{rel} read as {} bytes", text.len());
    }
}

#[test]
fn comments_and_string_literals_are_stripped_identifiers_are_not() {
    assert_eq!(code_only("let x = 1; // alpaca holds it"), "let x = 1; ");
    assert_eq!(code_only("/// Alpaca's lattice row"), "");
    assert_eq!(code_only(r#"let s = "robinhood";"#), "let s = ;");
    assert_eq!(
        code_only(r#"let s = "a // b"; alpaca()"#),
        "let s = ; alpaca()"
    );
    // A vendor token anywhere inside an identifier is a hit, in any casing,
    // including a vendor DTO name.
    assert_eq!(vendor_hits("fn alpaca_protection()"), vec!["alpaca"]);
    assert_eq!(
        vendor_hits("match provider { Robinhood => 1 }"),
        vec!["robinhood"]
    );
    assert_eq!(
        vendor_hits("struct TradeStationTier;"),
        vec!["tradestation"]
    );
    assert_eq!(vendor_hits("if venue == SCHWAB {"), vec!["schwab"]);
    assert_eq!(vendor_hits("let b: AlpacaOrderRequest;"), vec!["alpaca"]);
    // Prose and wire words are not identifiers.
    assert!(vendor_hits("/// Alpaca's lattice row, fetched 2026-09-01").is_empty());
    assert!(vendor_hits(r#"    "robinhood_options" => 1,"#).is_empty());
    assert!(vendor_hits("pub fn tier(cap: &ProtectionCapability) -> Tier {").is_empty());
}
