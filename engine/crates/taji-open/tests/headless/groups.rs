//! The position-group routes on `taji_sim`, read back off `groups`. The
//! headless sim holds only `FAKE` shares: the fake quotes `FAKE` alone, so an
//! option Market is refused and a resting option or spread never fills, and a
//! group needs two distinct held members. Every edit is therefore driven to
//! the kernel's refusal, and the account's groups are read unchanged after.

use serde_json::{Value, json};

use super::boot;
use super::kernel::Kernel;

pub const COVERS: &[(&str, fn())] = &[
    ("/read/trading/taji_sim/groups", refused),
    ("trading/{account}/groups/create", refused),
    ("trading/{account}/groups/update", refused),
    ("trading/{account}/groups/split", refused),
    ("trading/{account}/groups/merge", refused),
];

const GROUPS: &str = "/read/trading/taji_sim/groups";
const CALL: &str = "option:FAKE261218C00100000";

impl Kernel {
    /// `groups/<verb>` posted: its status and refusal word.
    fn regroup(&self, verb: &str, body: &Value) -> (u16, String) {
        let (code, said) = self.post(&format!("/verb/trading/taji_sim/groups/{verb}"), body);
        (code, said["error"].as_str().unwrap_or("").to_string())
    }
}

fn member(item: &str, qty: &str) -> Value {
    json!({"item": item, "qty": qty})
}

/// Four held shares read as ungrouped; each edit the kernel's rules refuse
/// answers its word, and the read stays as it was.
#[test]
fn refused() {
    let kernel = boot();
    kernel.market("buy", "4");
    kernel.position("4");
    let held = json!({"groups": [], "ungrouped": [member("equity:FAKE", "4")]});
    assert_eq!(kernel.read(GROUPS), held);

    let fake = |qty| member("equity:FAKE", qty);
    let call = member(CALL, "1");
    let refusals = [
        // A group of one member.
        ("create", json!({"members": [fake("2")]}), 400, "bad_ask"),
        // A fractional quantity.
        (
            "create",
            json!({"members": [fake("0.5"), call.clone()]}),
            400,
            "bad_ask",
        ),
        // One member twice.
        (
            "create",
            json!({"members": [fake("1"), fake("1")]}),
            409,
            "declined",
        ),
        // An option the account does not hold.
        (
            "create",
            json!({"members": [fake("2"), call.clone()]}),
            409,
            "declined",
        ),
        // No group has this id.
        (
            "update",
            json!({"id": "none", "members": [fake("1"), call.clone()]}),
            404,
            "no_group",
        ),
        (
            "split",
            json!({"id": "none", "parts": [[fake("1"), call.clone()]]}),
            404,
            "no_group",
        ),
        ("merge", json!({"ids": ["none", "nor"]}), 404, "no_group"),
        // A merge of one group.
        ("merge", json!({"ids": ["none"]}), 400, "bad_ask"),
    ];
    for (verb, body, code, word) in refusals {
        assert_eq!(
            kernel.regroup(verb, &body),
            (code, word.to_string()),
            "{verb} {body}"
        );
    }
    assert_eq!(kernel.read(GROUPS), held);
}
