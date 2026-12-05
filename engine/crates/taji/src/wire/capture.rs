//! `GET /read/ui/capture` and `POST /verb/ui/captured`: the window's pixels
//! for the agent. The read is held on its connection thread until a page
//! posts its answer or [`WAIT`] runs out; only a page's `/ws/live` hears the
//! ask, so how many page sockets listen is how the kernel knows a window is up.

use crate::wire::Code;
use std::collections::HashMap;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use base64::Engine;
use taji_trading::unescape;
use tokio::sync::broadcast;
use uuid::Uuid;

use super::data::bad_ask;
use super::{Reply, answers};

/// How long a capture waits for a page's post.
pub const WAIT: Duration = Duration::from_secs(5);

/// The captures held, by id, and the asks each page socket hears.
pub struct Capture {
    wait: Duration,
    held: Mutex<HashMap<Uuid, mpsc::SyncSender<Reply>>>,
    asks: broadcast::Sender<CaptureAsk>,
}

/// `/ws/live`'s `changed ui/capture` to a page socket: take a capture and post it to `ui/captured`. No `seq`: it changes no node a `since` would reread.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct CaptureAsk {
    /// `changed`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "changed"))]
    kind: &'static str,
    /// `ui/capture`.
    #[schemars(extend("const" = "ui/capture"))]
    path: &'static str,
    /// What to capture.
    pub record: CaptureRecord,
}

/// What to capture, and the id the page's post names.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct CaptureRecord {
    /// The capture's id, which `ui/captured`'s `id` names.
    pub id: String,
    /// The window or one pane.
    pub of: CaptureOf,
    /// The pane to capture, `null` for the active one or the window.
    pub pane: Option<String>,
}

/// What a capture takes: the whole window or one pane.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureOf {
    Window,
    Pane,
}

/// Why the page took no capture.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CaptureFailure {
    NoWindow,
    NoPane,
}

/// The page's answer to `changed ui/capture`: a PNG, or why there is none.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Captured {
    /// The `id` the `changed` frame's `record` carried.
    id: String,
    /// The PNG in base64.
    #[serde(default)]
    png: Option<String>,
    /// Why there is no PNG; exactly one of `png` and `error` is sent.
    #[serde(default)]
    error: Option<CaptureFailure>,
}

impl Capture {
    #[must_use]
    pub fn new(wait: Duration) -> Self {
        Self {
            wait,
            held: Mutex::default(),
            asks: broadcast::channel(16).0,
        }
    }

    /// A page socket's asks; it counts as a window while it holds them.
    pub fn page(&self) -> broadcast::Receiver<CaptureAsk> {
        self.asks.subscribe()
    }

    /// `GET /read/ui/capture?<query>`, blocking until a page answers.
    pub fn read(&self, query: &str) -> Reply {
        let (mut of, mut pane) = (CaptureOf::Pane, None);
        for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
            match (key, value) {
                ("of", "window") => of = CaptureOf::Window,
                ("of", "pane") => of = CaptureOf::Pane,
                ("pane", _) => pane = Some(unescape(value)),
                _ => return bad_ask("a capture takes `of=window` or `pane=<id>`"),
            }
        }
        let id = Uuid::now_v7();
        let (answer, answered) = mpsc::sync_channel(1);
        self.held.lock().expect("never poisoned").insert(id, answer);
        let ask = CaptureAsk {
            kind: "changed",
            path: "ui/capture",
            record: CaptureRecord {
                id: id.to_string(),
                of,
                pane,
            },
        };
        let reply = match self.asks.send(ask) {
            Err(_) => no_window(),
            Ok(_) => answered.recv_timeout(self.wait).unwrap_or_else(|_| {
                Reply::refusal(Code::Capture, "no window answered the capture in time")
            }),
        };
        self.held.lock().expect("never poisoned").remove(&id);
        reply
    }

    /// `POST /verb/ui/captured`: the held read answered with it, 204.
    pub fn captured(&self, body: &[u8]) -> Reply {
        let body: Captured = match answers::ask(body) {
            Ok(body) => body,
            Err(refusal) => return refusal,
        };
        let answer = match (body.png, body.error) {
            (Some(png), None) => match base64::engine::general_purpose::STANDARD.decode(png) {
                Ok(png) => Reply {
                    status: 200,
                    content_type: "image/png",
                    body: png,
                    pending: None,
                },
                Err(_) => return bad_ask("png is not base64"),
            },
            (None, Some(CaptureFailure::NoWindow)) => no_window(),
            (None, Some(CaptureFailure::NoPane)) => {
                Reply::refusal(Code::NoPane, "the window shows no such pane")
            }
            _ => return bad_ask("a capture is {id, png} or {id, error: no_window|no_pane}"),
        };
        let held = Uuid::parse_str(&body.id)
            .ok()
            .and_then(|id| self.held.lock().expect("never poisoned").remove(&id));
        let Some(held) = held else {
            return Reply::refusal(Code::NoCapture, "no capture is waiting under that id");
        };
        let _ = held.send(answer);
        Reply {
            status: 204,
            content_type: "application/json",
            body: Vec::new(),
            pending: None,
        }
    }
}

fn no_window() -> Reply {
    Reply::refusal(Code::NoWindow, "no Taji window is open to capture")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_no_page_answers_is_504_and_its_id_is_gone() {
        let capture = Capture::new(Duration::from_millis(20));
        let mut page = capture.page();
        let reply = capture.read("of=window");
        assert_eq!(reply.status, 504);
        let ask = page.try_recv().expect("the ask was framed");
        assert_eq!((ask.record.of, ask.record.pane), (CaptureOf::Window, None));
        let late = serde_json::json!({ "id": ask.record.id, "png": "" }).to_string();
        assert_eq!(capture.captured(late.as_bytes()).status, 404);
    }
}
