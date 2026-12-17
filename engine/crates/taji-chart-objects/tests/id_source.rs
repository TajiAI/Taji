//! ObjectId + ChartObjectSource serde + invariants.

use taji_chart_objects::{ChartObjectSource, DeskId, ObjectId, ObjectOwner, TurnId};

#[test]
fn object_id_v7_is_time_ordered() {
    // Two consecutive ObjectId::new() calls must produce strictly-increasing IDs
    // because UUID v7 embeds a ms-precision timestamp in the most-significant bits.
    //
    // We do NOT use tokio::time::pause + advance here — that controls tokio's
    // simulated clock, but ids::mint reads the OS wall clock (unpinned), which
    // is unaffected by tokio time-skipping. A tight sequential
    // loop is the most reliable test: at minimum, the per-millisecond monotonic
    // counter advances; at typical resolution, the wall ms differs.
    let mut prev = ObjectId::new();
    for _ in 0..1000 {
        let next = ObjectId::new();
        assert!(
            next > prev,
            "ObjectId::new() must be strictly increasing (v7 time-ordered)"
        );
        prev = next;
    }
}

#[test]
fn object_id_from_uuid_preserves_identity() {
    let u = taji_types::ids::mint("test");
    let id = ObjectId::from_uuid(u);
    assert_eq!(id.0, u);
}

#[test]
fn source_user_roundtrip_json() {
    let src = ChartObjectSource {
        owner: ObjectOwner::User,
        desk_id: DeskId(taji_types::ids::mint("desk")),
        model: None,
        turn_id: None,
    };
    let json = serde_json::to_string(&src).expect("serialize");
    // User source has no agent fields — assert they were skipped on the wire
    assert!(
        !json.contains("model"),
        "User source must skip model (got: {json})"
    );
    assert!(
        !json.contains("turn_id"),
        "User source must skip turn_id (got: {json})"
    );
    let back: ChartObjectSource = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(src, back);
}

#[test]
fn source_agent_full_roundtrip_json() {
    let src = ChartObjectSource {
        owner: ObjectOwner::Agent,
        desk_id: DeskId(taji_types::ids::mint("desk")),
        model: Some("claude-opus-4-7".to_string()),
        turn_id: Some(TurnId(taji_types::ids::mint("turn"))),
    };
    let json = serde_json::to_string(&src).expect("serialize");
    assert!(json.contains("desk_id"));
    assert!(json.contains("model"));
    assert!(json.contains("turn_id"));
    assert!(json.contains("claude-opus-4-7"));
    let back: ChartObjectSource = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(src, back);
}

#[test]
fn object_owner_serde_snake_case() {
    // enum ObjectOwner { User, Agent, Builtin }
    // Wire shape uses snake_case via #[serde(rename_all = "snake_case")]
    assert_eq!(
        serde_json::to_string(&ObjectOwner::User).unwrap(),
        r#""user""#
    );
    assert_eq!(
        serde_json::to_string(&ObjectOwner::Agent).unwrap(),
        r#""agent""#
    );
    assert_eq!(
        serde_json::to_string(&ObjectOwner::Builtin).unwrap(),
        r#""builtin""#
    );

    let back: ObjectOwner = serde_json::from_str(r#""builtin""#).unwrap();
    assert_eq!(back, ObjectOwner::Builtin);
}
