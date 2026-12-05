//! The account's custom position groups, off the `positiongroups` stream, and their edits.
//!
//! Read, as SIM answered 2026-12-02 (`tests/fixtures/positiongroups/custom_vertical.ndjson`,
//! shaped as it, account masked and figures made up): one payload frame `{Positions, Groups}`, then `{"StreamStatus":"EndSnapshot"}`.
//! `Groups[]` carries `GroupID` and the members as `Positions[]`, each a position object with a
//! signed `Quantity`; the top-level `Positions` are the ungrouped holdings.
//!
//! Write, as SIM answered 2026-12-02 (`tests/fixtures/positiongroups/writes.json`, ids and strikes made up): each edit is
//! one request under `/v3/brokerage/positiongroups/groups` carrying `AccountID`; quantities are
//! signed integers and a member is named by the `PositionID` one fresh snapshot resolves. Create,
//! merge and update answer `{AccountID, GroupID}`, split `{AccountID, Groups[{GroupID, Positions}]}`,
//! delete echoes its `GroupID`.

use std::collections::BTreeMap;

use rust_decimal::prelude::ToPrimitive;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::{GroupEdit, Member, Membership};

use crate::brokerage_stream::{self as ts_stream, SnapshotPhase};
use crate::error::{Result, TsError};
use crate::http::TsClient;

/// One snapshot frame: the groups and every `PositionID` the frame names, by the member's
/// `instrument_id` (the row's `Symbol`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Frame {
    pub(crate) groups: Vec<Membership>,
    pub(crate) position_ids: BTreeMap<String, String>,
}

/// Every group the account holds and the `PositionID` of each instrument it names, one dial of the
/// custom stream driven to its end-of-snapshot marker and dropped.
async fn read_frames(client: &TsClient, account: &str) -> Result<Frame> {
    let url = ts_stream::position_groups_stream_url(client, account)?;
    let resp = client.get_stream(&url).await?;
    let (snapshot, _live) = SnapshotPhase::groups(resp, ts_stream::SUGGESTED_READ_DEADLINE)
        .snapshot()
        .await?;
    let mut all = Frame::default();
    for frame in snapshot.into_items() {
        all.groups.extend(frame.groups);
        all.position_ids.extend(frame.position_ids);
    }
    Ok(all)
}

/// Every group the account holds.
///
/// # Errors
///
/// An unbuildable URL, a refused or failed dial, a frame the decode refuses, an error frame or a
/// response that ends before the marker.
pub async fn read_groups(client: &TsClient, account: &str) -> Result<Vec<Membership>> {
    Ok(read_frames(client, account).await?.groups)
}

/// One snapshot frame's groups. A group the venue marks `Deleted` is gone, not a group.
///
/// # Errors
///
/// [`TsError::UnrecognizedValue`] if the frame is none of the OpenAPI's `Groups`, `Positions` or
/// `Aggregates` messages, a group has no `GroupID`, a `Deleted` is not a bool, or a member is not a
/// position `orders::parse_positions` decodes.
pub(crate) fn decode_groups(frame: &Value) -> Result<Frame> {
    let mut out = Frame::default();
    let held = frame.get("Positions").and_then(Value::as_array);
    for row in held.into_iter().flatten() {
        note_position(&mut out.position_ids, row);
    }
    let Some(groups) = frame.get("Groups").and_then(Value::as_array) else {
        // A `Positions` or `Aggregates` message is documented and holds no groups.
        return if held.is_some() || frame.get("Aggregates").is_some() {
            Ok(out)
        } else {
            Err(TsError::UnrecognizedValue(
                "position group frame is none of Groups, Positions or Aggregates".into(),
            ))
        };
    };
    for group in groups {
        match group.get("Deleted") {
            None | Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) => continue,
            Some(other) => {
                return Err(TsError::UnrecognizedValue(format!(
                    "position group carries a non-bool Deleted ({other})"
                )));
            }
        }
        let id = group
            .get("GroupID")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                TsError::UnrecognizedValue("position group is missing a string GroupID".into())
            })?;
        let rows = group
            .get("Positions")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                TsError::UnrecognizedValue(format!(
                    "position group {id} is missing its Positions array"
                ))
            })?;
        let mut members = Vec::with_capacity(rows.len());
        for row in rows {
            let p = ts_stream::decode_position_row(row)?;
            members.push(Member {
                instrument_id: p.instrument_id,
                qty: p.side_quantity,
            });
            note_position(&mut out.position_ids, row);
        }
        out.groups.push(Membership {
            id: id.to_string(),
            members,
        });
    }
    Ok(out)
}

/// Keeps a position object's `PositionID` under its `Symbol`; an object without both names nothing.
fn note_position(ids: &mut BTreeMap<String, String>, row: &Value) {
    if let (Some(symbol), Some(id)) = (
        row.get("Symbol").and_then(Value::as_str),
        row.get("PositionID").and_then(Value::as_str),
    ) {
        ids.insert(symbol.to_string(), id.to_string());
    }
}

const GROUPS: &str = "brokerage/positiongroups/groups";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    Post,
    Put,
    Delete,
}

/// One request an edit is: how, where, and its body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Call {
    pub(crate) verb: Verb,
    pub(crate) path: String,
    pub(crate) body: Value,
}

/// The `Positions` array for `members`, each resolved to its `PositionID` and a signed integer
/// quantity.
fn positions(members: &[Member], ids: &BTreeMap<String, String>) -> Result<Vec<Value>> {
    members
        .iter()
        .map(|m| {
            let id = ids.get(&m.instrument_id).ok_or_else(|| {
                TsError::InvalidRequest(format!("no held position {}", m.instrument_id))
            })?;
            let qty = m
                .qty
                .to_i64()
                .filter(|_| m.qty.fract().is_zero())
                .ok_or_else(|| {
                    TsError::InvalidRequest(format!(
                        "quantity {} of {} is not a whole number",
                        m.qty, m.instrument_id
                    ))
                })?;
            Ok(json!({ "PositionID": id, "Quantity": qty }))
        })
        .collect()
}

/// Whether `edit`'s request names positions, so needs a snapshot to resolve them.
fn names_positions(edit: &GroupEdit) -> bool {
    match edit {
        GroupEdit::Create { .. } | GroupEdit::Split { .. } => true,
        GroupEdit::Update { members, .. } => !members.is_empty(),
        GroupEdit::Merge { .. } => false,
    }
}

/// The request `edit` is on `account`, `ids` resolving its members.
///
/// # Errors
///
/// [`TsError::InvalidRequest`] for a member `ids` does not hold or a fractional quantity.
pub(crate) fn call(
    account: &str,
    edit: &GroupEdit,
    ids: &BTreeMap<String, String>,
) -> Result<Call> {
    let (verb, tail, body) = match edit {
        GroupEdit::Create { members } => (
            Verb::Post,
            "",
            json!({ "AccountID": account, "Positions": positions(members, ids)? }),
        ),
        GroupEdit::Update { id, members } if members.is_empty() => (
            Verb::Delete,
            "",
            json!({ "AccountID": account, "GroupID": id }),
        ),
        GroupEdit::Update { id, members } => (
            Verb::Put,
            "",
            json!({ "AccountID": account, "GroupID": id, "Positions": positions(members, ids)? }),
        ),
        GroupEdit::Split { id, parts } => {
            let groupings = parts
                .iter()
                .map(|part| Ok(json!({ "Positions": positions(part, ids)? })))
                .collect::<Result<Vec<_>>>()?;
            (
                Verb::Post,
                "/split",
                json!({ "AccountID": account, "GroupID": id, "Groupings": groupings }),
            )
        }
        GroupEdit::Merge { ids } => (
            Verb::Post,
            "/merge",
            json!({ "AccountID": account, "GroupIDs": ids }),
        ),
    };
    Ok(Call {
        verb,
        path: format!("{GROUPS}{tail}"),
        body,
    })
}

/// The ids `edit` left, from the venue's answer. An update with no members is a delete and leaves
/// none.
///
/// # Errors
///
/// [`TsError::UnrecognizedValue`] for an answer without the id or `Groups` its edit answers with.
pub(crate) fn answer(edit: &GroupEdit, v: &Value) -> Result<Vec<String>> {
    let id = |v: &Value| {
        v.get("GroupID")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| TsError::UnrecognizedValue("group answer has no string GroupID".into()))
    };
    match edit {
        GroupEdit::Update { members, .. } if members.is_empty() => Ok(vec![]),
        GroupEdit::Split { .. } => v
            .get("Groups")
            .and_then(Value::as_array)
            .ok_or_else(|| TsError::UnrecognizedValue("split answer has no Groups array".into()))?
            .iter()
            .map(id)
            .collect(),
        _ => Ok(vec![id(v)?]),
    }
}

/// Applies `edit` to `account`'s groups and answers the ids it left. A member's `PositionID` comes
/// from one fresh snapshot; one send, never retried.
///
/// # Errors
///
/// The snapshot's, the request's (see [`call`]), the send's, or the answer's (see [`answer`]).
pub async fn regroup(client: &TsClient, account: &str, edit: &GroupEdit) -> Result<Vec<String>> {
    let ids = if names_positions(edit) {
        read_frames(client, account).await?.position_ids
    } else {
        BTreeMap::new()
    };
    let call = call(account, edit, &ids)?;
    let url = client.v3_url(&call.path);
    let answered = match call.verb {
        Verb::Post => client.post_json(&url, &call.body).await?,
        Verb::Put => client.put_json(&url, &call.body).await?,
        Verb::Delete => client.delete_json_body(&url, &call.body).await?,
    };
    answer(edit, &answered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::TokenStore;
    use crate::http::Env;
    use crate::ratelimit::RateLimits;
    use std::sync::Arc;
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TAPE: &str = include_str!("../tests/fixtures/positiongroups/custom_vertical.ndjson");

    fn frame(n: usize) -> Value {
        serde_json::from_str(TAPE.lines().nth(n).unwrap()).unwrap()
    }

    fn client_at(server: &MockServer) -> TsClient {
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(std::time::Duration::from_secs(1200));
        TsClient::with_http_and_env(
            "taji-test",
            Env::Sim,
            reqwest::Client::new(),
            tokens,
            Arc::new(RateLimits::new()),
        )
        .with_test_base(server.uri())
    }

    fn member(id: &str, qty: i64) -> Member {
        Member {
            instrument_id: id.into(),
            qty: qty.into(),
        }
    }

    #[test]
    fn the_measured_vertical_is_one_group_of_two_signed_members() {
        assert_eq!(
            decode_groups(&frame(0)).unwrap().groups,
            vec![Membership {
                id: "p12".into(),
                members: vec![member("SPY 261203C700", 1), member("SPY 261203C705", -1)],
            }]
        );
    }

    #[test]
    fn a_member_spells_its_id_as_a_held_position_does() {
        let f = frame(0);
        let held =
            crate::brokerage_stream::decode_position_row(&f["Groups"][0]["Positions"][1]).unwrap();
        let got = decode_groups(&f).unwrap().groups;
        assert_eq!(got[0].members[1].instrument_id, held.instrument_id);
        assert_eq!(got[0].members[1].qty, held.side_quantity);
    }

    #[test]
    fn a_deleted_group_is_dropped() {
        let mut f = frame(0);
        f["Groups"][0]["Deleted"] = true.into();
        assert_eq!(decode_groups(&f).unwrap().groups, vec![]);
        f["Groups"][0]["Deleted"] = false.into();
        assert_eq!(decode_groups(&f).unwrap().groups.len(), 1);
        f["Groups"][0]["Deleted"] = "yes".into();
        assert!(decode_groups(&f).is_err());
    }

    #[test]
    fn a_group_without_an_id_or_a_frame_of_no_known_kind_is_refused() {
        let mut f = frame(0);
        f["Groups"][0].as_object_mut().unwrap().remove("GroupID");
        assert!(decode_groups(&f).is_err());
        assert!(decode_groups(&serde_json::json!({"Other": []})).is_err());
    }

    #[test]
    fn a_positions_only_or_aggregates_frame_holds_no_groups() {
        let mut f = frame(0);
        f.as_object_mut().unwrap().remove("Groups");
        assert_eq!(decode_groups(&f).unwrap().groups, vec![]);
        assert_eq!(
            decode_groups(&serde_json::json!({"Aggregates": []}))
                .unwrap()
                .groups,
            vec![]
        );
    }

    #[test]
    fn the_url_dials_the_custom_type_alone() {
        let server_less = TsClient::with_http_and_env(
            "taji-test",
            Env::Sim,
            reqwest::Client::new(),
            TokenStore::new(crate::test_login("tok"), reqwest::Client::new()),
            Arc::new(RateLimits::new()),
        );
        assert_eq!(
            ts_stream::position_groups_stream_url(&server_less, "SIM1234567M").unwrap(),
            "https://sim-api.tradestation.com/v3/brokerage/stream/accounts/SIM1234567M/positiongroups?grouptype=custom"
        );
        assert!(ts_stream::position_groups_stream_url(&server_less, "1?x=1").is_err());
    }

    async fn serving(body: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(
                "/v3/brokerage/stream/accounts/SIM1234567M/positiongroups",
            ))
            .and(query_param("grouptype", "custom"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn the_tape_reads_to_its_marker() {
        let server = serving(TAPE).await;
        let got = read_groups(&client_at(&server), "SIM1234567M")
            .await
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].members.len(), 2);
    }

    #[tokio::test]
    async fn a_response_that_ends_before_the_marker_is_an_error() {
        let server = serving(TAPE.lines().next().unwrap()).await;
        let e = read_groups(&client_at(&server), "SIM1234567M")
            .await
            .unwrap_err();
        assert!(
            matches!(e, TsError::StreamControl { status: None, .. }),
            "{e:?}"
        );
    }

    #[tokio::test]
    async fn a_go_away_before_the_marker_is_an_error() {
        let server = serving("{\"StreamStatus\":\"GoAway\"}\n").await;
        assert!(
            read_groups(&client_at(&server), "SIM1234567M")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn an_error_frame_before_the_marker_is_an_error() {
        let server = serving("{\"Error\":\"Forbidden\",\"Message\":\"no\"}\n").await;
        assert!(
            read_groups(&client_at(&server), "SIM1234567M")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_positions_only_frame_then_the_marker_reads_empty() {
        let mut f = frame(0);
        f.as_object_mut().unwrap().remove("Groups");
        let body = format!("{f}\n{{\"StreamStatus\":\"EndSnapshot\"}}\n");
        let server = serving(&body).await;
        assert_eq!(
            read_groups(&client_at(&server), "SIM1234567M")
                .await
                .unwrap(),
            vec![]
        );
    }

    /// The futures account's measured shape: nothing before the marker.
    #[tokio::test]
    async fn the_marker_alone_reads_empty() {
        let server = serving("{\"StreamStatus\":\"EndSnapshot\"}\n").await;
        assert_eq!(
            read_groups(&client_at(&server), "SIM1234567M")
                .await
                .unwrap(),
            vec![]
        );
    }

    #[tokio::test]
    async fn an_account_with_no_groups_reads_empty() {
        let body = "{\"Positions\":[],\"Groups\":[]}\n{\"StreamStatus\":\"EndSnapshot\"}\n";
        let server = serving(body).await;
        assert_eq!(
            read_groups(&client_at(&server), "SIM1234567M")
                .await
                .unwrap(),
            vec![]
        );
    }

    const WRITES: &str = include_str!("../tests/fixtures/positiongroups/writes.json");

    /// The measured request and answer body of the write logged as `name`.
    fn measured(name: &str) -> (Value, Value) {
        let log: Vec<Value> = serde_json::from_str(WRITES).unwrap();
        let w = log.iter().find(|w| w["write"] == name).unwrap();
        (w["request"].clone(), w["answer"][1].clone())
    }

    fn held() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("SPY 261203C700".into(), "p13".into()),
            ("SPY 261203C705".into(), "p14".into()),
        ])
    }

    fn vertical(qty: i64) -> Vec<Member> {
        vec![
            member("SPY 261203C700", qty),
            member("SPY 261203C705", -qty),
        ]
    }

    type Measured = (
        &'static str,
        GroupEdit,
        Verb,
        &'static str,
        Vec<&'static str>,
    );

    fn the_five_edits() -> Vec<Measured> {
        vec![
            (
                "create signed",
                GroupEdit::Create {
                    members: vertical(2),
                },
                Verb::Post,
                "brokerage/positiongroups/groups",
                vec!["000000000000000000000005"],
            ),
            (
                "update to 1",
                GroupEdit::Update {
                    id: "000000000000000000000005".into(),
                    members: vertical(1),
                },
                Verb::Put,
                "brokerage/positiongroups/groups",
                vec!["000000000000000000000005"],
            ),
            (
                "delete",
                GroupEdit::Update {
                    id: "000000000000000000000004".into(),
                    members: vec![],
                },
                Verb::Delete,
                "brokerage/positiongroups/groups",
                vec![],
            ),
            (
                "split signed",
                GroupEdit::Split {
                    id: "000000000000000000000001".into(),
                    parts: vec![vertical(1), vertical(1)],
                },
                Verb::Post,
                "brokerage/positiongroups/groups/split",
                vec!["000000000000000000000002", "000000000000000000000003"],
            ),
            (
                "merge",
                GroupEdit::Merge {
                    ids: vec![
                        "000000000000000000000003".into(),
                        "000000000000000000000002".into(),
                    ],
                },
                Verb::Post,
                "brokerage/positiongroups/groups/merge",
                vec!["000000000000000000000004"],
            ),
        ]
    }

    #[test]
    fn each_edit_builds_the_measured_request_and_reads_the_measured_answer() {
        for (name, edit, verb, path, ids) in the_five_edits() {
            let (request, answered) = measured(name);
            let c = call("<ACCT>", &edit, &held()).unwrap();
            assert_eq!(
                (c.verb, c.path.as_str(), &c.body),
                (verb, path, &request),
                "{name}"
            );
            assert_eq!(answer(&edit, &answered).unwrap(), ids, "{name}");
        }
    }

    #[test]
    fn a_member_no_snapshot_row_names_or_a_fractional_quantity_is_refused_unsent() {
        let create = |members| call("A", &GroupEdit::Create { members }, &held());
        assert!(create(vec![member("SPY 261203C999", 1)]).is_err());
        let half = Member {
            instrument_id: "SPY 261203C700".into(),
            qty: "0.5".parse().unwrap(),
        };
        assert!(create(vec![half]).is_err());
    }

    #[test]
    fn an_answer_missing_its_id_is_refused() {
        let merge = GroupEdit::Merge { ids: vec![] };
        assert!(answer(&merge, &serde_json::json!({})).is_err());
        let split = GroupEdit::Split {
            id: "g".into(),
            parts: vec![],
        };
        assert!(answer(&split, &serde_json::json!({"GroupID": "g"})).is_err());
    }

    #[test]
    fn the_snapshot_keeps_every_position_id_beside_its_symbol() {
        let ids = decode_groups(&frame(0)).unwrap().position_ids;
        assert_eq!(ids["SPY 261203C700"], "p13");
        assert_eq!(ids["SPY 261203C705"], "p14");
        assert_eq!(ids["AAA"], "p1");
    }

    /// The edit sent against a mock that serves the tape and the one write, matched on method, path
    /// and the measured body, answering the measured answer.
    async fn regrouped(name: &str, edit: &GroupEdit) -> Result<Vec<String>> {
        let (mut request, answered) = measured(name);
        request["AccountID"] = "SIM1234567M".into();
        let server = serving(TAPE).await;
        let c = call("SIM1234567M", edit, &held()).unwrap();
        let verb = match c.verb {
            Verb::Post => "POST",
            Verb::Put => "PUT",
            Verb::Delete => "DELETE",
        };
        Mock::given(method(verb))
            .and(path(format!("/v3/{}", c.path)))
            .and(body_json(request))
            .respond_with(ResponseTemplate::new(200).set_body_json(answered))
            .expect(1)
            .mount(&server)
            .await;
        regroup(&client_at(&server), "SIM1234567M", edit).await
    }

    #[tokio::test]
    async fn every_edit_resolves_ids_from_a_snapshot_and_sends_once() {
        for (name, edit, _, _, ids) in the_five_edits() {
            assert_eq!(regrouped(name, &edit).await.unwrap(), ids, "{name}");
        }
    }

    #[tokio::test]
    async fn a_refused_write_is_an_error() {
        let server = serving(TAPE).await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"Error": "BadRequest", "Message": "no"})),
            )
            .mount(&server)
            .await;
        let edit = GroupEdit::Create {
            members: vertical(1),
        };
        assert!(
            regroup(&client_at(&server), "SIM1234567M", &edit)
                .await
                .is_err()
        );
    }
}
