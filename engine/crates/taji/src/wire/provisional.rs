//! The connection's half of a drafted pane (`written::provisional`), each
//! step an in-process ask of the app as the request's scope: a draft posted
//! with `desk` opened there as an answer; `layout/keep` on its answer sent
//! as a write of its files first, checked in full, the keep refused with
//! the write's refusal; `layout/close_pane` on it followed by its dismiss.

use serde_json::{Value, json};

use super::{Reply, Request, in_process};
use crate::plugin::Registry;

/// `request` answered here where it is one of the three asks above; `None`
/// for any other, which goes on as asked (a keep its write passed among them).
pub(super) fn route(
    request: &Request,
    answer: &(dyn Fn(Request) -> Reply + Send + Sync),
    plugins: &Registry,
) -> Option<Reply> {
    if request.method != "POST" {
        return None;
    }
    let target = request.path.strip_prefix("/verb/")?;
    let body: Value = serde_json::from_slice(&request.body).ok()?;
    let ask = |method: &str, path: String, body: Value| {
        let bytes = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let mut sent = in_process(method, path, bytes, request.scope);
        (sent.chat, sent.client, sent.by) = (
            request.chat.clone(),
            request.client.clone(),
            request.by.clone(),
        );
        answer(sent).settled()
    };
    let parsed = |reply: &Reply| serde_json::from_slice::<Value>(&reply.body).unwrap_or_default();
    match target.split('/').collect::<Vec<_>>()[..] {
        ["plugins", _, "provisional"] => {
            let desk = body.get("desk")?.as_str()?.to_string();
            let drafted = answer(forwarded(request)).settled();
            if drafted.status != 200 {
                return Some(drafted);
            }
            let mut out = parsed(&drafted);
            let opened = ask(
                "POST",
                format!("/verb/desk/{desk}/layout/add_pane"),
                json!({ "kind": out["kind"], "provisional": true }),
            );
            if opened.status != 200 {
                return Some(opened);
            }
            out["pane_ids"] = parsed(&opened)["pane_ids"].clone();
            Some(Reply::of(200, &out))
        }
        ["desk", desk, "layout", verb @ ("keep" | "close_pane")]
            if crate::written::provisional::floats(plugins) =>
        {
            let pane = body.get(if verb == "keep" { "pane" } else { "pane_id" })?;
            let layout = ask("GET", format!("/read/desk/{desk}/layout"), Value::Null);
            let answers = parsed(&layout)["answers"].as_array().cloned()?;
            let kind = (answers.iter()).find(|a| &a["pane_id"] == pane)?["kind"].clone();
            let id = kind.as_str()?.split_once('.')?.0.to_string();
            let files = crate::written::provisional::files(plugins, &id)?;
            if verb == "keep" {
                let note = "Kept from its draft";
                let write = json!({ "base": null, "files": files, "note": note, "from": null });
                let written = ask("POST", format!("/verb/plugins/{id}/write"), write);
                return (written.status != 200).then_some(written);
            }
            let closed = answer(forwarded(request)).settled();
            if (200..300).contains(&closed.status) {
                ask("POST", format!("/verb/plugins/{id}/dismiss"), json!({}));
            }
            Some(closed)
        }
        _ => None,
    }
}

/// `request` itself, asked in process.
fn forwarded(request: &Request) -> Request {
    let mut sent = in_process(
        "POST",
        request.path.clone(),
        request.body.clone(),
        request.scope,
    );
    (sent.chat, sent.client, sent.by, sent.hand) = (
        request.chat.clone(),
        request.client.clone(),
        request.by.clone(),
        request.hand,
    );
    sent
}
