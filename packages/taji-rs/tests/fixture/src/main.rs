use std::str::FromStr;

use serde_json::{Value, json};
use taji_sdk::{Decimal, Map, Refusal, Row, Words};

taji_sdk::products!();

fn map(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn assert_bad_ask(res: Result<AllTypesWords, Refusal>, word: &str) -> Refusal {
    let err = res.expect_err(&format!("expected refusal for word {word}"));
    assert_eq!(err.status, 400, "unexpected status: {err:?}");
    assert_eq!(err.error, "bad_ask", "unexpected error: {err:?}");
    assert!(
        err.reason.contains(word),
        "reason {:?} did not name word {word:?}",
        err.reason
    );
    err
}

fn main() {
    assert_eq!(<AllTypes as Row>::NAME, "all_types");
    assert_eq!(<BareTick as Row>::NAME, "bare_tick");

    // Row serialization: protocol JSON forms (decimal strings, lists as arrays, nullable as null/value).
    let row = AllTypes {
        ts_utc: 1_704_153_600,
        score: 2.5,
        price: Decimal::from_str("20.25").unwrap(),
        label: "spx".into(),
        active: true,
        expiry: "2026-12-18".into(),
        weights: vec![0.25, 0.75],
        levels: vec![
            Decimal::from_str("6000.50").unwrap(),
            Decimal::from_str("6050").unwrap(),
        ],
        counts: vec![10, 20],
        note: None,
    };
    let encoded = serde_json::to_value(&row).unwrap();
    assert_eq!(
        encoded,
        json!({
            "ts_utc": 1_704_153_600,
            "score": 2.5,
            "price": "20.25",
            "label": "spx",
            "active": true,
            "expiry": "2026-12-18",
            "weights": [0.25, 0.75],
            "levels": ["6000.50", "6050"],
            "counts": [10, 20],
            "note": null,
        })
    );
    let round_trip: AllTypes = serde_json::from_value(encoded).unwrap();
    assert_eq!(round_trip, row);

    let with_note = AllTypes {
        note: Some("pinned".into()),
        ..row.clone()
    };
    assert_eq!(
        serde_json::to_value(&with_note).unwrap()["note"],
        json!("pinned")
    );

    // Words: defaults when absent.
    let defaults = AllTypesWords::parse(&Map::new()).unwrap();
    assert_eq!(
        defaults,
        AllTypesWords {
            dte: 45,
            alpha: 0.5,
            net: true,
            lens: "gamma".into(),
            tag: "base".into(),
        }
    );

    // Words: in-range values (as protocol strings, including inclusive bounds).
    let parsed_min = AllTypesWords::parse(&map(&[
        ("dte", json!("1")),
        ("alpha", json!("0.0")),
        ("net", json!("false")),
        ("lens", json!("delta")),
        ("tag", json!("custom")),
    ]))
    .unwrap();
    assert_eq!(
        parsed_min,
        AllTypesWords {
            dte: 1,
            alpha: 0.0,
            net: false,
            lens: "delta".into(),
            tag: "custom".into(),
        }
    );

    let parsed_max = AllTypesWords::parse(&map(&[
        ("dte", json!("730")),
        ("alpha", json!("1.0")),
        ("net", json!("true")),
        ("lens", json!("vanna")),
    ]))
    .unwrap();
    assert_eq!(parsed_max.dte, 730);
    assert_eq!(parsed_max.alpha, 1.0);
    assert!(parsed_max.net);
    assert_eq!(parsed_max.lens, "vanna");
    assert_eq!(parsed_max.tag, "base");

    // Words: out-of-range int and float.
    assert_bad_ask(AllTypesWords::parse(&map(&[("dte", json!("0"))])), "dte");
    assert_bad_ask(AllTypesWords::parse(&map(&[("dte", json!("731"))])), "dte");
    assert_bad_ask(
        AllTypesWords::parse(&map(&[("alpha", json!("-0.01"))])),
        "alpha",
    );
    assert_bad_ask(
        AllTypesWords::parse(&map(&[("alpha", json!("1.01"))])),
        "alpha",
    );

    // Words: wrong type.
    assert_bad_ask(AllTypesWords::parse(&map(&[("dte", json!("abc"))])), "dte");
    assert_bad_ask(AllTypesWords::parse(&map(&[("dte", json!("1.5"))])), "dte");
    assert_bad_ask(AllTypesWords::parse(&map(&[("dte", json!(true))])), "dte");
    assert_bad_ask(
        AllTypesWords::parse(&map(&[("alpha", json!("nan"))])),
        "alpha",
    );
    assert_bad_ask(
        AllTypesWords::parse(&map(&[("alpha", json!("nope"))])),
        "alpha",
    );
    assert_bad_ask(AllTypesWords::parse(&map(&[("net", json!("yes"))])), "net");
    assert_bad_ask(AllTypesWords::parse(&map(&[("net", json!(1))])), "net");
    assert_bad_ask(AllTypesWords::parse(&map(&[("tag", json!(42))])), "tag");

    // Words: not-in-values.
    let not_in = assert_bad_ask(
        AllTypesWords::parse(&map(&[("lens", json!("rho"))])),
        "lens",
    );
    assert!(
        not_in.reason.contains("gamma") && not_in.reason.contains("delta"),
        "expected allowed values in reason: {}",
        not_in.reason
    );

    // Product with no words: unit struct.
    let unit: BareTickWords = BareTickWords;
    assert_eq!(BareTickWords::parse(&Map::new()), Ok(unit));
    let tick = BareTick {
        ts_utc: 1_704_153_600,
        price: Decimal::from_str("100.25").unwrap(),
    };
    assert_eq!(
        serde_json::to_value(&tick).unwrap(),
        json!({ "ts_utc": 1_704_153_600, "price": "100.25" })
    );
}
