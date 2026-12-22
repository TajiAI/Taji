//! The connection's half of a drafted pane (`written::provisional`), each
//! step an in-process ask of the app as the request's scope: a draft posted
//! with `desk` opened there as an answer; `layout/keep` on its answer, by hand
//! on a page ([`gate`]), asked first whether it would dock (`layout/keepable`),
//! then sent as a write of its files, checked in full, the keep refused with
//! the first refusal of the two.

use serde_json::{Value, json};
use uuid::Uuid;

use super::routes::Gate;
use super::{Reply, Request, in_process};
use crate::plugin::Registry;

type App<'a> = &'a (dyn Fn(Request) -> Reply + Send + Sync);

/// `gate`, but on a draft's Keep, which stores it, the one its draft and seat have.
pub(super) fn gate(gate: Gate, request: &Request, answer: App<'_>, plugins: &Registry) -> Gate {
    match kept(request, answer, plugins) {
        Some(_) => Gate::Plain,
        None => gate,
    }
}

/// The plugin id of the draft whose answer `request` keeps; `None` for any other ask.
fn kept(request: &Request, answer: App<'_>, plugins: &Registry) -> Option<String> {
    if request.method != "POST" {
        return None;
    }
    let target = request.path.strip_prefix("/verb/")?;
    let ["desk", desk, "layout", "keep"] = target.split('/').collect::<Vec<_>>()[..] else {
        return None;
    };
    if !crate::written::provisional::floats(plugins) {
        return None;
    }
    // The keep reads the desk as a UUID, the read by its text.
    let desk = Uuid::parse_str(desk).ok()?;
    let body: Value = serde_json::from_slice(&request.body).ok()?;
    let pane = body.get("pane")?;
    let path = format!("/read/desk/{desk}/layout");
    let layout = parsed(&ask(request, answer, "GET", path, &Value::Null));
    let shown = (layout["answers"].as_array()?.iter()).find(|a| &a["pane_id"] == pane)?;
    let (id, _) = shown["kind"].as_str()?.split_once('.')?;
    plugins.draft(id).is_some().then(|| id.to_string())
}

/// `method path` asked in process for `request`.
fn ask(request: &Request, answer: App<'_>, method: &str, path: String, body: &Value) -> Reply {
    let bytes = if body.is_null() {
        Vec::new()
    } else {
        body.to_string().into_bytes()
    };
    let mut sent = in_process(method, path, bytes, request.scope);
    (sent.chat, sent.client, sent.by, sent.asked) = (
        request.chat.clone(),
        request.client.clone(),
        request.by.clone(),
        request.asked.clone(),
    );
    answer(sent).settled()
}

fn parsed(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap_or_default()
}

/// `request` answered here where it is one of the two asks above; `None`
/// for any other, which goes on as asked (a keep its write passed among them).
pub(super) fn route(request: &Request, answer: App<'_>, plugins: &Registry) -> Option<Reply> {
    if request.method != "POST" {
        return None;
    }
    let target = request.path.strip_prefix("/verb/")?;
    let body: Value = serde_json::from_slice(&request.body).ok()?;
    let post = |path: String, body: &Value| ask(request, answer, "POST", path, body);
    match target.split('/').collect::<Vec<_>>()[..] {
        ["plugins", _, "provisional"] => {
            let desk = body.get("desk")?.as_str()?.to_string();
            let drafted = answer(forwarded(request)).settled();
            if drafted.status != 200 {
                return Some(drafted);
            }
            let mut out = parsed(&drafted);
            let opened = post(
                format!("/verb/desk/{desk}/layout/add_pane"),
                &json!({ "kind": out["kind"], "provisional": true }),
            );
            if opened.status != 200 {
                return Some(opened);
            }
            out["pane_ids"] = parsed(&opened)["pane_ids"].clone();
            Some(Reply::of(200, &out))
        }
        ["desk", desk, "layout", "keep"] => {
            let id = kept(request, answer, plugins)?;
            let files = crate::written::provisional::files(plugins, &id)?;
            let docks = post(format!("/verb/desk/{desk}/layout/keepable"), &body);
            if docks.status != 200 {
                return Some(docks);
            }
            let note = "Kept from its draft";
            let write = json!({ "base": null, "files": files, "note": note, "from": null });
            let written = post(format!("/verb/plugins/{id}/write"), &write);
            (written.status != 200).then_some(written)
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
    (sent.chat, sent.client, sent.by, sent.asked, sent.hand) = (
        request.chat.clone(),
        request.client.clone(),
        request.by.clone(),
        request.asked.clone(),
        request.hand,
    );
    sent
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use taji_plugin::Scope;

    use super::super::Asked;
    use super::*;

    /// A draft posted with its desk is two asks of the app, the draft and the pane it opens: each
    /// carries the request that posted it.
    #[test]
    fn request_id_is_carried_by_a_drafts_own_asks() {
        let body = json!({ "desk": "d1" }).to_string().into_bytes();
        let path = "/verb/plugins/mine/provisional".to_string();
        let mut posted = in_process("POST", path.clone(), body, Scope::Agent);
        posted.asked = Some(Asked {
            session: "c1".into(),
            request: uuid::Uuid::from_u128(1),
        });
        let heard = Mutex::new(Vec::new());
        let answer = |sent: Request| {
            heard.lock().unwrap().push((sent.path, sent.asked));
            Reply::json(200, &json!({ "kind": "mine.view", "pane_ids": [7] }))
        };
        let reply = route(&posted, &answer, &Registry::default()).expect("a draft's post");
        assert_eq!(reply.status, 200);
        assert_eq!(
            heard.into_inner().unwrap(),
            [
                (path, posted.asked.clone()),
                ("/verb/desk/d1/layout/add_pane".into(), posted.asked)
            ]
        );
    }
}
