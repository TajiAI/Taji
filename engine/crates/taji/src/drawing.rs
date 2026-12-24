//! A view drawn while Claude writes it. Claude Code's adapter sends each raw
//! event of its stream (`_claude/sdkMessage`, asked for in `session/new`), so
//! the input of a running `mcp__taji__call` is read as it is written. For a
//! `verb/desk/<id>/layout/add_pane` of a provisional `taji.view`, [`Drawing`]
//! gives the ACP `tool_call_update` whose `rawInput` holds the props so far,
//! cut after the last whole part of a `children` list and passed by
//! [`check`]. The finished call is the act: this only draws it early, and one
//! given up as it is written (a question taken into the turn, a stream that
//! starts over) is said `failed`, which the adapter says only as the turn ends.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::stock_panes::{VIEW, check};

/// Claude Code's name for Taji's `call` tool.
const CALL: &str = "mcp__taji__call";

/// The calls a chat's agent is writing that may yet add a view, by content block index.
#[derive(Default)]
pub struct Drawing {
    blocks: HashMap<u64, Block>,
}

/// One call's input as written so far, and where its scan stands.
#[derive(Default)]
struct Block {
    /// The call's id, ACP's `toolCallId`.
    id: String,
    text: String,
    /// Where the string being written opened.
    string: Option<usize>,
    escaped: bool,
    /// The containers not yet closed, outermost first.
    open: Vec<Open>,
    /// The props last given.
    sent: Option<Value>,
}

struct Open {
    close: char,
    /// The key of the member being written, an object's alone.
    key: Option<String>,
}

/// The call's route or kind is whole and no view's.
struct Another;

impl Drawing {
    /// The update to send once `event`, a raw event of the agent's stream, is read.
    pub fn heard(&mut self, event: &Value) -> Option<Value> {
        match event["type"].as_str()? {
            "message_start" => {
                return (self.blocks.drain())
                    .find(|(_, block)| block.sent.is_some())
                    .map(|(_, block)| {
                        json!({
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": block.id,
                            "status": "failed",
                        })
                    });
            }
            "content_block_start" => {
                let block = &event["content_block"];
                if block["type"] == "tool_use" && block["name"] == CALL {
                    let id = block["id"].as_str()?.to_owned();
                    let block = Block {
                        id,
                        ..Block::default()
                    };
                    self.blocks.insert(event["index"].as_u64()?, block);
                }
            }
            "content_block_delta" => {
                let index = event["index"].as_u64()?;
                let block = self.blocks.get_mut(&index)?;
                match block.grow(event["delta"]["partial_json"].as_str()?) {
                    Ok(cut) => return block.view(&cut?),
                    Err(Another) => {
                        self.blocks.remove(&index);
                    }
                }
            }
            "content_block_stop" => {
                let mut block = self.blocks.remove(&event["index"].as_u64()?)?;
                let whole = std::mem::take(&mut block.text);
                return block.view(&whole);
            }
            _ => {}
        }
        None
    }
}

impl Block {
    /// `piece` appended and it alone scanned: the input closed after the last whole part of a
    /// `children` list that `piece` ends.
    fn grow(&mut self, piece: &str) -> Result<Option<String>, Another> {
        let from = self.text.len();
        self.text.push_str(piece);
        let mut cut = None;
        for (at, byte) in (from..).zip(piece.bytes()) {
            if let Some(start) = self.string {
                match byte {
                    _ if self.escaped => self.escaped = false,
                    b'\\' => self.escaped = true,
                    b'"' => {
                        self.string = None;
                        self.said(start, at)?;
                    }
                    _ => {}
                }
                continue;
            }
            match byte {
                b'"' => self.string = Some(at),
                b'{' | b'[' => self.open.push(Open {
                    close: if byte == b'{' { '}' } else { ']' },
                    key: None,
                }),
                b'}' | b']' => {
                    self.open.pop();
                    if let [.., parent, list] = self.open.as_slice()
                        && byte == b'}'
                        && list.close == ']'
                        && parent.key.as_deref() == Some("children")
                    {
                        let closes: String =
                            self.open.iter().rev().map(|open| open.close).collect();
                        cut = Some((at + 1, closes));
                    }
                }
                b',' => {
                    if let Some(open) = self.open.last_mut() {
                        open.key = None;
                    }
                }
                _ => {}
            }
        }
        Ok(cut.map(|(end, closes)| format!("{}{closes}", &self.text[..end])))
    }

    /// The string between the quotes at `start` and `end` is whole: a member's key, or a value,
    /// which as the route or the kind says whether the call may still add a view.
    fn said(&mut self, start: usize, end: usize) -> Result<(), Another> {
        let Some(open) = self.open.last_mut().filter(|open| open.close == '}') else {
            return Ok(());
        };
        if open.key.is_none() {
            open.key = Some(self.text[start + 1..end].to_owned());
            return Ok(());
        }
        let path: Vec<&str> = (self.open.iter())
            .filter_map(|open| open.key.as_deref())
            .collect();
        let value = || serde_json::from_str::<String>(&self.text[start..=end]).unwrap_or_default();
        let may = match path.as_slice() {
            ["route"] => adds_pane(&value()),
            ["body", "kind"] => value() == VIEW,
            _ => true,
        };
        if may { Ok(()) } else { Err(Another) }
    }

    /// The update of the view `input` adds, when it is one [`check`] takes and not the last given.
    fn view(&mut self, input: &str) -> Option<Value> {
        let input: Value = serde_json::from_str(input).ok()?;
        let (route, body) = (input["route"].as_str()?, &input["body"]);
        let props = &body["props"];
        let new = adds_pane(route)
            && body["kind"] == VIEW
            && body["provisional"] == true
            && props.is_object()
            && self.sent.as_ref() != Some(props)
            && check(VIEW, props).is_ok();
        new.then(|| {
            self.sent = Some(props.clone());
            json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": self.id,
                "rawInput": {
                    "route": route,
                    "body": { "kind": VIEW, "provisional": true, "props": props },
                },
            })
        })
    }
}

/// Whether `route` is `verb/desk/<id>/layout/add_pane`.
fn adds_pane(route: &str) -> bool {
    (route.strip_prefix('/').unwrap_or(route))
        .strip_prefix("verb/desk/")
        .and_then(|rest| rest.strip_suffix("/layout/add_pane"))
        .is_some_and(|desk| !desk.is_empty() && !desk.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTE: &str = "verb/desk/d1/layout/add_pane";

    /// A call as Claude writes one: strings that hold braces, brackets, escaped quotes and a
    /// backslash at their end, a nested card, a `repeat`, an action after its card's children, and a
    /// sentence and candles whose figures follow what they are in.
    const WRITTEN: &str = r#"{"route": "verb/desk/d1/layout/add_pane", "body": {"kind": "taji.view", "provisional": true, "props": {"title": "Größe {of} \"SPY\"", "params": {"days": {"type": "number", "default": 7, "min": 0, "max": 30}, "sym": {"type": "symbol", "default": "equity:SPY"}}, "root": {"type": "stack", "children": [{"type": "slider", "param": "days", "label": "}]}, \"children\": [{"}, {"type": "card", "title": "Path \\", "children": [{"type": "stat", "label": "Last", "value": {"product": "quotes", "words": {"symbols": "equity:SPY"}, "column": "last"}}, {"type": "tick", "value": {"product": "quotes", "column": "bid"}}], "action": {"type": "ask_draft", "text": "Why [this]?"}}, {"type": "repeat", "source": {"product": "movers", "words": {"n": "$days"}}, "template": {"type": "section", "title": "Row", "children": [{"type": "tick", "value": {"column": "last"}}]}}, {"type": "text", "text": "$sym is at {last}, {chg} on the day.", "figures": {"last": {"value": {"product": "quotes", "words": {"symbols": "$sym"}, "column": "last"}}, "chg": {"value": {"product": "quotes", "words": {"symbols": "$sym"}, "column": "change_pct"}, "format": "percent"}}}, {"type": "candles", "source": {"product": "bars", "words": {"symbols": "$sym"}}, "levels": [{"label": "High", "tone": "up", "value": {"product": "details", "words": {"symbols": "$sym"}, "column": "high_52w"}}, {"label": "Low", "tone": "down", "value": {"product": "details", "words": {"symbols": "$sym"}, "column": "low_52w"}}]}, {"type": "section", "title": "End", "children": []}]}}}}"#;

    fn start(name: &str) -> Value {
        json!({ "type": "content_block_start", "index": 1,
            "content_block": { "type": "tool_use", "id": "toolu_1", "name": name, "input": {} } })
    }

    fn delta(piece: &str) -> Value {
        json!({ "type": "content_block_delta", "index": 1,
            "delta": { "type": "input_json_delta", "partial_json": piece } })
    }

    fn stop() -> Value {
        json!({ "type": "content_block_stop", "index": 1 })
    }

    /// The updates of a call written `text`, `size` characters a delta.
    fn updates(text: &str, size: usize) -> Vec<Value> {
        let mut drawing = Drawing::default();
        let chars: Vec<char> = text.chars().collect();
        let deltas = (chars.chunks(size)).map(|piece| delta(&piece.iter().collect::<String>()));
        (std::iter::once(start(CALL)).chain(deltas))
            .chain([stop()])
            .filter_map(|event| drawing.heard(&event))
            .collect()
    }

    /// [`updates`]' props.
    fn drawn(text: &str, size: usize) -> Vec<Value> {
        (updates(text, size).iter())
            .map(|update| update["rawInput"]["body"]["props"].clone())
            .collect()
    }

    fn props_of(text: &str) -> Value {
        serde_json::from_str::<Value>(text).unwrap()["body"]["props"].clone()
    }

    const PROVISIONAL: &str = r#""provisional":true,"#;

    /// A call in the order Claude writes one: as text, since `json!` sorts its keys.
    fn call(route: &str, kind: &str, provisional: &str, props: &str) -> String {
        format!(r#"{{"route":"{route}","body":{{"kind":"{kind}",{provisional}"props":{props}}}}}"#)
    }

    /// Props of two parts, so a cut stands before their end.
    fn two(part: &str) -> String {
        format!(r#"{{"root":{{"type":"stack","children":[{part},{part}]}}}}"#)
    }

    const STAT: &str =
        r#"{"type":"stat","label":"x","value":{"product":"quotes","column":"last"}}"#;

    #[test]
    fn a_view_grows_a_whole_part_at_a_time_however_its_input_is_split() {
        let whole = props_of(WRITTEN);
        let by_one = drawn(WRITTEN, 1);
        // The slider, the card with its first figure, its second, its action, the repeat, the sentence, the candles, the last section.
        let parts: Vec<(usize, usize)> = (by_one.iter())
            .map(|props| {
                let children = props["root"]["children"].as_array().unwrap();
                (
                    children.len(),
                    children
                        .get(1)
                        .map_or(0, |card| card["children"].as_array().unwrap().len()),
                )
            })
            .collect();
        assert_eq!(
            parts,
            [
                (1, 0),
                (2, 1),
                (2, 2),
                (2, 2),
                (3, 2),
                (4, 2),
                (5, 2),
                (6, 2)
            ]
        );
        assert_eq!(by_one[0]["title"], "Größe {of} \"SPY\"");
        assert!(by_one[2]["root"]["children"][1].get("action").is_none());
        for (i, props) in by_one.iter().enumerate() {
            assert_eq!(check(VIEW, props), Ok(()), "{props}");
            assert!(!by_one[..i].contains(props), "repeated: {props}");
            for part in [3, 4] {
                let part = |props: &Value| props["root"]["children"][part].clone();
                assert!(
                    part(props).is_null() || part(props) == part(&whole),
                    "half a part: {props}"
                );
            }
        }
        assert_eq!(by_one.last(), Some(&whole));
        for size in [2, 7, 40, 200, WRITTEN.len()] {
            let split = drawn(WRITTEN, size);
            let mut rest = by_one.iter();
            assert!(
                split.iter().all(|props| rest.any(|one| one == props)),
                "{size}: the same props in the same order"
            );
            assert_eq!(split.last(), Some(&whole), "{size}");
        }
    }

    #[test]
    fn an_update_is_the_calls_own_input_so_far() {
        let update = updates(WRITTEN, 1).remove(0);
        let props = update["rawInput"]["body"]["props"].clone();
        assert_eq!(
            update,
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "toolu_1",
                "rawInput": { "route": ROUTE, "body": { "kind": "taji.view", "provisional": true, "props": props } } })
        );
    }

    #[test]
    fn punctuation_inside_a_string_cuts_nothing() {
        let label = r#"a \"}]}\" {\"children\": [{}, {}], \\"#;
        let text = format!(
            r#"{{"route": "{ROUTE}", "body": {{"kind": "taji.view", "provisional": true, "props": {{"root": {{"type": "stack", "children": [{{"type": "stat", "label": "{label}", "value": {{"product": "quotes", "column": "last"}}}}, {{"type": "section", "title": "{label}", "children": []}}]}}}}}}}}"#
        );
        let drawn = drawn(&text, 1);
        assert_eq!(drawn.len(), 2, "{drawn:?}");
        assert_eq!(
            drawn[0]["root"]["children"][0]["label"],
            r#"a "}]}" {"children": [{}, {}], \"#
        );
        assert_eq!(drawn[1], props_of(&text));
    }

    #[test]
    fn params_written_after_the_root_that_reads_them_hold_the_view_until_they_stand() {
        let text = format!(
            r#"{{"route": "{ROUTE}", "body": {{"kind": "taji.view", "provisional": true, "props": {{"root": {{"type": "stack", "children": [{{"type": "table", "source": {{"product": "bars", "words": {{"symbols": "$pick"}}}}}}, {{"type": "segmented", "param": "pick"}}]}}, "params": {{"pick": {{"type": "select", "default": "equity:SPY", "options": [{{"value": "equity:SPY"}}]}}}}}}}}}}"#
        );
        assert_eq!(drawn(&text, 1), [props_of(&text)]);
    }

    #[test]
    fn a_route_written_last_holds_the_view_until_the_call_is_whole() {
        let props = two(STAT);
        let text = format!(
            r#"{{"body":{{"kind":"taji.view",{PROVISIONAL}"props":{props}}},"route":"{ROUTE}"}}"#
        );
        assert_eq!(drawn(&text, 1), [props_of(&text)]);
    }

    #[test]
    fn a_call_that_adds_no_provisional_view_draws_nothing() {
        let view = two(STAT);
        let drawing = call(ROUTE, VIEW, PROVISIONAL, &view);
        assert_eq!(drawn(&drawing, 1).len(), 2, "the view itself");
        let bad = two(r#"{"type":"nope"}"#);
        for (route, kind, provisional, props) in [
            (
                "verb/desk/d1/layout/set_props",
                VIEW,
                PROVISIONAL,
                view.as_str(),
            ),
            ("verb/desk/d1/x/layout/add_pane", VIEW, PROVISIONAL, &view),
            ("read/desk/d1/layout", VIEW, PROVISIONAL, &view),
            (ROUTE, "taji.card", PROVISIONAL, &view),
            (ROUTE, VIEW, r#""provisional":false,"#, &view),
            (ROUTE, VIEW, "", &view),
            (ROUTE, VIEW, PROVISIONAL, "null"),
            (ROUTE, VIEW, PROVISIONAL, &bad),
        ] {
            let text = call(route, kind, provisional, props);
            assert_eq!(drawn(&text, 1), [] as [Value; 0], "{text}");
            assert_eq!(drawn(&text, text.len()), [] as [Value; 0], "{text}");
        }
    }

    #[test]
    fn another_tools_input_draws_nothing() {
        for name in ["mcp__taji__commit", "mcp__other__call", "Write"] {
            let mut drawing = Drawing::default();
            for event in [start(name), delta(WRITTEN), stop()] {
                assert_eq!(drawing.heard(&event), None, "{name}");
            }
        }
    }

    #[test]
    fn a_call_is_dropped_once_its_route_or_kind_is_another() {
        for (stands, falls) in [
            (r#"{"route": "verb/desk/d1/layout/set_props"#, r#"""#),
            (
                r#"{"route": "verb/desk/d1/layout/add_pane", "body": {"kind": "taji.card"#,
                r#"""#,
            ),
        ] {
            let mut drawing = Drawing::default();
            drawing.heard(&start(CALL));
            drawing.heard(&delta(stands));
            assert_eq!(drawing.blocks.len(), 1, "{stands}");
            drawing.heard(&delta(falls));
            assert!(drawing.blocks.is_empty(), "{stands}");
        }
    }

    #[test]
    fn a_new_message_fails_the_drawn_call_left_unfinished() {
        let mut drawing = Drawing::default();
        let message = json!({ "type": "message_start", "message": {} });
        let (first, rest) = WRITTEN.split_at(WRITTEN.find(r#", {"type": "card""#).unwrap());
        drawing.heard(&start(CALL));
        assert!(drawing.heard(&delta(first)).is_some());
        assert_eq!(
            drawing.heard(&message),
            Some(
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "toolu_1", "status": "failed" })
            )
        );
        assert_eq!(drawing.heard(&delta(rest)), None);
        assert_eq!(drawing.heard(&stop()), None);
        // A call written whole is the adapter's to end, and one that drew nothing shows nothing to end.
        drawing.heard(&start(CALL));
        assert!(drawing.heard(&delta(WRITTEN)).is_some());
        drawing.heard(&stop());
        assert_eq!(drawing.heard(&message), None);
        drawing.heard(&start(CALL));
        assert_eq!(drawing.heard(&delta(r#"{"route":"#)), None);
        assert_eq!(drawing.heard(&message), None);
    }
}
