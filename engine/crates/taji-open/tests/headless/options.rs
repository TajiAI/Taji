//! The options reads over `fake`'s chain (`examples/headless/chains.rs`): a
//! call and a put at each whole-dollar strike from 90 to 112 on spot 101.15,
//! premium `intrinsic + 300 - 20 * |strike - 101|` cents, a nickel each side.

use arrow::array::{Array, Decimal128Array, StringArray};
use serde_json::Value;

use super::boot;
use super::kernel::Kernel;

pub const COVERS: &[(&str, fn())] = &[
    ("/get/chains", every_options_read_is_laid_on_the_fakes_chain),
    (
        "/read/options/payoff",
        every_options_read_is_laid_on_the_fakes_chain,
    ),
    (
        "/read/options/presets",
        every_options_read_is_laid_on_the_fakes_chain,
    ),
    (
        "/read/options/finder",
        every_options_read_is_laid_on_the_fakes_chain,
    ),
    (
        "/read/options/surface",
        every_options_read_is_laid_on_the_fakes_chain,
    ),
];

const FAKE: &str = "symbols=equity:FAKE&provider=fake";

/// One contract's `(bid, ask)` off a `get/chains` answer, and the answer's
/// spot and first expiry off its schema metadata.
struct Chain {
    spot: String,
    expiry: String,
    rows: Vec<(String, String, String)>,
}

fn chains(kernel: &Kernel, extra: &str) -> Chain {
    let path = format!("/get/chains?{FAKE}{extra}");
    let (code, body) = kernel.ask("GET", &path, "").expect("the kernel answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let meta = reader.schema().metadata().clone();
    let of_fake =
        |key: &str| serde_json::from_str::<Value>(&meta[key]).unwrap()["equity:FAKE"].clone();
    let batches: Vec<_> = reader.flatten().collect();
    let rows = arrow::compute::concat_batches(&batches[0].schema(), &batches).unwrap();
    let text = |name: &str| {
        let column = rows.column_by_name(name).unwrap();
        let strings = column.as_any().downcast_ref::<StringArray>().unwrap();
        (0..rows.num_rows())
            .map(|i| strings.value(i).to_string())
            .collect::<Vec<_>>()
    };
    let price = |name: &str| {
        let column = rows.column_by_name(name).unwrap();
        let prices = column.as_any().downcast_ref::<Decimal128Array>().unwrap();
        (0..rows.num_rows())
            .map(|i| {
                prices
                    .value_as_string(i)
                    .parse::<rust_decimal::Decimal>()
                    .unwrap()
                    .normalize()
                    .to_string()
            })
            .collect::<Vec<_>>()
    };
    let (contracts, bids, asks) = (text("contract"), price("bid"), price("ask"));
    Chain {
        spot: of_fake("spot").as_str().unwrap().to_string(),
        expiry: of_fake("expiries")[0]["expiry"]
            .as_str()
            .unwrap()
            .to_string(),
        rows: contracts
            .into_iter()
            .zip(bids)
            .zip(asks)
            .map(|((c, b), a)| (c, b, a))
            .collect(),
    }
}

impl Chain {
    /// The `(bid, ask)` of `FAKE`'s contract at `strike` and `right` (`C` or `P`).
    fn quote(&self, right: char, strike: i64) -> (&str, &str) {
        let contract = format!(
            "FAKE{}{right}{:08}",
            self.expiry[2..].replace('-', ""),
            strike * 1000
        );
        let (_, bid, ask) = self
            .rows
            .iter()
            .find(|(c, ..)| *c == contract)
            .unwrap_or_else(|| panic!("no {contract} in {:?}", self.rows));
        (bid, ask)
    }

    /// `FAKE`'s contract at `strike` and `right`, spelled as a leg takes it.
    fn leg(&self, side: &str, right: char, strike: i64) -> String {
        format!(
            "{side}:1:FAKE{}{right}{:08}",
            self.expiry[2..].replace('-', ""),
            strike * 1000
        )
    }
}

fn read(kernel: &Kernel, path: &str) -> Value {
    let (code, body) = kernel.json("GET", path, "");
    assert_eq!(code, 200, "{path}: {body}");
    body
}

/// `get/statistics` with `after` today adds `FAKE`'s `implied_move` off the
/// fake's chain: the 101 straddle's mids, 3.15 and 3.00, over its 101.15
/// spot, about 6.08%.
#[test]
fn implied_move() {
    let kernel = boot();
    let now = taji_types::clock::now();
    let today = now.in_tz("America/New_York").unwrap().date();
    let path = format!(
        "/get/statistics?{FAKE}&from={}&after={today}",
        now.as_second() - 86_400
    );
    let (code, body) = kernel.ask("GET", &path, "").expect("the kernel answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let schema = reader.schema();
    let batches: Vec<_> = reader.flatten().collect();
    let rows = arrow::compute::concat_batches(&schema, &batches).unwrap();
    let text = |name: &str, i: usize| {
        let column = rows.column_by_name(name).unwrap();
        column
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap()
            .value(i)
            .to_string()
    };
    let at = (0..rows.num_rows())
        .find(|&i| text("stat", i) == "implied_move")
        .expect("an implied_move row");
    let price = rows.column_by_name("price").unwrap();
    let price = price.as_any().downcast_ref::<Decimal128Array>().unwrap();
    let price: rust_decimal::Decimal = price.value_as_string(at).parse().unwrap();
    assert_eq!(price.round_dp(4).to_string(), "0.0608");
    assert_eq!(text("provider", at), "fake");
}

/// `get/chains` on the fake's month-out expiry (`dte=30`: the default window
/// also holds its 15th-of-next-month one, the same date on a few days a
/// year) centred on spot keeps the three strikes nearest 101.15, each at the
/// fake's premium: the 101 call is 3.15 (0.15 in the money, 3.00 of time
/// value) either side of its nickel, the 100 put 2.80.
///
/// The put vertical short 101 long 99 nets 3.00 - 2.60 = 0.40 a share: a
/// credit of $40 that is also its best case, its worst the $2.00 width less
/// it, and it breaks even at 101 less the credit. The presets lie at the strike
/// nearest spot, the finder's straddle at the sum of the 101 call and put, the
/// surface at spot 101.15.
#[test]
fn every_options_read_is_laid_on_the_fakes_chain() {
    let kernel = boot();
    let chain = chains(&kernel, "&strikes=3&dte=30");
    assert_eq!(chain.spot, "101.15");
    assert_eq!(chain.rows.len(), 6, "{:?}", chain.rows);
    assert_eq!(chain.quote('C', 101), ("3.1", "3.2"));
    assert_eq!(chain.quote('P', 100), ("2.75", "2.85"));

    let chain = chains(&kernel, "&strikes=3");
    let legs = format!(
        "{},{}",
        chain.leg("sell", 'P', 101),
        chain.leg("buy", 'P', 99)
    );
    let body = read(
        &kernel,
        &format!("/read/options/payoff?symbols=spread:{legs}"),
    );
    assert_eq!(body["provider"], "fake", "{body}");
    assert_eq!(body["spot"], "101.15", "{body}");
    assert_eq!(body["net"], "-0.4", "{body}");
    let payoff = &body["payoff"];
    assert_eq!(payoff["max_gain"], "40", "{body}");
    assert_eq!(payoff["max_loss"], "160", "{body}");
    assert_eq!(payoff["breakevens"][0], "100.6", "{body}");
    let at = |price: &str| {
        let vertex = payoff["vertices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v[0] == price);
        vertex.unwrap_or_else(|| panic!("no vertex at {price}: {body}"))[1].clone()
    };
    assert_eq!(at("101"), "40", "{body}");
    assert_eq!(at("99"), "-160", "{body}");

    let presets = read(&kernel, &format!("/read/options/presets?{FAKE}"));
    assert_eq!(presets["spot"], "101.15", "{presets}");
    let put_spread = presets["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "bull_put_spread")
        .unwrap();
    assert_eq!(put_spread["net"], "-0.4", "{put_spread}");
    let strikes: Vec<_> = put_spread["legs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let item = l["instrument"].as_str().expect("a leg's item");
            item[item.len() - 9..].to_string()
        })
        .collect();
    assert_eq!(strikes, ["P00101000", "P00099000"], "{put_spread}");

    let found = read(
        &kernel,
        &format!("/read/options/finder?{FAKE}&period=next_30_days&types=long_straddle&limit=200"),
    );
    let straddle = found["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["formula"] == serde_json::json!(["101P", "101C"]))
        .expect("a 101 straddle");
    assert_eq!(straddle["bid"], "6.05", "{straddle}");
    assert_eq!(straddle["ask"], "6.25", "{straddle}");

    let surface = read(&kernel, &format!("/read/options/surface?{FAKE}"));
    assert_eq!(surface["spot"], "101.15", "{surface}");
    let volume = surface["volume"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["strike"] == "101")
        .unwrap();
    assert_eq!(
        (volume["calls"].as_u64(), volume["puts"].as_u64()),
        (Some(100), Some(100))
    );
    assert!(
        surface["smiles"][0]["points"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p[0] == "101"),
        "{surface}"
    );
}
