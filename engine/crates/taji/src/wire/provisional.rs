//! The connection's half of a drafted pane (`written::provisional`), each
//! step an in-process ask of the app as the request's scope: a draft posted
//! with `desk` opened there as an answer; `layout/keep` on its answer sent
//! as a write of its files first, checked in full, the keep refused with
//! the write's refusal.

use serde_json::{Value, json};

use super::{Reply, Request, in_process};
use crate::plugin::Registry;

/// `request` answered here where it is one of the two asks above; `None`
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
        (sent.chat, sent.client, sent.by, sent.asked) = (
            request.chat.clone(),
            request.client.clone(),
            request.by.clone(),
            request.asked.clone(),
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
        ["desk", desk, "layout", "keep"] if crate::written::provisional::floats(plugins) => {
            let pane = body.get("pane")?;
            let layout = ask("GET", format!("/read/desk/{desk}/layout"), Value::Null);
            let answers = parsed(&layout)["answers"].as_array().cloned()?;
            let kind = (answers.iter()).find(|a| &a["pane_id"] == pane)?["kind"].clone();
            let id = kind.as_str()?.split_once('.')?.0.to_string();
            let files = crate::written::provisional::files(plugins, &id)?;
            let note = "Kept from its draft";
            let write = json!({ "base": null, "files": files, "note": note, "from": null });
            let written = ask("POST", format!("/verb/plugins/{id}/write"), write);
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
