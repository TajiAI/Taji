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
fn a_source_round_trips_and_names_a_model_and_a_turn_only_where_it_has_them() {
    for (case, src, by_agent) in [
        (
            "a user's",
            ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(taji_types::ids::mint("desk")),
                model: None,
                turn_id: None,
            },
            false,
        ),
        (
            "an agent's",
            ChartObjectSource {
                owner: ObjectOwner::Agent,
                desk_id: DeskId(taji_types::ids::mint("desk")),
                model: Some("claude-opus-4-7".to_string()),
                turn_id: Some(TurnId(taji_types::ids::mint("turn"))),
            },
            true,
        ),
    ] {
        let json = serde_json::to_string(&src).expect("serialize");
        assert!(json.contains("desk_id"), "{case}: {json}");
        for word in ["model", "turn_id", "claude-opus-4-7"] {
            assert_eq!(json.contains(word), by_agent, "{case}: {word} in {json}");
        }
        let back: ChartObjectSource = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(src, back, "{case}");
    }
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
