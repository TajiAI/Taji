//! The Desk's Symbol notes: text on a symbol, or on none
//! ("Non-symbol related notes"), newest edit first.

use crate::wire::Code;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_pane_layout::SymbolNote;

use crate::wire::{Reply, answers};

/// The Desk's Symbol notes, newest edit first.
#[derive(Serialize, JsonSchema)]
pub struct SymbolNotes<'a>(pub Vec<&'a SymbolNote>);

/// What `symbol_notes/add` answers: the new note.
#[derive(Serialize, JsonSchema)]
pub struct NewSymbolNote {
    /// The new note's id.
    pub id: String,
    /// The path of the notes it joined.
    pub node: String,
}

/// One `symbol_notes/<verb>` on a Desk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Add {
        symbol: Option<String>,
        text: String,
    },
    Edit {
        id: String,
        text: String,
    },
    Remove(String),
}

/// A symbol note added to a Desk.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolNoteDraft {
    /// An item as a watchlist row spells it (`equity:AAPL`), or `null` for a note on no symbol.
    #[serde(default)]
    pub symbol: Option<String>,
    /// The note's text; blank is 400.
    pub text: String,
}

/// An edit to an existing symbol note.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolNoteEdit {
    /// The note's id.
    pub id: String,
    /// The note's new text, made newest; blank is 400.
    pub text: String,
}

/// A symbol note to remove.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolNoteId {
    /// The note's id.
    pub id: String,
}

fn non_blank_text(text: &str) -> Result<String, Reply> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Reply::refusal(Code::BadAsk, "text is the note, not blank"));
    }
    Ok(text.to_string())
}

fn non_empty_id(id: &str) -> Result<String, Reply> {
    if id.is_empty() {
        return Err(Reply::refusal(Code::BadAsk, "id is a note's id"));
    }
    Ok(id.to_string())
}

/// The body of `symbol_notes/<verb>`; a symbol is spelled as a watchlist row's.
///
/// # Errors
/// 400 naming the field that is missing, empty or malformed.
pub fn editing(verb: &str, body: &[u8]) -> Result<Edit, Reply> {
    Ok(match verb {
        "add" => {
            let SymbolNoteDraft { symbol, text } = answers::ask(body)?;
            Edit::Add {
                symbol: symbol
                    .map(|symbol| {
                        crate::watchlist::symbol(&serde_json::json!({ "symbol": symbol }))
                            .map(|listed| listed.to_string())
                    })
                    .transpose()?,
                text: non_blank_text(&text)?,
            }
        }
        "edit" => {
            let SymbolNoteEdit { id, text } = answers::ask(body)?;
            Edit::Edit {
                id: non_empty_id(&id)?,
                text: non_blank_text(&text)?,
            }
        }
        _ => {
            let SymbolNoteId { id } = answers::ask(body)?;
            Edit::Remove(non_empty_id(&id)?)
        }
    })
}

/// `edit` on `notes` at `now` (UTC seconds); the answer for the verb, `node`
/// the notes' path.
///
/// # Errors
/// 404 an `id` the Desk holds no note for.
pub fn apply(
    notes: &mut Vec<SymbolNote>,
    node: &str,
    edit: Edit,
    now: i64,
) -> Result<Value, Reply> {
    let at = |notes: &[SymbolNote], id: &str| {
        notes
            .iter()
            .position(|note| note.id == id)
            .ok_or_else(|| Reply::refusal(Code::Note, format!("no note {id}")))
    };
    match edit {
        Edit::Add { symbol, text } => {
            let id = taji_types::ids::mint("note").to_string();
            notes.insert(
                0,
                SymbolNote {
                    id: id.clone(),
                    symbol,
                    text,
                    created_utc: now,
                    edited_utc: now,
                },
            );
            return Ok(crate::wire::to_wire(NewSymbolNote {
                id,
                node: node.to_string(),
            }));
        }
        Edit::Edit { id, text } => {
            let mut note = notes.remove(at(notes, &id)?);
            note.text = text;
            note.edited_utc = now;
            notes.insert(0, note);
        }
        Edit::Remove(id) => {
            notes.remove(at(notes, &id)?);
        }
    }
    Ok(crate::wire::Changed::at(node).into())
}

/// `symbol_notes[?symbols=]`: every note, or those on the listed symbols.
#[must_use]
pub fn node(notes: &[SymbolNote], symbols: Option<&[String]>) -> Value {
    crate::wire::to_wire(SymbolNotes(
        notes
            .iter()
            .filter(|note| {
                symbols.is_none_or(|symbols| {
                    note.symbol
                        .as_ref()
                        .is_some_and(|symbol| symbols.contains(symbol))
                })
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn status(result: Result<impl std::fmt::Debug, Reply>) -> u16 {
        result.expect_err("a refusal").status
    }

    #[test]
    fn a_body_missing_its_text_or_id_is_a_400() {
        for (verb, body) in [
            ("add", "{}"),
            ("add", r#"{"text":"  "}"#),
            ("add", r#"{"symbol":" ","text":"x"}"#),
            ("edit", r#"{"id":"a"}"#),
            ("edit", r#"{"id":"a","text":""}"#),
            ("edit", r#"{"text":"x"}"#),
            ("remove", "{}"),
        ] {
            assert_eq!(status(editing(verb, body.as_bytes())), 400, "{verb} {body}");
        }
        assert_eq!(
            editing("add", br#"{"symbol":"equity:spy","text":" up "}"#).unwrap(),
            Edit::Add {
                symbol: Some("equity:SPY".into()),
                text: "up".into()
            }
        );
    }

    #[test]
    fn notes_add_edit_and_remove_newest_edit_first() {
        let mut notes = Vec::new();
        let node = "desk/d/symbol_notes";
        let add = |notes: &mut Vec<SymbolNote>, symbol: Option<&str>, text: &str, now| {
            let edit = Edit::Add {
                symbol: symbol.map(str::to_string),
                text: text.into(),
            };
            apply(notes, node, edit, now).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let spy = add(&mut notes, Some("SPY"), "first", 10);
        let free = add(&mut notes, None, "rates", 20);
        assert_eq!(notes[0].id, free);

        let edit = Edit::Edit {
            id: spy.clone(),
            text: "second".into(),
        };
        assert_eq!(
            apply(&mut notes, node, edit, 30).unwrap(),
            json!({ "node": node })
        );
        assert_eq!(
            (notes[0].id.as_str(), notes[0].text.as_str()),
            (spy.as_str(), "second")
        );
        assert_eq!((notes[0].created_utc, notes[0].edited_utc), (10, 30));
        assert_eq!(node_of(&notes, Some("SPY")), std::slice::from_ref(&spy));
        assert_eq!(node_of(&notes, None), [spy.clone(), free.clone()]);

        let lost = || Edit::Remove("lost".into());
        assert_eq!(status(apply(&mut notes, node, lost(), 40)), 404);
        let lost = Edit::Edit {
            id: "lost".into(),
            text: "x".into(),
        };
        assert_eq!(status(apply(&mut notes, node, lost, 40)), 404);
        apply(&mut notes, node, Edit::Remove(spy), 40).unwrap();
        assert_eq!(node_of(&notes, None), [free]);
    }

    fn node_of(notes: &[SymbolNote], symbol: Option<&str>) -> Vec<String> {
        let symbols = symbol.map(|one| vec![one.to_string()]);
        node(notes, symbols.as_deref())
            .as_array()
            .unwrap()
            .iter()
            .map(|note| note["id"].as_str().unwrap().to_string())
            .collect()
    }
}
