//! The Agent panel's routes over [`crate::agent::Agent`], answered on
//! the connection thread: `start` waits on the adapter. A chat's frames are
//! `/ws/agent`'s ([`super::ws::agent`]).

use serde::de::DeserializeOwned;

use super::{Reply, Request, answers};
use crate::agent::Agent;

/// The panel's answer to `request`, or `None` for any other route.
pub(super) fn route(agent: &Agent, request: &Request) -> Option<Reply> {
    Some(match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/read/agent/adapters") => agent.adapters(),
        ("GET", path) if path.starts_with("/read/agent/chats/") => {
            agent.chats(&path["/read/agent/chats/".len()..])
        }
        ("GET", path) if crate::tree::split_query(path).0 == "/read/agent/search" => {
            agent.search(crate::tree::split_query(path).1)
        }
        ("POST", "/verb/agent/start") => asked(request, |body| agent.start(body)),
        ("POST", "/verb/agent/prompt") => asked(request, |body| agent.prompt(body)),
        ("POST", "/verb/agent/unqueue") => asked(request, |body| agent.unqueue(body)),
        ("POST", "/verb/agent/edit") => asked(request, |body| agent.edit(body)),
        ("POST", "/verb/agent/cancel") => asked(request, |body| agent.cancel(body)),
        ("POST", "/verb/agent/answer") => asked(request, |body| agent.answer(body)),
        ("POST", "/verb/agent/config") => asked(request, |body| agent.config(body)),
        ("POST", "/verb/agent/stop") => asked(request, |_: answers::Nothing| agent.stop()),
        ("POST", "/verb/agent/rename") => asked(request, |body| agent.rename(body)),
        ("POST", "/verb/agent/delete") => asked(request, |body| agent.delete(body)),
        ("POST", "/verb/agent/pin") => asked(request, |body| agent.pin(body)),
        ("POST", "/verb/agent/move") => asked(request, |body| agent.move_chat(body)),
        ("POST", "/verb/agent/sign_in") => asked(request, |body| agent.sign_in(body)),
        _ => return None,
    })
}

/// `act` on the request's body as `T`, else its refusal.
fn asked<T: DeserializeOwned>(request: &Request, act: impl FnOnce(T) -> Reply) -> Reply {
    answers::ask(&request.body).map_or_else(|refused| refused, act)
}
