//! `studies::Absorption` over a JSON tape on stdin (`{window_s, min_volume, prints: [{ts_ms, price, size, side}]}`, price as decimal text); prints its `taji-orderflow.absorption` rows as a JSON array.

use std::io::Read;

use serde_json::Value;
use taji_orderflow::studies::{Absorption, AbsorptionWords};
use taji_orderflow::{Absorption as Row, Prints};
use taji_sdk::Decimal;

fn main() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).expect("stdin");
    let tape: Value = serde_json::from_str(&text).expect("a JSON tape");
    let mut study = Absorption::new(&AbsorptionWords {
        window_s: tape["window_s"].as_f64().expect("window_s"),
        min_volume: tape["min_volume"].as_f64().expect("min_volume"),
        ..Default::default()
    });
    let rows: Vec<Row> = tape["prints"]
        .as_array()
        .expect("prints")
        .iter()
        .filter_map(|p| {
            let ts_ms = p["ts_ms"].as_i64().expect("ts_ms");
            study.take(&Prints {
                ts_utc: ts_ms.div_euclid(1000),
                ts_ms,
                price: p["price"]
                    .as_str()
                    .expect("price as text")
                    .parse::<Decimal>()
                    .expect("a decimal price"),
                size: p["size"].as_f64().expect("size"),
                side: p["side"].as_i64().expect("side"),
            })
        })
        .map(Row::from)
        .collect();
    println!("{}", serde_json::to_string(&rows).expect("rows"));
}
