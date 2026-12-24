//! ObjectId + ChartObjectSource serde + invariants.

use taji_chart_objects::{ChartObjectSource, DeskId, ObjectId, ObjectOwner, TurnId};

/// A v7 id leads with its millisecond, and ids minted in one millisecond count up.
#[test]
fn an_object_id_is_its_uuid_and_each_new_one_is_later_than_the_last() {
    let u = taji_types::ids::mint("test");
    let id = ObjectId::from_uuid(u);
    assert_eq!(id.0, u);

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
fn a_source_round_trips_its_owner_and_names_a_model_and_a_turn_only_where_it_has_them() {
    for (owner, word, model, turn_id) in [
        (ObjectOwner::User, r#""user""#, None, None),
        (
            ObjectOwner::Agent,
            r#""agent""#,
            Some("claude-opus-4-7".to_string()),
            Some(TurnId(taji_types::ids::mint("turn"))),
        ),
        (ObjectOwner::Builtin, r#""builtin""#, None, None),
    ] {
        assert_eq!(serde_json::to_string(&owner).unwrap(), word);
        let back: ObjectOwner = serde_json::from_str(word).unwrap();
        assert_eq!(back, owner);

        let by_agent = model.is_some();
        let src = ChartObjectSource {
            owner,
            desk_id: DeskId(taji_types::ids::mint("desk")),
            model,
            turn_id,
        };
        let json = serde_json::to_string(&src).expect("serialize");
        assert!(json.contains("desk_id"), "{word}: {json}");
        for key in ["model", "turn_id", "claude-opus-4-7"] {
            assert_eq!(json.contains(key), by_agent, "{word}: {key} in {json}");
        }
        let back: ChartObjectSource = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(src, back, "{word}");
    }
}
