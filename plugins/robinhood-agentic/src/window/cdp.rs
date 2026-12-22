//! The only way this plugin talks to Chrome: one JSON message per string over the helper's lines. A call takes a
//! [`Method`] from a closed list, so no `Runtime.*`, `Fetch.*`, cookie or emulation method can be sent, and is
//! refused before anything is written when it names a target, session or window this client did not learn.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

const CALL_TIMEOUT: Duration = Duration::from_secs(15);

macro_rules! methods {
    ($($(#[$a:meta])* $v:ident => $s:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Method { $($(#[$a])* $v),* }
        impl Method {
            pub(crate) fn name(self) -> &'static str {
                match self { $(Method::$v => $s),* }
            }
        }
    };
}

methods! {
    TargetCreateTarget => "Target.createTarget",
    TargetAttachToTarget => "Target.attachToTarget",
    TargetSetAutoAttach => "Target.setAutoAttach",
    TargetSetDiscoverTargets => "Target.setDiscoverTargets",
    // This and `Browser.close` are on the closed list, refusal rules and all, though no M1 flow sends them.
    #[allow(dead_code)]
    TargetCloseTarget => "Target.closeTarget",
    TargetGetTargetInfo => "Target.getTargetInfo",
    NetworkEnable => "Network.enable",
    NetworkGetResponseBody => "Network.getResponseBody",
    PageNavigate => "Page.navigate",
    PageReload => "Page.reload",
    PageBringToFront => "Page.bringToFront",
    PageGetLayoutMetrics => "Page.getLayoutMetrics",
    HeapProfilerCollectGarbage => "HeapProfiler.collectGarbage",
    InputDispatchKeyEvent => "Input.dispatchKeyEvent",
    InputDispatchMouseEvent => "Input.dispatchMouseEvent",
    InputInsertText => "Input.insertText",
    BrowserGetWindowForTarget => "Browser.getWindowForTarget",
    BrowserGetWindowBounds => "Browser.getWindowBounds",
    BrowserSetWindowBounds => "Browser.setWindowBounds",
    BrowserGetVersion => "Browser.getVersion",
    #[allow(dead_code)]
    BrowserClose => "Browser.close",
    AccessibilityGetFullAxTree => "Accessibility.getFullAXTree",
    AccessibilityDisable => "Accessibility.disable",
    DomGetBoxModel => "DOM.getBoxModel",
    DomGetNodeForLocation => "DOM.getNodeForLocation",
    DomDescribeNode => "DOM.describeNode",
    /// The helper's, not Chrome's: it opens the target's URL in the person's Chrome and closes the target.
    TajiHandOver => "Taji.handOver",
}

#[derive(Debug, PartialEq)]
pub(crate) enum CdpError {
    Refused(String),
    Protocol {
        method: &'static str,
        code: i64,
        message: String,
    },
    Timeout(&'static str),
    Closed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Event {
    pub method: String,
    pub params: Value,
    pub session: Option<String>,
}

type Pending = (&'static str, oneshot::Sender<Result<Value, CdpError>>);

#[derive(Default)]
struct State {
    next: u64,
    waiting: HashMap<u64, Pending>,
    targets: HashSet<String>,
    /// `page` targets learned from `targetCreated`, until destroyed.
    pages: HashSet<String>,
    sessions: HashSet<String>,
    windows: HashSet<i64>,
    sent: BTreeMap<&'static str, u64>,
    closed: bool,
    /// `requestId` -> url, from `requestWillBeSent`.
    requests: HashMap<String, String>,
    /// `requests` ids, oldest first.
    request_order: VecDeque<String>,
    /// `requestId` -> whether the socket is the market-data stream, from `webSocketCreated`.
    sockets: HashMap<String, bool>,
}

/// Allowed requests kept; Chrome's own response buffer drops old bodies too.
const REQUESTS_KEPT: usize = 512;

/// Body reads are allowed only for these (host, path prefix): market data, never the account's.
const BODY_ALLOW: &[(&str, &str)] = &[
    ("api.robinhood.com", "/instruments/"),
    ("api.robinhood.com", "/marketdata/"),
    ("api.robinhood.com", "/options/chains/"),
    ("api.robinhood.com", "/arsenal/v1/futures/"),
    ("api.robinhood.com", "/markets/"),
    ("bonfire.robinhood.com", "/search/"),
    ("dora.robinhood.com", "/feed/instrument/"),
];

/// `(host, path)` of an `https`/`wss` url, the query and fragment dropped.
pub(super) fn host_path(url: &str) -> Option<(&str, &str)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("wss://"))?;
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let end = path.find(['?', '#']).unwrap_or(path.len());
    Some((host, &path[..end]))
}

fn body_allowed(url: &str) -> bool {
    host_path(url).is_some_and(|(h, p)| {
        BODY_ALLOW
            .iter()
            .any(|(ah, ap)| h == *ah && p.starts_with(ap))
    })
}

/// The groups poll, whose path alone the tap times (whether the page is visible).
const POLL: (&str, &str) = ("api.robinhood.com", "/hippo/bw/groups");

/// A request's url as plugin code may see it, or `None`: whole when a body read of it is allowed, else its path
/// alone for the groups poll or a robinhood.com `.js` script (Legend's build); any other path can name an account.
fn requested(url: &str, script: bool) -> Option<&str> {
    if body_allowed(url) {
        return Some(url);
    }
    let (host, path) = host_path(url)?;
    let robinhood = host == "robinhood.com" || host.ends_with(".robinhood.com");
    let bundle = script && robinhood && path.ends_with(".js");
    ((host == POLL.0 && path.starts_with(POLL.1)) || bundle).then(|| visible(url))
}

/// The url with its query and fragment cut unless a body read of it is allowed.
fn visible(url: &str) -> &str {
    if body_allowed(url) {
        return url;
    }
    &url[..url.find(['?', '#']).unwrap_or(url.len())]
}

fn url_ok(params: &Value) -> bool {
    params["url"]
        .as_str()
        .is_some_and(|u| u == "about:blank" || u.starts_with("https://robinhood.com/legend"))
}

/// The `Input.dispatchKeyEvent` params Legend's keys send; any other would be an unvetted field.
const KEY_PARAMS: &[&str] = &[
    "type",
    "key",
    "code",
    "text",
    "unmodifiedText",
    "windowsVirtualKeyCode",
    "nativeVirtualKeyCode",
    "modifiers",
    "commands",
];

fn key_ok(params: &Value) -> bool {
    if !params
        .as_object()
        .is_some_and(|o| o.keys().all(|k| KEY_PARAMS.contains(&k.as_str())))
    {
        return false;
    }
    // Absent or null is 0; any other modifiers that is not an integer (a float `8.0`, a string) is refused, not read as 0.
    let modifiers = match params.get("modifiers") {
        None | Some(Value::Null) => 0,
        Some(m) => match m.as_i64() {
            Some(m) => m,
            None => return false,
        },
    };
    let Some(key) = params["key"].as_str() else {
        return false;
    };
    let commands = params.get("commands").filter(|c| !c.is_null());
    if let Some(c) = commands {
        let select_all = if cfg!(target_os = "macos") { 4 } else { 2 };
        return key == "a" && *c == json!(["selectAll"]) && modifiers == select_all;
    }
    let mut chars = key.chars();
    let single = matches!((chars.next(), chars.next()),
        (Some(c), None) if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '/' | '.' | ' '));
    modifiers == 0 && (single || matches!(key, "Enter" | "Escape"))
}

/// Text put in a field with no key event, so no hotkey: letters, digits and spaces, at most 32.
pub(super) fn text_ok(text: &str) -> bool {
    (1..=32).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|k| Some((k.to_string(), v.get(*k)?.clone())))
            .collect(),
    )
}

/// The event as plugin code may see it, or `None`: a named allowlist of events, each cut to named params,
/// so no header, cookie, post body or account-socket frame reaches the channel.
fn reduce(s: &mut State, ev: Event) -> Option<Event> {
    let p = &ev.params;
    let rid = p["requestId"].as_str().map(str::to_string);
    let params = match ev.method.as_str() {
        "Target.attachedToTarget" => json!({
            "sessionId": p["sessionId"],
            "targetInfo": {
                "targetId": p["targetInfo"]["targetId"],
                "type": p["targetInfo"]["type"],
            },
        }),
        "Target.targetCreated" => {
            let (id, kind) = (&p["targetInfo"]["targetId"], &p["targetInfo"]["type"]);
            if kind == "page"
                && let Some(id) = id.as_str()
            {
                s.pages.insert(id.to_string());
            }
            json!({"targetInfo": {"targetId": id, "type": kind}})
        }
        "Target.detachedFromTarget" => pick(p, &["sessionId"]),
        "Target.targetDestroyed" => {
            if let Some(id) = p["targetId"].as_str() {
                s.pages.remove(id);
            }
            pick(p, &["targetId"])
        }
        "Inspector.targetCrashed" if ev.session.is_some() => json!({}),
        "Network.webSocketCreated" => {
            let url = p["url"].as_str()?;
            let rid = rid?;
            if host_path(url).is_some_and(|(_, path)| path.contains("/marketdata/streaming")) {
                s.sockets.insert(rid, true);
            }
            json!({"requestId": p["requestId"], "url": visible(url)})
        }
        "Network.webSocketClosed" => {
            s.sockets.remove(rid.as_deref()?);
            pick(p, &["requestId"])
        }
        "Network.webSocketFrameSent" | "Network.webSocketFrameReceived" => {
            if !s.sockets.get(rid.as_deref()?).copied().unwrap_or(false) {
                return None;
            }
            let payload = p["response"]["payloadData"].as_str()?;
            if serde_json::from_str::<Value>(payload).is_ok_and(|j| j["type"] == "AUTH") {
                return None;
            }
            json!({"requestId": p["requestId"], "response": pick(&p["response"], &["opcode", "payloadData"])})
        }
        "Network.requestWillBeSent" => {
            let rid = rid?;
            let url = p["request"]["url"].as_str()?;
            if body_allowed(url) {
                if s.requests.insert(rid.clone(), url.to_string()).is_none() {
                    s.request_order.push_back(rid);
                }
                while s.requests.len() > REQUESTS_KEPT {
                    let old = s.request_order.pop_front()?;
                    s.requests.remove(&old);
                }
            }
            let mut request = json!({"method": p["request"]["method"]});
            if let Some(url) = requested(url, p["type"] == "Script") {
                request["url"] = url.into();
            }
            json!({"requestId": p["requestId"], "request": request, "type": p["type"]})
        }
        "Network.responseReceived" => {
            let mut response = pick(&p["response"], &["status", "mimeType"]);
            // Only a body read's url: no other response's url is read, and its path can name an account.
            if let Some(url) = p["response"]["url"].as_str().filter(|u| body_allowed(u)) {
                response["url"] = url.into();
            }
            json!({"requestId": p["requestId"], "type": p["type"], "response": response})
        }
        "Network.loadingFinished" => pick(p, &["requestId"]),
        "Network.loadingFailed" => {
            if let Some(r) = rid.as_deref()
                && s.requests.remove(r).is_some()
            {
                s.request_order.retain(|o| o != r);
            }
            pick(p, &["requestId"])
        }
        _ => return None,
    };
    Some(Event { params, ..ev })
}

pub(crate) struct Cdp {
    out: mpsc::Sender<String>,
    st: Arc<Mutex<State>>,
}

impl Cdp {
    /// Spawns the reader on the current tokio runtime.
    pub(crate) fn new(
        out: mpsc::Sender<String>,
        mut inp: mpsc::Receiver<String>,
    ) -> (Cdp, mpsc::Receiver<Event>) {
        let st = Arc::new(Mutex::new(State::default()));
        let (ev_tx, ev_rx) = mpsc::channel(1024);
        let reader = st.clone();
        tokio::spawn(async move {
            while let Some(line) = inp.recv().await {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(id) = msg["id"].as_u64() {
                    let waiting = reader.lock().unwrap().waiting.remove(&id);
                    if let Some((method, w)) = waiting {
                        let _ = w.send(match msg.get("error") {
                            Some(e) => Err(CdpError::Protocol {
                                method,
                                code: e["code"].as_i64().unwrap_or(0),
                                message: e["message"].as_str().unwrap_or_default().to_string(),
                            }),
                            None => Ok(msg["result"].clone()),
                        });
                    }
                    continue;
                }
                let Some(method) = msg["method"].as_str() else {
                    continue;
                };
                let ev = Event {
                    method: method.to_string(),
                    params: msg["params"].clone(),
                    session: msg["sessionId"].as_str().map(str::to_string),
                };
                if method == "Target.attachedToTarget" {
                    let mut s = reader.lock().unwrap();
                    if ev.session.as_ref().is_some_and(|x| s.sessions.contains(x)) {
                        if let Some(t) = ev.params["targetInfo"]["targetId"].as_str() {
                            s.targets.insert(t.to_string());
                        }
                        if let Some(x) = ev.params["sessionId"].as_str() {
                            s.sessions.insert(x.to_string());
                        }
                    }
                }
                let ev = reduce(&mut reader.lock().unwrap(), ev);
                if let Some(ev) = ev {
                    let _ = ev_tx.send(ev).await;
                }
            }
            let mut s = reader.lock().unwrap();
            s.closed = true;
            s.waiting.clear();
        });
        (Cdp { out, st }, ev_rx)
    }

    // A run's proof of what it sent; in M1 only the tests read it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn sent(&self) -> BTreeMap<&'static str, u64> {
        self.st.lock().unwrap().sent.clone()
    }

    pub(crate) async fn call(
        &self,
        m: Method,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, CdpError> {
        let name = m.name();
        let (id, rx) = {
            let mut s = self.st.lock().unwrap();
            if s.closed {
                return Err(CdpError::Closed);
            }
            let refuse = |why: &str| Err(CdpError::Refused(format!("{name}: {why}")));
            if session.is_some_and(|x| !s.sessions.contains(x)) {
                return refuse("session not created by this client");
            }
            if m == Method::TargetSetAutoAttach && session.is_none() {
                return refuse("browser-level auto-attach would attach to every tab");
            }
            if m == Method::TargetSetDiscoverTargets
                && (session.is_some() || params != json!({"discover": true}))
            {
                return refuse("only browser-level discovery, unfiltered");
            }
            if m == Method::BrowserGetVersion && (session.is_some() || params != json!({})) {
                return refuse("only browser-level, with no params");
            }
            if m == Method::HeapProfilerCollectGarbage && (session.is_none() || params != json!({}))
            {
                return refuse("only a page's, with no params");
            }
            if m == Method::TajiHandOver
                && !params["targetId"]
                    .as_str()
                    .is_some_and(|t| s.pages.contains(t) && !s.targets.contains(t))
            {
                return refuse("target not a page this client saw open and did not create");
            }
            if matches!(
                m,
                Method::TargetAttachToTarget
                    | Method::TargetCloseTarget
                    | Method::TargetGetTargetInfo
                    | Method::BrowserGetWindowForTarget
            ) && !params["targetId"]
                .as_str()
                .is_some_and(|t| s.targets.contains(t))
            {
                return refuse("target not created by this client");
            }
            if matches!(
                m,
                Method::BrowserGetWindowBounds | Method::BrowserSetWindowBounds
            ) && !params["windowId"]
                .as_i64()
                .is_some_and(|w| s.windows.contains(&w))
            {
                return refuse("window not learned from getWindowForTarget");
            }
            if matches!(m, Method::PageNavigate | Method::TargetCreateTarget) && !url_ok(&params) {
                return refuse("url must be about:blank or Legend");
            }
            if m == Method::InputDispatchKeyEvent && !key_ok(&params) {
                return refuse("key not on the allowed list");
            }
            if m == Method::InputInsertText && !params["text"].as_str().is_some_and(text_ok) {
                return refuse("text not letters, digits and spaces");
            }
            if m == Method::NetworkGetResponseBody
                && !params["requestId"]
                    .as_str()
                    .and_then(|r| s.requests.get(r))
                    .is_some_and(|u| body_allowed(u))
            {
                return refuse("body not on the market-data allowlist");
            }
            s.next += 1;
            let id = s.next;
            let (tx, rx) = oneshot::channel();
            s.waiting.insert(id, (name, tx));
            *s.sent.entry(name).or_default() += 1;
            (id, rx)
        };
        let mut msg = json!({ "id": id, "method": name, "params": params });
        if let Some(x) = session {
            msg["sessionId"] = json!(x);
        }
        if self.out.send(msg.to_string()).await.is_err() {
            self.st.lock().unwrap().waiting.remove(&id);
            return Err(CdpError::Closed);
        }
        let reply = match tokio::time::timeout(CALL_TIMEOUT, rx).await {
            Ok(Ok(r)) => r?,
            Ok(Err(_)) => return Err(CdpError::Closed),
            Err(_) => {
                self.st.lock().unwrap().waiting.remove(&id);
                return Err(CdpError::Timeout(name));
            }
        };
        let mut s = self.st.lock().unwrap();
        match m {
            Method::TargetCreateTarget => {
                if let Some(t) = reply["targetId"].as_str() {
                    s.targets.insert(t.to_string());
                }
            }
            Method::TargetAttachToTarget => {
                if let Some(x) = reply["sessionId"].as_str() {
                    s.sessions.insert(x.to_string());
                }
            }
            Method::BrowserGetWindowForTarget => {
                if let Some(w) = reply["windowId"].as_i64() {
                    s.windows.insert(w);
                }
            }
            _ => {}
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Peer {
        rx: mpsc::Receiver<String>,
        tx: mpsc::Sender<String>,
    }

    impl Peer {
        async fn read(&mut self) -> Value {
            serde_json::from_str(&self.rx.recv().await.unwrap()).unwrap()
        }
        async fn reply(&self, id: &Value, result: Value) {
            self.tx
                .send(json!({"id": id, "result": result}).to_string())
                .await
                .unwrap();
        }
    }

    fn rig() -> (Cdp, mpsc::Receiver<Event>, Peer) {
        let (out, rx) = mpsc::channel(16);
        let (tx, inp) = mpsc::channel(16);
        let (cdp, ev) = Cdp::new(out, inp);
        (cdp, ev, Peer { rx, tx })
    }

    /// Creates target `T1` and attaches session `S1` to it.
    async fn with_session(cdp: &Cdp, peer: &mut Peer) {
        let create = cdp.call(
            Method::TargetCreateTarget,
            json!({"url": "about:blank"}),
            None,
        );
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({"targetId": "T1"})).await;
        };
        let (r, _) = tokio::join!(create, answer);
        r.unwrap();
        let attach = cdp.call(
            Method::TargetAttachToTarget,
            json!({"targetId": "T1", "flatten": true}),
            None,
        );
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({"sessionId": "S1"})).await;
        };
        let (r, _) = tokio::join!(attach, answer);
        r.unwrap();
    }

    #[tokio::test]
    async fn replies_match_by_id_with_two_calls_in_flight() {
        let (cdp, _ev, mut peer) = rig();
        let a = cdp.call(Method::NetworkEnable, json!({}), None);
        let b = cdp.call(Method::PageReload, json!({}), None);
        let answer = async {
            let first = peer.read().await;
            let second = peer.read().await;
            peer.reply(&second["id"], json!({"who": second["method"]}))
                .await;
            peer.reply(&first["id"], json!({"who": first["method"]}))
                .await;
        };
        let (a, b, _) = tokio::join!(a, b, answer);
        assert_eq!(a.unwrap()["who"], "Network.enable");
        assert_eq!(b.unwrap()["who"], "Page.reload");
    }

    #[tokio::test]
    async fn events_arrive_with_and_without_a_session() {
        let (_cdp, mut ev, peer) = rig();
        send(
            &peer,
            json!({"method": "Target.targetDestroyed", "params": {"targetId": "T"}}),
        )
        .await;
        send(&peer, json!({"method": "Target.detachedFromTarget", "params": {"sessionId": "S9"}, "sessionId": "S9"})).await;
        let a = ev.recv().await.unwrap();
        assert_eq!(
            (a.method.as_str(), a.session, a.params["targetId"].clone()),
            ("Target.targetDestroyed", None, json!("T"))
        );
        let b = ev.recv().await.unwrap();
        assert_eq!(
            (b.method.as_str(), b.session.as_deref()),
            ("Target.detachedFromTarget", Some("S9"))
        );
    }

    #[tokio::test]
    async fn refusals_write_nothing() {
        let (cdp, _ev, mut peer) = rig();
        let refused =
            |r: Result<Value, CdpError>| assert!(matches!(r, Err(CdpError::Refused(_))), "{r:?}");
        refused(
            cdp.call(
                Method::TargetSetAutoAttach,
                json!({"autoAttach": true}),
                None,
            )
            .await,
        );
        for m in [
            Method::TargetAttachToTarget,
            Method::TargetCloseTarget,
            Method::TargetGetTargetInfo,
            Method::BrowserGetWindowForTarget,
        ] {
            refused(cdp.call(m, json!({"targetId": "user-tab"}), None).await);
        }
        for m in [
            Method::BrowserGetWindowBounds,
            Method::BrowserSetWindowBounds,
        ] {
            refused(cdp.call(m, json!({"windowId": 7}), None).await);
        }
        for p in [
            json!({"discover": false}),
            json!({"discover": true, "filter": []}),
        ] {
            refused(cdp.call(Method::TargetSetDiscoverTargets, p, None).await);
        }
        refused(
            cdp.call(Method::TajiHandOver, json!({"targetId": "user-tab"}), None)
                .await,
        );
        refused(
            cdp.call(Method::BrowserGetVersion, json!({"x": 1}), None)
                .await,
        );
        refused(
            cdp.call(Method::HeapProfilerCollectGarbage, json!({}), None)
                .await,
        );
        refused(
            cdp.call(Method::PageNavigate, json!({}), Some("nope"))
                .await,
        );
        assert!(peer.rx.try_recv().is_err());
        assert!(cdp.sent().is_empty());
    }

    #[tokio::test]
    async fn learned_targets_and_windows_pass_and_adopted_ones_too() {
        let (cdp, mut ev, mut peer) = rig();
        with_session(&cdp, &mut peer).await;
        peer.tx
            .send(
                json!({"method": "Target.attachedToTarget", "sessionId": "S1",
                       "params": {"sessionId": "S2", "targetInfo": {"targetId": "T2"}}})
                .to_string(),
            )
            .await
            .unwrap();
        ev.recv().await.unwrap();
        let info = cdp.call(
            Method::TargetGetTargetInfo,
            json!({"targetId": "T2"}),
            Some("S2"),
        );
        let win = cdp.call(
            Method::BrowserGetWindowForTarget,
            json!({"targetId": "T1"}),
            None,
        );
        let answer = async {
            for _ in 0..2 {
                let m = peer.read().await;
                let result = if m["method"] == "Browser.getWindowForTarget" {
                    json!({"windowId": 5})
                } else {
                    json!({})
                };
                peer.reply(&m["id"], result).await;
            }
        };
        let (i, w, _) = tokio::join!(info, win, answer);
        i.unwrap();
        w.unwrap();
        let bounds = cdp.call(Method::BrowserGetWindowBounds, json!({"windowId": 5}), None);
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({"bounds": {}})).await;
        };
        let (b, _) = tokio::join!(bounds, answer);
        b.unwrap();
    }

    #[tokio::test]
    async fn target_created_reduces_to_id_and_type() {
        let (cdp, mut ev, mut peer) = rig();
        with_session(&cdp, &mut peer).await;
        for (id, kind) in [("T1", "page"), ("T2", "page"), ("W1", "worker")] {
            send(&peer, json!({"method": "Target.targetCreated", "params": {"targetInfo": {
                "targetId": id, "type": kind, "url": "https://example.com/?secret=1", "title": "secret",
                "openerId": "T1", "browserContextId": "C"}}}))
            .await;
            assert_eq!(
                ev.recv().await.unwrap().params,
                json!({"targetInfo": {"targetId": id, "type": kind}})
            );
        }
        for id in ["T1", "W1", "T9"] {
            let r = cdp
                .call(Method::TajiHandOver, json!({"targetId": id}), None)
                .await;
            assert!(matches!(r, Err(CdpError::Refused(_))), "{id}: {r:?}");
        }
        assert!(peer.rx.try_recv().is_err());
        let call = cdp.call(Method::TajiHandOver, json!({"targetId": "T2"}), None);
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({"opened": true})).await;
        };
        tokio::join!(call, answer).0.unwrap();
        send(
            &peer,
            json!({"method": "Target.targetDestroyed", "params": {"targetId": "T2"}}),
        )
        .await;
        ev.recv().await.unwrap();
        let again = cdp
            .call(Method::TajiHandOver, json!({"targetId": "T2"}), None)
            .await;
        assert!(matches!(again, Err(CdpError::Refused(_))), "{again:?}");
    }

    #[tokio::test]
    async fn browser_get_version_is_browser_level_only() {
        let (cdp, _ev, mut peer) = rig();
        with_session(&cdp, &mut peer).await;
        let refused = cdp
            .call(Method::BrowserGetVersion, json!({}), Some("S1"))
            .await;
        assert!(matches!(refused, Err(CdpError::Refused(_))), "{refused:?}");
        assert!(peer.rx.try_recv().is_err());
        let call = cdp.call(Method::BrowserGetVersion, json!({}), None);
        let answer = async {
            let m = peer.read().await;
            assert!(m.get("sessionId").is_none());
            peer.reply(&m["id"], json!({"product": "Chrome/131"})).await;
        };
        assert_eq!(
            tokio::join!(call, answer).0.unwrap()["product"],
            "Chrome/131"
        );
    }

    #[tokio::test]
    async fn an_error_reply_is_protocol() {
        let (cdp, _ev, mut peer) = rig();
        let call = cdp.call(Method::PageNavigate, json!({"url": "about:blank"}), None);
        let answer = async {
            let m = peer.read().await;
            peer.tx
                .send(
                    json!({"id": m["id"], "error": {"code": -32000, "message": "no"}}).to_string(),
                )
                .await
                .unwrap();
        };
        let (r, _) = tokio::join!(call, answer);
        assert_eq!(
            r,
            Err(CdpError::Protocol {
                method: "Page.navigate",
                code: -32000,
                message: "no".into()
            })
        );
    }

    #[tokio::test]
    async fn the_peer_dropping_closes_an_in_flight_call() {
        let (cdp, _ev, mut peer) = rig();
        let call = cdp.call(Method::NetworkEnable, json!({}), None);
        let drop_peer = async {
            peer.read().await;
            drop(peer);
        };
        let (r, _) = tokio::join!(call, drop_peer);
        assert_eq!(r, Err(CdpError::Closed));
        assert_eq!(
            cdp.call(Method::NetworkEnable, json!({}), None).await,
            Err(CdpError::Closed)
        );
    }

    #[tokio::test]
    async fn sent_counts_each_method() {
        let (cdp, _ev, mut peer) = rig();
        for _ in 0..2 {
            let call = cdp.call(Method::PageReload, json!({}), None);
            let answer = async {
                let m = peer.read().await;
                peer.reply(&m["id"], json!({})).await;
            };
            tokio::join!(call, answer).0.unwrap();
        }
        assert_eq!(cdp.sent(), BTreeMap::from([("Page.reload", 2)]));
    }

    async fn send(peer: &Peer, m: Value) {
        peer.tx.send(m.to_string()).await.unwrap();
    }

    #[tokio::test]
    async fn the_canary_reaches_no_event_and_account_frames_drop() {
        let (_cdp, mut ev, peer) = rig();
        send(
            &peer,
            json!({"method": "Network.requestWillBeSent", "params": {
            "requestId": "r1", "type": "XHR",
            "request": {"url": "https://api.robinhood.com/marketdata/x", "method": "GET",
                        "headers": {"Authorization": "canary-7f3a"}, "postData": "canary-7f3a"}}}),
        )
        .await;
        send(
            &peer,
            json!({"method": "Network.webSocketCreated", "params": {
            "requestId": "md", "url": "wss://api.robinhood.com/marketdata/streaming/v1/"}}),
        )
        .await;
        send(
            &peer,
            json!({"method": "Network.webSocketCreated", "params": {
            "requestId": "acct", "url": "wss://api-streaming.robinhood.com/wss/connect"}}),
        )
        .await;
        send(&peer, json!({"method": "Network.webSocketFrameSent", "params": {"requestId": "md", "timestamp": 1,
            "response": {"opcode": 1, "payloadData": "{\"type\":\"AUTH\",\"token\":\"canary-7f3a\"}"}}})).await;
        send(&peer, json!({"method": "Network.webSocketFrameReceived", "params": {"requestId": "acct", "timestamp": 1,
            "response": {"opcode": 1, "payloadData": "account frame"}}})).await;
        send(
            &peer,
            json!({"method": "Network.webSocketFrameReceived", "params": {"requestId": "md",
            "response": {"opcode": 1, "payloadData": "{\"type\":\"FEED_DATA\"}"}}}),
        )
        .await;
        send(
            &peer,
            json!({"method": "Runtime.consoleAPICalled", "params": {"args": ["canary-7f3a"]}}),
        )
        .await;
        send(
            &peer,
            json!({"method": "Target.targetDestroyed", "params": {"targetId": "end"}}),
        )
        .await;
        let mut seen = Vec::new();
        loop {
            let e = ev.recv().await.unwrap();
            let done = e.method == "Target.targetDestroyed";
            seen.push(e);
            if done {
                break;
            }
        }
        let methods: Vec<_> = seen.iter().map(|e| e.method.as_str()).collect();
        assert_eq!(
            methods,
            [
                "Network.requestWillBeSent",
                "Network.webSocketCreated",
                "Network.webSocketCreated",
                "Network.webSocketFrameReceived",
                "Target.targetDestroyed"
            ]
        );
        assert_eq!(seen[3].params["requestId"], "md");
        assert!(!format!("{seen:?}").contains("canary-7f3a"));
    }

    #[tokio::test]
    async fn response_bodies_only_for_allowlisted_urls() {
        let (cdp, mut ev, mut peer) = rig();
        for (id, url) in [
            ("ok", "https://api.robinhood.com/marketdata/quotes/?ids=1"),
            ("acct", "https://api.robinhood.com/positions/"),
            ("host", "https://evil.example/marketdata/"),
        ] {
            send(&peer, json!({"method": "Network.requestWillBeSent",
                "params": {"requestId": id, "type": "XHR", "request": {"url": url, "method": "GET"}}})).await;
            ev.recv().await.unwrap();
        }
        for id in ["acct", "host", "unseen"] {
            let r = cdp
                .call(
                    Method::NetworkGetResponseBody,
                    json!({"requestId": id}),
                    None,
                )
                .await;
            assert!(matches!(r, Err(CdpError::Refused(_))), "{id}: {r:?}");
        }
        assert!(peer.rx.try_recv().is_err());
        let call = cdp.call(
            Method::NetworkGetResponseBody,
            json!({"requestId": "ok"}),
            None,
        );
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({"body": "{}"})).await;
        };
        tokio::join!(call, answer).0.unwrap();
    }

    fn will_be_sent(id: &str, url: &str) -> Event {
        Event {
            method: "Network.requestWillBeSent".into(),
            params: json!({"requestId": id, "type": "XHR", "request": {"url": url, "method": "GET"}}),
            session: None,
        }
    }

    #[test]
    fn only_the_paths_the_tap_reads_leave() {
        let mut s = State::default();
        let mut url = |method: &str, params: Value| {
            let ev = Event {
                method: method.into(),
                params,
                session: None,
            };
            let seen = reduce(&mut s, ev).unwrap().params;
            seen.pointer("/request/url")
                .or(seen.pointer("/targetInfo/url"))
                .cloned()
        };
        let sent = |url: &str, kind: &str| json!({"requestId": "r", "type": kind, "request": {"url": url, "method": "GET"}});
        let account = "https://api.robinhood.com/accounts/100000001/positions/";
        assert_eq!(url("Network.requestWillBeSent", sent(account, "XHR")), None);
        assert_eq!(
            url("Network.requestWillBeSent", sent(account, "Script")),
            None,
            "not a .js bundle"
        );
        assert_eq!(
            url(
                "Network.requestWillBeSent",
                sent("https://robinhood.com/legend/layout/100000001", "Document")
            ),
            None
        );
        assert_eq!(
            url(
                "Network.requestWillBeSent",
                sent("https://api.robinhood.com/hippo/bw/groups/?x=1", "XHR")
            ),
            Some(json!("https://api.robinhood.com/hippo/bw/groups/"))
        );
        assert_eq!(
            url(
                "Network.requestWillBeSent",
                sent("https://cdn.robinhood.com/legend/main.js?v=1", "Script")
            ),
            Some(json!("https://cdn.robinhood.com/legend/main.js"))
        );
        let attached = json!({"sessionId": "S", "targetInfo": {"targetId": "T", "type": "page",
            "url": "https://robinhood.com/legend/layout/100000001"}});
        assert_eq!(url("Target.attachedToTarget", attached), None);
        for path in ["/hippo/bw/groups/", "/hippo/bw/widgets/charts/comparisons/"] {
            assert!(
                !body_allowed(&format!("https://api.robinhood.com{path}")),
                "{path}"
            );
        }
    }

    #[test]
    fn unallowed_requests_are_not_kept() {
        let mut s = State::default();
        for i in 0..10_000 {
            reduce(
                &mut s,
                will_be_sent(&format!("r{i}"), "https://api.robinhood.com/positions/"),
            );
        }
        assert!(s.requests.is_empty());
        reduce(
            &mut s,
            will_be_sent("ok", "https://api.robinhood.com/marketdata/x"),
        );
        let failed = Event {
            method: "Network.loadingFailed".into(),
            params: json!({"requestId": "ok"}),
            session: None,
        };
        reduce(&mut s, failed);
        assert!(s.requests.is_empty());
    }

    #[test]
    fn non_market_sockets_are_not_kept() {
        let mut s = State::default();
        let ws = Event {
            method: "Network.webSocketCreated".into(),
            params: json!({"requestId": "acct", "url": "wss://api-streaming.robinhood.com/wss/connect"}),
            session: None,
        };
        reduce(&mut s, ws);
        assert!(s.sockets.is_empty());
    }

    #[tokio::test]
    async fn the_newest_512_allowed_requests_are_kept() {
        let (cdp, mut ev, mut peer) = rig();
        for i in 0..600 {
            send(&peer, json!({"method": "Network.requestWillBeSent", "params": {"requestId": format!("r{i}"),
                "type": "XHR", "request": {"url": "https://api.robinhood.com/marketdata/x", "method": "GET"}}})).await;
            ev.recv().await.unwrap();
        }
        assert_eq!(cdp.st.lock().unwrap().requests.len(), 512);
        let old = cdp
            .call(
                Method::NetworkGetResponseBody,
                json!({"requestId": "r87"}),
                None,
            )
            .await;
        assert!(matches!(old, Err(CdpError::Refused(_))), "{old:?}");
        let call = cdp.call(
            Method::NetworkGetResponseBody,
            json!({"requestId": "r88"}),
            None,
        );
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({"body": "{}"})).await;
        };
        tokio::join!(call, answer).0.unwrap();
    }

    #[test]
    fn plugin_code_sees_a_query_only_on_market_data_urls() {
        let mut s = State::default();
        let seen = reduce(
            &mut s,
            will_be_sent("b", "https://api.robinhood.com/marketdata/q/?ids=1"),
        )
        .unwrap();
        assert_eq!(
            seen.params["request"]["url"],
            "https://api.robinhood.com/marketdata/q/?ids=1"
        );
        let ws = Event {
            method: "Network.webSocketCreated".into(),
            params: json!({"requestId": "w", "url": "wss://x.robinhood.com/s?token=SECRET"}),
            session: None,
        };
        assert_eq!(
            reduce(&mut s, ws).unwrap().params["url"],
            "wss://x.robinhood.com/s"
        );
        let answered = |url: &str| Event {
            method: "Network.responseReceived".into(),
            params: json!({"requestId": "r", "type": "Fetch", "response": {"url": url, "status": 200, "headers": {"set-cookie": "SECRET"}}}),
            session: None,
        };
        let seen = reduce(
            &mut s,
            answered("https://api.robinhood.com/marketdata/earnings/?instrument=1"),
        )
        .unwrap();
        assert_eq!(
            seen.params,
            json!({"requestId": "r", "type": "Fetch", "response": {"status": 200,
                "url": "https://api.robinhood.com/marketdata/earnings/?instrument=1"}})
        );
        let seen = reduce(
            &mut s,
            answered("https://api.robinhood.com/accounts/100000001/positions/?token=SECRET"),
        )
        .unwrap();
        assert_eq!(seen.params["response"].get("url"), None, "an account path");
    }

    #[tokio::test]
    async fn urls_keys_and_text_are_checked() {
        let (cdp, _ev, mut peer) = rig();
        let refused =
            |r: Result<Value, CdpError>| assert!(matches!(r, Err(CdpError::Refused(_))), "{r:?}");
        for m in [Method::PageNavigate, Method::TargetCreateTarget] {
            refused(
                cdp.call(m, json!({"url": "https://robinhood.com/account"}), None)
                    .await,
            );
            refused(
                cdp.call(
                    m,
                    json!({"url": "https://evil.example/https://robinhood.com/legend"}),
                    None,
                )
                .await,
            );
            refused(cdp.call(m, json!({}), None).await);
        }
        let key = |k: Value| json!({"type": "keyDown", "key": k});
        refused(
            cdp.call(Method::InputDispatchKeyEvent, key(json!("A")), None)
                .await,
        );
        for k in ["Tab", "Backspace"] {
            refused(
                cdp.call(Method::InputDispatchKeyEvent, key(json!(k)), None)
                    .await,
            );
        }
        refused(
            cdp.call(Method::InputDispatchKeyEvent, key(json!("ab")), None)
                .await,
        );
        refused(
            cdp.call(
                Method::InputDispatchKeyEvent,
                json!({"key": "a", "modifiers": 2}),
                None,
            )
            .await,
        );
        // Legend's trading hotkeys all carry Shift (8) or Option (1): Shift+S sells at market.
        for p in [
            json!({"key": "s", "modifiers": 8}),
            json!({"key": "S"}),
            json!({"key": "b", "modifiers": 9}),
            json!({"key": "1", "modifiers": 1}),
        ] {
            refused(cdp.call(Method::InputDispatchKeyEvent, p, None).await);
        }
        refused(
            cdp.call(
                Method::InputDispatchKeyEvent,
                json!({"key": "a", "modifiers": 0, "commands": ["selectAll"]}),
                None,
            )
            .await,
        );
        refused(
            cdp.call(
                Method::InputDispatchKeyEvent,
                json!({"key": "a", "modifiers": 4, "commands": ["copy"]}),
                None,
            )
            .await,
        );
        for text in [
            json!("Taji\n"),
            json!("a+b"),
            json!(""),
            json!("x".repeat(33)),
            json!(1),
        ] {
            refused(
                cdp.call(Method::InputInsertText, json!({"text": text}), None)
                    .await,
            );
        }
        assert!(peer.rx.try_recv().is_err());
        let call = cdp.call(Method::InputInsertText, json!({"text": "Taji 2"}), None);
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({})).await;
        };
        tokio::join!(call, answer).0.unwrap();
        let select_all = if cfg!(target_os = "macos") { 4 } else { 2 };
        for p in [
            json!({"key": "a"}),
            json!({"key": "7", "modifiers": 0}),
            json!({"key": "/"}),
            json!({"key": " "}),
            json!({"key": "Enter"}),
            json!({"key": "Escape"}),
            json!({"key": "a", "commands": ["selectAll"], "modifiers": select_all}),
        ] {
            let call = cdp.call(Method::InputDispatchKeyEvent, p, None);
            let answer = async {
                let m = peer.read().await;
                peer.reply(&m["id"], json!({})).await;
            };
            tokio::join!(call, answer).0.unwrap();
        }
        let call = cdp.call(
            Method::PageNavigate,
            json!({"url": "https://robinhood.com/legend/charts"}),
            None,
        );
        let answer = async {
            let m = peer.read().await;
            peer.reply(&m["id"], json!({})).await;
        };
        tokio::join!(call, answer).0.unwrap();
    }

    #[test]
    fn key_ok_refuses_non_integer_modifiers_and_unlisted_fields() {
        for p in [
            json!({"key": "a", "modifiers": 8.0}),
            json!({"key": "Enter", "modifiers": 1.0}),
            json!({"key": "a", "modifiers": 0.0}),
            json!({"key": "a", "modifiers": "8"}),
            json!({"key": "a", "modifiers": true}),
            json!({"key": "a", "modifiers": {}}),
            json!({"key": "a", "isKeypad": true}),
            json!({"key": "Enter", "location": 3}),
        ] {
            assert!(!key_ok(&p), "{p}");
        }
        let select_all = if cfg!(target_os = "macos") { 4 } else { 2 };
        for p in [
            json!({"type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13,
                   "modifiers": 0, "text": "\r", "unmodifiedText": "\r"}),
            json!({"type": "rawKeyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27,
                   "modifiers": 0, "nativeVirtualKeyCode": 27}),
            json!({"type": "rawKeyDown", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65,
                   "modifiers": select_all, "commands": ["selectAll"]}),
            json!({"type": "keyUp", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 0}),
            json!({"key": "a", "modifiers": null}),
            json!({"key": "a"}),
        ] {
            assert!(key_ok(&p), "{p}");
        }
    }
}
