//! A bracket plan over a staged market entry: drafted, given a runner stop,
//! armed with the draft's rev, and disarmed. Its legs rest with the sim
//! supervised, so `trading/exits` stays empty (the fake's one print, at its
//! last, crosses no leg).

use serde_json::json;

use super::boot;

pub const COVERS: &[(&str, fn())] = &[
    ("trading/{account}/plans/draft", bracket),
    ("trading/{account}/plans/legs/create", bracket),
];

const PLANS: &str = "/read/trading/taji_sim/plans";

#[test]
fn bracket() {
    let kernel = boot();
    let (code, staged) = kernel.post(
        "/verb/trading/taji_sim/draft/stage",
        &json!({
            "symbol": "equity:FAKE", "side": "buy", "price": "101.15", "spot": "101.15",
            "qty": "2", "order_type": "market", "tif": "GTC",
            "pairs": [{"take": "110", "stop": "95"}],
        }),
    );
    assert_eq!(code, 200, "{staged}");
    let symbol = json!({"symbol": "equity:FAKE"});
    let (code, said) = kernel.post("/verb/trading/taji_sim/plans/draft", &symbol);
    assert_eq!(code, 200, "{said}");
    let plans = kernel.read(PLANS);
    assert_eq!(plans[0]["anchor"]["kind"], "order", "{plans}");
    assert_eq!(plans[0]["tranches"].as_array().unwrap().len(), 1, "{plans}");

    // A stop beside the pair is a runner: the two shares split over two tranches.
    let (code, said) = kernel.post(
        "/verb/trading/taji_sim/plans/legs/create",
        &json!({"symbol": "equity:FAKE", "stop": "90"}),
    );
    assert_eq!(code, 200, "{said}");
    let plans = kernel.read(PLANS);
    let tranches = plans[0]["tranches"].as_array().unwrap();
    assert_eq!(tranches.len(), 2, "{plans}");
    assert_eq!(tranches[1]["id"], "run", "{plans}");
    assert_eq!(tranches[1]["stop"], "90", "{plans}");

    let (code, said) = kernel.post(
        "/verb/trading/taji_sim/plans/arm",
        &json!({"symbol": "equity:FAKE", "rev": staged["rev"], "plan_rev": plans[0]["rev"]}),
    );
    assert_eq!(code, 202, "{said}");
    kernel.until(PLANS, |plans| plans[0]["armed"] == true);
    let fills = kernel.until("/read/trading/taji_sim/fills", |fills| {
        fills.as_array().is_some_and(|rows| !rows.is_empty())
    });
    assert_eq!(fills[0]["qty"], "2", "{fills}");
    assert_eq!(fills[0]["price"], "101.15", "{fills}");

    let (code, said) = kernel.post("/verb/trading/taji_sim/plans/disarm", &symbol);
    assert_eq!(code, 202, "{said}");
    // The entry has executed, so the disarmed plan has nothing left to hold.
    kernel.until(PLANS, |plans| plans == &json!([]));
}
