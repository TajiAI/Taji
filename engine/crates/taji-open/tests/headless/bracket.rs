//! A bracket plan over a staged market entry: drafted, given a runner stop,
//! armed with the draft's rev, and disarmed. The sim holds no pair on an
//! entry, so once the entry fills its nearest pair seats as an OCO over the
//! shares and the plan is over the position (the fake's one print, at its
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
    // The legs seat after the anchor moves: wait for TP1's seat too.
    let plans = kernel.until(PLANS, |plans| {
        plans[0]["anchor"] == json!({"kind": "position", "qty": "2"})
            && plans[0]["legs"].as_array().is_some_and(|legs| {
                legs.iter()
                    .any(|leg| leg["label"] == "TP1" && leg["seat"].is_string())
            })
    });
    assert_eq!(plans[0]["armed"], true, "{plans}");
    let legs = plans[0]["legs"].as_array().unwrap();
    let tp1 = legs.iter().find(|leg| leg["label"] == "TP1").expect("TP1");
    assert_eq!(tp1["state"], "WORKING", "{plans}");
    assert!(tp1["seat"].is_string(), "{plans}");

    let (code, said) = kernel.post("/verb/trading/taji_sim/plans/disarm", &symbol);
    assert_eq!(code, 202, "{said}");
    // The seat is cancelled and the plan stays over the shares, unarmed.
    kernel.until(PLANS, |plans| {
        plans[0]["armed"] == false && plans[0]["anchor"]["kind"] == "position"
    });
}
