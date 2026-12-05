//! `POST /v3/marketdata/options/riskreward` (max gain, max loss and breakevens
//! of legs about to be sent) and `GET /v3/marketdata/options/spreadtypes`.
//! Shapes off the OpenAPI (`RiskRewardAnalysisInput`/`Result`, `SpreadTypes`);
//! no response has been captured, and `SpreadPrice`'s sign is unmeasured.

use serde_json::{Value, json};

use crate::error::{Result, TsError};
use crate::http::READ_POSTS;

#[must_use]
pub fn url(base: &str) -> String {
    format!("{base}{}", READ_POSTS[0])
}

/// The request: `SpreadPrice` as the number `net_limit_price` spells, each leg
/// `(TradeStation symbol, contracts, "BUY"|"SELL")`.
pub fn body(net_limit_price: &str, legs: &[(String, i64, &'static str)]) -> Result<Value> {
    let price: serde_json::Number = net_limit_price.parse().map_err(|_| {
        TsError::InvalidRequest(format!("riskreward: SpreadPrice {net_limit_price:?}"))
    })?;
    let legs: Vec<Value> = legs
        .iter()
        .map(|(symbol, quantity, action)| {
            json!({"Symbol": symbol, "Quantity": quantity, "TradeAction": action})
        })
        .collect();
    Ok(json!({"SpreadPrice": price, "Legs": legs}))
}

const RESULT_KEYS: [&str; 5] = [
    "MaxGainIsInfinite",
    "AdjustedMaxGain",
    "MaxLossIsInfinite",
    "AdjustedMaxLoss",
    "BreakevenPoints",
];

/// The body unchanged, once it carries every `RiskRewardAnalysisResult` key.
pub fn decode(body: Value) -> Result<Value> {
    if let Some(missing) = RESULT_KEYS.iter().find(|k| body.get(**k).is_none()) {
        return Err(TsError::UnrecognizedValue(format!(
            "riskreward answered without {missing}: {body}"
        )));
    }
    Ok(body)
}

/// `SpreadTypes[]`, each row as sent.
pub fn decode_spreadtypes(body: &Value) -> Result<Vec<Value>> {
    body.get("SpreadTypes")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| {
            TsError::UnrecognizedValue(format!(
                "spreadtypes answered without SpreadTypes[]: {body}"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shaped as the OpenAPI's request example, its figures made up.
    #[test]
    fn the_body_is_the_openapi_example() {
        let legs = [
            ("AAPL 261218C150".to_string(), 1, "BUY"),
            ("AAPL 261218C155".to_string(), 1, "SELL"),
        ];
        assert_eq!(
            body("1.5", &legs).unwrap(),
            json!({"SpreadPrice": 1.5, "Legs": [
                {"Symbol": "AAPL 261218C150", "Quantity": 1, "TradeAction": "BUY"},
                {"Symbol": "AAPL 261218C155", "Quantity": 1, "TradeAction": "SELL"}]})
        );
        assert_eq!(body("-2.5", &legs).unwrap()["SpreadPrice"], json!(-2.5));
        assert!(body("x", &legs).is_err());
    }

    #[test]
    fn a_riskreward_result_needs_all_five_keys() {
        let example = json!({"MaxGainIsInfinite": false, "AdjustedMaxGain": "350",
            "MaxLossIsInfinite": false, "AdjustedMaxLoss": "-150",
            "BreakevenPoints": ["151.5", "153.5"]});
        assert_eq!(decode(example.clone()).unwrap(), example);
        let mut short = example;
        short.as_object_mut().unwrap().remove("BreakevenPoints");
        assert!(decode(short).is_err());
    }

    #[test]
    fn spreadtypes_are_the_rows_as_sent() {
        let row = json!({"Name": "Vertical", "StrikeInterval": true, "ExpirationInterval": false});
        assert_eq!(
            decode_spreadtypes(&json!({"SpreadTypes": [row.clone()]})).unwrap(),
            vec![row]
        );
        assert!(decode_spreadtypes(&json!({})).is_err());
    }
}
